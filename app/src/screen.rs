//! The 2D tree on one machine: who has the focus, what is written, and what was pointed at. The
//! app only hears what came of it, as `Act`.

use std::{
    collections::{BTreeMap, VecDeque},
    sync::Arc,
};

use epaint::{
    AlphaFromCoverage, ClippedPrimitive, ClippedShape, Color32, FontFamily, FontId, Fonts,
    ImageDelta, Pos2, Rect, Shape, Stroke, StrokeKind, TessellationOptions, Tessellator, Vec2,
    text::{FontData, FontDefinitions, cursor::CCursor},
};

use crate::{
    App, Value,
    acts::{Act, Done, could_be, value},
    edit::{Edit, Go},
    flat::{Flat, Layout, MARGIN, Seen, Spot, View, What, ink},
    style::Style,
    tree::Id,
};

/// What was done with a mouse or a finger.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Point {
    Down,
    Move,
    Up,
}

/// A key goes down. `code` is as in browsers, by its place, and `text` is what it writes.
#[derive(Clone, Copy, Debug, Default)]
pub struct Key<'a> {
    pub code: &'a str,
    pub text: Option<&'a str>,
    pub shift: bool,
    pub ctrl: bool,
}

/// What was copied, also in other programs.
pub trait Clip {
    fn get(&mut self) -> Option<String>;
    fn set(&mut self, text: String);
}

/// Only for this app.
impl Clip for String {
    fn get(&mut self) -> Option<String> {
        Some(self.clone())
    }

    fn set(&mut self, text: String) {
        *self = text;
    }
}

const SIDE: usize = 2048;
/// Seconds that a direction is held until it goes on, and between two moves then.
const HELD: [f64; 2] = [0.4, 0.11];
/// Seconds after which a guest believes the host, whatever was written here.
const TRUST: f64 = 2.0;
/// Points that a finger may slip.
const SLIP: f32 = 10.0;

struct Writing {
    edit: Edit,
    /// What the tree had when it was last seen.
    known: String,
    /// What the tree doesn't have yet.
    sent: VecDeque<String>,
    /// What was confirmed, and for how long the app can still answer that.
    done: Option<(String, f64)>,
}

struct Focus {
    id: Id,
    rect: Rect,
    top: Id,
    within: Option<Id>,
    /// Is it shown? Not to those who only point.
    ring: bool,
    writing: Option<Writing>,
    board: Option<Board>,
}

/// Letters to choose from, for those who have no keys.
#[derive(Clone, Copy, Default)]
struct Board {
    row: usize,
    column: usize,
    shift: bool,
}

const ROWS: [&str; 4] = ["1234567890", "qwertyuiopå", "asdfghjklöä", "zxcvbnm,.-?"];
const LAST: [(&str, &str); 6] = [
    ("Shift", "shift"),
    ("Space", " "),
    ("<", "left"),
    (">", "right"),
    ("Erase", "erase"),
    ("Done", "done"),
];

impl Board {
    fn width(row: usize) -> usize {
        ROWS.get(row).map_or(LAST.len(), |r| r.chars().count())
    }

    fn go(&mut self, [x, y]: [i32; 2]) {
        let count = ROWS.len() + 1;
        let row = (self.row as i32 + y).rem_euclid(count as i32) as usize;
        // About as far to the side as before.
        let part = (self.column as f32 + 0.5) / Self::width(self.row) as f32;
        let wide = Self::width(row);
        if row != self.row {
            self.column = ((part * wide as f32) as usize).min(wide - 1);
        }
        self.row = row;
        self.column = (self.column as i32 + x).rem_euclid(wide as i32) as usize;
    }
}

struct Drag {
    from: Pos2,
    last: Pos2,
    /// What scrolls under the finger.
    within: Option<Id>,
    slipped: bool,
    /// Text is selected with it.
    field: Option<Id>,
}

pub struct Screen {
    fonts: Fonts,
    /// The fonts of the app that are among them. A guest can get another version of its app.
    dressed: BTreeMap<String, Arc<[u8]>>,
    flat: Flat,
    room: Rect,
    people: BTreeMap<i64, Focus>,
    scrolls: BTreeMap<Id, f64>,
    /// Seconds since something was last written or scrolled here.
    since: f64,
    under: Option<Id>,
    pressed: Option<Id>,
    drag: Option<Drag>,
    keys: Vec<(Rect, usize, usize, i64)>,
    held: BTreeMap<i64, ([i32; 2], f64)>,
    /// How sticks lie, for each person.
    sticks: BTreeMap<(i64, bool), f64>,
    /// Is there also a world that people move in?
    world: bool,
    /// Does the system show letters to those who touch a field?
    pub letters: bool,
    out: Vec<Done>,
    stale: bool,
    /// What scripts want people to be at, once it is laid out.
    asked: BTreeMap<i64, Id>,
    /// Where the tree has what scrolls.
    known: BTreeMap<Id, f64>,
    /// Where the page wants panels, or that it doesn't show them now.
    docks: BTreeMap<Id, Option<Rect>>,
    /// It is only looked at, while people play.
    rests: bool,
}

/// A panel of the app, for the tabs of a page.
#[derive(Clone, Debug, PartialEq, serde::Serialize)]
pub struct Panel {
    pub node: u32,
    pub title: String,
    /// Does the app show it now?
    pub shown: bool,
    /// The action that opens and closes it, if one does.
    pub key: Option<String>,
    /// Is it away while people play with their panels beside them?
    pub leaves: bool,
    /// Who has the mouse while it is open: itself, or the app has it `held` or `free`.
    pub mouse: Option<String>,
    /// Where its tab is at first.
    pub side: Option<String>,
    /// How many points it is high at most.
    pub high: Option<f64>,
    /// The function key of its tab, 6 for F6.
    pub number: Option<f64>,
    /// The page may show something of its own by this name instead.
    pub page: Option<String>,
}

