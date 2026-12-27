//! What the pointer does in the world, and what is drawn over it: the cursor, the selection, what
//! hangs there and its handles.

use std::collections::HashSet;

use egui::{
    Align2, Color32, Context, FontId, Key, PointerButton, Pos2, Response, Sense, Stroke, Ui, pos2,
    vec2,
};
use glam::DVec3;
use lohko_app::{App, Brick, Value, place::Frame};

use crate::{
    clip::Turn,
    editor::{Chosen, Editor, REACH, Sculpt, Tool},
    ghost::{Ghost, to_world},
    history::Step,
    levels::{self, HIGHEST, VOXELS},
    radial::Radial,
    select::{Join, Region},
    shapes::{self, Form, Style, Voxel, corner},
    theme,
    view::{Hands, Lens, Mode, away},
};

/// What a hand is in the middle of.
#[derive(Default)]
pub enum Hand {
    #[default]
    None,
    Stroke {
        steps: Vec<Step>,
        last: Voxel,
        /// Cells that it has changed.
        done: HashSet<Voxel>,
        /// Where it goes on when it meets only what it has done itself: a place and which way out.
        plane: (DVec3, [i32; 3]),
        pointer: Pos2,
    },
    /// From a cell, and the way out of what it is on.
    Area { from: Voxel, to: Voxel, join: Join },
    Base {
        from: Voxel,
        to: Voxel,
        face: [i32; 3],
    },
    /// The base is there, and the height follows the pointer.
    Height {
        base: [Voxel; 2],
        axis: usize,
        /// Which way it grows, and voxels.
        up: bool,
        tall: i32,
        start: Option<f64>,
    },
    /// An arrow or a box at its tip, or a side of a box that is selected.
    Handle {
        axis: usize,
        what: Grip,
        /// Where along the axis it was taken, in voxels.
        start: f64,
        /// What was there then.
        low: Voxel,
        size: Voxel,
    },
    /// A node and where it was.
    Node {
        axis: usize,
        start: f64,
        from: [f64; 3],
    },
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Grip {
    Move,
    Scale,
    /// Is it the side with the larger numbers?
    Side(bool),
}

const HANDLE: f32 = 9.0;

impl Editor {
    pub(crate) fn world(&mut self, ctx: &Context, app: &mut App) {
        egui::CentralPanel::default()
            .frame(egui::Frame::NONE)
            .show(ctx, |ui| self.view(ui, app));
    }

    fn view(&mut self, ui: &mut Ui, app: &mut App) {
        let rect = ui.max_rect();
        let seen = ui.allocate_rect(rect, Sense::click_and_drag());
        let ctx = ui.ctx().clone();
        // The world is drawn over the whole window, also behind the panels.
        let whole = ctx.content_rect();
        self.lens = Some(Lens::new(&self.camera.gaze, whole));
        self.eye(&ctx, app, &seen);
        let lens = Lens::new(&self.camera.gaze, whole);
        self.lens = Some(lens);

        let free = self.radial.is_none() && self.asks.is_none() && !self.looks;
        let at = seen.hover_pos().filter(|_| free);
        self.point(app, at);
        if free || !matches!(self.hand, Hand::None) {
            self.work(&ctx, app, &seen);
        }
        let painter = ui.painter_at(rect);
        let frame = self.frame(app);
        self.draw(app, &painter, &lens, &frame, at);
        if self.looks {
            ctx.set_cursor_icon(egui::CursorIcon::None);
        } else if at.is_some() && self.active().is_some() {
            ctx.set_cursor_icon(egui::CursorIcon::Crosshair);
        }
        self.turn_radial(ui, app, &seen);
    }

    /// Moves the eye.
    fn eye(&mut self, ctx: &Context, app: &App, seen: &Response) {
        let mut hands = Hands {
            keys: !ctx.wants_keyboard_input() && self.asks.is_none(),
            ..Hands::default()
        };
        let delta = ctx.input(|i| i.pointer.delta());
        let gone = match self.moved {
            Some(gone) => gone,
            None => [delta.x, delta.y].map(f64::from),
        };
        let shift = ctx.input(|i| i.modifiers.shift);
        let right = seen.dragged_by(PointerButton::Secondary);
        let middle = seen.dragged_by(PointerButton::Middle);
        self.looks = right || middle;
        if self.looks {
            let orbits = middle || self.camera.mode == Mode::Orbit;
            if orbits && shift {
                hands.pan = gone;
            } else if orbits && self.camera.mode != Mode::Walk {
                hands.around = gone;
            } else {
                hands.look = gone;
            }
        }
        if middle && seen.drag_started() && self.camera.mode == Mode::Fly {
            // Around what one points at.
            self.camera.far = self
                .met
                .map_or(self.camera.far, |m| m.far.clamp(1.0, 300.0));
        }
        if seen.hovered() && self.radial.is_none() {
            let (wheel, command, shift, pinch) = ctx.input(|i| {
                let notch = i.events.iter().map(|event| match event {
                    egui::Event::MouseWheel { unit, delta, .. } => {
                        let by = if delta.y == 0.0 { delta.x } else { delta.y };
                        match unit {
                            egui::MouseWheelUnit::Point => by / 50.0,
                            _ => by,
                        }
                    }
                    _ => 0.0,
                });
                (
                    notch.sum::<f32>(),
                    i.modifiers.command,
                    i.modifiers.shift,
                    i.zoom_delta(),
                )
            });
            if command && wheel != 0.0 {
                self.resize_cursor(if wheel > 0.0 { 1 } else { -1 });
            } else if shift && wheel != 0.0 {
                self.radius = (self.radius + if wheel > 0.0 { 1 } else { -1 }).clamp(0, 16);
            } else if right && wheel != 0.0 {
                // Faster and slower while one flies.
                let by = 1.2f64.powf(f64::from(wheel));
                self.camera.speed = (self.camera.speed * by).clamp(0.5, 400.0);
                self.say(format!("Speed: {:.1} m/s", self.camera.speed));
            } else {
                hands.wheel = f64::from(wheel) + f64::from(pinch.ln()) * 5.0;
            }
        }
        let layers = std::mem::take(&mut self.layers);
        self.camera.go(ctx, app, &layers, &hands);
        self.layers = layers;
        if self.camera.moves() {
            ctx.request_repaint();
        }
    }

    pub(crate) fn resize_cursor(&mut self, by: i32) {
        let least = self.active().map_or(0, |l| i32::from(l.level));
        self.level = (i32::from(self.level) + by).clamp(least, i32::from(HIGHEST)) as u8;
        self.say(format!("Cursor: {}", levels::name(self.level)));
    }

    /// Finds what is under the pointer, and the cells there.
    fn point(&mut self, app: &App, at: Option<Pos2>) {
        self.met = at.and_then(|at| self.meet(app, at));
        self.cell = at.and_then(|at| self.cells_at(app, at));
    }

    /// Until the pointer is over the world, what hangs at it is in the middle of the view.
    pub(crate) fn hang_ahead(&mut self, app: &App) {
        let middle = self.lens.as_ref().map(|lens| lens.rect.center());
        if self.cell.is_none() && middle.is_some() {
            self.point(app, middle);
            self.follow();
            self.point(app, None);
        }
    }

