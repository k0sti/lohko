//! Where everything of the 2D tree is on a screen, and what it looks like there.

use std::{collections::BTreeMap, sync::Arc};

use epaint::{
    ClippedShape, Color32, CornerRadius, FontFamily, FontId, FontsView, Galley, PaintCallback,
    Pos2, Rect, Shape, Stroke, StrokeKind, TextureId, Vec2,
    text::{LayoutJob, TextFormat, TextWrapping, cursor::CCursor},
};

use lohko_render::panel::{Face, Panel};

use crate::{
    acts::{has, is_flat, value},
    components,
    edit::Edit,
    host::World,
    models::{Look, whole},
    style::Style,
    tree::Id,
    value::Value,
};

/// Between the edge of the screen and what is on it.
pub(crate) const MARGIN: f32 = 16.0;
/// Where text is in a field, from its edge.
pub(crate) const INSIDE: Vec2 = Vec2::new(10.0, 8.0);
/// How wide something is that takes all room, if there is no end to the room.
const WIDE: f32 = 240.0;
const LEAST: f32 = 120.0;
/// The least width of a cell, in a grid that has several beside each other.
const NARROW: f32 = 32.0;
/// Nothing is laid out deeper than this.
const DEEPEST: usize = 64;

/// Something that can be reached.
pub(crate) struct Spot {
    pub id: Id,
    pub rect: Rect,
    /// What of it can be seen.
    pub clip: Rect,
    pub what: What,
    /// Only this person can use it.
    pub only: Option<i64>,
    pub ready: bool,
    /// It can be dragged onto others that have the same message for it.
    pub drops: Option<String>,
    pub words: String,
    /// What it scrolls in, and the node at the top of its 2D tree.
    pub within: Option<Id>,
    pub top: Id,
}

pub(crate) enum What {
    Button,
    Field {
        text: Arc<Galley>,
        at: Pos2,
        many: bool,
    },
    /// How far it goes.
    Scroll(f32),
}

impl Spot {
    pub fn is_scroll(&self) -> bool {
        matches!(self.what, What::Scroll(_))
    }

    pub fn is_field(&self) -> bool {
        matches!(self.what, What::Field { .. })
    }
}

/// A model in the 2D tree.
pub(crate) struct View {
    pub rect: Rect,
    pub clip: Rect,
    pub look: Look,
    pub power: f32,
    /// What is behind it.
    pub back: [u8; 3],
}

/// All there is on a screen.
#[derive(Default)]
pub(crate) struct Flat {
    pub shapes: Vec<ClippedShape>,
    pub spots: Vec<Spot>,
    pub views: Vec<View>,
    /// Where the world behind can't be reached.
    pub covers: Vec<Rect>,
}

/// What the machine knows besides the tree.
pub(crate) struct Seen<'a> {
    /// Texts that people write now.
    pub edits: Vec<(Id, &'a Edit)>,
    pub scrolls: &'a BTreeMap<Id, f64>,
    /// Which nodes have a ring around them.
    pub rings: Vec<Id>,
    pub under: Option<Id>,
    pub pressed: Option<Id>,
    /// What is dragged, and how far.
    pub dragged: Option<(Id, Vec2)>,
    /// What each person has of the screen, if several share it: left, top, width and height.
    pub parts: std::collections::BTreeMap<i64, [f64; 4]>,
    /// Who is at this machine.
    pub here: Option<&'a std::collections::BTreeSet<i64>>,
}

pub(crate) struct Layout<'a, 'f> {
    pub world: &'a World,
    pub style: &'a Style,
    pub fonts: FontsView<'f>,
    /// Pixels in a point.
    pub sharp: f32,
    pub seen: Seen<'a>,
    /// Where a node of the world is on the screen.
    pub at: &'a dyn Fn(Id) -> Option<[f32; 2]>,
    pub out: Flat,
    /// The node at the top, and what scrolls, while those below are laid out.
    pub top: Option<Id>,
    pub within: Option<Id>,
    /// Where the page has a place for a panel. Without one it isn't seen.
    pub docks: &'a BTreeMap<Id, Option<Rect>>,
    /// What is dragged is drawn last, over all else.
    pub lifted: Option<Lifted>,
}

/// What a button has in it while it is dragged, with the room it had.
pub(crate) struct Lifted {
    id: Id,
    own: Own,
    room: Rect,
    only: Option<i64>,
    back: [u8; 3],
    deep: usize,
}

#[derive(Clone, Copy, PartialEq)]
enum Form {
    Column,
    Row,
    Stack,
    /// So many columns.
    Grid(usize),
}

/// How many cells a grid has across and down.
fn cells(count: usize, columns: usize) -> Vec2 {
    Vec2::new(columns as f32, count.div_ceil(columns).max(1) as f32)
}

fn gaps_of(cells: Vec2, gap: f32) -> Vec2 {
    (cells - Vec2::splat(1.0)) * gap
}

/// What is known of a node before it has a place.
struct Own {
    form: Form,
    gap: f32,
    pad: Vec2,
    size: Option<[f32; 2]>,
    /// The cells of a grid are.
    square: bool,
    down: Vec<Id>,
}

/// What a node shows itself, besides those below it.
enum Leaf {
    Text(Arc<Galley>),
    Bar(f32, Color32),
    Picture(TextureId, [f32; 2]),
    Badge(String, Color32),
    Icon(String, Color32),
    View(Look),
}

pub(crate) fn ink([r, g, b]: [u8; 3]) -> Color32 {
    Color32::from_rgb(r, g, b)
}