/// Those of the app, and after them the ones that every app has.
fn fonts(style: &Style) -> Fonts {
    let mut fonts = FontDefinitions::empty();
    let own = [
        ("text", epaint_default_fonts::UBUNTU_LIGHT),
        ("signs", epaint_default_fonts::NOTO_EMOJI_REGULAR),
    ];
    for (name, bytes) in own {
        let data = FontData::from_static(bytes);
        fonts.font_data.insert(name.into(), data.into());
    }
    let last = || own.iter().map(|(name, _)| (*name).to_owned());
    let mut all = |family, first: Option<String>| {
        let names = first.into_iter().chain(last()).collect();
        fonts.families.insert(family, names);
    };
    // A file has a slash or an end, so it is never called as one of ours.
    let text = style.fonts.get("text");
    all(FontFamily::Proportional, text.cloned());
    all(FontFamily::Monospace, text.cloned());
    for (name, file) in &style.fonts {
        all(FontFamily::Name(name.as_str().into()), Some(file.clone()));
    }
    for file in style.fonts.values() {
        let data = FontData::from_owned(style.letters[file].to_vec());
        fonts.font_data.insert(file.clone(), data.into());
    }
    Fonts::new(SIDE, AlphaFromCoverage::default(), fonts)
}

impl Default for Screen {
    fn default() -> Self {
        Self {
            fonts: fonts(&Style::default()),
            dressed: BTreeMap::new(),
            flat: Flat::default(),
            room: Rect::from_min_size(Pos2::ZERO, Vec2::new(1280.0, 720.0)),
            people: BTreeMap::new(),
            scrolls: BTreeMap::new(),
            since: 0.0,
            under: None,
            pressed: None,
            drag: None,
            keys: Vec::new(),
            held: BTreeMap::new(),
            sticks: BTreeMap::new(),
            world: false,
            letters: false,
            out: Vec::new(),
            stale: true,
            asked: BTreeMap::new(),
            known: BTreeMap::new(),
            docks: BTreeMap::new(),
            rests: false,
        }
    }
}

/// What is to be drawn: triangles in points, and models over them.
pub(crate) struct Drawn {
    pub meshes: Vec<ClippedPrimitive>,
    pub views: Vec<View>,
    pub letters: Option<ImageDelta>,
}

fn middle(rect: Rect) -> Pos2 {
    rect.center()
}

impl Screen {
    /// Lays out the 2D tree on a screen of this size in points. `world` is whether something else
    /// is seen too, and `at` where nodes of it are.
    pub(crate) fn lay(
        &mut self,
        app: &App,
        size: [f32; 2],
        sharp: f32,
        world: bool,
        at: &dyn Fn(Id) -> Option<[f32; 2]>,
    ) {
        self.stale = false;
        self.world = world;
        self.room = Rect::from_min_size(Pos2::ZERO, size.into());
        let package = app.package();
        let style = &package.style;
        let has = |(name, file): (&String, &String)| {
            let font = self.dressed.get(name);
            font.is_some_and(|f| Arc::ptr_eq(f, &style.letters[file]))
        };
        if style.fonts.len() != self.dressed.len() || !style.fonts.iter().all(has) {
            let own = style.fonts.iter();
            let own = own.map(|(name, file)| (name.clone(), style.letters[file].clone()));
            self.dressed = own.collect();
            self.fonts = fonts(style);
        }
        self.fonts.begin_pass(SIDE, AlphaFromCoverage::default());
        let tree = app.world();
        for (id, focus) in &mut self.people {
            // Those who have left.
            if app.here.as_ref().is_some_and(|h| !h.contains(id)) {
                focus.ring = false;
            }
        }
        let edits = self.people.values();
        let edits = edits.filter_map(|f| Some((f.id, &f.writing.as_ref()?.edit)));
        let dragged = self.dragged();
        let layout = Layout {
            world: &tree,
            style: &package.style,
            fonts: self.fonts.with_pixels_per_point(sharp),
            sharp,
            seen: Seen {
                edits: edits.collect(),
                scrolls: &self.scrolls,
                rings: self
                    .people
                    .values()
                    .filter(|f| f.ring)
                    .map(|f| f.id)
                    .collect(),
                under: self.under,
                pressed: self.pressed,
                dragged,
                parts: app.parts(),
                here: app.here.as_ref(),
            },
            at,
            out: Flat::default(),
            top: None,
            within: None,
            docks: &self.docks,
            lifted: None,
        };
        self.flat = layout.all(self.room);
        let scrolls = self.flat.spots.iter().filter(|s| s.is_scroll());
        let at = |id| value(&tree.tree, id, "scroll.at").and_then(|v| v.number());
        self.known = scrolls.map(|s| (s.id, at(s.id).unwrap_or(0.0))).collect();
        for (person, id) in std::mem::take(&mut self.asked) {
            if self.spot(id).is_some_and(|s| !s.is_scroll()) {
                self.focus(person, id, true);
            }
        }
        self.follow();
        self.letters(&package.style, sharp);
    }

    /// Draws these under all else in the last layout.
    pub(crate) fn under(&mut self, mut shapes: Vec<ClippedShape>) {
        shapes.append(&mut self.flat.shapes);
        self.flat.shapes = shapes;
    }