    /// The cell of what is met, the one in front of it, and which way out is.
    fn cells_at(&self, app: &App, at: Pos2) -> Option<(Voxel, Voxel, [i32; 3])> {
        let (lens, layer) = (self.lens.as_ref()?, self.active()?);
        let frame = self.frame(app);
        let Some(met) = self.met else {
            // In the open, it is as far away as one looks around.
            let far = self.camera.far.clamp(2.0, 60.0);
            let end = lens.eye + lens.along(at) * far;
            let voxel = voxel_of(&frame, end);
            let cell = corner(voxel, self.level);
            return Some((cell, cell, [0, 1, 0]));
        };
        let (voxel, face, point) = if met.layer == layer.id {
            (met.voxel, met.face, met.at.map(|v| v))
        } else {
            let end = self.met_at(app, &met);
            let point = DVec3::from(frame.seen(end.to_array())) * VOXELS;
            let ahead = lens.along(at) * 0.2 / VOXELS;
            (voxel_of(&frame, end + ahead), met.face, point.to_array())
        };
        let before: Voxel =
            std::array::from_fn(|a| (point[a] + f64::from(face[a]) * 0.5).floor() as i32);
        // A smooth surface is not where its cells are.
        let mut out = before;
        for _ in 0..3 {
            if !app.filled(layer.id, out) {
                break;
            }
            out = std::array::from_fn(|a| out[a] + (face[a] << layer.level));
        }
        Some((corner(voxel, self.level), corner(out, self.level), face))
    }

    /// Does the tool work in front of what is there, or on it?
    fn cursor(&self) -> Option<Voxel> {
        let (on, before, _) = self.cell?;
        Some(match self.tool {
            Tool::Draw | Tool::Shape | Tool::Thing => before,
            Tool::Fill if !self.same => before,
            _ => on,
        })
    }

    fn work(&mut self, ctx: &Context, app: &mut App, seen: &Response) {
        let (down, up, held, pointer, shift, command, alt) = ctx.input(|i| {
            (
                i.pointer.primary_pressed(),
                i.pointer.primary_released(),
                i.pointer.primary_down(),
                i.pointer.latest_pos(),
                i.modifiers.shift,
                i.modifiers.command,
                i.modifiers.alt,
            )
        });
        let Some(pointer) = pointer else { return };
        let down = down && seen.contains_pointer();
        if seen.secondary_clicked() && self.radial.is_none() {
            self.radial = Some(Radial::new(pointer, self.met, self.cell));
            return;
        }
        if self.go_on(app, pointer, up, held, down) || !down {
            self.follow();
            return;
        }
        if alt && self.tool != Tool::Move {
            self.pick(app);
            return;
        }
        if self.tool != Tool::Thing && self.take_handle(app, pointer, alt) {
            return;
        }
        let Some(cell) = self.cursor() else { return };
        let (_, before, face) = self.cell.unwrap_or_default();
        let join = match (shift, command) {
            (true, _) => Join::Add,
            (_, true) => Join::Take,
            _ => Join::New,
        };
        match self.tool {
            Tool::Select => {
                self.hand = Hand::Area {
                    from: cell,
                    to: cell,
                    join,
                };
            }
            Tool::Wand => self.wand(app, join),
            Tool::Move => match &mut self.float {
                Some(float) if float.hangs => {
                    if shift {
                        self.stamp(app);
                    } else {
                        float.hangs = false;
                        self.say("A click or Enter builds it here, Esc takes it away");
                    }
                }
                Some(_) => self.place(app),
                None => {
                    self.wand(app, Join::New);
                }
            },
            Tool::Draw | Tool::Erase | Tool::Paint | Tool::Sculpt => {
                if self.tool != Tool::Erase && self.held(app, self.level).is_none() {
                    self.fail("the block in the hand can't be placed here");
                    return;
                }
                let frame = self.frame(app);
                let on = match self.met {
                    Some(met) => self.met_at(app, &met),
                    None => to_world(&frame, cell),
                };
                self.hand = Hand::Stroke {
                    steps: Vec::new(),
                    last: cell,
                    done: HashSet::new(),
                    plane: (on, face),
                    pointer,
                };
                self.dab(app, &[cell]);
            }
            Tool::Shape => {
                self.hand = Hand::Base {
                    from: before,
                    to: before,
                    face,
                };
            }
            Tool::Fill => self.bucket(app),
            Tool::Pick => self.pick(app),
            Tool::Thing => self.thing_at(app, pointer),
        }
    }

    /// What hangs there goes where the pointer is.
    fn follow(&mut self) {
        let Some((_, before, face)) = self.cell else {
            return;
        };
        let Some(float) = &mut self.float else { return };
        if !float.hangs {
            return;
        }
        let size = float.clip.size;
        let half = 1 << self.level >> 1;
        // It stands on what is there, or against it.
        let at: Voxel = std::array::from_fn(|a| match face[a] {
            1 => before[a],
            -1 => before[a] + (1 << self.level) - size[a],
            _ if a == 1 => before[a],
            _ => before[a] + half - size[a] / 2,
        });
        // Something smaller than the cursor goes from cell to cell of its own.
        let own = float.clip.level();
        let fits = size.iter().all(|v| *v >= 1 << self.level);
        float.at = corner(at, if fits { own.max(self.level) } else { own });
    }

