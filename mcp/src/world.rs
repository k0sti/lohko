//! The world that the server runs, its save, and what the AI has built in it.

use std::{
    collections::{BTreeSet, HashMap, HashSet},
    path::{Path, PathBuf},
    time::SystemTime,
};

use lohko_app::{App, Brick, Fault, Gaze, Layer, Package, Past, open_folder, write_save};

use crate::{drawer::Drawer, parts::VOXELS};

/// Steps that a new world gets to make itself, and one after a change.
const YOUNG: u32 = 900;
const AFTER: u32 = 60;
/// That can stand where something is built.
const MOST_NEAR: usize = 400_000;
/// That can be taken back.
const MOST_BUILDS: usize = 100;
/// Of all blocks there can be.
const HIGHEST: u8 = 20;

pub type Box3 = [[i32; 3]; 2];
/// The level and the lowest corner.
type Cell = (u8, [i32; 3]);
/// A cell, and which block is in it.
type Kind = (u8, [i32; 3], usize);

fn corner(at: [i32; 3], level: u8) -> [i32; 3] {
    at.map(|v| v >> level << level)
}

/// Finds out fast whether something is written in a cell.
struct Reach {
    cells: HashSet<Cell>,
    /// Those with smaller ones in them.
    around: HashSet<Cell>,
}

impl Reach {
    /// It can be asked about cells of some levels.
    fn new(bricks: &[Brick], levels: impl IntoIterator<Item = u8>) -> Self {
        let levels: BTreeSet<u8> = levels.into_iter().collect();
        let mut around = HashSet::new();
        for brick in bricks {
            let above = levels.range(brick.level + 1..);
            around.extend(above.map(|l| (*l, corner(brick.at, *l))));
        }
        Self {
            cells: bricks.iter().map(|b| (b.level, b.at)).collect(),
            around,
        }
    }

    fn touches(&self, (level, at): Cell) -> bool {
        let mut up = level..=HIGHEST;
        self.around.contains(&(level, at)) || up.any(|l| self.cells.contains(&(l, corner(at, l))))
    }
}

/// Places that something else has by now: their level and lowest corner.
pub type Left = Vec<(u8, [i32; 3])>;

#[derive(Clone, Copy)]
pub enum Which {
    Last,
    One(usize),
    All,
}

pub struct Build {
    pub number: usize,
    pub name: String,
    pub bounds: Box3,
    pub count: usize,
    pub stands: bool,
    /// The build that this came in place of.
    replaced: Option<usize>,
    /// What was done last: the building, or the taking back of it.
    past: Past,
    /// Where it has written.
    bricks: Vec<Brick>,
}

/// What came of a build.
pub struct Built {
    pub number: usize,
    /// Blocks that are new by it.
    pub count: usize,
    pub bounds: Box3,
    /// Blocks of others that it replaces.
    pub gone: usize,
    /// Where the build before it could not be taken away.
    pub left: Left,
}

pub struct World {
    pub app: App,
    pub builds: Vec<Build>,
    package: Package,
    save: Option<PathBuf>,
    /// The save as this has read or written it.
    seen: Option<(SystemTime, u64)>,
    /// Blocks that the AI has made.
    own: HashSet<Kind>,
    kinds: HashMap<String, usize>,
    /// Made when something is looked at for the first time.
    drawer: Option<Drawer>,
}

fn lines(faults: Vec<Fault>) -> String {
    let lines: Vec<String> = faults.iter().map(Fault::to_string).collect();
    lines.join("\n")
}

fn stamp(file: &Path) -> Option<(SystemTime, u64)> {
    let about = file.metadata().ok()?;
    Some((about.modified().ok()?, about.len()))
}

fn load(package: &Package, file: &Path) -> Result<App, String> {
    let text = std::fs::read_to_string(file).map_err(|e| format!("{}: {e}", file.display()))?;
    App::open(package.clone(), &text).map_err(lines)
}

fn run(app: &mut App, most: u32) {
    for _ in 0..most {
        if !app.awake() {
            break;
        }
        app.step();
    }
    // Nobody reads it, and it would grow.
    app.take_log();
}