    /// Triangles for the last layout.
    pub(crate) fn drawn(&mut self, sharp: f32) -> Drawn {
        let shapes = std::mem::take(&mut self.flat.shapes);
        let (size, discs) = {
            let atlas = self.fonts.texture_atlas();
            (atlas.size(), atlas.prepared_discs())
        };
        let options = TessellationOptions::default();
        let mut made = Tessellator::new(sharp, options, size, discs);
        Drawn {
            meshes: made.tessellate_shapes(shapes),
            views: std::mem::take(&mut self.flat.views),
            letters: self.fonts.font_image_delta(),
        }
    }

    /// After the letters were lost, all of them.
    pub(crate) fn all_letters(&self) -> ImageDelta {
        let image = self.fonts.image();
        ImageDelta::full(image, epaint::TextureAtlas::texture_options())
    }

    /// Has it changed since it was last laid out?
    pub fn stale(&self) -> bool {
        self.stale
    }

    /// Something here still goes on by itself.
    pub fn awake(&self) -> bool {
        !self.held.is_empty()
    }

    pub(crate) fn take_acts(&mut self) -> Vec<Done> {
        std::mem::take(&mut self.out)
    }

    fn spot(&self, id: Id) -> Option<&Spot> {
        self.flat.spots.iter().find(|s| s.id == id)
    }

    /// Is it only looked at? Not where the app itself has its panels, as when several people share
    /// the screen: then the page can only have its own beside them.
    fn looks(&self) -> bool {
        self.rests && !self.docks.is_empty()
    }

    /// Those that a person can go to, in the order of the tree.
    fn open(&self, person: i64) -> impl Iterator<Item = &Spot> {
        let spots = self.flat.spots.iter();
        let spots = spots.filter(|_| !self.looks());
        spots.filter(move |s| !s.is_scroll() && s.only.is_none_or(|p| p == person))
    }

    /// Keeps the focus where it was if its node is gone.
    fn follow(&mut self) {
        let people: Vec<i64> = self.people.keys().copied().collect();
        for person in people {
            let focus = &self.people[&person];
            let spot = self
                .spot(focus.id)
                .filter(|s| s.only.is_none_or(|p| p == person));
            if let Some(spot) = spot {
                let (rect, top, within) = (spot.rect, spot.top, spot.within);
                let focus = self.people.get_mut(&person).expect("it was there");
                (focus.rect, focus.top, focus.within) = (rect, top, within);
                continue;
            }
            let (from, top, ring) = (middle(focus.rect), focus.top, focus.ring);
            let near = self.open(person).filter(|s| !self.world || s.top == top);
            let near = near.min_by(|a, b| {
                let far = |s: &Spot| middle(s.rect).distance(from);
                far(a).total_cmp(&far(b))
            });
            // Nobody wants to write by accident.
            let near = near.filter(|s| !s.is_field()).map(|s| s.id);
            self.people.remove(&person);
            if let Some(id) = near {
                self.focus(person, id, ring);
            }
        }
    }

    fn focus(&mut self, person: i64, id: Id, ring: bool) {
        if self.looks() {
            return;
        }
        self.stale = true;
        if let Some(focus) = self.people.get_mut(&person)
            && focus.id == id
        {
            focus.ring |= ring;
            return;
        }
        let Some(spot) = self.spot(id) else { return };
        let writing = match &spot.what {
            What::Field { text, many, .. } => {
                let text = text.text().to_owned();
                Some(Writing {
                    edit: Edit::new(&text, *many),
                    known: text,
                    sent: VecDeque::new(),
                    done: None,
                })
            }
            _ => None,
        };
        let focus = Focus {
            id,
            rect: spot.rect,
            top: spot.top,
            within: spot.within,
            ring: ring || writing.is_some(),
            writing,
            board: None,
        };
        self.people.insert(person, focus);
        self.out.push((person, id, Act::Focused));
        self.reveal(id);
    }

    fn blur(&mut self, person: i64) -> bool {
        self.stale = true;
        self.held.remove(&person);
        self.people.remove(&person).is_some()
    }

    /// Scrolls until it is seen.
    fn reveal(&mut self, id: Id) {
        let Some(spot) = self.spot(id) else { return };
        let (rect, Some(within)) = (spot.rect, spot.within) else {
            return;
        };
        let Some(outer) = self.spot(within) else {
            return;
        };
        let room = outer.rect.shrink2(Vec2::new(0.0, 6.0));
        let by = if rect.top() < room.top() || rect.height() > room.height() {
            rect.top() - room.top()
        } else {
            (rect.bottom() - room.bottom()).max(0.0)
        };
        if by != 0.0 {
            self.scroll(1, within, by);
        }
    }

    /// Whether it moves.
    fn scroll(&mut self, person: i64, id: Id, by: f32) -> bool {
        let Some(Spot {
            what: What::Scroll(most),
            ..
        }) = self.spot(id)
        else {
            return false;
        };
        let most = f64::from(*most);
        let was = self
            .scrolls
            .get(&id)
            .copied()
            .unwrap_or_else(|| self.known.get(&id).copied().unwrap_or(0.0));
        let to = (was.min(most) + f64::from(by)).clamp(0.0, most);
        if to == was {
            return false;
        }
        self.scrolls.insert(id, to);
        self.since = 0.0;
        self.stale = true;
        self.out.push((person, id, Act::Scrolled(to)));
        true
    }

