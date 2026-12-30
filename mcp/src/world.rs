//! The world that the server runs, its save, and what the AI has built in it.

use std::{
    collections::{BTreeMap, BTreeSet, HashMap, HashSet},
    fs,
    io::Write,
    path::{Path, PathBuf},
    time::SystemTime,
};

use lohko_app::{
    App, Brick, Fault, Gaze, Id, Kept, Layer, Package, Past, Value, open_folder, write_save,
};

use crate::{
    drawer::Drawer,
    parts::{MOST_BLOCKS, VOXELS},
    studio::{Maker, Studio},
    things::{self, Put},
};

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

/// What was left as it is, since somebody has changed it.
#[derive(Default)]
pub struct Left {
    /// Places that something else has by now: their level and lowest corner.
    pub blocks: Vec<(u8, [i32; 3])>,
    /// Things, by the lowest corner of where they were.
    pub things: Vec<[i32; 3]>,
}

impl Left {
    fn add(&mut self, other: Self) {
        self.blocks.extend(other.blocks);
        self.things.extend(other.things);
    }
}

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
    pub things: usize,
    pub stands: bool,
    /// The build that this came in place of.
    replaced: Option<usize>,
    /// What was done last: the building, or the taking back of it.
    past: Past,
    /// Where it has written.
    bricks: Vec<Brick>,
    placed: Vec<Placed>,
}

/// What a node is: its kind, the one above it, those below it and its properties.
#[derive(PartialEq)]
struct Node(String, Option<Id>, Vec<Id>, Vec<(String, Value)>);

/// A thing of a build.
struct Placed {
    id: Id,
    kind: String,
    /// The node above it, and where it was placed.
    up: Id,
    how: [[f64; 3]; 2],
    /// All of it as it was placed. If that is another now, somebody has changed it.
    stands: Node,
    /// Where it is, for who is told of it.
    corner: [i32; 3],
    /// What it was when it was taken back.
    kept: Option<Kept>,
}

/// What came of a build.
pub struct Built {
    pub number: usize,
    /// Blocks that are new by it.
    pub count: usize,
    pub things: usize,
    pub bounds: Box3,
    /// Blocks of others that it replaces.
    pub gone: usize,
    /// Where the build before it could not be taken away.
    pub left: Left,
}

/// What one looks at and builds in: a world of one's own, or one that somebody hosts.
pub struct Scene<'a> {
    pub app: &'a App,
    pub name: &'a str,
    pub shelf: Option<&'a Path>,
    pub builds: Vec<Sketch>,
    /// Where whoever looks is, if they have a body.
    pub here: Option<[f64; 2]>,
    /// Blocks that one build can have.
    pub most: usize,
    /// Does somebody else run it?
    pub is_joined: bool,
}

/// What is told of a build.
#[derive(Clone)]
pub struct Sketch {
    pub number: usize,
    pub name: String,
    pub bounds: Box3,
    pub count: usize,
    pub things: usize,
    pub stands: bool,
}

impl Scene<'_> {
    /// Where one builds: the land, or else the first node with blocks.
    pub fn layer(&self) -> Result<Layer, String> {
        layer(self.app)
    }
}

pub fn layer(app: &App) -> Result<Layer, String> {
    let mut all = app.layers();
    all.retain(|l| l.shown);
    all.sort_by_key(|l| !l.land);
    let first = all.into_iter().next();
    first.ok_or_else(|| "this world has no blocks to build with".into())
}

/// Those of some blocks that others which are written there would replace.
pub fn replaced(before: &[Brick], new: &[Brick]) -> Vec<Brick> {
    let reach = Reach::new(new, before.iter().map(|b| b.level));
    let same: HashSet<&Brick> = new.iter().collect();
    let goes = |b: &&Brick| reach.touches((b.level, b.at)) && !same.contains(b);
    before.iter().filter(goes).copied().collect()
}