impl World {
    pub fn open(folder: &Path, save: Option<PathBuf>) -> Result<Self, String> {
        let package = open_folder(folder).map_err(lines)?;
        let old = save.as_deref().filter(|f| f.exists());
        let seen = old.and_then(stamp);
        let app = match old {
            Some(file) => load(&package, file)?,
            None => {
                let mut app = App::start(package.clone(), 1).map_err(lines)?;
                run(&mut app, YOUNG);
                app
            }
        };
        let world = Self {
            app,
            builds: Vec::new(),
            package,
            save,
            seen,
            own: HashSet::new(),
            kinds: HashMap::new(),
            drawer: None,
        };
        world.layer()?;
        Ok(world)
    }

    pub fn name(&self) -> &str {
        &self.package.manifest.name
    }

    pub fn is_kept(&self) -> bool {
        self.save.is_some()
    }

    /// Where one builds: the land, or else the first node with blocks.
    pub fn layer(&self) -> Result<Layer, String> {
        let mut all = self.app.layers();
        all.retain(|l| l.shown);
        all.sort_by_key(|l| !l.land);
        let first = all.into_iter().next();
        first.ok_or_else(|| "this world has no blocks to build with".into())
    }

    /// Takes in what another program, such as the editor, has saved meanwhile. Says if it did.
    pub fn refresh(&mut self) -> Result<bool, String> {
        let Some(file) = &self.save else {
            return Ok(false);
        };
        let now = stamp(file);
        if now.is_none() || now == self.seen {
            return Ok(false);
        }
        // Nodes and blocks have the same numbers as before, so builds can still be taken back.
        self.app = load(&self.package, file)?;
        self.seen = now;
        if let Some(drawer) = &mut self.drawer {
            drawer.clear();
        }
        Ok(true)
    }

    /// What each eye sees, as `Drawer::draw` gives it.
    pub fn draw(&mut self, eyes: &[Gaze], size: [usize; 2]) -> Result<Vec<Vec<u8>>, String> {
        if self.drawer.is_none() {
            let made = Drawer::new().map_err(|e| {
                format!("No pictures can be made on this computer: {e}. Use `around` and `map`.")
            })?;
            self.drawer = Some(made);
        }
        let drawer = self.drawer.as_mut().expect("it was made");
        let app = &self.app;
        Ok(eyes
            .iter()
            .map(|eye| drawer.draw(app, *eye, size))
            .collect())
    }

    fn keep(&mut self) -> Result<(), String> {
        run(&mut self.app, AFTER);
        if let Some(file) = &self.save {
            write_save(file, &self.app)
                .map_err(|e| format!("It is done, but could not be saved: {e}"))?;
            self.seen = stamp(file);
        }
        Ok(())
    }

    fn near(&self, layer: &Layer, bounds: Box3) -> Result<HashSet<Brick>, String> {
        let all = self.app.bricks(layer.id, bounds, MOST_NEAR);
        let all = all.ok_or("too much stands there already. Build it in smaller parts")?;
        Ok(all.into_iter().collect())
    }

    fn at(&self, number: usize) -> Result<usize, String> {
        let at = self.builds.iter().position(|b| b.number == number);
        at.ok_or_else(|| format!("there is no build {number}"))
    }

    /// Blocks of one kind have one number here, whatever state they are in.
    fn kind(&mut self, brick: &Brick) -> Kind {
        let id = self.app.named(brick.number).map_or(String::new(), |n| n.0);
        let next = self.kinds.len();
        let kind = *self.kinds.entry(id).or_insert(next);
        (brick.level, brick.at, kind)
    }

    /// Has no build that stands been made over this one? When such a one goes later, it would bring
    /// back what this has built.
    fn is_free(&self, at: usize) -> Result<(), String> {
        let build = &self.builds[at];
        let mut later = self.builds[at + 1..].iter().filter(|b| b.stands).peekable();
        if later.peek().is_none() {
            return Ok(());
        }
        let reach = Reach::new(&build.bricks, 0..=HIGHEST);
        let meets = |b: &Brick| reach.touches((b.level, b.at));
        let over = later.find(|b| b.bricks.iter().any(meets));
        match over {
            Some(other) => Err(format!(
                "Nothing was changed: build {} was made over build {}. Take that back first. \
                 Afterwards you can make it `again`.",
                other.number, build.number
            )),
            None => Ok(()),
        }
    }