    /// What the tree has now. The app is sure of it if it runs here. On its way from a host, it can
    /// be older than what was written here.
    pub(crate) fn agree(&mut self, app: &App, sure: bool) {
        let world = app.world();
        let tree = &world.tree;
        let sure = sure || self.since > TRUST;
        self.scrolls.retain(|id, at| {
            let there = value(tree, *id, "scroll.at").and_then(|v| v.number());
            !sure && there.is_some_and(|there| there != *at)
        });
        for (person, focus) in &mut self.people {
            let Some(writing) = &mut focus.writing else {
                continue;
            };
            let Some(Value::Text(now)) = value(tree, focus.id, "field.text") else {
                continue;
            };
            if sure {
                writing.sent.clear();
            }
            if writing.known != now || sure {
                match writing.sent.iter().position(|s| *s == now) {
                    Some(at) => _ = writing.sent.drain(..=at),
                    None if writing.edit.text() != now => {
                        // What was written since it was confirmed goes on after the new text.
                        let own = writing.edit.text();
                        let done = writing.done.take();
                        let more = done.and_then(|(done, _)| own.strip_prefix(&*done));
                        let more = more.unwrap_or_default().to_owned();
                        writing.edit.adopt(&format!("{now}{more}"));
                        if more.is_empty() {
                            writing.sent.clear();
                        } else {
                            let all = writing.edit.text().to_owned();
                            writing.sent.push_back(all.clone());
                            self.since = 0.0;
                            self.out.push((*person, focus.id, Act::Wrote(all)));
                        }
                        self.stale = true;
                    }
                    None => {}
                }
                writing.known = now;
            }
        }
    }

    /// What scripts want the focus to be at.
    pub(crate) fn wants(&mut self, all: &[(Id, Option<i64>)], here: &[i64]) {
        for (id, whom) in all {
            for person in here.iter().filter(|p| whom.is_none_or(|w| w == **p)) {
                self.asked.insert(*person, *id);
                self.stale = true;
            }
        }
    }

    pub(crate) fn pass(&mut self, seconds: f64) {
        self.since += seconds;
        let all = self.people.values_mut().filter_map(|f| f.writing.as_mut());
        for writing in all {
            if let Some((_, left)) = &mut writing.done {
                *left -= seconds;
            }
            writing.done.take_if(|(_, left)| *left <= 0.0);
        }
        let mut go = Vec::new();
        for (person, (to, left)) in &mut self.held {
            *left -= seconds;
            if *left <= 0.0 {
                *left += HELD[1];
                go.push((*person, *to));
            }
        }
        for (person, to) in go {
            self.go(person, to);
        }
    }

    /// The nearest in a direction gets the focus.
    fn go(&mut self, person: i64, to: [i32; 2]) -> bool {
        let Some(focus) = self.people.get_mut(&person) else {
            let first = self.open(person).next().map(|s| s.id);
            let found = first.is_some();
            if let Some(id) = first {
                self.focus(person, id, true);
            }
            return found;
        };
        self.stale = true;
        focus.ring = true;
        if let Some(board) = &mut focus.board {
            board.go(to);
            return true;
        }
        let (id, from, within) = (focus.id, focus.rect, focus.within);
        let to = Vec2::new(to[0] as f32, to[1] as f32);
        let far = |spot: &Spot| {
            let mut rect = spot.rect;
            // What is out of sight counts as at the edge of what it scrolls in.
            if spot.within != within
                && let Some(outer) = spot.within.and_then(|w| self.spot(w))
            {
                let low = Pos2::new(
                    rect.min.x.clamp(outer.rect.min.x, outer.rect.max.x),
                    rect.min.y.clamp(outer.rect.min.y, outer.rect.max.y),
                );
                let high = Pos2::new(
                    rect.max.x.clamp(low.x, outer.rect.max.x.max(low.x)),
                    rect.max.y.clamp(low.y, outer.rect.max.y.max(low.y)),
                );
                rect = Rect::from_min_max(low, high);
            }
            let by = middle(rect) - middle(from);
            let along = by.dot(to);
            let side = if to.x == 0.0 {
                (rect.min.x - from.max.x).max(from.min.x - rect.max.x)
            } else {
                (rect.min.y - from.max.y).max(from.min.y - rect.max.y)
            };
            let across = (by - to * along).length();
            (along > 1.0).then_some(along + side.max(0.0) * 4.0 + across * 0.3)
        };
        let others = self.open(person).filter(|s| s.id != id);
        let near = others.filter_map(|s| Some((far(s)?, s.id)));
        let near = near.min_by(|(a, _), (b, _)| a.total_cmp(b));
        if let Some((_, id)) = near {
            self.focus(person, id, true);
        }
        near.is_some()
    }

    /// To the next in the order of the tree. False at the end.
    fn next(&mut self, person: i64, back: bool, round: bool) -> bool {
        let all: Vec<Id> = self.open(person).map(|s| s.id).collect();
        let at = self.people.get(&person);
        let at = at.and_then(|f| all.iter().position(|id| *id == f.id));
        let to = match at {
            None if back => all.last(),
            None => all.first(),
            Some(at) if back => at.checked_sub(1).and_then(|at| all.get(at)),
            Some(at) => all.get(at + 1),
        };
        let to = to.or(if !round {
            None
        } else if back {
            all.last()
        } else {
            all.first()
        });
        if let Some(id) = to.copied() {
            self.focus(person, id, true);
        }
        to.is_some()
    }

    /// Whether something was there to choose.
    fn choose(&mut self, person: i64, id: Id) {
        if self.spot(id).is_some_and(|s| s.ready && !s.is_field()) {
            self.out.push((person, id, Act::Chosen));
        }
    }