impl<'f> Layout<'_, 'f> {
    fn number(&self, id: Id, name: &str) -> f32 {
        let value = value(&self.world.tree, id, name);
        value.and_then(|v| v.number()).unwrap_or(0.0) as f32
    }

    fn text(&self, id: Id, name: &str) -> Option<&str> {
        self.world.tree.get(id, name).and_then(Value::text)
    }

    /// Of a property, or else the one of the style with this name.
    fn colour(&self, id: Id, name: &str, otherwise: &str) -> Color32 {
        let own = self.text(id, name).and_then(|t| self.style.colour(t));
        ink(own
            .or_else(|| self.style.colour(otherwise))
            .unwrap_or_default())
    }

    fn shown(&self, id: Id) -> bool {
        let tree = &self.world.tree;
        let other = match tree.get(id, "node.for") {
            Some(Value::Int(person)) => self.seen.here.is_some_and(|h| !h.contains(person)),
            _ => false,
        };
        // A panel whose tab is open is there at once, also if the app hears of that only later.
        let docked = matches!(self.docks.get(&id), Some(Some(_)));
        (docked || tree.get(id, "node.shown") != Some(&Value::Flag(false))) && !other
    }

    /// Lays out all of it. `room` is the screen, in points.
    pub fn all(mut self, room: Rect) -> Flat {
        let tree = &self.world.tree;
        let mut next: Vec<Id> = tree.root().into_iter().collect();
        let mut tops = Vec::new();
        while let Some(id) = next.pop() {
            if !self.shown(id) {
                continue;
            }
            if is_flat(tree, id) {
                tops.push(id);
            } else {
                next.extend(tree.down(id).iter().rev());
            }
        }
        // What follows something in the world is behind all else.
        tops.sort_by_key(|id| tree.get(*id, "follow.node").is_none());
        for id in tops {
            // What is for one person is in their part of the screen.
            let part = match tree.get(id, "node.for") {
                Some(Value::Int(person)) if tree.get(id, "follow.node").is_none() => {
                    self.seen.parts.get(person)
                }
                _ => None,
            };
            let part = part.map_or(room, |part| {
                let [left, top, wide, high] = part.map(|v| v as f32);
                let at = room.min + Vec2::new(left, top) * room.size();
                Rect::from_min_size(at, Vec2::new(wide, high) * room.size())
            });
            self.top(id, part);
        }
        if let Some(Lifted {
            id,
            mut own,
            room: inner,
            only,
            back,
            deep,
        }) = self.lifted.take()
        {
            self.fit(&mut own, inner.width());
            self.inside(id, &own, inner, (room, only, back), deep);
        }
        self.out
    }

    fn top(&mut self, id: Id, room: Rect) {
        let tree = &self.world.tree;
        let back = self.style.colour("dark").unwrap_or_default();
        if let Some(dock) = self.docks.get(&id) {
            if let Some(rect) = *dock {
                self.top = Some(id);
                self.put(id, rect, rect, None, back, 0);
            }
            return;
        }
        let inner = room.shrink(MARGIN.min(room.width() / 8.0));
        let follows = match tree.get(id, "follow.node") {
            None => None,
            Some(Value::Node(to)) => Some(*to),
            Some(Value::Text(name)) => {
                let root = tree.root().expect("it has nodes");
                let to = tree.find(root, name);
                let Some(to) =
                    to.or_else(|| (self.text(root, "node.name") == Some(name)).then_some(root))
                else {
                    return;
                };
                Some(to)
            }
            Some(_) => return,
        };
        let size = self.size(id, inner.size(), 0).min(inner.size());
        let rect = if let Some(to) = follows {
            let Some([x, y]) = (self.at)(to) else { return };
            Rect::from_center_size(Pos2::new(x, y - size.y / 2.0), size)
        } else {
            place(inner, size, self.text(id, "box.at").unwrap_or("top-left"))
        };
        // On whole pixels, so that lines are sharp.
        let sharp = |v: f32| (v * 4.0).round() / 4.0;
        let rect = Rect::from_min_size(Pos2::new(sharp(rect.min.x), sharp(rect.min.y)), size);
        self.top = Some(id);
        self.put(id, rect, room, None, back, 0);
    }

    fn own(&self, id: Id) -> Own {
        let tree = &self.world.tree;
        let form = match self.text(id, "box.form") {
            Some("row") => Form::Row,
            Some("stack") => Form::Stack,
            Some("grid") => Form::Grid(self.number(id, "box.columns").max(1.0) as usize),
            Some(_) => Form::Column,
            None if has(tree, id, "button") => Form::Row,
            None => Form::Column,
        };
        let pad = tree.get(id, "box.pad").and_then(Value::number);
        let pad = match pad {
            Some(pad) => Vec2::splat(pad as f32),
            None if has(tree, id, "button") => Vec2::new(14.0, 9.0),
            None if tree.get(id, "box.colour").is_some() => Vec2::splat(14.0),
            None => Vec2::ZERO,
        };
        let size = tree.get(id, "box.size").and_then(components::two);
        // Something small has not all of it for its edge.
        let most = |n: f64| if n > 1.0 { n as f32 / 4.0 } else { f32::MAX };
        let least = size.map_or(Vec2::splat(f32::MAX), |[w, h]| Vec2::new(most(w), most(h)));
        let pad = pad.min(least);
        let down = tree.down(id).iter().copied();
        let docked = self.top.is_some_and(|top| self.docks.contains_key(&top));
        let head = |id| docked && tree.get(id, "panel.head") == Some(&Value::Flag(true));
        Own {
            form,
            gap: self.number(id, "box.gap"),
            pad,
            size: size.map(|s| s.map(|n| n as f32)),
            square: tree.get(id, "box.square") == Some(&Value::Flag(true)),
            down: down
                .filter(|d| self.shown(*d) && is_flat(tree, *d) && !head(*d))
                .collect(),
        }
    }

    /// The font and size of a node's text. Without a name of its own it is that of all text.
    fn font(&self, id: Id) -> FontId {
        let size = self.number(id, "text.size");
        let name = self.text(id, "text.font");
        match name.filter(|n| self.style.fonts.contains_key(*n)) {
            Some(name) => FontId::new(size, FontFamily::Name(name.into())),
            None => FontId::proportional(size),
        }
    }

    /// `wide` is where the text goes on in the next line.
    fn write(&mut self, text: &str, font: FontId, colour: Color32, wide: f32) -> Arc<Galley> {
        let format = TextFormat::simple(font, colour);
        let mut job = LayoutJob::single_section(text.to_owned(), format);
        job.wrap = TextWrapping::wrap_at_width(wide.max(1.0));
        self.fonts.layout_job(job)
    }

    fn leaves(&mut self, id: Id, wide: f32) -> Vec<Leaf> {
        let tree = &self.world.tree;
        let mut all = Vec::new();
        // `bind` gives an empty text for nothing.
        let some = |name| self.text(id, name).filter(|t| !t.is_empty());
        if let Some(name) = some("view.model") {
            let own = |name| some(name).map(str::to_owned);
            all.push(Leaf::View(Look {
                name: name.to_owned(),
                material: own("view.material"),
                accent: own("view.accent"),
                finish: Look::finish(tree.get(id, "view.rough"), tree.get(id, "view.metal")),
                seed: whole(self.world.tree.get(id, "view.seed")),
            }));
        }
        let picture = self.text(id, "picture.file");
        if let Some(pixels) = picture.and_then(|name| self.style.pictures.get(name)) {
            let id = TextureId::User(pixels.number as u64);
            all.push(Leaf::Picture(id, pixels.size.map(|n| n as f32)));
        }
        let badge = self.text(id, "picture.badge");
        if let Some((form, colour)) = badge.and_then(|name| self.style.badge(name)) {
            all.push(Leaf::Badge(form.to_owned(), ink(colour)));
        }
        let ready = tree.get(id, "button.ready") != Some(&Value::Flag(false));
        let colour = self.colour(id, "text.colour", if ready { "shell" } else { "metal" });
        if let Some(icon) = some("picture.icon") {
            all.push(Leaf::Icon(icon.to_owned(), colour));
        }
        if let Some(text) = self.text(id, "text.text").filter(|t| !t.is_empty()) {
            let text = text.to_owned();
            let font = self.font(id);
            all.push(Leaf::Text(self.write(&text, font, colour, wide)));
        }
        if has(tree, id, "bar") {
            let part = self.number(id, "bar.part").clamp(0.0, 1.0);
            all.push(Leaf::Bar(part, self.colour(id, "bar.colour", "on")));
        }
        all
    }

    fn leaf_size(leaf: &Leaf, room: Vec2) -> Vec2 {
        match leaf {
            Leaf::Text(text) => text.size(),
            Leaf::Bar(..) => Vec2::new(room.x.min(160.0), 10.0),
            Leaf::Picture(_, [w, h]) => {
                let part = (room.x / w).min(1.0);
                Vec2::new(w * part, h * part)
            }
            Leaf::Badge(..) | Leaf::Icon(..) => Vec2::splat(18.0),
            Leaf::View(_) => Vec2::splat(room.x.min(96.0)),
        }
    }

    /// Does it take what is left in a row?
    fn grows(&self, id: Id) -> bool {
        let tree = &self.world.tree;
        let sized = tree.get(id, "box.size").and_then(components::two);
        sized.is_none_or(|[w, _]| w == 0.0) && ["field", "scroll"].iter().any(|c| has(tree, id, c))
    }

    /// The least width with which it can be used. A grid can have narrow cells. 0 if it isn't known.
    fn least(&self, id: Id, deep: usize) -> f32 {
        let own = self.own(id);
        let asked = own.size.map_or(0.0, |[w, _]| w);
        if asked > 1.0 {
            return match own.form {
                Form::Grid(columns) if columns > 1 => {
                    let gaps = (columns - 1) as f32 * own.gap;
                    asked.min(columns as f32 * NARROW + gaps + own.pad.x * 2.0)
                }
                _ => asked,
            };
        }
        if asked > 0.0 || deep > DEEPEST {
            return 0.0;
        }
        let all = own.down.iter().map(|d| self.least(*d, deep + 1));
        let least = match own.form {
            Form::Row => all.sum::<f32>() + own.gap * own.down.len().saturating_sub(1) as f32,
            _ => all.fold(0.0, f32::max),
        };
        if least > 0.0 {
            least + own.pad.x * 2.0
        } else {
            0.0
        }
    }

    /// What has no room in a row, such as on a phone, isn't there. The last goes first.
    fn fit(&self, own: &mut Own, wide: f32) {
        if own.form != Form::Row {
            return;
        }
        while own.down.len() > 1 {
            let least: Vec<f32> = own.down.iter().map(|d| self.least(*d, 0)).collect();
            let gaps = own.gap * (least.len() - 1) as f32;
            // Not for a part of a point, which adding them up may cost.
            if least.iter().sum::<f32>() + gaps <= wide + 0.5 {
                return;
            }
            match least.iter().rposition(|l| *l > 0.0) {
                Some(i) if i > 0 => own.down.remove(i),
                _ => return,
            };
        }
    }

    /// How large it is in this room, if nobody asks for more.
    fn size(&mut self, id: Id, room: Vec2, deep: usize) -> Vec2 {
        if deep > DEEPEST {
            return Vec2::ZERO;
        }
        let mut own = self.own(id);
        let sized = own.size.map(|size| {
            let share = |n: f32, all: f32| if n <= 1.0 { n * all } else { n };
            Vec2::new(share(size[0], room.x), share(size[1], room.y))
        });
        let mut sized = sized.unwrap_or_default();
        if matches!(own.form, Form::Grid(_)) && room.x > 0.0 {
            // Its cells get narrower where there is little room.
            sized.x = sized.x.min(room.x);
        }
        let pick = |own: f32, room: f32| if own > 0.0 { own } else { room };
        let outer = Vec2::new(pick(sized.x, room.x), pick(sized.y, room.y));
        let inner = (outer - own.pad * 2.0).max(Vec2::ZERO);
        self.fit(&mut own, inner.x);
        let mut size = if has(&self.world.tree, id, "field") {
            let row = self.row(id);
            let lines = self.number(id, "field.lines").round().max(1.0);
            Vec2::new(inner.x.min(WIDE), row * lines) + INSIDE * 2.0
        } else if sized.x > 0.0 && sized.y > 0.0 {
            sized
        } else {
            self.content(id, &own, inner, deep) + own.pad * 2.0
        };
        if has(&self.world.tree, id, "scroll") {
            size.y = size.y.min(outer.y);
        }
        Vec2::new(pick(sized.x, size.x), pick(sized.y, size.y))
    }

    fn row(&mut self, id: Id) -> f32 {
        let font = self.font(id);
        self.fonts.row_height(&font)
    }

    /// The sizes of all that is in it.
    fn parts(
        &mut self,
        id: Id,
        own: &Own,
        inner: Vec2,
        deep: usize,
    ) -> (Vec<(Leaf, Vec2)>, Vec<Vec2>) {
        let row = own.form == Form::Row;
        let mut inner = inner;
        if let Form::Grid(columns) = own.form {
            // Each has the room of a cell.
            let cells = cells(own.down.len(), columns);
            inner = ((inner - gaps_of(cells, own.gap)) / cells).max(Vec2::ZERO);
            if own.square {
                // As high as is needed, or as fits.
                let high = own.size.is_some_and(|[_, high]| high > 0.0);
                inner = Vec2::splat(if high { inner.min_elem() } else { inner.x });
            }
        }
        let mut left = inner.x;
        let mut leaves = Vec::new();
        // In a row, a text comes after pictures and before bars, and has what is left.
        for leaf in self.leaves(id, inner.x) {
            let mut leaf = leaf;
            if row
                && let Leaf::Text(text) = &leaf
                && text.size().x > left
            {
                let job = LayoutJob::clone(&text.job);
                let colour = job.sections[0].format.color;
                let font = job.sections[0].format.font_id.clone();
                leaf = Leaf::Text(self.write(&job.text, font, colour, left));
            }
            let size = Self::leaf_size(&leaf, inner);
            left -= if row { size.x + own.gap } else { 0.0 };
            leaves.push((leaf, size));
        }
        let mut sizes = vec![Vec2::ZERO; own.down.len()];
        // What those after it need at least is kept for them.
        let mut later = vec![0.0; own.down.len()];
        if row {
            for i in (1..own.down.len()).rev() {
                let least = self.least(own.down[i], 0);
                later[i - 1] = later[i] + if least > 0.0 { least + own.gap } else { 0.0 };
            }
        }
        // Those that take what is left are asked last.
        let grows: Vec<bool> = own.down.iter().map(|d| row && self.grows(*d)).collect();
        let count = grows.iter().filter(|g| **g).count() as f32;
        for last in [false, true] {
            let share = (left - (count - 1.0).max(0.0) * own.gap) / count.max(1.0);
            for (i, down) in own.down.iter().enumerate() {
                if grows[i] != last {
                    continue;
                }
                let wide = if last {
                    share.max(LEAST)
                } else {
                    (left - later[i]).max(0.0)
                };
                sizes[i] = self.size(*down, Vec2::new(wide, inner.y), deep + 1);
                if row && !last {
                    left -= sizes[i].x + own.gap;
                }
            }
        }
        (leaves, sizes)
    }

    fn content(&mut self, id: Id, own: &Own, inner: Vec2, deep: usize) -> Vec2 {
        let (leaves, sizes) = self.parts(id, own, inner, deep);
        let all: Vec<Vec2> = leaves.iter().map(|(_, s)| *s).chain(sizes).collect();
        let most = all.iter().fold(Vec2::ZERO, |a, b| a.max(*b));
        let sum = all.iter().fold(Vec2::ZERO, |a, b| a + *b);
        let gaps = own.gap * all.len().saturating_sub(1) as f32;
        match own.form {
            Form::Column => Vec2::new(most.x, sum.y + gaps),
            Form::Row => Vec2::new(sum.x + gaps, most.y),
            Form::Stack => most,
            Form::Grid(columns) => {
                let cells = cells(all.len(), columns);
                most * cells + gaps_of(cells, own.gap)
            }
        }
    }

    fn draw(&mut self, clip: Rect, shape: Shape) {
        if clip.is_positive() {
            let shape = ClippedShape {
                clip_rect: clip,
                shape,
            };
            self.out.shapes.push(shape);
        }
    }

    fn put(
        &mut self,
        id: Id,
        rect: Rect,
        clip: Rect,
        only: Option<i64>,
        mut back: [u8; 3],
        deep: usize,
    ) {
        if deep > DEEPEST {
            return;
        }
        let tree = &self.world.tree;
        let mut own = self.own(id);
        let only = match tree.get(id, "node.for") {
            Some(Value::Int(person)) => Some(*person),
            _ => only,
        };
        let (button, scroll) = (has(tree, id, "button"), has(tree, id, "scroll"));
        let ready = tree.get(id, "button.ready") != Some(&Value::Flag(false));
        let colour = self
            .text(id, "box.colour")
            .and_then(|t| self.style.colour(t));
        let face = self.face(id);
        let own_colour = match face {
            _ if button => Some("frame"),
            Some(_) => Some("dark"),
            None => None,
        };
        let colour = colour.or_else(|| own_colour.and_then(|name| self.style.colour(name)));
        if let Some(mut colour) = colour {
            let pressed = button && ready && self.seen.pressed == Some(id);
            let under = button && ready && self.seen.under == Some(id);
            if face.is_none() && (under || pressed) {
                // A little lighter, or darker while it is held.
                let light = if pressed { 0 } else { 255 };
                colour = colour.map(|c| ((u32::from(c) * 6 + light) / 7) as u8);
            }
            back = colour;
            let cover = clip.intersect(rect);
            // Models are drawn after all else, so those under this must go.
            let views = &mut self.out.views;
            views.retain(|v| !cover.contains_rect(v.rect.intersect(v.clip)));
            self.out.covers.push(cover);
            match face {
                _ if has(tree, id, "field") => {}
                Some(face) => {
                    let face = if pressed { Face::Sunk } else { face };
                    let light = if under && !pressed { 0.08 } else { 0.0 };
                    self.panel(id, rect, clip, (face, colour, light));
                }
                None => {
                    let round = self.round(id);
                    self.draw(clip, Shape::rect_filled(rect, round, ink(colour)));
                }
            }
        }
        if has(tree, id, "field") {
            self.field(id, rect, clip, only);
        } else {
            let mut inner = rect.shrink2(own.pad);
            let mut inside = clip;
            let mut spot = None;
            if scroll {
                inside = clip.intersect(rect);
                let whole = self.content(id, &own, Vec2::new(inner.width(), f32::INFINITY), deep);
                let most = (whole.y - inner.height()).max(0.0);
                let at = self.seen.scrolls.get(&id).copied();
                let at = at.unwrap_or_else(|| f64::from(self.number(id, "scroll.at")));
                // By whole pixels. Text and boxes are each drawn on the nearest pixel, so by parts of
                // one they would not move together, and tremble.
                let at = ((at as f32).clamp(0.0, most) * self.sharp).round() / self.sharp;
                spot = Some((What::Scroll(most), String::new()));
                if most > 0.0 {
                    let part = inner.height() / whole.y;
                    let high = (rect.height() * part).max(16.0);
                    let top = rect.top() + (rect.height() - high) * at / most;
                    let bar = Rect::from_min_size(
                        Pos2::new(rect.right() - 4.0, top),
                        Vec2::new(4.0, high),
                    );
                    let grey = self.colour(id, "", "metal");
                    self.draw(inside, Shape::rect_filled(bar, 2, grey));
                    inner.max.x -= 10.0;
                }
                inner = Rect::from_min_size(
                    inner.min - Vec2::new(0.0, at),
                    Vec2::new(inner.width(), whole.y.max(inner.height())),
                );
            } else if button {
                spot = Some((What::Button, self.words(id, 0)));
            }
            if let Some((what, words)) = spot {
                self.out.spots.push(Spot {
                    id,
                    rect,
                    clip: clip.intersect(rect),
                    what,
                    only,
                    ready,
                    drops: self.text(id, "button.drops").map(str::to_owned),
                    words,
                    within: self.within,
                    top: self.top.unwrap_or(id),
                });
            }
            let outer = self.within;
            if scroll {
                self.within = Some(id);
            }
            match self.seen.dragged {
                Some((dragged, by)) if dragged == id => {
                    let room = inner.translate(by);
                    self.lifted = Some(Lifted {
                        id,
                        own,
                        room,
                        only,
                        back,
                        deep,
                    });
                }
                _ => {
                    self.fit(&mut own, inner.width());
                    self.inside(id, &own, inner, (inside, only, back), deep);
                }
            }
            self.within = outer;
        }
        if self.seen.rings.contains(&id) {
            let on = self.colour(id, "", "on");
            let round = self.round(id);
            let ring =
                Shape::rect_stroke(rect, round, Stroke::new(2.0f32, on), StrokeKind::Outside);
            self.draw(clip.expand(2.0), ring);
        }
    }

    fn round(&self, id: Id) -> CornerRadius {
        // The page has a frame around it.
        if self.top == Some(id) && self.docks.contains_key(&id) {
            return CornerRadius::ZERO;
        }
        let round = value(&self.world.tree, id, "box.round").and_then(|v| v.number());
        CornerRadius::same(round.unwrap_or(4.0).clamp(0.0, 200.0) as u8)
    }

    /// What depth a box has, if any.
    fn face(&self, id: Id) -> Option<Face> {
        match self.text(id, "box.face")? {
            "glass" => Some(Face::Glass),
            "raised" => Some(Face::Raised),
            "sunk" => Some(Face::Sunk),
            _ => None,
        }
    }

    fn panel(&mut self, id: Id, rect: Rect, clip: Rect, (face, tint, light): (Face, [u8; 3], f32)) {
        let own = |name| self.world.tree.get(id, name).and_then(Value::number);
        let (edge, clear) = match face {
            Face::Glass => (1.0, 0.4),
            Face::Raised => (1.0, 0.4),
            Face::Sunk => (1.0, 0.5),
        };
        let panel = Panel {
            rect: [rect.min.x, rect.min.y, rect.width(), rect.height()],
            face,
            tint,
            round: f32::from(self.round(id).nw),
            edge: own("box.edge").map_or(edge, |v| v as f32),
            clear: own("box.clear").map_or(clear, |v| v as f32),
            light,
        };
        let callback = Arc::new(panel);
        self.draw(clip, Shape::Callback(PaintCallback { rect, callback }));
    }

    /// All text in it, for those who can't see it.
    fn words(&self, id: Id, deep: usize) -> String {
        if let Some(says) = self.text(id, "button.says") {
            return says.to_owned();
        }
        let mut all = self.text(id, "text.text").unwrap_or_default().to_owned();
        for down in self.world.tree.down(id) {
            if deep < DEEPEST && self.shown(*down) {
                let more = self.words(*down, deep + 1);
                if !all.is_empty() && !more.is_empty() {
                    all.push(' ');
                }
                all.push_str(&more);
            }
        }
        all
    }

    fn inside(
        &mut self,
        id: Id,
        own: &Own,
        inner: Rect,
        (clip, only, back): (Rect, Option<i64>, [u8; 3]),
        deep: usize,
    ) {
        let (leaves, mut sizes) = self.parts(id, own, inner.size(), deep);
        let count = leaves.len() + sizes.len();
        let gaps = own.gap * count.saturating_sub(1) as f32;
        let sum: Vec2 = leaves
            .iter()
            .map(|(_, s)| *s)
            .chain(sizes.iter().copied())
            .fold(Vec2::ZERO, |a, b| a + b);
        // What scrolls gives way to all else, and gets what is left.
        let which = |layout: &Self, name: &str| {
            let down = own.down.iter().enumerate();
            down.filter(|(_, d)| has(&layout.world.tree, **d, name))
                .map(|(i, _)| i)
                .collect::<Vec<_>>()
        };
        match own.form {
            Form::Column => {
                let more = inner.height() - sum.y - gaps;
                let mut gives = which(self, "scroll");
                if gives.is_empty() {
                    // Or what asked for a share of the height, which the others have some of.
                    let tree = &self.world.tree;
                    let high = |d| tree.get(d, "box.size").and_then(components::two);
                    let shares = |d: Id| high(d).is_some_and(|[_, h]| h > 0.0 && h <= 1.0);
                    gives = (0..sizes.len()).filter(|i| shares(own.down[*i])).collect();
                }
                if more < 0.0 {
                    for i in &gives {
                        sizes[*i].y = (sizes[*i].y + more / gives.len() as f32).max(40.0);
                    }
                }
            }
            Form::Row => {
                let grows: Vec<usize> = (0..own.down.len())
                    .filter(|i| self.grows(own.down[*i]))
                    .collect();
                let more = inner.width() - sum.x - gaps;
                for i in &grows {
                    sizes[*i].x = (sizes[*i].x + more / grows.len() as f32).max(LEAST);
                }
            }
            Form::Stack | Form::Grid(_) => {}
        }
        let mut at = inner.min;
        let mut chart = None;
        for (leaf, size) in leaves {
            let mut rect = match own.form {
                Form::Column => Rect::from_min_size(at, size),
                Form::Row => {
                    Rect::from_min_size(Pos2::new(at.x, inner.center().y - size.y / 2.0), size)
                }
                Form::Stack | Form::Grid(_) => place(inner, size, "middle"),
            };
            // What has a size of its own is filled.
            // So is a map: a picture in a stack with marks on it, which keep to the picture.
            let marked = own.form == Form::Stack
                && matches!(leaf, Leaf::Picture(..))
                && (own.down.iter()).any(|d| self.world.tree.get(*d, "box.middle").is_some());
            let alone = (count == 1 || marked) && own.size.is_some();
            if !matches!(leaf, Leaf::Text(_)) && alone {
                rect = match leaf {
                    Leaf::Picture(..) => {
                        let part = (inner.size() / size).min_elem();
                        Rect::from_center_size(inner.center(), size * part)
                    }
                    _ => inner,
                };
            } else if let (Leaf::Bar(..), Form::Column) = (&leaf, own.form) {
                rect.max.x = inner.right();
            }
            match own.form {
                Form::Column => at.y += rect.height() + own.gap,
                Form::Row => at.x += rect.width() + own.gap,
                Form::Stack | Form::Grid(_) => {}
            }
            if marked {
                chart = Some(rect);
            }
            self.leaf(id, leaf, rect, clip, back);
        }
        let cell = match own.form {
            Form::Grid(columns) => {
                let count = cells(own.down.len(), columns);
                let mut cell = (inner.size() - gaps_of(count, own.gap)) / count;
                let free = own.size.is_none_or(|[_, high]| high == 0.0);
                if own.square {
                    cell = Vec2::splat(if free { cell.x } else { cell.min_elem() });
                } else if free {
                    cell.y = sizes.iter().fold(0.0, |most, s| s.y.max(most));
                }
                Some((columns, cell))
            }
            _ => None,
        };
        for (i, (down, size)) in own.down.iter().zip(sizes).enumerate() {
            let asked = self.text(*down, "box.at").map(str::to_owned);
            let tree = &self.world.tree;
            let sized = tree.get(*down, "box.size").and_then(components::two);
            let [w, h] = sized.unwrap_or_default();
            let rect = match (own.form, asked) {
                (Form::Column, None) => {
                    let wide = if w > 0.0 { size.x } else { inner.width() };
                    Rect::from_min_size(at, Vec2::new(wide, size.y))
                }
                (Form::Column, Some(to)) => {
                    let line = Rect::from_min_size(at, Vec2::new(inner.width(), size.y));
                    place(line, size, &to)
                }
                (Form::Row, to) => {
                    let line = Rect::from_min_size(at, Vec2::new(size.x, inner.height()));
                    place(line, size, to.as_deref().unwrap_or("middle"))
                }
                (Form::Stack | Form::Grid(_), to) => {
                    let room = cell.map_or(inner, |(columns, cell)| {
                        let at = Vec2::new((i % columns) as f32, (i / columns) as f32);
                        let by = cell + Vec2::splat(own.gap);
                        Rect::from_min_size(inner.min + at * by, cell)
                    });
                    let middle = tree.get(*down, "box.middle").and_then(components::two);
                    match (middle, to) {
                        (Some(at), _) => {
                            let room = chart.unwrap_or(room);
                            let part = Vec2::from(at.map(|n| n.min(1.0) as f32));
                            Rect::from_center_size(room.min + part * room.size(), size)
                        }
                        (None, Some(to)) => place(room, size, &to),
                        (None, None) => {
                            let wide = if w > 0.0 { size.x } else { room.width() };
                            let high = if h > 0.0 { size.y } else { room.height() };
                            Rect::from_min_size(room.min, Vec2::new(wide, high))
                        }
                    }
                }
            };
            match own.form {
                Form::Column => at.y += size.y + own.gap,
                Form::Row => at.x += size.x + own.gap,
                Form::Stack | Form::Grid(_) => {}
            }
            self.put(*down, rect, clip, only, back, deep + 1);
        }
    }

    fn leaf(&mut self, id: Id, leaf: Leaf, rect: Rect, clip: Rect, back: [u8; 3]) {
        match leaf {
            Leaf::Text(text) => self.draw(clip, Shape::galley(rect.min, text, Color32::WHITE)),
            Leaf::Bar(part, colour) => {
                let off = self.colour(id, "", "off");
                self.draw(clip, Shape::rect_filled(rect, 2, off));
                let mut done = rect;
                done.max.x = rect.left() + rect.width() * part;
                if part > 0.0 {
                    self.draw(clip, Shape::rect_filled(done, 2, colour));
                }
            }
            Leaf::Picture(texture, _) => {
                let whole = Rect::from_min_max(Pos2::ZERO, Pos2::new(1.0, 1.0));
                self.draw(clip, Shape::image(texture, rect, whole, Color32::WHITE));
            }
            Leaf::Badge(form, colour) => self.draw(clip, badge(&form, rect, colour)),
            Leaf::Icon(name, colour) => {
                for shape in icon(&name, rect, colour) {
                    self.draw(clip, shape);
                }
            }
            Leaf::View(look) => {
                let power = self.world.tree.get(id, "model.power");
                let power = power.and_then(Value::number).unwrap_or(1.0) as f32;
                self.out.views.push(View {
                    rect,
                    clip,
                    look,
                    power,
                    back,
                });
            }
        }
    }

    fn field(&mut self, id: Id, rect: Rect, clip: Rect, only: Option<i64>) {
        let many = self.number(id, "field.lines") > 1.5;
        let edit = self.seen.edits.iter().find(|(own, _)| *own == id);
        let edit = edit.map(|(_, e)| *e);
        let text = match edit {
            Some(edit) => edit.text().to_owned(),
            None => self.text(id, "field.text").unwrap_or_default().to_owned(),
        };
        let font = self.font(id);
        let shell = self.colour(id, "text.colour", "shell");
        let grey = self.colour(id, "", "metal");
        if let Some(face) = self.face(id) {
            let own = self.text(id, "box.colour").unwrap_or("dark");
            let tint = self.style.colour(own).unwrap_or_default();
            self.panel(id, rect, clip, (face, tint, 0.0));
        } else {
            let (round, dark) = (self.round(id), self.colour(id, "", "dark"));
            self.draw(clip, Shape::rect_filled(rect, round, dark));
            let line = Stroke::new(1.0f32, grey);
            let edge = Shape::rect_stroke(rect, round, line, StrokeKind::Inside);
            self.draw(clip, edge);
        }
        let inner = rect.shrink2(INSIDE);
        let inside = clip.intersect(rect.shrink2(INSIDE / 2.0));
        let wide = if many { inner.width() } else { f32::INFINITY };
        if text.is_empty()
            && let Some(hint) = self.text(id, "field.hint").map(str::to_owned)
        {
            let hint = self.write(&hint, font.clone(), grey, inner.width());
            self.draw(inside, Shape::galley(inner.min, hint, grey));
        }
        let galley = self.write(&text, font, shell, wide);
        let mut at = inner.min;
        if let Some(edit) = edit {
            // The caret is always seen.
            let caret = galley.pos_from_cursor(CCursor::new(edit.caret()));
            at.x -= (caret.max.x - inner.width()).max(0.0);
            at.y -= (caret.max.y - inner.height()).max(0.0);
            let caret = caret.translate(at.to_vec2());
            let on = self.colour(id, "", "on");
            for part in selected(&galley, edit.selected()) {
                let part = part.translate(at.to_vec2());
                self.draw(inside, Shape::rect_filled(part, 0, on.gamma_multiply(0.35)));
            }
            let line = Rect::from_min_max(caret.min, Pos2::new(caret.min.x + 1.5, caret.max.y));
            self.draw(inside, Shape::rect_filled(line, 0, on));
        }
        self.draw(inside, Shape::galley(at, galley.clone(), shell));
        let hint = self.text(id, "field.hint").unwrap_or_default();
        self.out.spots.push(Spot {
            id,
            rect,
            clip: clip.intersect(rect),
            words: if text.is_empty() {
                hint.to_owned()
            } else {
                text
            },
            what: What::Field {
                text: galley,
                at,
                many,
            },
            only,
            ready: true,
            drops: None,
            within: self.within,
            top: self.top.unwrap_or(id),
        });
    }
}