    /// Builds, in place of an earlier build if one is given. With `check` it only tells what would
    /// come of it. Unless it may go `over` them, it leaves alone all blocks of others.
    pub fn build(
        &mut self,
        name: &str,
        bricks: &[Brick],
        (replaces, over, check): (Option<usize>, bool, bool),
    ) -> Result<Built, String> {
        let layer = self.layer()?;
        let bounds = bounds(bricks).ok_or("there is nothing in it")?;
        let replaced = replaces.map(|n| self.at(n)).transpose()?;
        if let Some(at) = replaced {
            if !self.builds[at].stands {
                let number = self.builds[at].number;
                return Err(format!("build {number} doesn't stand"));
            }
            self.is_free(at)?;
        }

        // What is in the way is found before anything is changed.
        let before = self.near(&layer, bounds)?;
        let reach = Reach::new(bricks, before.iter().map(|b| b.level));
        let same: HashSet<&Brick> = bricks.iter().collect();
        let mut gone = Vec::new();
        for brick in &before {
            let kind = self.kind(brick);
            let goes = reach.touches((brick.level, brick.at)) && !same.contains(brick);
            if goes && !self.own.contains(&kind) {
                gone.push(*brick);
            }
        }
        if !over
            && !check
            && let Some([low, high]) = self::bounds(&gone)
        {
            return Err(format!(
                "Nothing was built: {} blocks are in the way that you haven't made in this \
                 session, from {} to {}. Build elsewhere, or ask the person whether they may go, \
                 and then set `over`.",
                gone.len(),
                place(low),
                place(high)
            ));
        }
        let number = self.builds.last().map_or(1, |b| b.number + 1);
        let mut built = Built {
            number,
            count: 0,
            bounds,
            gone: gone.len(),
            left: Vec::new(),
        };
        if check {
            let last: HashMap<_, _> = bricks.iter().map(|b| ((b.level, b.at), b.number)).collect();
            built.count = last.values().filter(|n| **n != 0).count();
            return Ok(built);
        }

        if let Some(at) = replaced {
            built.left = self.flip(at)?;
        }
        // All of the blocks that it breaks, also where they are outside of it.
        let wide = self::bounds(&before.iter().copied().collect::<Vec<_>>());
        let wide = wide.map_or(bounds, |b| join(b, bounds));
        let done = self.near(&layer, wide).and_then(|before| {
            let past = self.app.write(layer.id, bricks)?;
            Ok((before, past))
        });
        let (before, past) = match done {
            Ok(done) => done,
            Err(text) => {
                if let Some(at) = replaced {
                    self.flip(at)?;
                }
                return Err(text);
            }
        };
        let after = self.near(&layer, wide).unwrap_or_default();
        let mut whole: HashMap<Cell, Kind> = HashMap::new();
        for brick in before.difference(&after) {
            let kind = self.kind(brick);
            whole.insert((brick.level, brick.at), kind);
        }
        for brick in after.difference(&before) {
            let kind = self.kind(brick);
            // What is left of a broken block is whose the block was.
            let of = (brick.level + 1..=HIGHEST)
                .find_map(|l| whole.get(&(l, corner(brick.at, l))))
                .filter(|_| !reach.touches((brick.level, brick.at)));
            if of.is_none_or(|of| self.own.contains(of)) {
                self.own.insert(kind);
            }
            built.count += usize::from(of.is_none());
        }
        self.builds.push(Build {
            number,
            name: name.to_owned(),
            bounds,
            count: built.count,
            stands: true,
            replaced: replaces,
            past,
            bricks: bricks.to_vec(),
        });
        if self.builds.len() > MOST_BUILDS {
            self.builds.remove(0);
        }
        self.keep()?;
        Ok(built)
    }