    /// Something on a gamepad. True if it was for the 2D tree, and the app shouldn't get it.
    pub(crate) fn pad(&mut self, person: i64, control: &str, far: f64) -> bool {
        let down = far >= 0.5;
        let there = self.open(person).next().is_some();
        let on = self.people.contains_key(&person);
        let to = match control {
            "up" => [0, -1],
            "down" => [0, 1],
            "left" => [-1, 0],
            "right" => [1, 0],
            "left-stick-x" | "left-stick-y" => {
                let side = control == "left-stick-x";
                let was = self.sticks.insert((person, side), far).unwrap_or(0.0);
                let over = |v: f64| v.abs() >= 0.5;
                if over(was) == over(far) && was.signum() == far.signum() {
                    return on;
                }
                if !over(far) {
                    self.held.remove(&person);
                    return on;
                }
                let sign = far.signum() as i32;
                if side { [sign, 0] } else { [0, -sign] }
            }
            _ => [0, 0],
        };
        if to != [0, 0] {
            let takes = on || (there && !self.world);
            if !takes {
                return false;
            }
            if down || control.starts_with("left-stick") {
                self.held.insert(person, (to, HELD[0]));
                self.go(person, to);
            } else {
                self.held.remove(&person);
            }
            return true;
        }
        if !down {
            return on && ["south", "west", "menu"].contains(&control);
        }
        match control {
            "view" if on => self.blur(person),
            "view" if there => self.next(person, false, true),
            "south" if on => {
                let focus = self.people.get_mut(&person).expect("it was seen");
                let id = focus.id;
                if let Some(Board { row, column, .. }) = focus.board {
                    self.strike(person, row, column);
                } else if focus.writing.is_some() {
                    focus.board = Some(Board {
                        row: 1,
                        ..Board::default()
                    });
                } else {
                    self.choose(person, id);
                }
                self.stale = true;
                true
            }
            "east" if on => {
                let focus = self.people.get_mut(&person).expect("it was seen");
                self.stale = true;
                if focus.board.take().is_some() {
                    return true;
                }
                // The app may want to close what was open.
                self.blur(person);
                false
            }
            "west" if on => {
                self.write(person, |edit| edit.erase(Go::Left));
                true
            }
            "menu" if on && self.people[&person].board.is_some() => {
                self.confirm(person);
                true
            }
            _ => false,
        }
    }

    /// A letter of those that are shown.
    fn strike(&mut self, person: i64, row: usize, column: usize) {
        let Some(focus) = self.people.get_mut(&person) else {
            return;
        };
        let Some(board) = &mut focus.board else {
            return;
        };
        (board.row, board.column) = (row, column);
        self.stale = true;
        if let Some(letters) = ROWS.get(row) {
            let Some(letter) = letters.chars().nth(column) else {
                return;
            };
            let text = if board.shift {
                letter.to_uppercase().to_string()
            } else {
                letter.to_string()
            };
            board.shift = false;
            self.write(person, |edit| edit.write(&text));
            return;
        }
        match LAST.get(column).map(|(_, what)| *what) {
            Some("shift") => board.shift = !board.shift,
            Some(" ") => self.write(person, |edit| edit.write(" ")),
            Some("left") => self.write(person, |edit| _ = edit.go(Go::Left, false)),
            Some("right") => self.write(person, |edit| _ = edit.go(Go::Right, false)),
            Some("erase") => self.write(person, |edit| edit.erase(Go::Left)),
            _ => self.confirm(person),
        }
    }

    fn confirm(&mut self, person: i64) {
        if let Some(focus) = self.people.get_mut(&person) {
            focus.board = None;
            if let Some(writing) = &mut focus.writing {
                writing.done = Some((writing.edit.text().to_owned(), TRUST));
            }
            self.out.push((person, focus.id, Act::Confirmed));
            self.stale = true;
        }
    }

    /// Changes the text that a person writes.
    fn write(&mut self, person: i64, how: impl FnOnce(&mut Edit)) {
        let Some(focus) = self.people.get_mut(&person) else {
            return;
        };
        let Some(writing) = &mut focus.writing else {
            return;
        };
        let was = writing.edit.text().to_owned();
        how(&mut writing.edit);
        self.stale = true;
        let now = writing.edit.text();
        if now != was {
            writing.sent.push_back(now.to_owned());
            self.since = 0.0;
            self.out
                .push((person, focus.id, Act::Wrote(now.to_owned())));
        }
    }

    /// The text of a field, and from where to where it is selected, for a page that lets people
    /// write in its own way.
    pub fn writing(&self, person: i64) -> Option<(&str, usize, usize, bool)> {
        let edit = &self.people.get(&person)?.writing.as_ref()?.edit;
        Some((edit.text(), edit.anchor(), edit.caret(), edit.many))
    }

    pub fn set_writing(&mut self, person: i64, text: &str, from: usize, to: usize) {
        self.write(person, |edit| edit.set(text, from, to));
    }

    /// What has the focus, in words.
    pub fn said(&self, person: i64) -> Option<&str> {
        let focus = self.people.get(&person).filter(|f| f.ring)?;
        Some(&self.spot(focus.id)?.words)
    }

    /// The words of all that can be reached, and where it is: left, top, width and height, in
    /// points. What is out of sight has no size.
    pub fn places(&self) -> Vec<(String, [f32; 4])> {
        let spots = self.flat.spots.iter().filter(|s| !s.is_scroll());
        let place = |s: &Spot| {
            let seen = if s.clip.is_positive() {
                s.clip
            } else {
                Rect::ZERO
            };
            [seen.min.x, seen.min.y, seen.width(), seen.height()]
        };
        spots.map(|s| (s.words.clone(), place(s))).collect()
    }