pub struct World {
    pub app: App,
    pub builds: Vec<Build>,
    package: Package,
    folder: PathBuf,
    shelf: Option<PathBuf>,
    pub maker: Option<Maker>,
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
    /// Things from the shelf are written into the folder when they are placed.
    pub fn open(
        folder: &Path,
        save: Option<PathBuf>,
        shelf: Option<PathBuf>,
    ) -> Result<Self, String> {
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
            folder: folder.to_owned(),
            shelf,
            maker: None,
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

    /// Lets it `paint` and `make` new things for its shelf.
    pub fn with_studio(mut self, studio: Studio) -> Result<Self, String> {
        let shelf = self
            .shelf()
            .ok_or("a studio needs a shelf for what it makes")?;
        self.maker = Some(Maker::new(studio, shelf)?);
        Ok(self)
    }

    pub fn shelf(&self) -> Option<&Path> {
        self.shelf.as_deref()
    }

    pub fn has_kind(&self, name: &str) -> bool {
        self.package.kinds.contains_key(name)
    }

    pub fn is_kept(&self) -> bool {
        self.save.is_some()
    }

    pub fn layer(&self) -> Result<Layer, String> {
        layer(&self.app)
    }

    pub fn scene(&self) -> Scene<'_> {
        let sketch = |b: &Build| Sketch {
            number: b.number,
            name: b.name.clone(),
            bounds: b.bounds,
            count: b.count,
            things: b.things,
            stands: b.stands,
        };
        Scene {
            app: &self.app,
            name: self.name(),
            shelf: self.shelf(),
            builds: self.builds.iter().map(sketch).collect(),
            here: None,
            most: MOST_BLOCKS,
            is_joined: false,
        }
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
        // It may have new things or blocks, whose files are in the folder.
        let package = open_folder(&self.folder).map_err(lines)?;
        let app = load(&package, file)?;
        self.adopt(package, app);
        self.seen = now;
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

    /// Goes on with the same world, opened anew. Nodes have the same numbers as before, but blocks may
    /// have others, and what is kept to take builds back gets those too.
    fn adopt(&mut self, package: Package, app: App) -> BTreeMap<u16, u16> {
        let to = app.numbers_from(&self.app);
        for build in &mut self.builds {
            build.past.renumber(&to);
            renumber(&mut build.bricks, &to);
        }
        (self.package, self.app) = (package, app);
        if let Some(drawer) = &mut self.drawer {
            drawer.clear();
        }
        to
    }

    /// The files that the world needs for these things and doesn't have yet.
    fn missing(&self, things: &[Put]) -> Result<Vec<(PathBuf, String)>, String> {
        let names: BTreeSet<&str> = things.iter().map(|t| t.name.as_str()).collect();
        let mut all = Vec::new();
        for name in names {
            let other = || {
                format!(
                    "this world has another `{name}` already. Give the new one another name on \
                     the shelf"
                )
            };
            let mut new = Vec::new();
            let files = things::find(self.shelf(), name)?.files()?;
            // One with materials of its own is not the one that has none.
            let own = things::materials(name);
            let there = fs::symlink_metadata(self.folder.join(&own)).is_ok();
            if there && !files.contains_key(&own) {
                return Err(other());
            }
            for (path, text) in files {
                let file = self.folder.join(path);
                match things::read(&file) {
                    Ok(old) if old == text => {}
                    // What cannot be read is not ours either.
                    _ if fs::symlink_metadata(&file).is_ok() => return Err(other()),
                    _ => new.push((file, text)),
                }
            }
            // It may also have the kind from somewhere else.
            if !new.is_empty() && self.package.kinds.contains_key(name) {
                return Err(other());
            }
            all.append(&mut new);
        }
        Ok(all)
    }

    /// Writes files of things into the folder of the world, and opens it with them. The blocks that
    /// are to be built get their new numbers.
    fn install(
        &mut self,
        files: Vec<(PathBuf, String)>,
        bricks: &mut [Brick],
    ) -> Result<(), String> {
        if files.is_empty() {
            return Ok(());
        }
        let mut written = Vec::new();
        let mut write = |file: PathBuf, text: String| -> Result<(), String> {
            let fault = |e: std::io::Error| format!("{}: {e}", file.display());
            let up = file.parent().expect("it is in a folder");
            fs::create_dir_all(up).map_err(fault)?;
            // It could lead out of the world.
            if fs::symlink_metadata(up).map_err(fault)?.is_symlink() {
                return Err(format!("{} is a link", up.display()));
            }
            let mut new = fs::File::create_new(&file).map_err(fault)?;
            written.push(file.clone());
            new.write_all(text.as_bytes()).map_err(fault)
        };
        let done = files.into_iter().try_for_each(|(f, text)| write(f, text));
        let opened = done.and_then(|()| {
            let package = open_folder(&self.folder).map_err(lines)?;
            let app = App::open(package.clone(), &self.app.save()).map_err(lines)?;
            Ok((package, app))
        });
        match opened {
            Ok((package, app)) => {
                let to = self.adopt(package, app);
                renumber(bricks, &to);
                Ok(())
            }
            Err(text) => {
                written.iter().for_each(|file| _ = fs::remove_file(file));
                Err(format!("The world doesn't open with it: {text}"))
            }
        }
    }

    fn node(&self, id: Id) -> Option<Node> {
        let tree = self.app.tree();
        if !tree.has(id) {
            return None;
        }
        let properties = tree.properties(id);
        let properties = properties.map(|(k, v)| (k.to_owned(), v.clone()));
        let kind = tree.kind(id).to_owned();
        Some(Node(
            kind,
            tree.up(id),
            tree.down(id).to_vec(),
            properties.collect(),
        ))
    }

    /// A new node of a kind, with its place and turn.
    fn stand(&mut self, up: Id, kind: &str, [at, turn]: [[f64; 3]; 2]) -> Result<Id, String> {
        let id = self.app.plant(up, kind, at)?;
        if let Err(text) = self.app.set(id, "node.turn", Some(Value::from(turn))) {
            _ = self.app.pull(id);
            return Err(text);
        }
        Ok(id)
    }

    fn place(&mut self, up: Id, put: &Put) -> Result<Placed, String> {
        let how = [put.at, [0.0, put.turn, 0.0]];
        let id = self.stand(up, &put.name, how)?;
        Ok(Placed {
            id,
            kind: put.name.clone(),
            up,
            how,
            stands: self.node(id).ok_or("it went away again")?,
            corner: put.bounds[0],
            kept: None,
        })
    }

    /// Puts a thing of a build back, or takes it away. False if somebody has changed it: it stays.
    fn turn_thing(&mut self, one: &mut Placed, stand: bool) -> Result<bool, String> {
        let now = self.node(one.id).filter(|n| n.0 == one.kind);
        let is_same = now.as_ref() == Some(&one.stands);
        if !stand {
            if is_same {
                one.kept = Some(self.app.pull(one.id)?);
            }
            return Ok(is_same || now.is_none());
        }
        // It never went, or another program has brought it back.
        if is_same || (now.is_some() && one.kept.is_none()) {
            one.kept = None;
            return Ok(true);
        }
        let kept = one.kept.as_ref();
        if !kept.is_some_and(|k| self.app.plant_again(k).is_ok()) {
            // Somebody has taken it away, or something else has its number by now.
            one.id = self.stand(one.up, &one.kind, one.how)?;
            one.stands = self.node(one.id).ok_or("it went away again")?;
        }
        one.kept = None;
        Ok(true)
    }

    /// All things of a build. If one cannot be put back, none are.
    fn turn_things(&mut self, at: usize, stand: bool) -> Result<Vec<[i32; 3]>, String> {
        let mut all = std::mem::take(&mut self.builds[at].placed);
        let (mut left, mut fault) = (Vec::new(), None);
        for i in 0..all.len() {
            match self.turn_thing(&mut all[i], stand) {
                Ok(true) => {}
                Ok(false) => left.push(all[i].corner),
                Err(text) => {
                    for one in &mut all[..i] {
                        _ = self.turn_thing(one, !stand);
                    }
                    fault = Some(text);
                    break;
                }
            }
        }
        self.builds[at].placed = all;
        fault.map_or(Ok(left), Err)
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
        (mut bricks, things): (Vec<Brick>, &[Put]),
        (replaces, over, check): (Option<usize>, bool, bool),
    ) -> Result<Built, String> {
        let layer = self.layer()?;
        let of_things = things.iter().map(|t| t.bounds).reduce(join);
        let of_blocks = bounds(&bricks);
        let bounds = of_blocks.into_iter().chain(of_things).reduce(join);
        let bounds = bounds.ok_or("there is nothing in it")?;
        let files = self.missing(things)?;
        let replaced = replaces.map(|n| self.at(n)).transpose()?;
        if let Some(at) = replaced {
            if !self.builds[at].stands {
                let number = self.builds[at].number;
                return Err(format!("build {number} doesn't stand"));
            }
            self.is_free(at)?;
        }

        // What is in the way is found before anything is changed.
        // Things may stand among blocks, and take none away.
        let written = of_blocks.unwrap_or([bounds[0]; 2]);
        let before = self.near(&layer, written)?;
        let reach = Reach::new(&bricks, before.iter().map(|b| b.level));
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
            things: things.len(),
            bounds,
            gone: gone.len(),
            left: Left::default(),
        };
        if check {
            let last: HashMap<_, _> = bricks.iter().map(|b| ((b.level, b.at), b.number)).collect();
            built.count = last.values().filter(|n| **n != 0).count();
            return Ok(built);
        }
        self.install(files, &mut bricks)?;

        if let Some(at) = replaced {
            built.left = self.flip(at)?;
        }
        // All of the blocks that it breaks, also where they are outside of it.
        let wide = self::bounds(&before.iter().copied().collect::<Vec<_>>());
        let wide = wide.map_or(written, |b| join(b, written));
        let done = self.near(&layer, wide).and_then(|before| {
            let past = self.app.write(layer.id, &bricks)?;
            let mut placed = Vec::new();
            for thing in things {
                match self.place(layer.id, thing) {
                    Ok(one) => placed.push(one),
                    Err(text) => {
                        for one in &placed {
                            self.app.pull(one.id)?;
                        }
                        self.app.take_back(&past)?;
                        return Err(text);
                    }
                }
            }
            Ok((before, past, placed))
        });
        let (before, past, placed) = match done {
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
            things: things.len(),
            stands: true,
            replaced: replaces,
            past,
            bricks,
            placed,
        });
        if self.builds.len() > MOST_BUILDS {
            self.builds.remove(0);
        }
        self.keep()?;
        Ok(built)
    }

    /// Takes one build back, or makes it again, and nothing else. All of it, or nothing.
    fn flip(&mut self, at: usize) -> Result<Left, String> {
        let taken = self.app.take_back(&self.builds[at].past)?;
        let things = match self.turn_things(at, !self.builds[at].stands) {
            Ok(things) => things,
            Err(text) => {
                self.app.take_back(&taken.past)?;
                return Err(text);
            }
        };
        let build = &mut self.builds[at];
        build.past = taken.past;
        build.stands = !build.stands;
        let blocks = taken.left;
        Ok(Left { blocks, things })
    }

    fn older(&self, at: usize) -> Option<usize> {
        self.builds[at].replaced.and_then(|n| self.at(n).ok())
    }

    /// The same, and the build that it had replaced goes the other way.
    fn turn(&mut self, at: usize) -> Result<Left, String> {
        let stands = self.builds[at].stands;
        let older = self.older(at);
        let older = older.filter(|o| self.builds[*o].stands != stands);
        // First goes what stands.
        let (first, second) = match older {
            Some(older) if !stands => (older, Some(at)),
            _ => (at, older),
        };
        let mut left = self.flip(first)?;
        if let Some(second) = second {
            match self.flip(second) {
                Ok(more) => left.add(more),
                Err(text) => {
                    self.flip(first)?;
                    return Err(text);
                }
            }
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
                    match self.turn(at) {
                        Ok(left) => all.push((self.builds[at].number, left)),
                        Err(text) if all.is_empty() => return Err(text),
                        // The others are done, and stay so.
                        Err(text) => {
                            self.keep()?;
                            let number = self.builds[at].number;
                            return Err(format!(
                                "{} builds are done, but not build {number}: {text}",
                                all.len()
                            ));
                        }
                    }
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

fn renumber(bricks: &mut [Brick], to: &BTreeMap<u16, u16>) {
    for brick in bricks {
        brick.number = to.get(&brick.number).copied().unwrap_or(0);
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