    /// Goes on with what the hand does. True if it does something.
    fn go_on(&mut self, app: &mut App, pointer: Pos2, up: bool, held: bool, down: bool) -> bool {
        let Some(lens) = self.lens else { return false };
        let frame = self.frame(app);
        match std::mem::take(&mut self.hand) {
            Hand::None => return false,
            Hand::Stroke {
                steps,
                last,
                done,
                plane,
                pointer: old,
            } => {
                if up || !held {
                    let name = match self.tool {
                        Tool::Sculpt => format!("{:?}", self.sculpt),
                        tool => tool.name().to_owned(),
                    };
                    self.history.add(name, steps);
                    return true;
                }
                let mut next = last;
                // A hand that rests changes nothing more.
                if pointer != old
                    && let Some(cell) = self.cursor()
                {
                    let own = |at: Voxel| done.contains(&corner(at, self.level));
                    let normal = turned(&frame, plane.1);
                    // The cell so many voxels above the plane, where one looks through it.
                    let at_plane = |by: f64| {
                        let by = normal * by / VOXELS;
                        let at = lens.on_plane(pointer, plane.0 + by, normal)?;
                        Some(corner(voxel_of(&frame, at), self.level))
                    };
                    let (on, before, _) = self.cell.unwrap_or_default();
                    let deep = f64::from(1 << self.level) - 0.5;
                    let inside = match self.tool {
                        Tool::Draw => own(on),
                        // Through a hole that it has made, it digs no deeper.
                        Tool::Erase => {
                            let ways = [Some(before), at_plane(-0.5), at_plane(-deep)];
                            ways.into_iter().flatten().any(own)
                        }
                        _ => false,
                    };
                    next = if inside {
                        let by = if self.tool == Tool::Draw { 0.5 } else { -0.5 };
                        at_plane(by).unwrap_or(last)
                    } else {
                        cell
                    };
                }
                self.hand = Hand::Stroke {
                    steps,
                    last: next,
                    done,
                    plane,
                    pointer,
                };
                if next != last {
                    let mut way = shapes::line(last, next, self.level);
                    way.remove(0);
                    // It may have jumped far: over an edge, there is nothing between.
                    if way.len() > 24 {
                        way = vec![next];
                    }
                    self.dab(app, &way);
                }
            }
            Hand::Area { from, to, join } => {
                let to = self.cursor().filter(|_| held).unwrap_or(to);
                if up {
                    let wide = 1 << self.level;
                    let low = std::array::from_fn(|a| from[a].min(to[a]));
                    let high = std::array::from_fn(|a| from[a].max(to[a]) + wide);
                    self.join(Region::Box([low, high]), join);
                } else {
                    self.hand = Hand::Area { from, to, join };
                }
            }
            Hand::Base { from, to, face } => {
                let axis = face.iter().position(|v| *v != 0).unwrap_or(1);
                let flat = |axis: usize| {
                    let mut normal = [0; 3];
                    normal[axis] = 1;
                    let half = (1 << self.level) / 2;
                    let on = to_world(&frame, from.map(|v| v + half));
                    let at = lens.on_plane(pointer, on, turned(&frame, normal))?;
                    let mut at = corner(voxel_of(&frame, at), self.level);
                    at[axis] = from[axis];
                    let near = (0..3).all(|a| (at[a] - from[a]).abs() < 1 << 15);
                    near.then_some(at)
                };
                let to = if self.form == Form::Line {
                    let there = self.met.and(self.cell).map(|c| c.1);
                    there.or_else(|| flat(axis)).unwrap_or(to)
                } else {
                    flat(axis).unwrap_or(to)
                };
                if !up {
                    self.hand = Hand::Base { from, to, face };
                } else if self.form == Form::Line {
                    self.build(app, [from, to]);
                } else {
                    let wide = 1 << self.level;
                    let low = std::array::from_fn(|a| from[a].min(to[a]));
                    let high = std::array::from_fn(|a| from[a].max(to[a]) + wide);
                    self.hand = Hand::Height {
                        base: [low, high],
                        axis,
                        up: face[axis] >= 0,
                        tall: wide,
                        start: None,
                    };
                }
            }
            Hand::Height {
                base,
                axis,
                mut up,
                mut tall,
                mut start,
            } => {
                let mut way = [0; 3];
                way[axis] = 1;
                let middle: [f64; 3] =
                    std::array::from_fn(|a| f64::from(base[0][a] + base[1][a]) / 2.0 / VOXELS);
                let on = DVec3::from(frame.put(middle));
                let far = lens
                    .on_line(pointer, on, turned(&frame, way))
                    .map(|v| v * VOXELS);
                if let Some(far) = far.filter(|v| v.abs() < 32768.0) {
                    let from = *start.get_or_insert(far);
                    let wide = 1 << self.level;
                    let steps = ((far - from) / f64::from(wide)).round() as i32;
                    // Through the base, it grows to the other side.
                    (up, tall) = match steps {
                        n if n >= 0 => (true, (n + 1) * wide),
                        n => (false, (1 - n) * wide),
                    };
                }
                if down {
                    let bounds = tall_box(base, axis, up, tall);
                    self.build(app, bounds);
                } else {
                    self.hand = Hand::Height {
                        base,
                        axis,
                        up,
                        tall,
                        start,
                    };
                }
            }
            Hand::Handle {
                axis,
                what,
                start,
                low,
                size,
            } => {
                if up || !held {
                    return true;
                }
                let mut way = [0; 3];
                way[axis] = 1;
                let on = self.middle_of(&frame, low, size);
                if let Some(now) = lens.on_line(pointer, on, turned(&frame, way)) {
                    self.drag_handle(app, axis, what, now * VOXELS - start, (low, size));
                }
                self.hand = Hand::Handle {
                    axis,
                    what,
                    start,
                    low,
                    size,
                };
            }
            Hand::Node { axis, start, from } => {
                if up || !held {
                    return true;
                }
                if let Some(id) = self.thing {
                    let above = app.tree().up(id);
                    let frame = above.map_or(self.frame(app), |up| app.place(up));
                    let mut way = [0; 3];
                    way[axis] = 1;
                    let on = DVec3::from(frame.put(from));
                    if let Some(now) = lens.on_line(pointer, on, turned(&frame, way)) {
                        let mut to = from;
                        // In steps of an eighth of the cursor.
                        let step = levels::metres(self.level) / 8.0;
                        to[axis] += ((now - start) / step).round() * step;
                        self.set_property(app, id, "node.place", Some(to.into()));
                    }
                }
                self.hand = Hand::Node { axis, start, from };
            }
        }
        true
    }

    fn middle_of(&self, frame: &Frame, low: Voxel, size: Voxel) -> DVec3 {
        let middle: [f64; 3] =
            std::array::from_fn(|a| (f64::from(low[a]) + f64::from(size[a]) / 2.0) / VOXELS);
        frame.put(middle).into()
    }

    fn drag_handle(
        &mut self,
        app: &mut App,
        axis: usize,
        what: Grip,
        by: f64,
        (low, size): (Voxel, Voxel),
    ) {
        let level = match (&self.float, what) {
            (Some(float), Grip::Move) => self.level.max(float.clip.level()),
            _ => self.level,
        };
        let wide = f64::from(1 << level);
        let steps = ((by / wide).round() * wide) as i32;
        match what {
            Grip::Move => {
                if let Some(float) = &mut self.float {
                    float.at = low;
                    float.at[axis] += steps;
                }
            }
            Grip::Scale => {
                // It grows to both sides of its middle, so the tip goes half as far.
                let mut to = size;
                to[axis] = (size[axis] + steps * 2).max(1);
                self.scale(app, to);
                if let Some(float) = &mut self.float {
                    let new = float.clip.size;
                    let at = std::array::from_fn(|a| low[a] + (size[a] - new[a]) / 2);
                    float.at = corner(at, float.clip.level());
                    // It stays on the ground.
                    float.at[1] = low[1];
                }
            }
            Grip::Side(upper) => {
                let mut bounds = [low, std::array::from_fn(|a| low[a] + size[a])];
                let i = usize::from(upper);
                bounds[i][axis] += steps;
                bounds[i][axis] = if upper {
                    bounds[1][axis].max(bounds[0][axis] + (1 << level))
                } else {
                    bounds[0][axis].min(bounds[1][axis] - (1 << level))
                };
                if let Some(layer) = self.layer {
                    let new = crate::select::Selection::new(layer, Region::Box(bounds));
                    if self.selection.as_ref() != Some(&new) {
                        self.select(Some(new));
                    }
                }
            }
        }
    }

    /// The handles that are there: which axis, what it does, where it begins and where it ends.
    fn handles(&self, lens: &Lens, frame: &Frame) -> Vec<(usize, Grip, Pos2, Pos2)> {
        let mut all = Vec::new();
        let bounds = match (&self.float, &self.selection) {
            (Some(f), _) if !f.hangs => Some((f.at, f.clip.size)),
            (None, Some(s)) => {
                let [low, high] = s.bounds();
                Some((low, std::array::from_fn(|a| high[a] - low[a])))
            }
            _ => None,
        };
        let Some((low, size)) = bounds else {
            return all;
        };
        let middle = self.middle_of(frame, low, size);
        if self.tool == Tool::Move {
            // As long on the screen wherever it is.
            let long = lens.point(middle) * 92.0;
            for axis in 0..3 {
                let mut way = [0; 3];
                way[axis] = 1;
                let way = turned(frame, way).normalize_or_zero();
                let ends = [0.18, 0.78, 1.0].map(|share| lens.at(middle + way * long * share));
                if let [Some(from), Some(tip), Some(end)] = ends {
                    all.push((axis, Grip::Scale, tip, end));
                    all.push((axis, Grip::Move, from, tip));
                }
            }
        } else if self.tool == Tool::Select
            && let Some([low, high]) = self.selection.as_ref().and_then(|s| s.as_box())
        {
            for axis in 0..3 {
                for upper in [false, true] {
                    let mut at: [f64; 3] =
                        std::array::from_fn(|a| f64::from(low[a] + high[a]) / 2.0 / VOXELS);
                    at[axis] = f64::from(if upper { high[axis] } else { low[axis] }) / VOXELS;
                    if let Some(at) = lens.at(frame.put(at).into()) {
                        all.push((axis, Grip::Side(upper), at, at));
                    }
                }
            }
        }
        all
    }