    /// The panels that this person could see, as the page may show them in tabs.
    pub(crate) fn panels(app: &App, person: i64) -> Vec<Panel> {
        let world = app.world();
        let tree = &world.tree;
        let all = tree.with("panel.title").iter().copied();
        let all = all.filter(|id| could_be(tree, *id, person));
        let all = all.map(|id| Panel {
            node: id.0,
            title: tree
                .get(id, "panel.title")
                .and_then(Value::text)
                .unwrap_or_default()
                .into(),
            shown: tree.get(id, "node.shown") != Some(&Value::Flag(false)),
            key: tree
                .get(id, "panel.key")
                .and_then(Value::text)
                .map(Into::into),
            mouse: tree
                .get(id, "panel.mouse")
                .and_then(Value::text)
                .map(Into::into),
            side: tree
                .get(id, "panel.side")
                .and_then(Value::text)
                .map(Into::into),
            high: tree.get(id, "panel.high").and_then(Value::number),
            number: tree.get(id, "panel.number").and_then(Value::number),
            page: tree
                .get(id, "panel.page")
                .and_then(Value::text)
                .map(Into::into),
            leaves: tree.get(id, "panel.leaves") == Some(&Value::Flag(true)),
        });
        all.collect()
    }

    /// The page has places for panels: left, top, width and height in points, or none for one that
    /// is behind another tab. All others are where the app has them.
    pub fn dock(&mut self, all: &[(u32, Option<[f32; 4]>)]) {
        let rect = |[x, y, w, h]: [f32; 4]| Rect::from_min_size(Pos2::new(x, y), Vec2::new(w, h));
        let all = all.iter().map(|(id, at)| (Id(*id), at.map(rect)));
        let all = all.collect();
        self.stale |= self.docks != all;
        self.docks = all;
    }

    /// The panels stay in sight while people play, and nobody has the focus there. Keys are for the
    /// world then.
    pub fn rest(&mut self, rests: bool) {
        self.stale |= self.rests != rests;
        self.rests = rests;
        if rests {
            self.people.clear();
        }
    }

    /// The tab of a panel was opened or closed.
    pub fn turn(&mut self, person: i64, node: u32, open: bool) {
        self.out.push((person, Id(node), Act::Panel(open)));
    }

    /// Does this person use the 2D tree now, so that keys are not for the world?
    pub fn has(&self, person: i64) -> bool {
        self.people.contains_key(&person)
    }

    /// True if the key was for the 2D tree, and the app shouldn't get it. `round` is whether Tab
    /// starts anew after the last.
    pub(crate) fn key(&mut self, person: i64, key: &Key, clip: &mut dyn Clip, round: bool) -> bool {
        let there = self.open(person).next().is_some();
        let on = self.people.get(&person);
        let to = match key.code {
            "ArrowUp" => [0, -1],
            "ArrowDown" => [0, 1],
            "ArrowLeft" => [-1, 0],
            "ArrowRight" => [1, 0],
            _ => [0, 0],
        };
        if key.code == "Tab" {
            return there && self.next(person, key.shift, round);
        }
        let Some(focus) = on else {
            return to != [0, 0] && there && !self.world && self.go(person, to);
        };
        let id = focus.id;
        if key.code == "Escape" {
            return self.blur(person);
        }
        if focus.writing.is_some() {
            self.keyed(person, key, to, clip);
            // All other keys write something too, or could.
            return !key.code.starts_with('F') || key.code == "F";
        }
        match key.code {
            "Enter" | "NumpadEnter" | "Space" => {
                self.people.get_mut(&person).expect("it was seen").ring = true;
                self.stale = true;
                self.choose(person, id);
                true
            }
            _ if to != [0, 0] => {
                self.go(person, to);
                true
            }
            _ => false,
        }
    }

    /// A key while a text is written.
    fn keyed(&mut self, person: i64, key: &Key, to: [i32; 2], clip: &mut dyn Clip) {
        let focus = &self.people[&person];
        let id = focus.id;
        let edit = &focus.writing.as_ref().expect("it was seen").edit;
        let (many, caret) = (edit.many, edit.caret());
        let by = |ctrl, plain| if key.ctrl { ctrl } else { plain };
        // Lines are known only to the layout.
        let line = |how: &dyn Fn(&epaint::Galley, CCursor) -> CCursor| {
            let spot = self.flat.spots.iter().find(|s| s.id == id);
            match spot.map(|s| &s.what) {
                Some(What::Field { text, .. }) => {
                    let at = text.clamp_cursor(&CCursor::new(caret));
                    Go::To(how(text, at).index)
                }
                _ => Go::To(caret),
            }
        };
        let go = match key.code {
            "ArrowLeft" => Some(by(Go::WordLeft, Go::Left)),
            "ArrowRight" => Some(by(Go::WordRight, Go::Right)),
            "Home" if many && !key.ctrl => Some(line(&|t, at| t.cursor_begin_of_row(&at))),
            "End" if many && !key.ctrl => Some(line(&|t, at| t.cursor_end_of_row(&at))),
            "Home" => Some(Go::First),
            "End" => Some(Go::Last),
            "ArrowUp" if many => Some(line(&|t, at| t.cursor_up_one_row(&at, None).0)),
            "ArrowDown" if many => Some(line(&|t, at| t.cursor_down_one_row(&at, None).0)),
            _ => None,
        };
        if let Some(go) = go {
            return self.write(person, |edit| _ = edit.go(go, key.shift));
        }
        match (key.code, key.ctrl) {
            ("ArrowUp" | "ArrowDown", _) => _ = self.go(person, to),
            ("Backspace", ctrl) => {
                let to = if ctrl { Go::WordLeft } else { Go::Left };
                self.write(person, |edit| edit.erase(to));
            }
            ("Delete", ctrl) => {
                let to = if ctrl { Go::WordRight } else { Go::Right };
                self.write(person, |edit| edit.erase(to));
            }
            ("Enter" | "NumpadEnter", false) if many => {
                self.write(person, |edit| edit.write("\n"));
            }
            ("Enter" | "NumpadEnter", _) => self.confirm(person),
            ("KeyA", true) => self.write(person, Edit::all),
            ("KeyC", true) => {
                let text = edit.copy();
                if !text.is_empty() {
                    clip.set(text);
                }
            }
            ("KeyX", true) => {
                let text = edit.copy();
                if !text.is_empty() {
                    clip.set(text);
                    self.write(person, |edit| edit.erase(Go::Left));
                }
            }
            ("KeyV", true) => {
                if let Some(text) = clip.get() {
                    self.write(person, |edit| edit.write(&text));
                }
            }
            ("KeyZ", true) if key.shift => self.write(person, Edit::redo),
            ("KeyZ", true) => self.write(person, Edit::undo),
            ("KeyY", true) => self.write(person, Edit::redo),
            (_, false) => {
                if let Some(text) = key.text.filter(|t| !t.chars().all(char::is_control)) {
                    self.write(person, |edit| edit.write(text));
                }
            }
            _ => {}
        }
    }