/// The boxes of what is selected, one for each row.
fn selected(text: &Galley, range: std::ops::Range<usize>) -> Vec<Rect> {
    if range.is_empty() {
        return Vec::new();
    }
    let mut all = Vec::new();
    let mut first = 0;
    for row in &text.rows {
        let count = row.char_count_including_newline();
        let (from, to) = (range.start.max(first), range.end.min(first + count));
        if from < to {
            let x = |at: usize| row.pos.x + row.x_offset(at - first);
            let mut end = x(to);
            // A line that goes on in the next one shows it.
            if to == first + count && row.ends_with_newline {
                end = x(first + row.char_count_excluding_newline()) + 6.0;
            }
            all.push(Rect::from_min_max(
                Pos2::new(x(from), row.min_y()),
                Pos2::new(end, row.max_y()),
            ));
        }
        first += count;
    }
    all
}

/// `at` is as in `components::PLACES`.
fn place(room: Rect, size: Vec2, at: &str) -> Rect {
    let part = |low: &str, high: &str| match at {
        _ if at.contains(low) => 0.0,
        _ if at.contains(high) => 1.0,
        _ => 0.5,
    };
    let part = Vec2::new(part("left", "right"), part("top", "bottom"));
    Rect::from_min_size(room.min + (room.size() - size) * part, size)
}