    fn handle_at(&self, lens: &Lens, frame: &Frame, at: Pos2) -> Option<(usize, Grip)> {
        let far = |(_, grip, a, b): &(usize, Grip, Pos2, Pos2)| match grip {
            Grip::Move => away(at, [*a, *b]),
            Grip::Scale => (at - *b).length() - 3.0,
            Grip::Side(_) => (at - *b).length(),
        };
        let all = self.handles(lens, frame);
        let near = all
            .iter()
            .map(|h| (far(h), h))
            .filter(|(far, _)| *far < HANDLE);
        let near = near.min_by(|a, b| a.0.total_cmp(&b.0))?;
        Some((near.1.0, near.1.1))
    }

    fn take_handle(&mut self, app: &mut App, pointer: Pos2, copies: bool) -> bool {
        let Some(lens) = self.lens else { return false };
        let frame = self.frame(app);
        let Some((axis, what)) = self.handle_at(&lens, &frame, pointer) else {
            return false;
        };
        if self.tool == Tool::Move && !self.lift(app, copies) {
            return true;
        }
        let (low, size) = match (&self.float, &self.selection) {
            (Some(f), _) => (f.at, f.clip.size),
            (None, Some(s)) => {
                let [low, high] = s.bounds();
                (low, std::array::from_fn(|a| high[a] - low[a]))
            }
            _ => return false,
        };
        let mut way = [0; 3];
        way[axis] = 1;
        let on = self.middle_of(&frame, low, size);
        let start = lens
            .on_line(pointer, on, turned(&frame, way))
            .unwrap_or(0.0)
            * VOXELS;
        self.hand = Hand::Handle {
            axis,
            what,
            start,
            low,
            size,
        };
        true
    }

    pub(crate) fn wand(&mut self, app: &App, join: Join) {
        let brick = self.met.filter(|m| Some(m.layer) == self.layer);
        let Some(brick) = brick.and_then(|m| m.brick) else {
            if join == Join::New {
                self.select(None);
            }
            return;
        };
        if let Some(region) = self.connected(app, brick).and_then(Region::cells) {
            self.join(region, join);
        }
    }

    pub(crate) fn pick(&mut self, app: &App) {
        let brick = self.met.filter(|m| Some(m.layer) == self.layer);
        match brick.and_then(|m| m.brick) {
            Some(brick) => {
                if let Some((id, states)) = app.named(brick.number) {
                    self.level = self.level.max(brick.level);
                    self.choose(Chosen { id, states });
                }
            }
            None => self.say("There is no block. The ground can't be picked"),
        }
    }

    fn bucket(&mut self, app: &mut App) {
        let Some((level, number)) = self.held(app, self.level) else {
            return;
        };
        if !self.same {
            let Some((_, before, _)) = self.cell else {
                return;
            };
            let from = corner(before, level);
            if let Some(cells) = self.flood_empty(app, from, level) {
                let bricks = cells.into_iter().map(|at| Brick { level, at, number });
                self.apply(app, "Fill a hole", bricks.collect());
            }
            return;
        }
        let brick = self.met.filter(|m| Some(m.layer) == self.layer);
        let Some(brick) = brick.and_then(|m| m.brick) else {
            self.say("Point at a block to change all that are connected with it");
            return;
        };
        let Some(cells) = self.connected(app, brick) else {
            return;
        };
        let Some(layer) = self.active().cloned() else {
            return;
        };
        let bricks = cells.into_iter().filter_map(|(level, at)| {
            let number = app.resized(&layer, number, level)?;
            Some(Brick { level, at, number })
        });
        let bricks: Vec<Brick> = bricks.collect();
        if bricks.is_empty() {
            self.fail("the block in the hand doesn't come in this size");
            return;
        }
        self.apply(app, "Fill", bricks);
    }

    /// What a brush does at some cells.
    fn dab(&mut self, app: &mut App, middles: &[Voxel]) {
        let level = self.level;
        let mut cells: Vec<Voxel> = middles
            .iter()
            .flat_map(|at| shapes::brush(self.brush, *at, self.radius, level))
            .collect();
        cells.sort_unstable();
        cells.dedup();
        if let Hand::Stroke { done, .. } = &mut self.hand {
            cells.retain(|at| self.tool == Tool::Sculpt || done.insert(*at));
        }
        let bricks: Vec<Brick> = match self.tool {
            Tool::Draw => {
                let Some((own, number)) = self.held(app, level) else {
                    return;
                };
                let cells = self.fill_cells(&cells, level, own);
                let brick = |at| Brick {
                    level: own,
                    at,
                    number,
                };
                cells.into_iter().map(brick).collect()
            }
            Tool::Erase => {
                let there = cells
                    .into_iter()
                    .filter(|at| self.occupied(app, *at, level));
                there
                    .map(|at| Brick {
                        level,
                        at,
                        number: 0,
                    })
                    .collect()
            }
            Tool::Paint => self.painted(app, &cells),
            Tool::Sculpt => middles
                .iter()
                .take(1)
                .flat_map(|at| self.sculpted(app, *at))
                .collect(),
            _ => return,
        };
        let step = self.write(app, bricks);
        if let Hand::Stroke { steps, .. } = &mut self.hand {
            steps.extend(step);
        }
    }

    /// The blocks in cells as what the hand holds, in the sizes that they have.
    fn painted(&self, app: &App, cells: &[Voxel]) -> Vec<Brick> {
        let Some(layer) = self.active() else {
            return Vec::new();
        };
        let level = self.level;
        let mut all: Vec<Brick> = Vec::new();
        for at in cells {
            let bounds = [*at, at.map(|v| v + (1 << level))];
            let there = app.bricks(layer.id, bounds, 100_000).unwrap_or_default();
            let empty = there.is_empty();
            all.extend(there.into_iter().filter_map(|b| {
                let swatch = &self.chosen;
                let number = app.number(layer, &swatch.id, b.level, &swatch.states)?;
                Some(Brick { number, ..b })
            }));
            // The ground becomes blocks where it is painted.
            if empty
                && layer.land
                && let Some((own, number)) = self.held(app, level)
            {
                let parts = self.fill_cells(&[*at], level, own);
                let ground = parts
                    .into_iter()
                    .filter(|at| app.filled(layer.id, at.map(|v| v + (1 << own) / 2)));
                all.extend(ground.map(|at| Brick {
                    level: own,
                    at,
                    number,
                }));
            }
        }
        all
    }

