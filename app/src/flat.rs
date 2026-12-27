//! Where everything of the 2D tree is on a screen, and what it looks like there.

use std::{collections::BTreeMap, sync::Arc};

use epaint::{
    ClippedShape, Color32, CornerRadius, FontFamily, FontId, FontsView, Galley, Pos2, Rect, Shape,
    Stroke, StrokeKind, TextureId, Vec2,
    text::{LayoutJob, TextFormat, TextWrapping, cursor::CCursor},
};

use crate::{
    acts::{has, is_flat, value},
    components,
    edit::Edit,
    host::World,
    models::Look,
    style::Style,
    tree::Id,
    value::Value,
};

/// Between the edge of the screen and what is on it.
pub(crate) const MARGIN: f32 = 16.0;
const ROUND: u8 = 4;
/// Where text is in a field, from its edge.
pub(crate) const INSIDE: Vec2 = Vec2::new(10.0, 8.0);
/// How wide something is that takes all room, if there is no end to the room.
const WIDE: f32 = 240.0;
const LEAST: f32 = 120.0;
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
    down: Vec<Id>,
}

/// What a node shows itself, besides those below it.
enum Leaf {
    Text(Arc<Galley>),
    Bar(f32, Color32),
    Picture(TextureId, [f32; 2]),
    Badge(String, Color32),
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
        tree.get(id, "node.shown") != Some(&Value::Flag(false)) && !other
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
        self.out
    }

    fn top(&mut self, id: Id, room: Rect) {
        let tree = &self.world.tree;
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
        let back = self.style.colour("dark").unwrap_or_default();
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
        Own {
            form,
            gap: self.number(id, "box.gap"),
            pad,
            size: size.map(|s| s.map(|n| n as f32)),
            down: down
                .filter(|d| self.shown(*d) && is_flat(tree, *d))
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
        if let Some(text) = self.text(id, "text.text").filter(|t| !t.is_empty()) {
            let text = text.to_owned();
            let font = self.font(id);
            let ready = tree.get(id, "button.ready") != Some(&Value::Flag(false));
            let colour = self.colour(id, "text.colour", if ready { "shell" } else { "metal" });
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
            Leaf::Badge(..) => Vec2::splat(18.0),
            Leaf::View(_) => Vec2::splat(room.x.min(96.0)),
        }
    }

    /// Does it take what is left in a row?
    fn grows(&self, id: Id) -> bool {
        let tree = &self.world.tree;
        let sized = tree.get(id, "box.size").and_then(components::two);
        sized.is_none_or(|[w, _]| w == 0.0) && ["field", "scroll"].iter().any(|c| has(tree, id, c))
    }

    /// How large it is in this room, if nobody asks for more.
    fn size(&mut self, id: Id, room: Vec2, deep: usize) -> Vec2 {
        if deep > DEEPEST {
            return Vec2::ZERO;
        }
        let own = self.own(id);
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
                    left.max(0.0)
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
        let own = self.own(id);
        let only = match tree.get(id, "node.for") {
            Some(Value::Int(person)) => Some(*person),
            _ => only,
        };
        let (button, scroll) = (has(tree, id, "button"), has(tree, id, "scroll"));
        let ready = tree.get(id, "button.ready") != Some(&Value::Flag(false));
        let colour = self
            .text(id, "box.colour")
            .and_then(|t| self.style.colour(t));
        let colour = colour.or_else(|| button.then(|| self.style.colour("frame")).flatten());
        if let Some(mut colour) = colour {
            if button && ready && (self.seen.under == Some(id) || self.seen.pressed == Some(id)) {
                // A little lighter, or darker while it is held.
                let light = if self.seen.pressed == Some(id) {
                    0
                } else {
                    255
                };
                colour = colour.map(|c| ((u32::from(c) * 6 + light) / 7) as u8);
            }
            back = colour;
            let cover = clip.intersect(rect);
            // Models are drawn after all else, so those under this must go.
            let views = &mut self.out.views;
            views.retain(|v| !cover.contains_rect(v.rect.intersect(v.clip)));
            self.out.covers.push(cover);
            self.draw(clip, Shape::rect_filled(rect, ROUND, ink(colour)));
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
                    words,
                    within: self.within,
                    top: self.top.unwrap_or(id),
                });
            }
            let outer = self.within;
            if scroll {
                self.within = Some(id);
            }
            self.inside(id, &own, inner, (inside, only, back), deep);
            self.within = outer;
        }
        if self.seen.rings.contains(&id) {
            let on = self.colour(id, "", "on");
            let ring = Shape::rect_stroke(
                rect,
                CornerRadius::same(ROUND),
                Stroke::new(2.0f32, on),
                StrokeKind::Outside,
            );
            self.draw(clip.expand(2.0), ring);
        }
    }

    /// All text in it, for those who can't see it.
    fn words(&self, id: Id, deep: usize) -> String {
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
                let scrolls = which(self, "scroll");
                if more < 0.0 {
                    for i in &scrolls {
                        sizes[*i].y = (sizes[*i].y + more / scrolls.len() as f32).max(40.0);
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
        for (leaf, size) in leaves {
            let mut rect = match own.form {
                Form::Column => Rect::from_min_size(at, size),
                Form::Row => {
                    Rect::from_min_size(Pos2::new(at.x, inner.center().y - size.y / 2.0), size)
                }
                Form::Stack | Form::Grid(_) => place(inner, size, "middle"),
            };
            // What has a size of its own is filled.
            let alone = count == 1 && own.size.is_some();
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
            self.leaf(id, leaf, rect, clip, back);
        }
        let cell = match own.form {
            Form::Grid(columns) => {
                let count = cells(own.down.len(), columns);
                let mut cell = (inner.size() - gaps_of(count, own.gap)) / count;
                if own.size.is_none_or(|[_, high]| high == 0.0) {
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
                    match to {
                        Some(to) => place(room, size, &to),
                        None => {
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
        self.draw(
            clip,
            Shape::rect_filled(rect, ROUND, self.colour(id, "", "dark")),
        );
        let edge = Shape::rect_stroke(rect, ROUND, Stroke::new(1.0f32, grey), StrokeKind::Inside);
        self.draw(clip, edge);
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