/// The signs of the approved style.
fn badge(form: &str, rect: Rect, colour: Color32) -> Shape {
    let middle = rect.center();
    let reach = rect.size().min_elem() / 2.0;
    let round = |count: usize, turn: f32| {
        let corner = |i: usize| {
            let angle = (i as f32 + turn) / count as f32 * std::f32::consts::TAU;
            middle + Vec2::new(angle.sin(), -angle.cos()) * reach
        };
        (0..count).map(corner).collect::<Vec<_>>()
    };
    let drawn = |all: &[(f32, f32)]| {
        let corner = |(x, y): &(f32, f32)| middle + Vec2::new(*x, *y) * reach;
        all.iter().map(corner).collect::<Vec<_>>()
    };
    let points = match form {
        "circle" => return Shape::circle_filled(middle, reach, colour),
        "square" => drawn(&[(-0.85, -0.85), (0.85, -0.85), (0.85, 0.85), (-0.85, 0.85)]),
        "diamond" => round(4, 0.0),
        "pentagon" => round(5, 0.0),
        "hexagon" => round(6, 0.0),
        "octagon" => round(8, 0.5),
        "triangle" => round(3, 0.0),
        "arrow" => drawn(&[
            (-0.9, -0.8),
            (0.1, -0.8),
            (1.0, 0.0),
            (0.1, 0.8),
            (-0.9, 0.8),
        ]),
        _ => drawn(&[
            (-0.85, -0.9),
            (0.85, -0.9),
            (0.85, 0.2),
            (0.5, 0.7),
            (0.0, 1.0),
            (-0.5, 0.7),
            (-0.85, 0.2),
        ]),
    };
    Shape::convex_polygon(points, colour, Stroke::NONE)
}