    /// The tops of columns around a cell go up, down or towards each other.
    fn sculpted(&self, app: &App, middle: Voxel) -> Vec<Brick> {
        let Some(layer) = self.active() else {
            return Vec::new();
        };
        let (level, wide) = (self.level, 1 << self.level);
        let radius = self.radius.max(1);
        let reach = radius + 4;
        let filled = |at: Voxel| app.filled(layer.id, at.map(|v| v + wide / 2));
        // The highest cell of a column that has something.
        let top = |x: i32, z: i32| {
            let at = |y: i32| {
                [
                    middle[0] + x * wide,
                    middle[1] + y * wide,
                    middle[2] + z * wide,
                ]
            };
            (-reach..=reach)
                .rev()
                .find(|y| filled(at(*y)) && !filled(at(*y + 1)))
        };
        let mut all = Vec::new();
        for x in -radius..=radius {
            for z in -radius..=radius {
                let far = f64::from(x * x + z * z).sqrt() / (f64::from(radius) + 0.5);
                if far > 1.0 && self.brush != Form::Box {
                    continue;
                }
                let Some(y) = top(x, z) else { continue };
                let to = match self.sculpt {
                    Sculpt::Raise => y + 1,
                    Sculpt::Lower => y - 1,
                    Sculpt::Smooth => {
                        let near = (-1..=1).flat_map(|a| (-1..=1).map(move |b| (a, b)));
                        let near: Vec<i32> = near.filter_map(|(a, b)| top(x + a, z + b)).collect();
                        let mean = near.iter().sum::<i32>() as f64 / near.len().max(1) as f64;
                        y + (mean - f64::from(y)).round().clamp(-1.0, 1.0) as i32
                    }
                };
                let at = |y: i32| {
                    [
                        middle[0] + x * wide,
                        middle[1] + y * wide,
                        middle[2] + z * wide,
                    ]
                };
                if to < y {
                    all.push(Brick {
                        level,
                        at: at(y),
                        number: 0,
                    });
                } else if to > y {
                    // Of what is on top already, or else of what the hand holds.
                    let same = app.brick_at(layer.id, at(y).map(|v| v + wide / 2));
                    let same = same.and_then(|b| {
                        let own = b.level.min(level);
                        Some((own, app.resized(layer, b.number, own)?))
                    });
                    let Some((own, number)) = same.or_else(|| self.held(app, level)) else {
                        continue;
                    };
                    let parts = self.fill_cells(&[at(to)], level, own);
                    all.extend(parts.into_iter().map(|at| Brick {
                        level: own,
                        at,
                        number,
                    }));
                }
            }
        }
        all
    }

    /// The cells of the shape between two corners, with the size and the number of its blocks.
    fn shape_cells(&self, app: &App, bounds: [Voxel; 2]) -> Option<(u8, u16, Vec<Voxel>)> {
        let (own, number) = self.held(app, self.level)?;
        if self.form == Form::Line {
            let mut all = Vec::new();
            for at in shapes::line(bounds[0], bounds[1], self.level) {
                all.extend(shapes::brush(self.brush, at, self.radius, self.level));
            }
            all.sort_unstable();
            all.dedup();
            return Some((own, number, self.fill_cells(&all, self.level, own)));
        }
        let end = 1 << own;
        let low = corner(bounds[0], own);
        let high = bounds[1].map(|v| corner([v + end - 1; 3], own)[0]);
        let all = shapes::cells(self.form, self.style, [low, high], own, crate::editor::MOST)?;
        Some((own, number, all))
    }

    fn build(&mut self, app: &mut App, bounds: [Voxel; 2]) {
        let Some((level, number, cells)) = self.shape_cells(app, bounds) else {
            self.fail("that would be too many blocks");
            return;
        };
        let bricks = cells.into_iter().map(|at| Brick { level, at, number });
        let name = self.form.name();
        self.apply(app, name, bricks.collect());
    }

    /// Ends what the hand does at once, as Enter does.
    pub(crate) fn finish(&mut self, app: &mut App) {
        match std::mem::take(&mut self.hand) {
            Hand::Height {
                base,
                axis,
                up,
                tall,
                ..
            } => self.build(app, tall_box(base, axis, up, tall)),
            _ => self.place(app),
        }
    }

    // Nodes.

    pub(crate) fn set_property(
        &mut self,
        app: &mut App,
        id: lohko_app::Id,
        name: &str,
        value: Option<Value>,
    ) {
        if app.tree().get(id, name) == value.as_ref() {
            return;
        }
        match app.set(id, name, value.clone()) {
            Ok(old) => self.history.set(
                Step::Property {
                    id,
                    name: name.into(),
                    old,
                    new: value,
                },
                self.drag,
            ),
            Err(why) => self.fail(why),
        }
    }

    /// Nodes that can be seen and taken with the pointer, with where they are.
    fn things(&self, app: &App, lens: &Lens) -> Vec<(lohko_app::Id, Pos2)> {
        let tree = app.tree();
        let ids = tree.ids().filter(|id| {
            let own = |name| tree.get(*id, name).is_some();
            own("node.place") && !own("cells.size") && !own("model.part")
        });
        let near = ids.filter_map(|id| {
            let at = DVec3::from(app.place(id).at);
            if (at - lens.eye).length() > 400.0 {
                return None;
            }
            Some((id, lens.at(at)?))
        });
        near.take(2000).collect()
    }

    /// The arrows of a node.
    fn node_handles(&self, app: &App, lens: &Lens) -> Vec<(usize, Pos2, Pos2)> {
        let Some(id) = self.thing.filter(|id| app.tree().has(*id)) else {
            return Vec::new();
        };
        let Some(up) = app.tree().up(id) else {
            return Vec::new();
        };
        let frame = app.place(up);
        let at = DVec3::from(app.place(id).at);
        let long = lens.point(at) * 80.0;
        let arrow = |axis: usize| {
            let mut way = [0; 3];
            way[axis] = 1;
            let way = turned(&frame, way).normalize_or_zero();
            Some((
                axis,
                lens.at(at + way * long * 0.15)?,
                lens.at(at + way * long)?,
            ))
        };
        (0..3).filter_map(arrow).collect()
    }

    fn thing_at(&mut self, app: &mut App, pointer: Pos2) {
        let Some(lens) = self.lens else { return };
        let arrows = self.node_handles(app, &lens);
        let arrow = arrows
            .iter()
            .find(|(_, a, b)| away(pointer, [*a, *b]) < HANDLE);
        if let (Some((axis, ..)), Some(id)) = (arrow, self.thing) {
            let from = app.tree().get(id, "node.place").and_then(Value::three);
            let from = from.unwrap_or_default();
            let up = app.tree().up(id);
            let frame = up.map_or(self.frame(app), |up| app.place(up));
            let mut way = [0; 3];
            way[*axis] = 1;
            let on = DVec3::from(frame.put(from));
            let start = lens
                .on_line(pointer, on, turned(&frame, way))
                .unwrap_or(0.0);
            self.hand = Hand::Node {
                axis: *axis,
                start,
                from,
            };
            return;
        }
        if let Some(kind) = self.kind.clone() {
            let root = app.tree().root();
            let at = match self.met {
                Some(met) => self.met_at(app, &met),
                None => lens.eye + lens.along(pointer) * self.camera.far,
            };
            let Some(root) = root else { return };
            let at = app.place(root).seen(at.to_array());
            match app.plant(root, &kind, at) {
                Ok(id) => {
                    self.history
                        .add(format!("Place {kind}"), vec![Step::Planted(id, None)]);
                    self.thing = Some(id);
                    self.say(format!("Placed {kind}"));
                }
                Err(why) => self.fail(why),
            }
            return;
        }
        let all = self.things(app, &lens);
        let near = all.iter().map(|(id, at)| ((*at - pointer).length(), *id));
        let near = near.filter(|(far, _)| *far < 18.0);
        self.thing = near.min_by(|a, b| a.0.total_cmp(&b.0)).map(|n| n.1);
        if self.thing.is_some() {
            self.lower = crate::editor::Lower::Scene;
        }
    }

    pub(crate) fn pull(&mut self, app: &mut App) {
        let Some(id) = self.thing.take() else { return };
        let name = app.tree().kind(id).to_owned();
        match app.pull(id) {
            Ok(kept) => self
                .history
                .add(format!("Delete {name}"), vec![Step::Pulled(kept)]),
            Err(why) => self.fail(why),
        }
    }