    /// What is under a place, the last one that was drawn first.
    fn hit(&self, person: i64, at: Pos2, scroll: bool) -> Option<&Spot> {
        let mut spots = self.flat.spots.iter().rev();
        spots.find(|s| {
            s.is_scroll() == scroll && s.clip.contains(at) && s.only.is_none_or(|p| p == person)
        })
    }

    /// The message of a button for when it is dragged onto another.
    fn drops(&self, id: Id) -> Option<&str> {
        let spot = self.spot(id).filter(|s| s.ready);
        spot.and_then(|s| s.drops.as_deref())
    }

    /// The button that is dragged now, and how far.
    fn dragged(&self) -> Option<(Id, Vec2)> {
        let drag = self.drag.as_ref().filter(|d| d.slipped)?;
        let id = self.pressed.filter(|id| self.drops(*id).is_some())?;
        Some((id, drag.last - drag.from))
    }

    /// A mouse or a finger, in points. True if it was at something of the 2D tree.
    pub fn point(&mut self, person: i64, at: [f32; 2], how: Point, touch: bool) -> bool {
        let at = Pos2::from(at);
        let board = self
            .keys
            .iter()
            .find(|(rect, ..)| rect.contains(at))
            .copied();
        let spot = self.hit(person, at, false);
        let found = spot.map(|s| (s.id, s.is_field()));
        let within = self.hit(person, at, true).map(|s| s.id);
        let covered = self.flat.covers.iter().any(|r| r.contains(at));
        match how {
            Point::Down => {
                if let Some((_, row, column, person)) = board {
                    self.strike(person, row, column);
                    return true;
                }
                let field = found.filter(|(_, field)| *field).map(|(id, _)| id);
                self.drag = Some(Drag {
                    from: at,
                    last: at,
                    within,
                    slipped: false,
                    field: field.filter(|_| !touch),
                });
                self.stale = true;
                match found {
                    Some((id, true)) if !touch => self.start(person, id, at, touch),
                    Some((id, false)) => self.pressed = Some(id),
                    None => {
                        let writes = |f: &Focus| f.writing.is_some();
                        if self.people.get(&person).is_some_and(writes) {
                            self.blur(person);
                        }
                    }
                    _ => {}
                }
            }
            Point::Move => {
                let under = found.map(|(id, _)| id).filter(|_| !touch);
                self.stale |= under != self.under;
                self.under = under;
                if let Some(mut drag) = self.drag.take() {
                    drag.slipped |= at.distance(drag.from) > SLIP;
                    let drops = self.pressed.is_some_and(|id| self.drops(id).is_some());
                    self.stale |= drops && drag.slipped;
                    if let Some(id) = drag.field {
                        self.caret(person, id, at, true);
                    } else if let (true, true, false, Some(id)) =
                        (touch, drag.slipped, drops, drag.within)
                    {
                        self.pressed = None;
                        self.scroll(person, id, drag.last.y - at.y);
                    }
                    drag.last = at;
                    let held = drag.within.is_some() || drag.field.is_some();
                    let held = held || self.pressed.is_some();
                    self.drag = Some(drag);
                    return held || covered;
                }
            }
            Point::Up => {
                let drag = self.drag.take();
                let pressed = self.pressed.take();
                self.stale = true;
                let slipped = touch
                    && drag
                        .as_ref()
                        .is_some_and(|d| d.slipped && d.within.is_some());
                match found {
                    Some((id, false)) if pressed == Some(id) => {
                        // In a world, keys stay with it.
                        if !self.world {
                            self.focus(person, id, false);
                        }
                        self.choose(person, id);
                    }
                    Some((id, true)) if touch && !slipped && drag.is_some() => {
                        self.start(person, id, at, touch);
                    }
                    // It was dragged onto another, or let go beside all of them.
                    Some((onto, false))
                        if drag.is_some_and(|d| d.slipped)
                            && let Some(id) = pressed
                            && self.drops(id).is_some()
                            && self.drops(id) == self.drops(onto) =>
                    {
                        self.out.push((person, id, Act::Dropped(onto)));
                    }
                    _ => {}
                }
            }
        }
        found.is_some() || within.is_some() || covered || board.is_some()
    }

    /// Somebody wants to write in a field, from this place on.
    fn start(&mut self, person: i64, id: Id, at: Pos2, touch: bool) {
        self.focus(person, id, true);
        self.caret(person, id, at, false);
        if touch
            && !self.letters
            && let Some(focus) = self.people.get_mut(&person)
        {
            focus.board.get_or_insert(Board {
                row: 1,
                ..Board::default()
            });
        }
    }

    fn caret(&mut self, person: i64, id: Id, to: Pos2, selects: bool) {
        let Some(What::Field { text, at, .. }) = self.spot(id).map(|s| &s.what) else {
            return;
        };
        let to = Go::To(text.cursor_from_pos(to - *at).index);
        self.write(person, |edit| _ = edit.go(to, selects));
    }