/// Signs made of lines. Their names are in `components::ICONS`.
fn icon(name: &str, rect: Rect, colour: Color32) -> Vec<Shape> {
    let reach = rect.size().min_elem() / 2.0;
    let at = |[x, y]: [f32; 2]| rect.center() + Vec2::new(x, y) * reach;
    let pen = Stroke::new((reach * 0.2).max(1.2), colour);
    let line = |all: &[[f32; 2]]| {
        let all: Vec<Pos2> = all.iter().map(|p| at(*p)).collect();
        // Round where lines end.
        let ends = [all[0], all[all.len() - 1]];
        let dots = ends.map(|p| Shape::circle_filled(p, pen.width / 2.0, colour));
        Shape::Vec([vec![Shape::line(all, pen)], dots.into()].concat())
    };
    let closed = |all: &[[f32; 2]]| Shape::closed_line(all.iter().map(|p| at(*p)).collect(), pen);
    let ring = |middle, r: f32| Shape::circle_stroke(at(middle), r * reach, pen);
    let dot = |middle, r: f32| Shape::circle_filled(at(middle), r * reach, colour);
    // Shoulders under a head.
    let bust = |x: f32, y: f32, wide: f32| {
        let point = |i: i32| {
            let a = std::f32::consts::PI * i as f32 / 10.0;
            [x - a.cos() * wide, y - a.sin() * wide]
        };
        line(&(0..=10).map(point).collect::<Vec<_>>())
    };
    match name {
        "back" => vec![line(&[[0.3, -0.65], [-0.35, 0.0], [0.3, 0.65]])],
        "on" => vec![line(&[[-0.3, -0.65], [0.35, 0.0], [-0.3, 0.65]])],
        "close" => vec![
            line(&[[-0.55, -0.55], [0.55, 0.55]]),
            line(&[[0.55, -0.55], [-0.55, 0.55]]),
        ],
        "less" => vec![line(&[[-0.6, 0.0], [0.6, 0.0]])],
        "more" => vec![
            line(&[[-0.6, 0.0], [0.6, 0.0]]),
            line(&[[0.0, -0.6], [0.0, 0.6]]),
        ],
        "play" => vec![closed(&[[-0.4, -0.65], [0.65, 0.0], [-0.4, 0.65]])],
        "home" => vec![
            line(&[[-0.8, 0.0], [0.0, -0.7], [0.8, 0.0]]),
            line(&[[-0.55, -0.1], [-0.55, 0.7], [0.55, 0.7], [0.55, -0.1]]),
        ],
        "door" => vec![
            line(&[[0.1, -0.7], [-0.7, -0.7], [-0.7, 0.7], [0.1, 0.7]]),
            line(&[[-0.2, 0.0], [0.8, 0.0]]),
            line(&[[0.45, -0.35], [0.8, 0.0], [0.45, 0.35]]),
        ],
        "copy" => vec![
            closed(&[[-0.25, -0.25], [0.7, -0.25], [0.7, 0.7], [-0.25, 0.7]]),
            line(&[
                [-0.6, 0.3],
                [-0.7, 0.3],
                [-0.7, -0.7],
                [0.3, -0.7],
                [0.3, -0.6],
            ]),
        ],
        "info" => vec![
            ring([0.0, 0.0], 0.8),
            line(&[[0.0, -0.05], [0.0, 0.42]]),
            dot([0.0, -0.4], 0.13),
        ],
        "keys" => vec![
            closed(&[[-0.85, -0.5], [0.85, -0.5], [0.85, 0.5], [-0.85, 0.5]]),
            dot([-0.45, -0.12], 0.1),
            dot([0.0, -0.12], 0.1),
            dot([0.45, -0.12], 0.1),
            line(&[[-0.35, 0.22], [0.35, 0.22]]),
        ],
        "cube" => vec![
            closed(&[
                [0.0, -0.8],
                [0.7, -0.4],
                [0.7, 0.4],
                [0.0, 0.8],
                [-0.7, 0.4],
                [-0.7, -0.4],
            ]),
            line(&[[-0.7, -0.4], [0.0, 0.0], [0.7, -0.4]]),
            line(&[[0.0, 0.0], [0.0, 0.8]]),
        ],
        "bag" => vec![
            closed(&[[-0.65, -0.25], [0.65, -0.25], [0.75, 0.75], [-0.75, 0.75]]),
            line(&[[-0.32, -0.25], [-0.25, -0.7], [0.25, -0.7], [0.32, -0.25]]),
        ],
        "person" => vec![ring([0.0, -0.4], 0.35), bust(0.0, 0.8, 0.65)],
        "people" => vec![
            ring([-0.3, -0.35], 0.3),
            bust(-0.3, 0.7, 0.55),
            line(&[[0.25, -0.62], [0.5, -0.5], [0.52, -0.2], [0.3, -0.05]]),
            line(&[[0.5, 0.2], [0.78, 0.42], [0.85, 0.7]]),
        ],
        // Three sliders.
        _ => [(-0.5, 0.3), (0.0, -0.3), (0.5, 0.15)]
            .into_iter()
            .flat_map(|(y, x)| [line(&[[-0.75, y], [0.75, y]]), dot([x, y], 0.2)])
            .collect(),
    }
}