    // Keys.

    pub(crate) fn keys(&mut self, ctx: &Context, app: &mut App) {
        if self.asks.is_some() || ctx.wants_keyboard_input() {
            return;
        }
        // With what was held as each was pressed: in a slow picture it may be up again by now.
        let keys: Vec<(Key, egui::Modifiers)> = ctx.input(|i| {
            let pressed = i.events.iter().filter_map(|e| match e {
                egui::Event::Key {
                    key,
                    pressed: true,
                    modifiers,
                    ..
                } => Some((*key, *modifiers)),
                _ => None,
            });
            pressed.collect()
        });
        let with = |key: Key| keys.iter().find(|k| k.0 == key && k.1.command);
        let pressed = |key: Key| keys.iter().any(|k| k.0 == key && !k.1.command);
        let (copies, cuts, pasted) = ctx.input(|i| {
            let has = |what: fn(&egui::Event) -> bool| i.events.iter().any(what);
            (
                has(|e| matches!(e, egui::Event::Copy)),
                has(|e| matches!(e, egui::Event::Cut)),
                i.events.iter().find_map(|e| match e {
                    egui::Event::Paste(text) => Some(text.clone()),
                    _ => None,
                }),
            )
        });
        // Where the window gives them as such, they are no keys.
        if copies || with(Key::C).is_some() {
            self.copy(app);
        }
        if cuts || with(Key::X).is_some() {
            self.cut(app);
        }
        if let Some(text) = pasted {
            self.paste_text(app, &text);
        } else if with(Key::V).is_some() {
            self.paste(app);
        }
        if let Some((_, held)) = with(Key::Z) {
            if held.shift {
                self.redo(app)
            } else {
                self.undo(app)
            }
        }
        for (key, does) in [
            (Key::Y, Self::redo as fn(&mut Self, &mut App)),
            (Key::S, Self::save),
            (Key::O, |s, _| s.ask_open()),
            (Key::A, |s, app| s.select_all(app)),
            (Key::D, |s, _| s.select(None)),
            (Key::H, Self::hollow),
            (Key::R, |s, app| s.replace(app, None)),
            (Key::F, |s, app| s.fill(app, Style::Filled)),
        ] {
            if with(key).is_some() {
                does(self, app);
            }
        }
        if pressed(Key::Escape) {
            if self.radial.take().is_some() || self.helps {
                self.helps = false;
            } else if !matches!(self.hand, Hand::None) {
                self.hand = Hand::None;
            } else if self.float.is_some() {
                self.cancel(app);
            } else if self.kind.take().is_some() || self.talk.open {
                self.talk.open = false;
            } else {
                self.select(None);
            }
        }
        if pressed(Key::Enter) {
            self.finish(app);
        }
        if pressed(Key::Delete) || pressed(Key::Backspace) {
            if self.float.is_some() {
                // What was taken stays away.
                self.drop_float();
            } else if self.tool == Tool::Thing {
                self.pull(app);
            } else {
                self.delete(app, "Delete");
            }
        }
        const TOOLS: [Key; 11] = [
            Key::Num1,
            Key::Num2,
            Key::Num3,
            Key::Num4,
            Key::Num5,
            Key::Num6,
            Key::Num7,
            Key::Num8,
            Key::Num9,
            Key::Num0,
            Key::N,
        ];
        for (key, tool) in TOOLS.iter().zip(Tool::ALL) {
            if pressed(*key) {
                self.set_tool(app, tool.0);
            }
        }
        for (key, does) in [
            (
                Key::V,
                (|s, _| s.set_mode(s.camera.mode.next())) as fn(&mut Self, &mut App),
            ),
            (Key::X, |s, _| s.swap()),
            (Key::F, |s, app| s.focus(app)),
            (Key::G, |s, _| s.grid = !s.grid),
            (Key::H, |s, _| s.hidden = !s.hidden),
            (Key::L, |s, _| s.camera.gaze.lit = !s.camera.gaze.lit),
            (Key::T, |s, _| s.talk.open = true),
            (Key::OpenBracket, |s, _| s.resize_cursor(-1)),
            (Key::CloseBracket, |s, _| s.resize_cursor(1)),
            (Key::Minus, |s, _| s.radius = (s.radius - 1).max(0)),
            (Key::Plus, |s, _| s.radius = (s.radius + 1).min(16)),
            (Key::F1, |s, _| s.helps = !s.helps),
            (Key::F5, |s, _| s.playing = !s.playing),
            (Key::PageUp, |s, app| s.nudge(app, [0, 1, 0])),
            (Key::PageDown, |s, app| s.nudge(app, [0, -1, 0])),
        ] {
            if pressed(key) {
                does(self, app);
            }
        }
        if pressed(Key::R) && (self.float.is_some() || self.selection.is_some()) {
            self.turn(app, Turn::Around(1));
        }
        // As they look from here.
        let ahead = self.camera.gaze.ways()[2];
        let main = if ahead.x.abs() > ahead.z.abs() {
            [if ahead.x > 0.0 { 1 } else { -1 }, 0, 0]
        } else {
            [0, 0, if ahead.z > 0.0 { 1 } else { -1 }]
        };
        let right = [-main[2], 0, main[0]];
        for (key, way) in [
            (Key::ArrowUp, main),
            (Key::ArrowDown, main.map(|v| -v)),
            (Key::ArrowRight, right),
            (Key::ArrowLeft, right.map(|v| -v)),
        ] {
            if pressed(key) {
                self.nudge(app, way);
            }
        }
    }

    pub(crate) fn set_tool(&mut self, app: &mut App, tool: Tool) {
        if self.tool == tool {
            return;
        }
        if tool != Tool::Move {
            self.place(app);
        }
        self.hand = Hand::None;
        self.tool = tool;
        if tool != Tool::Thing {
            self.kind = None;
        }
    }

    // What is drawn.

    fn draw(
        &mut self,
        app: &App,
        painter: &egui::Painter,
        lens: &Lens,
        frame: &Frame,
        at: Option<Pos2>,
    ) {
        if let (Some(selection), None) = (&self.selection, &self.float) {
            let march = (self.now * 14.0) as f32;
            for (adds, region) in &selection.parts {
                let colour = if *adds { theme::ACCENT } else { theme::GONE };
                match region {
                    Region::Box(bounds) => dashed(painter, lens, frame, *bounds, colour, march),
                    Region::Cells(cells, bounds) => {
                        if cells.len() <= 1500 {
                            for (level, at) in cells.iter() {
                                outline(painter, lens, frame, (*level, *at), cells, colour);
                            }
                        } else {
                            dashed(painter, lens, frame, *bounds, colour, march);
                        }
                    }
                }
            }
            painter
                .ctx()
                .request_repaint_after(std::time::Duration::from_millis(50));
        }
        for a in (0..3).filter(|a| self.mirror[*a]) {
            self.draw_mirror(painter, lens, frame, a);
        }
        if let Some(float) = &self.float {
            let end = std::array::from_fn(|a| float.at[a] + float.clip.size[a]);
            float.ghost.draw(painter, lens, frame, float.at, 0.86);
            wires(
                painter,
                lens,
                frame,
                [float.at, end],
                Stroke::new(1.5_f32, theme::ACCENT),
            );
            if let Some(at) = lens.at(to_world(frame, [float.at[0], end[1], float.at[2]])) {
                label(painter, at - vec2(0.0, 14.0), &size_of(float.clip.size));
            }
        }
        self.draw_hand(app, painter, lens, frame);
        if self.tool == Tool::Thing {
            self.draw_things(app, painter, lens, at);
        } else {
            self.draw_handles(painter, lens, frame, at);
        }
        let hangs = self.float.as_ref().is_some_and(|f| f.hangs);
        let busy = !matches!(self.hand, Hand::None | Hand::Stroke { .. });
        let on_handle = at.is_some_and(|at| self.handle_at(lens, frame, at).is_some());
        if at.is_some() && !hangs && !busy && !on_handle && self.tool != Tool::Thing {
            self.draw_cursor(app, painter, lens, frame);
        }
    }