    /// Takes one build back, or makes it again, and nothing else.
    fn flip(&mut self, at: usize) -> Result<Left, String> {
        let build = &mut self.builds[at];
        let taken = self.app.take_back(&build.past)?;
        build.past = taken.past;
        build.stands = !build.stands;
        Ok(taken.left)
    }

    fn older(&self, at: usize) -> Option<usize> {
        self.builds[at].replaced.and_then(|n| self.at(n).ok())
    }

    /// The same, and the build that it had replaced goes the other way.
    fn turn(&mut self, at: usize) -> Result<Left, String> {
        let older = self.older(at);
        let mut left = Vec::new();
        if self.builds[at].stands {
            left.extend(self.flip(at)?);
            if let Some(older) = older.filter(|o| !self.builds[*o].stands) {
                left.extend(self.flip(older)?);
            }
        } else {
            if let Some(older) = older.filter(|o| self.builds[*o].stands) {
                left.extend(self.flip(older)?);
            }
            left.extend(self.flip(at)?);
        }
        Ok(left)
    }

    /// Can a build that doesn't stand be made again? Not if another came in its place, or in the
    /// place of the one that it had replaced.
    fn can_return(&self, at: usize) -> bool {
        let number = self.builds[at].number;
        let mut newer = (0..self.builds.len()).filter(|n| self.builds[*n].replaced == Some(number));
        !newer.any(|n| self.holds(n)) && self.older(at).is_none_or(|o| self.builds[o].stands)
    }

    /// Does a build stand, or one that came in its place?
    fn holds(&self, at: usize) -> bool {
        let number = self.builds[at].number;
        let mut newer =
            (at + 1..self.builds.len()).filter(|n| self.builds[*n].replaced == Some(number));
        self.builds[at].stands || newer.any(|n| self.holds(n))
    }

    /// The next one to take back, from the last to the first, or to make again, the other way.
    fn next(&self, again: bool) -> Option<usize> {
        let mut all = 0..self.builds.len();
        match again {
            true => all.find(|n| !self.builds[*n].stands && self.can_return(*n)),
            false => all.rfind(|n| self.builds[*n].stands),
        }
    }

    /// Takes builds back, or makes them again. Gives for each its number, and where something else
    /// was left alone.
    pub fn undo(&mut self, which: Which, again: bool) -> Result<Vec<(usize, Left)>, String> {
        let mut all = Vec::new();
        match which {
            Which::One(number) => {
                let at = self.at(number)?;
                if self.builds[at].stands == again {
                    let how = if again { "stands" } else { "was taken back" };
                    return Err(format!("build {number} {how} already"));
                }
                if !again {
                    self.is_free(at)?;
                } else if !self.can_return(at) {
                    return Err(format!("another build has the place of build {number} now"));
                }
                all.push((number, self.turn(at)?));
            }
            Which::Last | Which::All => {
                // It ends, as each goes to one with a lower number here, or a higher one.
                while let Some(at) = self.next(again) {
                    all.push((self.builds[at].number, self.turn(at)?));
                    if matches!(which, Which::Last) {
                        break;
                    }
                }
            }
        }
        if all.is_empty() {
            let what = if again { "make again" } else { "take back" };
            return Err(format!("there is nothing of yours to {what}"));
        }
        self.keep()?;
        Ok(all)
    }
}

fn join([a, b]: Box3, [c, d]: Box3) -> Box3 {
    [
        std::array::from_fn(|i| a[i].min(c[i])),
        std::array::from_fn(|i| b[i].max(d[i])),
    ]
}

/// The box around blocks, in voxels.
pub fn bounds(bricks: &[Brick]) -> Option<Box3> {
    let mut all = bricks.iter();
    let of = |b: &Brick| [b.at, b.at.map(|v| v + (1 << b.level))];
    let first = of(all.next()?);
    Some(all.map(of).fold(first, join))
}

/// A place in metres, as an AI reads and writes it.
pub fn place(at: [i32; 3]) -> String {
    let [x, y, z] = at.map(|v| f64::from(v) / VOXELS);
    format!("[{x}, {y}, {z}]")
}