    /// Turns a wheel by so many points. True if something could scroll there.
    pub fn wheel(&mut self, person: i64, at: [f32; 2], by: f32) -> bool {
        let at = Pos2::from(at);
        match self.hit(person, at, true).map(|s| s.id) {
            Some(id) => {
                self.scroll(person, id, by);
                true
            }
            None => self.flat.covers.iter().any(|r| r.contains(at)),
        }
    }

    /// The mouse has left, or the window is no longer the one in use.
    pub fn away(&mut self) {
        self.stale |= self.under.is_some() || self.pressed.is_some();
        (self.under, self.pressed, self.drag) = (None, None, None);
        self.held.clear();
    }

    /// Draws the letters to choose from, at the foot of the screen.
    fn letters(&mut self, style: &Style, sharp: f32) {
        self.keys.clear();
        let boards = self.people.iter();
        let boards = boards.filter_map(|(person, f)| Some((*person, f.board?)));
        let boards: Vec<(i64, Board)> = boards.collect();
        let colour = |name| ink(style.colour(name).unwrap_or_default());
        let count = boards.len() as f32;
        let mut fonts = self.fonts.with_pixels_per_point(sharp);
        for (n, (person, board)) in boards.into_iter().enumerate() {
            let part = self.room.width() / count;
            let wide = (part - 2.0 * MARGIN).min(560.0);
            let key = (wide / 11.0 - 4.0).max(8.0);
            let high = key.min(40.0) + 4.0;
            let size = Vec2::new(wide + 16.0, high * (ROWS.len() + 1) as f32 + 16.0);
            let foot = Pos2::new(
                part * (n as f32 + 0.5),
                self.room.bottom() - MARGIN - size.y / 2.0,
            );
            let back = Rect::from_center_size(foot, size);
            let mut draw = |shape| {
                self.flat.shapes.push(ClippedShape {
                    clip_rect: self.room,
                    shape,
                });
            };
            draw(Shape::rect_filled(back, 6, colour("dark")));
            draw(Shape::rect_stroke(
                back,
                6,
                Stroke::new(1.0f32, colour("metal")),
                StrokeKind::Inside,
            ));
            self.flat.covers.push(back);
            for row in 0..=ROWS.len() {
                let columns = Board::width(row);
                let step = wide / columns as f32;
                for column in 0..columns {
                    let at =
                        back.min + Vec2::new(8.0 + step * column as f32, 8.0 + high * row as f32);
                    let rect = Rect::from_min_size(at, Vec2::new(step - 4.0, high - 4.0));
                    let here = (board.row, board.column) == (row, column);
                    let held = row == ROWS.len() && column == 0 && board.shift;
                    let fill = if here {
                        "on"
                    } else if held {
                        "metal"
                    } else {
                        "frame"
                    };
                    draw(Shape::rect_filled(rect, 4, colour(fill)));
                    let text = match (ROWS.get(row), LAST.get(column)) {
                        (Some(all), _) => {
                            let letter = all.chars().nth(column).unwrap_or(' ');
                            let large = letter.to_uppercase().to_string();
                            if board.shift {
                                large
                            } else {
                                letter.to_string()
                            }
                        }
                        (None, last) => last.map_or("", |l| l.0).to_owned(),
                    };
                    let dark = colour(if here { "dark" } else { "shell" });
                    let size = (high * 0.45).max(8.0);
                    let galley = fonts.layout_no_wrap(text, FontId::proportional(size), dark);
                    let at = rect.center() - galley.size() / 2.0;
                    draw(Shape::galley(at, galley, Color32::WHITE));
                    self.keys.push((rect, row, column, person));
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use std::path::Path;

    use super::*;
    use crate::{Package, open_files};

    /// How far each corner has moved since the last picture, in pixels, without those of the bar.
    fn moves(was: &[Pos2], now: &[Pos2], sharp: f32) -> Vec<f32> {
        let mut all: Vec<f32> = was
            .iter()
            .zip(now)
            .map(|(a, b)| ((b.y - a.y) * sharp * 100.0).round() / 100.0)
            .filter(|by| *by != 0.0)
            .collect();
        all.sort_by(f32::total_cmp);
        all.dedup();
        all
    }

    #[test]
    fn what_scrolls_moves_as_one() {
        let folder = Path::new(env!("CARGO_MANIFEST_DIR")).join("../web/site/app");
        let (files, kits) = open_files(&folder).unwrap();
        let mut app = App::start(Package::load(files, kits).unwrap(), 7).unwrap();
        for _ in 0..5 {
            app.step();
        }
        let size = [1200.0, 800.0];
        for sharp in [1.0, 1.25, 2.0] {
            let mut screen = Screen::default();
            screen.lay(&app, size, sharp, false, &|_| None);
            let corners = |screen: &mut Screen| -> Vec<Pos2> {
                let mut all = Vec::new();
                for part in screen.drawn(sharp).meshes {
                    if let epaint::Primitive::Mesh(mesh) = part.primitive {
                        let own = mesh.vertices.iter().map(|v| v.pos);
                        all.extend(own.filter(|p| p.x < size[0] - 30.0));
                    }
                }
                all
            };
            let mut was = corners(&mut screen);
            let mut compared = 0;
            for _ in 0..60 {
                assert!(screen.wheel(1, [700.0, 400.0], 3.3));
                screen.lay(&app, size, sharp, false, &|_| None);
                let now = corners(&mut screen);
                if now.len() == was.len() {
                    let all = moves(&was, &now, sharp);
                    assert!(all.len() <= 1, "at {sharp}: {all:?}");
                    compared += 1;
                }
                was = now;
            }
            assert!(compared > 20, "{compared}");
        }
    }
}