    fn draw_cursor(&self, app: &App, painter: &egui::Painter, lens: &Lens, frame: &Frame) {
        let (Some(cell), Some((_, _, face))) = (self.cursor(), self.cell) else {
            return;
        };
        let wide = 1 << self.level;
        if self.grid && self.met.is_some() {
            self.draw_grid(painter, lens, frame, cell, face);
        }
        let colour = match self.tool {
            Tool::Erase => theme::GONE,
            Tool::Pick => theme::WARN,
            _ => Color32::WHITE,
        };
        let brushes = matches!(
            self.tool,
            Tool::Draw | Tool::Erase | Tool::Paint | Tool::Sculpt
        );
        let radius = if brushes { self.radius } else { 0 };
        let bounds = [
            cell.map(|v| v - radius * wide),
            cell.map(|v| v + (radius + 1) * wide),
        ];
        if radius > 0 {
            if self.brush == Form::Ball {
                let middle = to_world(frame, cell.map(|v| v + wide / 2));
                let far = f64::from(radius * 2 + 1) * levels::metres(self.level) / 2.0;
                ball(painter, lens, middle, far * frame.scale, colour);
            } else {
                wires(
                    painter,
                    lens,
                    frame,
                    bounds,
                    Stroke::new(1.0_f32, colour.gamma_multiply(0.6)),
                );
            }
        }
        // What is behind something is fainter.
        let bounds = [cell, cell.map(|v| v + wide)];
        for [a, b] in edges(bounds).map(|e| e.map(|v| to_world(frame, v))) {
            let middle = (a + b) / 2.0;
            let way = middle - lens.eye;
            let far = way.length();
            let along = (way / far).to_array();
            let met = app.meet(&self.layers, lens.eye.to_array(), along, far.min(REACH));
            let slack = 0.03 + levels::metres(self.level) * 0.03;
            let hidden = met.is_some_and(|m| m.far < far - slack);
            let (strong, dark) = if hidden { (0.28, 0.12) } else { (1.0, 0.6) };
            if let Some(line) = lens.line(a, b) {
                painter.line_segment(
                    line,
                    Stroke::new(4.0_f32, Color32::BLACK.gamma_multiply(dark)),
                );
                painter.line_segment(line, Stroke::new(1.8_f32, colour.gamma_multiply(strong)));
            }
        }
    }

    /// Lines of cells around the cursor, on what it touches.
    fn draw_grid(
        &self,
        painter: &egui::Painter,
        lens: &Lens,
        frame: &Frame,
        cell: Voxel,
        face: [i32; 3],
    ) {
        let axis = face.iter().position(|v| *v != 0).unwrap_or(1);
        let (u, v) = ((axis + 1) % 3, (axis + 2) % 3);
        let wide = 1 << self.level;
        const REACH: i32 = 6;
        let mut base = cell;
        let in_front = matches!(self.tool, Tool::Draw | Tool::Shape);
        if (face[axis] < 0) == in_front {
            base[axis] += wide;
        }
        let at = |i: i32, k: i32| {
            let mut at = base;
            at[u] += i * wide;
            at[v] += k * wide;
            to_world(frame, at)
        };
        for i in -REACH..=REACH + 1 {
            for k in -REACH..=REACH {
                let far = f64::from(i * i + k * k).sqrt() / f64::from(REACH);
                let light = ((1.0 - far) * 0.34) as f32;
                if light <= 0.0 {
                    continue;
                }
                let stroke = Stroke::new(1.0_f32, Color32::WHITE.gamma_multiply(light));
                for ends in [[at(i, k), at(i, k + 1)], [at(k, i), at(k + 1, i)]] {
                    if let Some(line) = lens.line(ends[0], ends[1]) {
                        painter.line_segment(line, stroke);
                    }
                }
            }
        }
    }

    fn draw_mirror(&self, painter: &egui::Painter, lens: &Lens, frame: &Frame, axis: usize) {
        let (u, v) = ((axis + 1) % 3, (axis + 2) % 3);
        let at = |i: i32, k: i32| {
            let mut at = self.centre.map(|v| f64::from(v) / 2.0 / VOXELS);
            at[u] += f64::from(i) * 4.0;
            at[v] += f64::from(k) * 4.0;
            DVec3::from(frame.put(at))
        };
        let stroke = Stroke::new(1.0_f32, theme::AXES[axis].gamma_multiply(0.45));
        for i in -4..=4 {
            for ends in [[at(i, -4), at(i, 4)], [at(-4, i), at(4, i)]] {
                if let Some(line) = lens.line(ends[0], ends[1]) {
                    painter.line_segment(line, stroke);
                }
            }
        }
    }

    /// The shape that is being drawn.
    fn draw_hand(&mut self, app: &App, painter: &egui::Painter, lens: &Lens, frame: &Frame) {
        let wide = 1 << self.level;
        let bounds = match &self.hand {
            Hand::Area { from, to, .. } | Hand::Base { from, to, .. } => [
                std::array::from_fn(|a| from[a].min(to[a])),
                std::array::from_fn(|a| from[a].max(to[a]) + wide),
            ],
            Hand::Height {
                base,
                axis,
                up,
                tall,
                ..
            } => tall_box(*base, *axis, *up, *tall),
            _ => return,
        };
        let line = match &self.hand {
            Hand::Base { from, to, .. } if self.form == Form::Line => Some([*from, *to]),
            _ => None,
        };
        if !matches!(self.hand, Hand::Area { .. })
            && let Some((level, number, cells)) = self.shape_cells(app, line.unwrap_or(bounds))
        {
            let bricks = cells.into_iter().map(|at| Brick { level, at, number });
            let bricks: Vec<Brick> = bricks.take(120_000).collect();
            let colour = self.colour(app, number);
            Ghost::new(&bricks, |_| colour).draw(painter, lens, frame, [0; 3], 0.7);
        }
        let colour = match &self.hand {
            Hand::Area {
                join: Join::Take, ..
            } => theme::GONE,
            _ => theme::ACCENT,
        };
        wires(painter, lens, frame, bounds, Stroke::new(1.8_f32, colour));
        let size = std::array::from_fn(|a| bounds[1][a] - bounds[0][a]);
        if let Some(at) = lens.at(to_world(frame, bounds[1])) {
            label(painter, at + vec2(12.0, -12.0), &size_of(size));
        }
    }

    fn draw_handles(&self, painter: &egui::Painter, lens: &Lens, frame: &Frame, at: Option<Pos2>) {
        let over = match &self.hand {
            Hand::Handle { axis, what, .. } => Some((*axis, *what)),
            _ => at.and_then(|at| self.handle_at(lens, frame, at)),
        };
        for (axis, grip, from, to) in self.handles(lens, frame) {
            let lit = over == Some((axis, grip));
            let colour = if lit {
                Color32::WHITE
            } else {
                theme::AXES[axis]
            };
            let back = Color32::from_black_alpha(130);
            match grip {
                Grip::Move => {
                    let way = (to - from).normalized();
                    let side = way.rot90() * 6.5;
                    painter.line_segment([from, to], Stroke::new(6.0_f32, back));
                    painter.line_segment([from, to], Stroke::new(3.0_f32, colour));
                    let tip = vec![to + way * 9.0, to + side, to - side];
                    painter.add(egui::Shape::convex_polygon(
                        tip,
                        colour,
                        Stroke::new(1.0_f32, back),
                    ));
                }
                Grip::Scale => {
                    let rect = egui::Rect::from_center_size(to, vec2(11.0, 11.0));
                    painter.rect_filled(rect.expand(1.5), 2.0, back);
                    painter.rect_filled(rect, 2.0, colour);
                }
                Grip::Side(_) => {
                    let wide = if lit { 7.0 } else { 5.5 };
                    painter.circle(to, wide, colour, Stroke::new(1.5_f32, Color32::WHITE));
                }
            }
        }
    }

    fn draw_things(&self, app: &App, painter: &egui::Painter, lens: &Lens, pointer: Option<Pos2>) {
        for (id, at) in self.things(app, lens) {
            let own = self.thing == Some(id);
            let near = pointer.is_some_and(|p| (p - at).length() < 18.0) && self.kind.is_none();
            let colour = if own { theme::ACCENT } else { Color32::WHITE };
            let wide = if own || near { 6.0 } else { 3.5 };
            painter.circle(
                at,
                wide,
                colour.gamma_multiply(0.85),
                Stroke::new(1.5_f32, Color32::from_black_alpha(160)),
            );
            if own || near {
                label(
                    painter,
                    at + vec2(0.0, -20.0),
                    &crate::panels::called(app, id),
                );
            }
        }
        for (axis, from, to) in self.node_handles(app, lens) {
            let lit = pointer.is_some_and(|p| away(p, [from, to]) < HANDLE);
            let colour = if lit {
                Color32::WHITE
            } else {
                theme::AXES[axis]
            };
            painter.line_segment([from, to], Stroke::new(3.0_f32, colour));
            painter.circle_filled(to, 5.0, colour);
        }
        if let (Some(met), Some(_)) = (&self.met, &self.kind)
            && let Some(at) = lens.at(self.met_at(app, met))
        {
            painter.circle_stroke(at, 9.0, Stroke::new(2.0_f32, theme::ACCENT));
        }
    }
}

fn tall_box(base: [Voxel; 2], axis: usize, up: bool, tall: i32) -> [Voxel; 2] {
    let [mut low, mut high] = base;
    if up {
        high[axis] = low[axis] + tall;
    } else {
        low[axis] = high[axis] - tall;
    }
    [low, high]
}

pub fn voxel_of(frame: &Frame, at: DVec3) -> Voxel {
    frame
        .seen(at.to_array())
        .map(|v| (v * VOXELS).floor() as i32)
}

/// A way in a layer, in the world: as long as a metre there.
fn turned(frame: &Frame, way: [i32; 3]) -> DVec3 {
    DVec3::from(frame.put(way.map(f64::from))) - DVec3::from(frame.at)
}

fn edges([low, high]: [Voxel; 2]) -> [[Voxel; 2]; 12] {
    std::array::from_fn(|i| {
        let axis = i / 4;
        let (u, v) = ((axis + 1) % 3, (axis + 2) % 3);
        let mut from = low;
        if i % 2 == 1 {
            from[u] = high[u];
        }
        if i % 4 >= 2 {
            from[v] = high[v];
        }
        let mut to = from;
        to[axis] = high[axis];
        [from, to]
    })
}

fn wires(painter: &egui::Painter, lens: &Lens, frame: &Frame, bounds: [Voxel; 2], stroke: Stroke) {
    for [a, b] in edges(bounds) {
        if let Some(line) = lens.line(to_world(frame, a), to_world(frame, b)) {
            let dark = Color32::BLACK.gamma_multiply(0.45);
            painter.line_segment(line, Stroke::new(stroke.width + 2.0, dark));
            painter.line_segment(line, stroke);
        }
    }
}

fn dashed(
    painter: &egui::Painter,
    lens: &Lens,
    frame: &Frame,
    bounds: [Voxel; 2],
    colour: Color32,
    march: f32,
) {
    for [a, b] in edges(bounds) {
        let Some([a, b]) = lens.line(to_world(frame, a), to_world(frame, b)) else {
            continue;
        };
        // What is far outside would have endless dashes.
        let long = (b - a).length();
        painter.line_segment(
            [a, b],
            Stroke::new(3.2_f32, Color32::BLACK.gamma_multiply(0.4)),
        );
        painter.line_segment([a, b], Stroke::new(1.6_f32, colour.gamma_multiply(0.75)));
        if long < 4000.0 {
            let shapes = egui::Shape::dashed_line_with_offset(
                &[a, b],
                Stroke::new(1.6_f32, Color32::WHITE),
                &[6.0],
                &[8.0],
                march % 14.0,
            );
            painter.extend(shapes);
        }
    }
}

/// The edges of a cell that no other selected one touches there.
fn outline(
    painter: &egui::Painter,
    lens: &Lens,
    frame: &Frame,
    (level, at): (u8, Voxel),
    cells: &HashSet<(u8, Voxel)>,
    colour: Color32,
) {
    let wide = 1 << level;
    let has = |a: usize, up: bool| {
        let mut next = at;
        next[a] += if up { wide } else { -wide };
        cells.contains(&(level, next))
    };
    let all = edges([at, at.map(|v| v + wide)]);
    for (i, [a, b]) in all.into_iter().enumerate() {
        let axis = i / 4;
        let (u, v) = ((axis + 1) % 3, (axis + 2) % 3);
        if has(u, i % 2 == 1) || has(v, i % 4 >= 2) {
            continue;
        }
        if let Some(line) = lens.line(to_world(frame, a), to_world(frame, b)) {
            painter.line_segment(line, Stroke::new(1.6_f32, colour));
        }
    }
}

fn ball(painter: &egui::Painter, lens: &Lens, middle: DVec3, far: f64, colour: Color32) {
    const PARTS: usize = 40;
    for axis in 0..3 {
        let at = |i: usize| {
            let (s, c) = (i as f64 / PARTS as f64 * std::f64::consts::TAU).sin_cos();
            let mut by = [0.0; 3];
            by[(axis + 1) % 3] = c * far;
            by[(axis + 2) % 3] = s * far;
            middle + DVec3::from(by)
        };
        for i in 0..PARTS {
            if let Some(line) = lens.line(at(i), at(i + 1)) {
                painter.line_segment(line, Stroke::new(1.2_f32, colour.gamma_multiply(0.55)));
            }
        }
    }
}

pub fn size_of(size: Voxel) -> String {
    let all = size.map(|v| levels::length(f64::from(v) / VOXELS));
    let bare = |text: &str| text.trim_end_matches(" m").to_owned();
    if all.iter().all(|t| t.ends_with(" m")) {
        return format!("{} × {} × {}", bare(&all[0]), bare(&all[1]), all[2]);
    }
    all.join(" × ")
}

pub fn label(painter: &egui::Painter, at: Pos2, text: &str) {
    let font = FontId::proportional(12.0);
    let galley = painter.layout_no_wrap(text.to_owned(), font, Color32::WHITE);
    let rect = Align2::CENTER_CENTER.anchor_size(pos2(at.x, at.y), galley.size());
    painter.rect_filled(
        rect.expand2(vec2(6.0, 3.0)),
        4.0,
        Color32::from_black_alpha(190),
    );
    painter.galley(rect.min, galley, Color32::WHITE);
}
