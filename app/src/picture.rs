//! What an app looks like: every stiff piece of its models with its place, and the camera of who
//! looks at it.

use std::{
    cell::Cell,
    collections::{BTreeMap, BTreeSet, HashMap},
    rc::Rc,
    sync::atomic::{AtomicU64, Ordering},
};

use glam::{DMat3, DMat4, DVec3, Mat4, Vec3};
use lohko_models::{detail::Finest, figure::Skin};
use lohko_render::{
    air::Rain,
    clouds::Flash,
    draw::{Chunks, Cut, Pass, Renderer},
    figures::{Bending, Posed},
    filter::Filter,
    flat::{Corner, Flat, Layer, Pixels, Sheet},
    light::Sky,
    mesh::Mesh,
    models::{Bend, Library, Loose},
    panel::Panel,
    stream::{Key as ChunkKey, Sink, Stream},
};
use lohko_terrain::{
    plants::models::{Forms, Models as Plants},
    terrain::WORLD_METRES,
    world::Changed,
};

use crate::{
    app::App,
    bends,
    cameras::View,
    editing::Gaze,
    host::World,
    models::{self, Detail, Made, VOXELS},
    place::Frame,
    screen::Screen,
    tree::Id,
    value::Value,
};

use lohko_terrain::timing::{Part, time};

mod footprints;
mod life;

struct Upload<'a>(&'a mut Renderer, &'a mut life::Places);

impl Sink for Upload<'_> {
    fn insert(&mut self, key: ChunkKey, mesh: &Mesh) {
        self.1.insert(key, mesh);
        time(Part::Upload, || self.0.insert(key, mesh));
    }

    fn remove(&mut self, key: ChunkKey) {
        self.1.remove(key);
        self.0.remove(key);
    }
}

mod kept;
mod television;
mod walls;

use kept::{Kept, Rest, Wants, loose_far};
pub(crate) use walls::TILE;
pub(crate) use walls::Walls;
use walls::{Far, Near, Plain, SLANTED};

use crate::quick::Quickly;

/// A piece of a model, somewhere.
pub struct Thing {
    /// The node that shows it.
    pub of: Id,
    pub made: Rc<Made>,
    /// Its number among the pieces of the model.
    pub piece: usize,
    /// In which cells: 0 for its own, and then those of `Piece::far`.
    pub(crate) form: usize,
    /// The same of what throws its shadow, which is one for all eyes.
    pub(crate) shade: usize,
    /// From the voxels of the piece to metres in the world.
    pub pose: DMat4,
    pub power: f32,
    /// It is of a person: the node or one above it has `input.person`.
    pub(crate) own: bool,
    /// It is a side of a block, which is made finer where one is near.
    pub(crate) detail: Option<Rc<Detail>>,
    /// What throws its shadow, if not that.
    pub(crate) casts: Option<Rc<Made>>,
    pub(crate) bend: Bend,
    /// If it bends: from the voxels of the model to metres in the world, for each bone.
    pub bones: Vec<DMat4>,
}

impl Thing {
    /// Which mesh is drawn.
    fn key(&self) -> (usize, usize, usize) {
        (self.made.number, self.piece, self.form)
    }

    /// What throws its shadow.
    fn casting(&self) -> (&Rc<Made>, usize, usize) {
        match &self.casts {
            Some(casts) => (casts, self.piece, 0),
            None => (&self.made, self.piece, self.shade),
        }
    }

    /// May it be another mesh for another eye?
    fn differs(&self) -> bool {
        self.detail.is_some() || !self.made.model.pieces[self.piece].far.is_empty()
    }
}

/// The number of a model, a piece and its form.
type Key = (usize, usize, usize);

/// Large models go to the graphics card one after another, as many at once would hold up a picture.
struct Room {
    /// So many corners may still go there with this picture.
    left: usize,
    /// Nothing has yet.
    first: bool,
    /// Those that do.
    new: BTreeSet<Key>,
    /// Some have to wait.
    late: bool,
}

impl Room {
    fn new(left: usize) -> Self {
        Self {
            left,
            first: true,
            new: BTreeSet::new(),
            late: false,
        }
    }

    /// The form to draw where one is wanted: that one, or another until it is its turn. The coarsest
    /// can always be drawn.
    fn form(&mut self, places: &Quickly<Key, usize>, thing: &Thing, wanted: usize) -> usize {
        let piece = &thing.made.model.pieces[thing.piece];
        let coarsest = piece.far.len();
        let key = |form| (thing.made.number, thing.piece, form);
        let is_there =
            |new: &BTreeSet<Key>, form| places.contains_key(&key(form)) || new.contains(&key(form));
        if wanted == coarsest || is_there(&self.new, wanted) {
            return wanted;
        }
        let corners = match wanted {
            0 => piece.vertices.len(),
            _ => piece.far[wanted - 1].vertices.len(),
        };
        if self.first || corners <= self.left {
            self.first = false;
            self.left = self.left.saturating_sub(corners);
            self.new.insert(key(wanted));
            return wanted;
        }
        self.late = true;
        let others = (0..coarsest).filter(|form| is_there(&self.new, *form));
        others
            .min_by_key(|form| form.abs_diff(wanted))
            .unwrap_or(coarsest)
    }
}

fn matrix(frame: &Frame) -> DMat4 {
    let turn = DMat3::from_cols_array_2d(&frame.turn).transpose();
    DMat4::from_translation(frame.at.into()) * DMat4::from_mat3(turn * frame.scale)
}

/// Models are made in voxels, and with their front towards +Z.
fn out_of_voxels() -> DMat4 {
    DMat4::from_scale(DVec3::new(-1.0, 1.0, -1.0) / VOXELS)
}

impl App {
    /// Is there anything in 3D? Not all has to be made for it.
    pub fn has_things(&self) -> bool {
        // Without any time, what isn't made yet is only told of.
        let near = Near {
            eyes: Vec::new(),
            until: 0.0,
        };
        self.walls.any() || {
            let (all, late) = self.things_for(0.0, 0.0, Some(&near), None);
            late || !all.is_empty()
        }
    }

    /// Where the words of someone stand in the world now, if they have a node that is shown.
    pub fn words_at(&self, person: i64, between: f64) -> Option<[f64; 3]> {
        let world = self.world();
        let tree = &world.tree;
        let own = |id: &&Id| tree.get(**id, "input.person") == Some(&Value::Int(person));
        tree.with("input.person").iter().filter(own).find_map(|id| {
            let words = tree.get(*id, "input.words").and_then(Value::three);
            let mut at = DVec3::from(words.unwrap_or([0.0, 2.0, 0.0]));
            let mut next = Some(*id);
            while let Some(id) = next {
                if tree.get(id, "node.shown") == Some(&Value::Flag(false)) {
                    return None;
                }
                at = matrix(&self.drawn(&world, id, between)).transform_point3(at);
                next = tree.up(id);
            }
            Some(at.to_array())
        })
    }

    /// All that is seen, `between` this step and the next: 0 to 1, or as `Guest::between` says. The small movements of models
    /// follow `seconds`, which nothing in the app knows.
    pub fn things(&self, between: f64, seconds: f32) -> Vec<Thing> {
        self.things_for(between, seconds, None, None).0
    }

    /// The same for these eyes, or all in full without them. Sides of blocks that are flat for all
    /// eyes are put together, as there are very many, and go to `far` if it is given. The second is
    /// whether more sides are to come.
    fn things_for(
        &self,
        between: f64,
        seconds: f32,
        eyes: Option<&Near>,
        mut far: Option<&mut Vec<Far>>,
    ) -> (Vec<Thing>, bool) {
        let world = self.world();
        let (mut all, mut late, mut made_one) = (Vec::new(), false, false);
        let Some(root) = world.tree.root() else {
            return (all, late);
        };
        let now = world.now as f64 + between;
        // Where the parts are of models that bend, by the nodes that show these.
        let mut limbs: BTreeMap<(Id, usize), DMat4> = BTreeMap::new();
        let mut next = vec![(root, DMat4::IDENTITY, None, false)];
        while let Some((id, up, model, of_one)) = next.pop() {
            if world.tree.get(id, "node.shown") == Some(&Value::Flag(false)) {
                continue;
            }
            let mine = |person| self.here.as_ref().is_none_or(|h| h.contains(&person));
            if let Some(Value::Int(person)) = world.tree.get(id, "node.for")
                && !mine(*person)
            {
                continue;
            }
            let of_one = of_one || world.tree.get(id, "input.person").is_some();
            let at = up * matrix(&self.drawn(&world, id, between));
            // One new model at least in each picture, and then no more than there is time for.
            let time = |near: &Near| lohko_terrain::now_ms() < near.until;
            let more = || eyes.is_none_or(time);
            let Some((model, part, new)) = seen(&world, id, model, !made_one, more) else {
                // Either there was no time left, or it took what there was.
                (late, made_one) = (true, true);
                continue;
            };
            made_one |= new;
            if let Some((made, power, whose, display)) = &model {
                if let Some(part) = part.filter(|_| made.bends()) {
                    limbs.insert((*whose, part), at * out_of_voxels());
                }
                let pieces = made.model.pieces.iter().enumerate();
                for (number, piece) in pieces.filter(|(_, p)| Some(p.part) == part) {
                    let Some(own) = piece.pose(seconds, *power) else {
                        continue;
                    };
                    all.push(Thing {
                        of: id,
                        made: made.clone(),
                        piece: number,
                        form: 0,
                        shade: 0,
                        pose: at * out_of_voxels() * own.as_dmat4(),
                        power: *power,
                        own: of_one,
                        detail: None,
                        casts: None,
                        bend: if *display {
                            lohko_watch::channel::screen()
                        } else {
                            Bend::default()
                        },
                        bones: Vec::new(),
                    });
                }
            }
            let to = (&mut all, far.as_deref_mut());
            late |= self.walls.add(&world, id, at, (now, seconds), eyes, to);
            let down = world.tree.down(id).iter();
            next.extend(down.map(|d| (*d, at, model.clone(), of_one)));
        }
        for thing in &mut all {
            let made = thing.made.clone();
            if let Some(skin) = &made.model.pieces[thing.piece].skin {
                let of = |part: usize| limbs.get(&(thing.of, part)).copied();
                thing.bones = bones(skin, thing.pose, of);
            }
        }
        (all, late)
    }
}

/// Where the bones have the voxels of a model. `of` gives the places of parts, and a part that has
/// none stays as it is at rest.
fn bones(skin: &Skin, rest: DMat4, of: impl Fn(usize) -> Option<DMat4>) -> Vec<DMat4> {
    let one = |(part, pivot): &(usize, Vec3)| match of(*part) {
        Some(at) => at * DMat4::from_translation(-pivot.as_dvec3()),
        None => rest,
    };
    skin.bones.iter().map(one).collect()
}

/// With the node that shows it.
type Model = Option<(Rc<Made>, f32, Id, bool)>;

/// The model that a node shows, which part of it, and whether it was made now. None if it must wait, as
/// it isn't all made yet and there is no more `time`. A part of the `first` one is made without any.
fn seen(
    world: &World,
    id: Id,
    above: Model,
    first: bool,
    time: impl Fn() -> bool,
) -> Option<(Model, Option<usize>, bool)> {
    if let Some(name) = world.tree.get(id, "model.part").and_then(Value::text) {
        let part = above.as_ref().and_then(|(made, ..)| made.part(name));
        return Some((above, part, false));
    }
    let look = models::Look::of(&world.tree, id);
    let new = look.as_ref().is_some_and(|l| world.models.waits(l));
    if let Some(look) = look.as_ref().filter(|_| new)
        && !((first || time()) && world.models.go_on(look, time))
    {
        return None;
    }
    let power = world.tree.get(id, "model.power").and_then(Value::number);
    let display = look
        .as_ref()
        .is_some_and(|l| lohko_watch::channel::selected(&l.name, l.accent.as_deref()));
    let made = look.and_then(|l| world.models.known(&l));
    let model = made.map(|m| (m, power.unwrap_or(1.0) as f32, id, display));
    Some((model, Some(0), new))
}

/// Draws an app, seen by a camera that goes around all that is in it.
pub struct Picture {
    #[cfg(target_arch = "wasm32")]
    pub(crate) chunks: crate::chunks::Queue,
    renderer: Renderer,
    tv: Option<Result<television::Television, String>>,
    /// Where the pieces are in `library`, by the numbers of the model, the piece and its form.
    places: Quickly<Key, usize>,
    /// The same of those that bend, in the renderer.
    bodies: Quickly<(usize, usize), usize>,
    library: Library,
    /// The middle of what was there first, and how far it reaches.
    around: Option<(DVec3, f64)>,
    flat: Option<Flat>,
    /// What was seen in the last picture.
    eyes: Vec<Eye>,
    /// Files in screen/ that come later: those missing in the last picture, and those told of.
    missing: BTreeSet<String>,
    asked: BTreeSet<String>,
    land: Option<Ground>,
    plants: Option<Plants>,
    /// How far the wind had moved the clouds, and when.
    wind: Option<(f64, DVec3)>,
    /// How fast the drops or flakes were falling and how far they had come.
    falls: Option<Rain>,
    /// What doesn't work here and was told.
    told: BTreeSet<String>,
    /// Each picture waits for all of the land. Otherwise it comes in while one looks.
    pub whole: bool,
    /// With `whole`, it doesn't wait for land that is out of sight, and none is made there. For one
    /// picture that is all right, but who turns around then sees land come in.
    pub in_sight: bool,
    /// The part of the detail of the land that is drawn: 1 for all of it, less where that is too
    /// much for the graphics card.
    pub ease: f64,
    pub route_yaw: f64,
    pub hard_trees: bool,
    pub no_insects: bool,
    pub no_shadows: bool,
    pub effects: lohko_render::effects::Effects,
    /// Milliseconds for each picture, to make land and what grows on it in. Without it, that is a
    /// part of how long the last picture took, which keeps slow ones slow for as long as some is to
    /// be made.
    pub making: Option<f64>,
    pub draw_limit: Option<f64>,
    pub draw_units: f64,
    /// Looks from here, and not through the cameras of the app. Its 2D tree is not drawn then.
    pub gaze: Option<Gaze>,
    /// Pixels in a point, for lines in the world.
    pub sharp: f32,
    /// The frames of the models on the screen.
    fits: HashMap<usize, (DVec3, DVec3)>,
    /// Another one when `places` begins anew.
    number: u64,
    kept: Kept,
}

/// The land that is drawn.
struct Ground {
    node: Id,
    stream: Stream,
    places: life::Places,
    tracks: footprints::Tracks,
    /// From places in the world to those of the terrain.
    shift: DVec3,
    /// When it was last looked at.
    last: f64,
    /// Until when nothing is made that is out of sight.
    rests: f64,
    /// Is something in sight still to come that never was there?
    opens: bool,
}

/// How many times their size away cells of land are cut in smaller ones, and from how many pixels
/// of height on. In a lower picture, far cells would else be too small to be seen.
const DETAIL: f64 = 96.0;
const SHARP: f64 = 720.0;
/// `camera.fine` and `camera.voxels` of an eye that is no camera.
pub(crate) const SHARPNESS: [f64; 2] = [6.0, 64.0];
/// Things far away are drawn in cells of up to so many pixels.
const CELL: f64 = 2.0;
/// Eyes that are so many metres from each other can count places from the same one.
const TOGETHER: f64 = 500.0;
/// Milliseconds for each picture, to make details in.
const MAKING: f64 = 4.0;
/// No more details are made when the graphics card has so many.
const MOST_VERTICES: usize = 6_000_000;
/// Corners of large models that go to the graphics card with one picture, or one model of more.
const CORNERS: usize = 100_000;
/// Milliseconds for each picture, to make land in. A quarter of the time that a picture takes, if
/// that is more: land would else come very slowly where pictures are slow.
const BUDGET: [f64; 2] = [8.0, 200.0];
/// The same until all that is in sight is there for the first time, as one waits for it then.
const OPENING: f64 = 25.0;
/// Land that is out of sight is made so that this is the share of the time that goes into it.
const HIDDEN: f64 = 0.15;
/// Radians beside the picture that count as in sight, as one turns there soon.
const BESIDE: f64 = 0.15;

/// Who sees a part of the screen.
struct Eye {
    /// The camera. None for the one that goes around everything.
    node: Option<Id>,
    frame: Frame,
    /// From around the eye to its part of the screen.
    view: Mat4,
    /// Left, top, width and height, as shares of the screen.
    /// How large things look, beside an eye that sees 60 degrees.
    zoom: f64,
    /// Metres up to which blocks have all details, and up to which they have voxels.
    sharp: [f64; 2],
    filter: Filter,
    without: Option<Id>,
    cut: Option<Cut>,
    person: Option<i64>,
    part: [f64; 4],
}

impl Eye {
    fn at(&self) -> DVec3 {
        self.frame.at.into()
    }

    /// Is this place on the screen in its part?
    fn within(&self, [x, y]: [f64; 2]) -> bool {
        let [left, top, wide, high] = self.part;
        (left..left + wide).contains(&x) && (top..top + high).contains(&y)
    }

    /// The widest cells of a thing that it can't tell from the thing's own, on a screen so many pixels
    /// high.
    fn form(&self, thing: &Thing, high: i32) -> usize {
        let piece = &thing.made.model.pieces[thing.piece];
        if piece.far.is_empty() {
            return 0;
        }
        // How wide a pixel is a metre away.
        let high = (f64::from(high) * self.part[3]).max(1.0);
        let pixel = 2.0 * 30f64.to_radians().tan() / (self.zoom * high);
        let axes = [thing.pose.x_axis, thing.pose.y_axis, thing.pose.z_axis];
        let scale = axes.map(|a| a.truncate().length());
        let scale = scale.into_iter().fold(0.0, f64::max);
        let middle = thing.pose.w_axis.truncate();
        let away = middle.distance(self.at()) - f64::from(piece.reach) * scale;
        let fits = |far: &&lohko_models::Far| f64::from(far.wide) * scale <= CELL * pixel * away;
        piece.far.iter().take_while(fits).count()
    }

    /// Which way it looks, and how far from there its farthest corner is, in radians.
    fn cone(&self) -> (DVec3, f64) {
        let back = self.view.inverse();
        let way = |x: f32, y: f32| {
            let to = back.project_point3(Vec3::new(x, y, -1.0));
            to.as_dvec3().normalize_or_zero()
        };
        (way(0.0, 0.0), way(0.0, 0.0).angle_between(way(1.0, 1.0)))
    }

    /// Where on the screen a place is, as shares of it. Nothing if this eye doesn't see it.
    fn sees(&self, at: DVec3) -> Option<[f64; 2]> {
        let at = self.view * (at - self.at()).as_vec3().extend(1.0);
        let [x, y] = [at.x / at.w, at.y / at.w].map(f64::from);
        let [left, top, wide, high] = self.part;
        (at.w > 0.0 && x.abs() <= 1.0 && y.abs() <= 1.0)
            .then_some([left + (x + 1.0) / 2.0 * wide, top + (1.0 - y) / 2.0 * high])
    }
}

/// A way into the world from a place on the screen: through which camera, from where, which way,
/// and where in the view that is.
pub type Along = (Id, [f64; 3], [f64; 3], [f64; 2]);

/// Where someone looks from.
#[derive(Clone, Copy, Debug)]
pub struct Look {
    /// Radians: around, and up.
    pub yaw: f32,
    pub pitch: f32,
    /// In sizes of what there is.
    pub far: f32,
}

impl Look {
    /// From what is seen towards the eye.
    fn from(&self) -> DVec3 {
        let (s, c) = f64::from(self.yaw).sin_cos();
        let (u, d) = f64::from(self.pitch).sin_cos();
        DVec3::new(s * d, u, c * d)
    }
}

/// Drops take a little time to turn with the wind. Count the distance they travel
/// while turning too, so it is the same at any number of pictures a second.
fn fall(rain: &mut Rain, last: Rain) {
    let seconds = rain.seconds - last.seconds;
    if seconds < 0.0 {
        return;
    }
    let wait = 0.2;
    let left = (-seconds / wait).exp();
    let change = (last.speed - rain.speed).with_y(0.0).as_dvec3();
    rain.fallen = last.fallen + rain.speed.as_dvec3() * seconds + change * (wait * (1.0 - left));
    let still = change * left;
    if still.length_squared() > 1e-6 {
        rain.speed += still.as_vec3();
    }
}

impl Picture {
    pub fn new(renderer: Renderer) -> Self {
        Self {
            #[cfg(target_arch = "wasm32")]
            chunks: Default::default(),
            renderer,
            tv: None,
            places: Quickly::default(),
            bodies: Quickly::default(),
            library: Library::default(),
            around: None,
            flat: None,
            eyes: Vec::new(),
            missing: BTreeSet::new(),
            asked: BTreeSet::new(),
            land: None,
            plants: None,
            wind: None,
            falls: None,
            told: BTreeSet::new(),
            whole: false,
            in_sight: false,
            ease: 1.0,
            route_yaw: 0.,
            hard_trees: false,
            no_insects: false,
            no_shadows: false,
            effects: lohko_render::effects::Effects::all(),
            making: None,
            draw_limit: None,
            draw_units: 0.,
            gaze: None,
            sharp: 1.0,
            fits: HashMap::new(),
            number: next_number(),
            kept: Kept::default(),
        }
    }

    /// Pictures in screen/ that are missing in what was last drawn. Each is told once.
    pub fn wanted(&mut self) -> Vec<String> {
        let mut all = std::mem::take(&mut self.missing);
        all.retain(|name| self.asked.insert(name.clone()));
        all.into_iter().collect()
    }

    /// Why something can't be drawn on this machine. Each reason is told once.
    pub fn trouble(&mut self) -> Option<String> {
        let whys = [
            (
                "live display",
                self.tv
                    .as_ref()
                    .and_then(|tv| tv.as_ref().err())
                    .map(String::as_str),
            ),
            ("filters", self.renderer.no_filters()),
            ("sky with air", self.renderer.no_air()),
        ];
        let whys = whys
            .into_iter()
            .filter_map(|(what, why)| Some((what, why?)));
        let mut all = whys.map(|(what, why)| format!("no {what} here: {why}"));
        all.find(|text| self.told.insert(text.clone()))
    }

    /// For another app.
    pub fn clear(&mut self) {
        self.places.clear();
        self.bodies.clear();
        self.fits.clear();
        self.renderer.clear_figures();
        self.number = next_number();
        self.kept = Kept::default();
        self.library = Library::default();
        self.around = None;
        self.wind = None;
        self.falls = None;
        self.eyes.clear();
        self.missing.clear();
        self.asked.clear();
        if let Some(old) = self.land.take() {
            old.stream.clear(&mut self.renderer);
        }
        if let Some(flat) = &mut self.flat {
            flat.keep(self.renderer.gl(), |_| false);
        }
    }

    /// Which way into the world a place on the screen is, given in shares of the screen. `to` is a
    /// camera that is held already, also where its part ends.
    pub fn along(&self, [x, y]: [f64; 2], to: Option<Id>) -> Option<Along> {
        let eye = match to {
            Some(id) => self.eyes.iter().find(|e| e.node == Some(id)),
            None => self.eyes.iter().rev().find(|e| e.within([x, y])),
        }?;
        let [left, top, wide, high] = eye.part;
        let at = [(x - left) / wide, (y - top) / high];
        let near = Vec3::new(at[0] as f32 * 2.0 - 1.0, 1.0 - at[1] as f32 * 2.0, -1.0);
        let along = eye.view.inverse().project_point3(near).as_dvec3();
        Some((
            eye.node?,
            eye.frame.at,
            along.normalize_or_zero().to_array(),
            at,
        ))
    }

    /// A place in the world as the last picture saw it: where on the screen, in shares of it, which
    /// only counts for what is ahead, and then how far to the right, up and ahead of the eye.
    pub fn sees(&self, place: [f64; 3]) -> Option<[f64; 5]> {
        let eye = self.eyes.first()?;
        let to = DVec3::from(place) - eye.at();
        let side = |i: usize| to.dot(DVec3::from(eye.frame.turn.map(|row| row[i])));
        let at = eye.view.project_point3(to.as_vec3()).as_dvec3();
        let [left, top, wide, high] = eye.part;
        let (x, y) = (
            left + (at.x + 1.0) / 2.0 * wide,
            top + (1.0 - at.y) / 2.0 * high,
        );
        Some([x, y, side(0), side(1), -side(2)])
    }

    /// Where the camera is, once something has been drawn.
    pub fn eye(&self, look: Look) -> Option<Frame> {
        if let Some(eye) = self.eyes.first().filter(|e| e.node.is_some()) {
            return Some(eye.frame);
        }
        let (middle, reach) = self.around?;
        Some(Frame {
            at: (middle + look.from() * reach * f64::from(look.far)).to_array(),
            ..self.around_all(look)
        })
    }

    /// Which way someone looks who goes around everything.
    fn around_all(&self, look: Look) -> Frame {
        let to = look.from();
        let right = DVec3::new(f64::from(look.yaw).cos(), 0.0, -f64::from(look.yaw).sin());
        let up = to.cross(right);
        Frame {
            at: [0.0; 3],
            turn: std::array::from_fn(|i| [right[i], up[i], to[i]]),
            scale: 1.0,
        }
    }

    /// Whether anything moves by itself, so that the next picture is another one.
    pub fn draw(
        &mut self,
        app: &App,
        size: (i32, i32),
        look: Look,
        between: f64,
        seconds: f32,
    ) -> bool {
        self.draw_units = 0.;
        let views = match self.gaze {
            Some(gaze) => gaze.view(app).into_iter().collect(),
            None => app.views(between),
        };
        let start = lohko_terrain::now_ms();
        let near = (!views.is_empty()).then(|| {
            let eye = |v: &View| {
                let far = v.sharp[0].max(v.sharp[1]) * zoom(v.fov as f32);
                (v.frame.at.into(), far)
            };
            let time = if self.whole {
                f64::INFINITY
            } else if self.draw_limit.is_some() {
                self.making.unwrap_or(MAKING).min(MAKING)
            } else {
                MAKING
            };
            Near {
                eyes: views.iter().map(eye).collect(),
                until: start + time,
            }
        });
        let mut far = Vec::new();
        let to = near.is_some().then_some(&mut far);
        let (mut things, more) = time(Part::Models, || {
            app.things_for(between, seconds, near.as_ref(), to)
        });
        if self.draw_limit.is_some()
            && let Some(ms) = &mut self.making
        {
            *ms = (*ms - (lohko_terrain::now_ms() - start)).max(0.);
        }
        // Keep walls, the ground, and anything near any eye. Only omit
        // isolated model pieces smaller than two pixels in every view.
        if self.ease <= 0.5 && !views.is_empty() {
            things.retain(|thing| {
                if thing.detail.is_some() || !thing.bones.is_empty() {
                    return true;
                }
                let pose = thing.pose;
                let scale = [pose.x_axis, pose.y_axis, pose.z_axis]
                    .map(|a| a.truncate().length())
                    .into_iter()
                    .fold(0., f64::max);
                let radius = f64::from(thing.made.model.pieces[thing.piece].reach) * scale;
                views.iter().any(|v| {
                    let distance = pose.w_axis.truncate().distance(DVec3::from(v.frame.at));
                    distance < 20. || radius * f64::from(size.1) * zoom(v.fov as f32) >= distance
                })
            });
        }
        let is_empty = things.is_empty() && far.is_empty();
        // Only needed without a view, and not known for good while some are still to come.
        let (middle, reach) = match self.around {
            Some(known) => known,
            None if views.is_empty() => around(&things),
            None => (DVec3::ZERO, 1.0),
        };
        if views.is_empty() && !more {
            self.around = Some((middle, reach));
        }
        let bent: Vec<Thing> = things.extract_if(.., |t| !t.bones.is_empty()).collect();
        if is_empty {
            self.around = None;
        }
        let mut sky = app.sky(between);
        if self.gaze.is_some_and(|gaze| gaze.lit) {
            // Lamps would be too much on top of it.
            sky = Sky::default();
            sky.lights.iter_mut().for_each(|l| l.shadows = true);
        }
        let has_land = app.world().first_land().is_some();
        if is_empty && !app.has_sky() && !has_land {
            // Nothing but the 2D tree is there, and it has the colours of the style.
            let dark = app.package().style.colour("dark").unwrap_or_default();
            sky.colour = Vec3::from(dark.map(|c| f32::from(c) / 255.0));
        }
        let colour = sky.colour;
        let aspect = |[_, _, wide, high]: [f64; 4]| {
            (f64::from(size.0) * wide / (f64::from(size.1.max(1)) * high)) as f32
        };
        self.eyes = if views.is_empty() {
            let frame = Frame {
                at: (middle + look.from() * reach * f64::from(look.far)).to_array(),
                ..self.around_all(look)
            };
            let away = reach * f64::from(look.far);
            let near = (away * 0.02).clamp(1e-3, 1.0) as f32;
            let part = [0.0, 0.0, 1.0, 1.0];
            let lens = [0.6, aspect(part), near, (away + reach * 50.0) as f32];
            vec![Eye {
                node: None,
                view: sight(&frame, lens),
                zoom: zoom(lens[0]),
                sharp: SHARPNESS,
                filter: Filter::default(),
                without: None,
                cut: None,
                person: None,
                frame,
                part,
            }]
        } else {
            let eye = |mut view: View| {
                if self.route_yaw != 0. {
                    let rotation = DMat3::from_rotation_y(self.route_yaw);
                    let turn = DMat3::from_cols_array_2d(&view.frame.turn);
                    view.frame.turn = (turn * rotation.transpose()).to_cols_array_2d();
                }
                let lens = [view.fov, view.near, view.far].map(|v| v as f32);
                let lens = [lens[0], aspect(view.part), lens[1], lens[2]];
                Eye {
                    node: Some(view.node),
                    view: sight(&view.frame, lens),
                    zoom: zoom(lens[0]),
                    sharp: view.sharp,
                    filter: view.filter,
                    without: view.without,
                    cut: view.cut,
                    person: view.person,
                    frame: view.frame,
                    part: view.part,
                }
            };
            views.into_iter().map(eye).collect()
        };
        let waits = self.grow(app, f64::from(size.1));
        let shift = self.land.as_ref().map_or(DVec3::ZERO, |l| l.shift);
        let here = self.eyes[0].at();
        let weather = app.weather(between);
        self.renderer.land = has_land;
        self.renderer.ease = self.ease as f32;
        self.renderer.effects = self.effects.eased(self.ease);
        self.renderer.wind = weather.as_ref().map(|w| w.wind.as_vec3());
        let sun = sky.air.as_ref().map_or(1.0, |air| air.sun.y);
        if seconds != 0.0
            && let Some(land) = &mut self.land
        {
            land.tracks.update(
                app,
                (land.node, shift),
                &self.eyes,
                things.iter().chain(&bent),
                between,
            );
        }
        let scene = life::Scene {
            no_insects: self.no_insects,
            weather,
            sun,
            between,
            ease: self.ease as f32,
            seconds,
        };
        let flash = weather.and_then(|w| w.flash(here));
        if let Some(flash) = flash {
            let light = Vec3::new(0.80, 0.86, 1.0) * flash.power;
            sky.above += light * 0.30;
            sky.below += light * 0.15;
        }
        sky.lamps.iter_mut().for_each(|lamp| lamp.at += shift);
        let alive = sky.air.as_ref();
        let alive = alive
            .is_some_and(|air| air.clouds.is_some() || air.rain.is_some() || air.aurora() > 0.0);
        if let Some(rain) = sky.air.as_mut().and_then(|a| a.rain.as_mut()) {
            if let Some(last) = self.falls {
                fall(rain, last);
            }
            self.falls = Some(*rain);
        } else {
            self.falls = None;
        }
        if let Some(clouds) = sky.air.as_mut().and_then(|a| a.clouds.as_mut()) {
            // The wind may change, and clouds go on from where they are.
            if let Some((when, drift)) = self.wind {
                clouds.drift = drift + clouds.wind * (clouds.seconds - when);
            }
            self.wind = Some((clouds.seconds, clouds.drift));
            clouds.at += shift;
            clouds.flash = flash.map(|f| Flash {
                at: f.at + shift,
                ..f
            });
        }
        let television = self.television(app, &mut things, between);
        self.renderer.set_seconds(seconds);
        if self.no_shadows {
            sky.lights
                .iter_mut()
                .for_each(|light| light.shadows = false);
        }
        self.renderer.set_sky(sky);
        self.renderer.grow_clouds(self.whole);
        if self.eyes.len() > 1 || self.eyes[0].part != [0.0, 0.0, 1.0, 1.0] {
            self.renderer.clear(colour.to_array());
        }
        let model_height = (f64::from(size.1) * self.ease).round() as i32;
        let mut late = more;
        // Only what may be finer differs from eye to eye.
        let sides = 0..things.len();
        let sides: Vec<usize> = sides.filter(|i| things[*i].differs()).collect();
        // The finest that any eye sees.
        for i in &sides {
            let thing = &mut things[*i];
            let forms = self.eyes.iter().map(|eye| eye.form(thing, model_height));
            thing.shade = forms.min().unwrap_or(0);
        }
        let mut room = Room::new(if self.whole { usize::MAX } else { CORNERS });
        for i in &sides {
            let thing = &mut things[*i];
            thing.shade = room.form(&self.places, thing, thing.shade);
        }
        let mut around: Option<DVec3> = None;
        let mut loose: Vec<Loose> = Vec::new();
        let own: Vec<(Id, i64)> = {
            let world = app.world();
            let whose = |id: Id| match world.tree.get(id, "node.for") {
                Some(Value::Int(person)) => Some((id, *person)),
                _ => None,
            };
            world.tree.ids().filter_map(whose).collect()
        };
        // What not all eyes see can't stay with the rest.
        let without = self.eyes.iter().filter_map(|e| e.without);
        let apart = below(app, own.iter().map(|(id, _)| *id).chain(without));
        let rest = self.keep(&far, &apart, shift);
        let first: usize = rest.iter().map(Rest::count).sum();
        let outlines = if self.gaze.is_none() {
            app.outlines()
        } else {
            Vec::new()
        };
        for at in 0..self.eyes.len() {
            late |= time(Part::Models, || {
                self.refine(&app.world(), &mut things, &sides, &self.eyes[at], start)
            });
            for i in &sides {
                let form = self.eyes[at].form(&things[*i], model_height);
                things[*i].form = room.form(&self.places, &things[*i], form);
            }
            late |= room.late;
            time(Part::Models, || self.learn(&things));
            let eye = &self.eyes[at];
            // Places are given from near the eye, as they are too coarse from far away.
            let from = match eye.node {
                Some(_) => eye.at().round(),
                None => middle,
            };
            let same = around.filter(|a| a.distance(from) < TOGETHER);
            let from = same.unwrap_or(from);
            let view = eye.view * Mat4::from_translation((from - eye.at()).as_vec3());
            if same.is_some() {
                for i in &sides {
                    let thing = &things[*i];
                    loose[first + *i].model = self.places[&thing.key()];
                }
            } else {
                loose.clear();
                for one in &rest {
                    loose_far(one.pose, one.plain, from, &mut loose);
                }
                self.loose(&things, from, &mut loose);
                self.renderer.set_loose(&loose, from + shift, Some(view));
                around = Some(from);
            }
            // What is for one person is not for the others at this screen.
            let others = own
                .iter()
                .filter(|(_, p)| eye.person.is_some_and(|e| e != *p));
            let hidden = below(app, others.map(|(id, _)| *id).chain(eye.without));
            let bodies = Self::posed(&mut self.bodies, &mut self.renderer, &bent, from, &hidden);
            self.renderer.set_figures(bodies, from + shift);
            if hidden.is_empty() {
                if same.is_some() {
                    self.renderer.see_loose(&loose, Some(view));
                }
            } else {
                let own = rest.iter().map(|one| (one.of, one.count()));
                let own = own.chain(things.iter().map(|t| (t.of, 1)));
                let (mut first, mut old) = (0, Vec::new());
                for (of, count) in own {
                    if hidden.contains(&of) {
                        for (i, one) in loose.iter_mut().enumerate().skip(first).take(count) {
                            // There is no such model, so nothing is drawn.
                            old.push((i, std::mem::replace(&mut one.model, usize::MAX)));
                        }
                    }
                    first += count;
                }
                self.renderer.see_loose(&loose, Some(view));
                old.into_iter()
                    .for_each(|(i, model)| loose[i].model = model);
            }
            let [left, top, wide, high] = eye.part;
            let (w, h) = (f64::from(size.0), f64::from(size.1));
            let x = [left, left + wide].map(|v| (v * w).round() as i32);
            let y = [top + high, top].map(|v| ((1.0 - v) * h).round() as i32);
            let part = [x[0], y[0], x[1] - x[0], y[1] - y[0]];
            let mut pass = pass(eye.view, eye.at() + shift);
            if let Some(chunks) = &mut pass.chunks {
                chunks.cut = eye.cut.map(|c| Cut {
                    feet: c.feet + shift,
                    ..c
                });
            }
            if let (Some(land), Some(chunks)) = (&self.land, &mut pass.chunks) {
                chunks.keys = &land.stream.drawn;
                chunks.borders = &land.stream.borders;
                chunks.size = WORLD_METRES;
                (chunks.haze, chunks.plants, chunks.walls) = (true, true, true);
            }
            scene.gather(
                app,
                self.land.as_ref(),
                eye.at(),
                &hidden,
                &mut self.renderer.groups,
            );
            late |= !self.renderer.groups.all.is_empty() || !self.renderer.groups.soles.is_empty();
            self.renderer.wires.clear();
            if eye.node.is_some() {
                let wires = &mut self.renderer.wires;
                outlines
                    .iter()
                    .for_each(|o| o.draw(eye.person, eye.at(), self.sharp, wires));
            }
            self.renderer.draw_filtered(&pass, part, &eye.filter);
        }
        let moves = |t: &Thing| t.power > 0.0 && t.made.model.pieces[t.piece].moves();
        waits
            || television
            || late
            || alive
            || (has_land && self.effects.wind && seconds != 0.0)
            || self.renderer.has_waves()
            || things.iter().any(moves)
    }

    /// Makes the land that the first eye sees. Whether some of it is still to come.
    fn grow(&mut self, app: &App, high: f64) -> bool {
        let world = app.world();
        let node = world.first_land();
        let fresh = node.and_then(|id| world.land(id, |lay, _| lay.is_fresh()));
        let other = self.land.as_ref().is_some_and(|l| Some(l.node) != node);
        if (other || fresh == Some(true))
            && let Some(old) = self.land.take()
        {
            old.stream.clear(&mut self.renderer);
        }
        let (Some(node), Some(eye)) = (node, self.eyes.first()) else {
            return false;
        };
        #[cfg(target_arch = "wasm32")]
        if self.land.is_none() {
            self.chunks.reset();
        }
        let ground = self.land.get_or_insert_with(|| Ground {
            node,
            stream: Stream::new(WORLD_METRES),
            tracks: Default::default(),
            places: Default::default(),
            shift: DVec3::ZERO,
            last: f64::INFINITY,
            rests: 0.0,
            opens: true,
        });
        let plants = self
            .plants
            .get_or_insert_with(|| Plants::new(&Forms::default()));
        let start = lohko_terrain::now_ms();
        let budget = if self.whole {
            f64::INFINITY
        } else {
            let least = if ground.opens { OPENING } else { BUDGET[0] };
            let share = ((start - ground.last) / 4.0).clamp(least, BUDGET[1]);
            self.making.unwrap_or(share)
        };
        ground.last = start;
        // When something out of sight was begun.
        let (rests, began) = (ground.rests, Cell::new(None));
        let all_seen = Cell::new(false);
        let late = |seen: bool| {
            let now = lohko_terrain::now_ms();
            // Those in sight come first, so the last that was asked for tells.
            all_seen.set(!seen);
            if seen {
                return now - start >= budget;
            }
            // Only one of them for each picture.
            let half = budget.min(BUDGET[0]) / 2.0;
            let waits = now < rests || now - start >= half || began.get().is_some();
            if !waits {
                began.set(Some(now));
            }
            waits
        };
        let hidden = |seen: bool| !seen;
        let late: Option<&dyn Fn(bool) -> bool> = match (self.whole, self.in_sight) {
            (false, _) => Some(&late),
            (true, true) => Some(&hidden),
            (true, false) => None,
        };
        let detail = DETAIL * (high / SHARP).clamp(0.25, 1.0) * self.ease;
        let cones: Vec<_> = self.eyes.iter().map(|e| (e.at(), e.cone())).collect();
        let at = DVec3::from(world.frame(node).at);
        ground.stream.draw_limit = self.draw_limit;
        time(Part::Land, || {
            world.land(node, |lay, dug| {
                lay.land.hard_trees = self.hard_trees;
                ground.shift = lay.origin() - at;
                for [low, high] in lay.news() {
                    ground.tracks.changed(low, high);
                    ground.stream.again(low, high);
                }
                #[cfg(target_arch = "wasm32")]
                self.chunks.begin(lay);
                let source = &mut Changed {
                    land: &mut lay.land,
                    changes: dug,
                };
                let eye = eye.at() + ground.shift;
                let shift = ground.shift;
                let sight = |middle: DVec3, reach: f64| {
                    cones.iter().any(|(at, (way, wide))| {
                        let to = middle - shift - *at;
                        let far = to.length();
                        far <= reach || {
                            let beside = way.angle_between(to) - (reach / far).asin();
                            beside <= wide + BESIDE
                        }
                    })
                };
                let sink = &mut Upload(&mut self.renderer, &mut ground.places);
                #[cfg(target_arch = "wasm32")]
                if self.chunks.enabled && !self.whole {
                    let source = &mut crate::chunks::Background {
                        local: source,
                        queue: &mut self.chunks,
                    };
                    ground
                        .stream
                        .update(source, eye, detail, Some(&sight), late, sink);
                    return;
                }
                ground
                    .stream
                    .update(source, eye, detail, Some(&sight), late, sink);
            })
        });
        self.draw_units = ground.stream.draw_units;
        if all_seen.get() || ground.stream.stats.pending == 0 {
            ground.opens = false;
        }
        if let Some(began) = began.get() {
            let now = lohko_terrain::now_ms();
            ground.rests = now + (now - began) * (1.0 / HIDDEN - 1.0);
        }
        // What the land has left of it.
        let left = match self.making {
            Some(all) if !self.whole && self.draw_limit.is_some() => {
                (all - (lohko_terrain::now_ms() - start)).max(0.)
            }
            Some(all) if !self.whole => (all - (lohko_terrain::now_ms() - start)).max(1.0),
            _ => budget,
        };
        if left > 0.
            && let Some(library) = time(Part::Models, || plants.work(left))
        {
            self.renderer.set_models(library);
        }
        ground.stream.stats.pending > 0 || plants.missing() > 0
    }

    /// How many pieces of the land are still to be made for what was drawn last.
    pub fn pending(&self) -> usize {
        let land = self.land.as_ref();
        land.map_or(0, |land| land.stream.stats.pending)
    }

    /// The 2D tree over the picture, with `sharp` pixels in a point. Whether anything in it moves by
    /// itself.
    pub fn draw_over(
        &mut self,
        app: &App,
        screen: &mut Screen,
        size: (i32, i32),
        sharp: f32,
        seconds: f32,
    ) -> bool {
        let points = [size.0 as f32 / sharp, size.1 as f32 / sharp];
        let around = self.around;
        let eyes = &self.eyes;
        let at = |id: Id| {
            let at = app.place(id).at.into();
            let mut all = eyes.iter().enumerate();
            let [x, y] = all.find_map(|(i, eye)| {
                // Another view may be drawn over it.
                let seen = eye.sees(at)?;
                let over = eyes[i + 1..].iter().any(|e| e.within(seen));
                (!over).then_some(seen)
            })?;
            Some([x as f32 * points[0], y as f32 * points[1]])
        };
        screen.lay(
            app,
            points,
            sharp,
            around.is_some() || self.land.is_some(),
            &at,
        );
        let drawn = screen.drawn(sharp);
        if self.flat.is_none() {
            self.flat = Flat::new(self.renderer.gl()).ok();
        }
        let Some(flat) = &mut self.flat else {
            return false;
        };
        let gl = self.renderer.gl();
        let letters = if flat.has(LETTERS) {
            drawn.letters
        } else {
            Some(screen.all_letters())
        };
        if let Some(delta) = letters {
            let epaint::ImageData::Color(image) = &delta.image;
            let pixels = Pixels {
                size: image.size,
                rows: image.as_raw(),
                at: delta.pos,
            };
            flat.set(gl, LETTERS, &pixels);
        }
        let pictures = &app.package().style.pictures;
        self.missing.clear();
        let mut layers = Vec::new();
        for part in &drawn.meshes {
            let mesh = match &part.primitive {
                epaint::Primitive::Mesh(mesh) => mesh,
                epaint::Primitive::Callback(own) => {
                    if let Some(panel) = own.callback.downcast_ref::<Panel>() {
                        let clip = pixels_of(part.clip_rect, size, sharp);
                        layers.push(Layer::Panel(*panel, clip));
                    }
                    continue;
                }
            };
            let picture = match mesh.texture_id {
                epaint::TextureId::User(number) => number,
                epaint::TextureId::Managed(_) => LETTERS,
            };
            if !flat.has(picture)
                && let Some((name, own)) = pictures.iter().find(|(_, p)| p.number as u64 == picture)
            {
                let Some(rows) = own.rows.get() else {
                    self.missing.insert(name.clone());
                    continue;
                };
                // Alpha is worked in, as in all that is drawn here.
                let worked = rows.as_chunks::<4>().0.iter().flat_map(|p| {
                    let by = |c: u8| (u32::from(c) * u32::from(p[3]) / 255) as u8;
                    [by(p[0]), by(p[1]), by(p[2]), p[3]]
                });
                let rows: Vec<u8> = worked.collect();
                let pixels = Pixels {
                    size: own.size.map(|n| n as usize),
                    rows: &rows,
                    at: None,
                };
                flat.set(gl, picture, &pixels);
            }
            layers.push(Layer::Sheet(Sheet {
                picture,
                clip: pixels_of(part.clip_rect, size, sharp),
                corners: bytemuck::cast_slice::<epaint::Vertex, Corner>(&mesh.vertices),
                indices: &mesh.indices,
            }));
        }
        flat.draw(gl, &layers, size, sharp);
        self.renderer.show_still(false);
        let mut moves = false;
        for view in drawn.views {
            let world = app.world();
            let Ok(made) = world.models.get(&view.look) else {
                continue;
            };
            let mut things = alone(&made, view.power, seconds);
            moves |= view.power > 0.0 && made.model.pieces.iter().any(|p| p.moves());
            drop(world);
            let look = Look {
                yaw: 0.6,
                pitch: 0.4,
                far: 1.0,
            };
            // Whoever has a model that moves has it in the same frame all the time.
            let fits = || fit(&things, look);
            let (middle, half) = *self.fits.entry(made.number).or_insert_with(fits);
            let bent: Vec<Thing> = things.extract_if(.., |t| !t.bones.is_empty()).collect();
            let none = BTreeSet::new();
            let bodies = Self::posed(&mut self.bodies, &mut self.renderer, &bent, middle, &none);
            self.renderer.set_figures(bodies, middle);
            self.learn(&things);
            let mut loose = Vec::new();
            self.loose(&things, middle, &mut loose);
            self.renderer.set_loose(&loose, middle, None);
            let [r, g, b] = view.back.map(|c| f32::from(c) / 255.0);
            let mut sky = Sky {
                colour: Vec3::new(r, g, b),
                // Brighter than a day, as they are small and before something dark.
                above: Vec3::splat(0.85),
                below: Vec3::splat(0.55),
                ..Sky::default()
            };
            for light in &mut sky.lights {
                (light.shadows, light.colour) = (false, Vec3::splat(0.75));
            }
            self.renderer.set_sky(sky);
            let to = look.from();
            let aspect = view.rect.width() / view.rect.height().max(1.0);
            let high = half.y.max(half.x / f64::from(aspect)) * 1.06;
            // From far away, or an end that is nearer would look larger and go over the edge.
            let away = high.max(half.z) * 20.0;
            let (near, far) = ((away - half.z * 1.2) as f32, (away + half.z * 4.0) as f32);
            let fov = 2.0 * (high / away).atan() as f32;
            let matrix = Mat4::perspective_rh_gl(fov, aspect, near.max(far * 0.01), far)
                * Mat4::look_to_rh(Vec3::ZERO, -to.as_vec3(), Vec3::Y);
            // The renderer counts from the foot of the screen.
            let up = |[x, y, w, h]: [i32; 4]| [x, size.1 - y - h, w, h];
            let whole = {
                let min = (view.rect.min.to_vec2() * sharp).round();
                let by = (view.rect.size() * sharp).round();
                [min.x as i32, min.y as i32, by.x as i32, by.y as i32]
            };
            let clip = pixels_of(view.clip.intersect(view.rect), size, sharp);
            if clip[2] > 0 && clip[3] > 0 {
                let pass = pass(matrix, middle + to * away);
                self.renderer.draw_within(&pass, up(whole), up(clip));
            }
        }
        moves
    }

    /// Sides of blocks get their details where the eye is near, and are flat far away. What takes
    /// too long comes with a later picture, and then this gives true.
    fn refine(
        &self,
        world: &World,
        things: &mut [Thing],
        sides: &[usize],
        eye: &Eye,
        start: f64,
    ) -> bool {
        let ([fine, voxels], zoom, eye) = (eye.sharp, eye.zoom, eye.at());
        let mut late = false;
        let mut found: Quickly<(usize, u8), Option<Rc<Made>>> = Quickly::default();
        let full = self.library.vertices.len() > MOST_VERTICES;
        // All flat sides of a size throw the same shadow, whatever they are made of.
        let mut flat: BTreeMap<_, Option<Rc<Made>>> = BTreeMap::new();
        for i in sides {
            let thing = &mut things[*i];
            let Some(detail) = &thing.detail else {
                continue;
            };
            let casts = flat.entry(detail.casts());
            let casts = casts.or_insert_with(|| world.models.cube(detail, Finest::Block));
            thing.casts.clone_from(casts);
            let away = thing.pose.w_axis.truncate().distance(eye) / zoom;
            let mut finest = match away {
                _ if away >= fine.max(voxels) => Finest::Block,
                // One sees nothing of it, but it still throws a shadow.
                _ if !looks_at(thing, detail, eye) => Finest::Block,
                _ if away < fine => Finest::Unit,
                _ => Finest::Voxel,
            };
            let key = |finest| (Rc::as_ptr(detail) as usize, finest as u8);
            if let Some(made) = found.get(&key(finest)) {
                thing.made = made.clone().unwrap_or_else(|| thing.made.clone());
                continue;
            }
            let wanted = key(finest);
            if finest == Finest::Unit && !world.models.has_cube(detail, finest) {
                let slow = !self.whole && lohko_terrain::now_ms() - start > MAKING;
                late |= slow && !full;
                if slow || full {
                    finest = Finest::Voxel;
                }
            }
            let made = world.models.cube(detail, finest);
            found.insert(wanted, made.clone());
            if let Some(made) = made {
                thing.made = made;
            }
        }
        late
    }

    /// Things that bend, as the renderer wants them, from a place. Of the hidden ones only the
    /// shadows are there.
    fn posed(
        known: &mut Quickly<(usize, usize), usize>,
        renderer: &mut Renderer,
        things: &[Thing],
        from: DVec3,
        hidden: &BTreeSet<Id>,
    ) -> Vec<Posed> {
        let shift = DMat4::from_translation(-from);
        let one = |thing: &Thing| {
            let key = (thing.made.number, thing.piece);
            let mesh = match known.get(&key) {
                Some(mesh) => *mesh,
                None => {
                    let skin = thing.made.model.pieces[thing.piece].skin.as_ref()?;
                    let mesh = renderer.add_figure(&Bending {
                        vertices: &skin.vertices,
                        indices: &skin.indices,
                        holds: &skin.holds,
                    });
                    let mesh = mesh.ok()?;
                    known.insert(key, mesh);
                    mesh
                }
            };
            Some(Posed {
                mesh,
                bones: thing.bones.iter().map(|b| (shift * *b).as_mat4()).collect(),
                dark: 1.0 - thing.power,
                seen: !hidden.contains(&thing.of),
            })
        };
        things.iter().filter_map(one).collect()
    }

    /// Pieces that were not seen before go to the graphics card.
    fn learn(&mut self, things: &[Thing]) {
        let known = self.places.len();
        let casts = things.iter().map(Thing::casting);
        let all = things.iter().map(|t| (&t.made, t.piece, t.form));
        let all = all.chain(casts);
        self.learn_all(all, known);
    }

    /// The same of flat sides, which then know where they are.
    fn learn_far<'a>(&mut self, all: impl Iterator<Item = &'a Plain>) {
        let known = self.places.len();
        let new = all.filter(|p| p.known.get().0 != self.number);
        let new: Vec<&Plain> = new.collect();
        let all = new
            .iter()
            .flat_map(|p| [&p.made, &p.casts].map(|made| (made, p.piece, 0)));
        self.learn_all(all, known);
        for plain in new {
            let place = |made: &Made| self.places[&(made.number, plain.piece, 0)];
            let places = [place(&plain.made), place(&plain.casts)];
            plain.known.set((self.number, places));
        }
    }

    fn learn_all<'a>(
        &mut self,
        all: impl Iterator<Item = (&'a Rc<Made>, usize, usize)>,
        known: usize,
    ) {
        // Many of the same come one after another.
        let mut last = None;
        for (made, piece, form) in all {
            let key = (made.number, piece, form);
            if last.replace(key) == Some(key) {
                continue;
            }
            let piece = &made.model.pieces[piece];
            let vertices = match form {
                0 => &piece.vertices,
                _ => &piece.far[form - 1].vertices,
            };
            self.places.entry(key).or_insert_with(|| {
                let library = &mut self.library;
                let (first, count) = (library.vertices.len(), vertices.len());
                // What is clear comes last, as the renderer wants it.
                let sides = vertices.as_chunks::<3>().0;
                for clear in [false, true] {
                    let own = sides.iter().filter(|s| (s[0].normal[3] != 0) == clear);
                    library.vertices.extend(own.flatten());
                }
                let first_index = library.indices.len() as u32;
                library.indices.extend(first as u32..(first + count) as u32);
                library.ranges.push((first_index, count as u32));
                library.ranges.len() - 1
            });
        }
        if self.places.len() == known {
            return;
        }
        // The renderer may still have those of another app.
        if known == 0 {
            self.renderer.set_things(self.library.clone());
        } else {
            self.renderer.grow_things(&self.library);
        }
    }

    fn loose(&self, things: &[Thing], middle: DVec3, all: &mut Vec<Loose>) {
        let loose = things.iter().map(|thing| {
            let (casts, piece, form) = thing.casting();
            let from = DMat4::from_translation(-middle) * thing.pose;
            let (size, turn, at) = from.as_mat4().to_scale_rotation_translation();
            Loose {
                model: self.places[&thing.key()],
                casts: self.places[&(casts.number, piece, form)],
                middle: at.to_array(),
                turn: turn.to_array(),
                size: size.to_array(),
                dark: 1.0 - thing.power,
                own: thing.own,
                block: thing.detail.is_some(),
                bend: thing.bend,
            }
        });
        all.extend(loose);
    }

    /// Sees to it that the renderer has most flat sides, and shows those that are to be drawn. Gives
    /// the rest, to be drawn piece by piece.
    fn keep<'a>(&mut self, far: &'a [Far], apart: &BTreeSet<Id>, shift: DVec3) -> Vec<Rest<'a>> {
        let eye = self.eyes[0].at() + shift;
        let wants = self.kept.look(far, apart, eye);
        let (batches, own) = match wants {
            Wants::Nothing => (0, Vec::new()),
            Wants::More => self.kept.take_more(far, apart),
            Wants::All => (0, self.kept.take(far, apart, eye)),
        };
        if wants != Wants::Nothing {
            self.learn_far(own.iter().flat_map(|(_, plain)| plain.iter()));
            let around = self.kept.around;
            let (mut loose, mut ends) = (Vec::new(), Vec::new());
            for (pose, plain) in own {
                loose_far(pose, plain, around - shift, &mut loose);
                ends.push(loose.len());
            }
            if wants == Wants::All {
                self.renderer.set_still(&loose, &ends, around);
            } else {
                self.renderer.add_still(&loose, &ends, batches);
            }
        }
        let (turned, rest) = self.kept.show(far);
        for (group, shows) in turned {
            self.renderer.show_group(group, shows);
        }
        self.renderer.show_still(self.kept.any());
        self.learn_far(rest.iter().flat_map(|r| r.plain.iter()));
        rest
    }
}

/// Nodes and all below them.
fn below(app: &App, ids: impl Iterator<Item = Id>) -> BTreeSet<Id> {
    let world = app.world();
    let (mut all, mut next) = (BTreeSet::new(), ids.collect::<Vec<_>>());
    while let Some(id) = next.pop() {
        next.extend(world.tree.down(id));
        all.insert(id);
    }
    all
}

/// Another one each time, and never 0.
fn next_number() -> u64 {
    static LAST: AtomicU64 = AtomicU64::new(0);
    LAST.fetch_add(1, Ordering::Relaxed) + 1
}

fn zoom(fov: f32) -> f64 {
    30f64.to_radians().tan() / f64::from(fov / 2.0).tan()
}

/// Is an eye in front of a side of a block?
fn looks_at(thing: &Thing, detail: &Detail, eye: DVec3) -> bool {
    let eye = thing.pose.inverse().transform_point3(eye).to_array();
    let (axis, up) = (thing.piece / 2, thing.piece % 2 == 1);
    let wide = f64::from(1u32 << detail.level);
    if let (SLANTED, Some(way)) = (thing.piece, detail.slant) {
        let far = (0..3).map(|a| f64::from(way[a]) * (eye[a] - [0.0, wide / 2.0, 0.0][a]));
        return far.sum::<f64>() > 0.0;
    }
    if detail.pillar.is_some() && axis != 1 {
        // Each is a quarter of what is round.
        return true;
    }
    if !thing.bend.is_none() {
        // Each half of it looks another way, and which halves it has depends on its details.
        let corners = std::array::from_fn(|i| thing.bend.corner(i));
        let from = [-(1i32 << detail.level) / 2, 0, -(1i32 << detail.level) / 2];
        let corners = bends::corners((detail.level, from), &corners);
        let ring = bends::ring(thing.piece).map(|i| corners[i]);
        return (0..4).any(|i| {
            let [a, b, c] = [0, 1, 2].map(|k| ring[(i + k) % 4]);
            (b - a).cross(c - a).dot(DVec3::from(eye) - a) > 0.0
        });
    }
    // Blocks stand on their place, with it in the middle.
    let low = if axis == 1 { 0.0 } else { -wide / 2.0 };
    if up {
        eye[axis] > low + wide
    } else {
        eye[axis] < low
    }
}

/// The number of the picture with all letters. Those of apps count from 0.
const LETTERS: u64 = u64::MAX;

/// From around an eye to its part of the screen. `lens` is how much it sees from top to bottom, how
/// wide its part is for its height, and from where to where it sees.
fn sight(frame: &Frame, [fov, aspect, near, far]: [f32; 4]) -> Mat4 {
    let turn = DMat3::from_cols_array_2d(&frame.turn).transpose();
    let [up, back] = [turn.y_axis, turn.z_axis].map(|v| v.normalize_or_zero().as_vec3());
    Mat4::perspective_rh_gl(fov, aspect, near, far) * Mat4::look_to_rh(Vec3::ZERO, -back, up)
}

fn pass(view: Mat4, eye: DVec3) -> Pass<'static> {
    Pass {
        view_projection: view,
        chunks: Some(Chunks {
            keys: &[],
            size: 1.0,
            borders: &[],
            eye,
            haze: false,
            tint_lod: false,
            edges: false,
            smooth: 1.0,
            plants: false,
            walls: false,
            cut: None,
        }),
    }
}

/// Left, top, width and height, within the screen.
fn pixels_of(rect: epaint::Rect, (width, height): (i32, i32), sharp: f32) -> [i32; 4] {
    let x = |v: f32| (v * sharp).round().clamp(0.0, width as f32) as i32;
    let y = |v: f32| (v * sharp).round().clamp(0.0, height as f32) as i32;
    let (left, top) = (x(rect.min.x), y(rect.min.y));
    [left, top, x(rect.max.x) - left, y(rect.max.y) - top]
}

/// A model that stands nowhere, with its front to who looks.
fn alone(made: &Rc<Made>, power: f32, seconds: f32) -> Vec<Thing> {
    let mut frames: Vec<Frame> = Vec::new();
    for number in 0..made.model.parts.len() {
        let own = made.rest(number);
        frames.push(match frames.get(made.model.parts[number].up) {
            Some(up) => up.of_inner(&own),
            None => own,
        });
    }
    let pieces = made.model.pieces.iter().enumerate();
    let thing = |(number, piece): (usize, &lohko_models::Piece)| {
        let own = piece.pose(seconds, power)?.as_dmat4();
        let front = DMat4::from_rotation_y(std::f64::consts::PI);
        let of = |part: usize| Some(front * matrix(&frames[part]) * out_of_voxels());
        let skin = piece.skin.as_ref();
        Some(Thing {
            of: Id(0),
            made: made.clone(),
            piece: number,
            form: 0,
            shade: 0,
            pose: of(piece.part)? * own,
            power,
            own: false,
            detail: None,
            casts: None,
            bend: Bend::default(),
            bones: skin.map_or_else(Vec::new, |s| bones(s, DMat4::IDENTITY, of)),
        })
    };
    pieces.filter_map(thing).collect()
}

/// The middle of all things, and how far they reach from there.
fn around(things: &[Thing]) -> (DVec3, f64) {
    let (mut lo, mut hi) = (DVec3::splat(f64::MAX), DVec3::splat(f64::MIN));
    // Pieces that are there many times are measured once.
    let mut boxes = HashMap::new();
    for thing in things {
        let key = (thing.made.number, thing.piece);
        let (low, high) = *boxes.entry(key).or_insert_with(|| {
            let corners = thing.made.model.pieces[thing.piece].corners();
            let corners = corners.map(|v| Vec3::from(v.position));
            let none = (Vec3::splat(f32::MAX), Vec3::splat(f32::MIN));
            corners.fold(none, |(lo, hi), at| (lo.min(at), hi.max(at)))
        });
        for i in (0..8).filter(|_| low.x <= high.x) {
            let pick = |a: usize| if i >> a & 1 == 1 { high[a] } else { low[a] };
            let at = DVec3::from([pick(0), pick(1), pick(2)].map(f64::from));
            let at = thing.pose.transform_point3(at);
            (lo, hi) = (lo.min(at), hi.max(at));
        }
    }
    if lo.x > hi.x {
        return (DVec3::ZERO, 1.0);
    }
    ((lo + hi) / 2.0, ((hi - lo).length() / 2.0).max(0.05))
}

/// The middle of things as someone sees them who looks from there, and how far they go from it to
/// the right, up and towards the eye.
fn fit(things: &[Thing], look: Look) -> (DVec3, DVec3) {
    let to = look.from();
    let right = DVec3::new(f64::from(look.yaw).cos(), 0.0, -f64::from(look.yaw).sin());
    let turned = glam::DMat3::from_cols(right, to.cross(right), to);
    let (mut lo, mut hi) = (DVec3::splat(f64::MAX), DVec3::splat(f64::MIN));
    for thing in things {
        for corner in thing.made.model.pieces[thing.piece].corners() {
            let at = Vec3::from(corner.position).as_dvec3();
            let at = turned.transpose() * thing.pose.transform_point3(at);
            (lo, hi) = (lo.min(at), hi.max(at));
        }
    }
    if lo.x > hi.x {
        return (DVec3::ZERO, DVec3::ONE);
    }
    (
        turned * ((lo + hi) / 2.0),
        ((hi - lo) / 2.0).max(DVec3::splat(0.02)),
    )
}

#[cfg(test)]
mod tests {
    use super::{kept::at_chunk, *};
    use crate::{bends::Bends, files::Files, package::Package};

    #[test]
    fn rain_turns_without_jumping() {
        let first = Rain {
            speed: Vec3::new(8.0, -11.0, 0.0),
            fallen: DVec3::new(8000.0, -11000.0, 0.0),
            seconds: 1000.0,
            amount: 1.0,
            snow: false,
        };
        let after = |last: Rain, seconds, speed| {
            let mut rain = Rain {
                seconds: last.seconds + seconds,
                speed,
                ..first
            };
            fall(&mut rain, last);
            rain
        };
        let turns = Vec3::new(-8.0, -11.0, 4.0);
        assert_eq!(after(first, 0.0, turns), first);
        let soon = after(first, 0.1, turns);
        assert!((0.0..8.0).contains(&soon.speed.x) && (0.0..4.0).contains(&soon.speed.z));
        assert!(soon.fallen.distance(first.fallen) < 1.4);
        let later = after(soon, 0.3, turns);
        assert!(later.speed.x < 0.0);
        let once = after(first, 0.4, turns);
        assert!(later.speed.distance(once.speed) < 1e-5);
        assert!(later.fallen.distance(once.fallen) < 1e-5);
        let calm = Vec3::new(0.0, -1.5, 0.0);
        assert_eq!(after(later, 2.0, calm).speed, calm);
    }

    /// Where a side is: its direction, and its corners in voxels.
    fn sides(app: &App, eyes: Option<&Near>) -> Vec<(usize, [i32; 3], [i32; 3])> {
        let (things, late) = app.things_for(0.0, 0.0, eyes, None);
        assert!(!late);
        let side = |t: &Thing| {
            let ends = [[-16.0, 0.0, -16.0], [16.0, 32.0, 16.0]];
            let ends = ends.map(|e| t.pose.transform_point3(DVec3::from(e)) * VOXELS);
            let [low, high] = ends.map(|e| e.to_array().map(|v| v.round() as i32));
            (t.piece, low, high)
        };
        things.iter().map(side).collect()
    }

    /// A ball, which has three wider forms.
    fn ball(number: usize) -> Thing {
        let materials = lohko_models::Materials::new(BTreeMap::from([(
            "a".to_owned(),
            lohko_models::Material::default(),
        )]));
        let a = materials.find("a").unwrap();
        let mut maker = lohko_models::Maker::new(Rc::new(materials));
        maker.ball(Vec3::ZERO, 32.0, a).unwrap();
        let made = Rc::new(Made {
            number,
            model: maker.build().unwrap(),
            clips: BTreeMap::new(),
            shapes: Default::default(),
        });
        assert_eq!(made.model.pieces[0].far.len(), 3);
        alone(&made, 1.0, 0.0).remove(0)
    }

    #[test]
    fn large_models_come_one_after_another_and_none_is_missing() {
        let things = [ball(0), ball(1), ball(1)];
        let mut places: Quickly<Key, usize> = Quickly::default();
        let mut picture = |wanted: usize, left: usize| {
            let mut room = Room::new(left);
            let forms = [0, 1, 2].map(|i| room.form(&places, &things[i], wanted));
            for (thing, form) in things.iter().zip(forms) {
                places.insert((thing.made.number, 0, form), 0);
            }
            (forms, room.late)
        };
        // The first one comes however large it is, and the others are coarse until it is their turn.
        assert_eq!(picture(1, 10), ([1, 3, 3], true));
        assert_eq!(picture(1, 10), ([1, 1, 1], false));
        // While one is waited for, the form that is most like it is there.
        assert_eq!(picture(0, 10), ([0, 1, 1], true));
        assert_eq!(picture(0, 10), ([0, 0, 0], false));
        assert_eq!(picture(2, usize::MAX), ([2, 2, 2], false));
    }

    /// The form of a thing for an eye so many metres away, which sees so much of the screen's height.
    fn form(far: f64, part: f64, scale: f64) -> usize {
        let mut thing = ball(0);
        thing.pose = DMat4::from_scale(DVec3::splat(scale / VOXELS));
        let frame = Frame {
            at: [0.0, 0.0, far],
            turn: DMat3::IDENTITY.to_cols_array_2d(),
            scale: 1.0,
        };
        let eye = Eye {
            node: None,
            view: Mat4::IDENTITY,
            zoom: 1.0,
            sharp: SHARPNESS,
            filter: Filter::default(),
            without: None,
            cut: None,
            person: None,
            frame,
            part: [0.0, 0.0, 1.0, part],
        };
        eye.form(&thing, 1000)
    }

    #[test]
    fn things_far_away_have_wider_cells() {
        // A pixel is 1.15 mm wide a metre away, and a cell of 2 voxels 62.5 mm. The ball is a metre
        // nearer than its middle.
        assert_eq!(
            [1.0, 28.0, 28.3, 55.0, 55.4].map(|far| form(far, 1.0, 1.0)),
            [0, 0, 1, 1, 2]
        );
        assert_eq!(form(1000.0, 1.0, 1.0), 3);
        // Half as many pixels, or half as large.
        assert_eq!(form(28.0, 0.5, 1.0), 1);
        assert_eq!([14.0, 14.2].map(|far| form(far, 1.0, 0.5)), [0, 1]);
    }

    const A: &str = "[a]\nsize = 32\nmaterial = \"a\"\n";
    const B: &str = "[b]\nsize = 32\nmaterial = \"b\"\n";

    fn world(script: &str) -> App {
        world_of(&format!("{A}{B}"), script)
    }

    /// The same, but `a` is round.
    fn round_world(script: &str) -> App {
        world_of(&format!("{A}round = 0.75\n{B}"), script)
    }

    fn world_of(blocks: &str, script: &str) -> App {
        let texts = [
            (
                "app.toml",
                "api = 1\nid = \"a\"\nname = \"A\"\nversion = \"1\"",
            ),
            (
                "nodes/app.toml",
                "script.file = \"scripts/app.koto\"\ncells.size = 1",
            ),
            (
                "data/materials.toml",
                "a = { colour = \"#808080\" }\nb = { colour = \"#404040\" }",
            ),
            ("data/blocks.toml", blocks),
            ("scripts/app.koto", script),
        ];
        let app = Files {
            texts: texts.map(|(p, t)| (p.to_owned(), t.to_owned())).into(),
            folder: "a".into(),
            bytes: BTreeMap::new(),
        };
        let package = Package::load(app, Vec::new()).unwrap();
        let mut app = App::start(package, 1).unwrap();
        app.step();
        app
    }

    /// Cuts sides in those of single blocks again.
    fn single(all: Vec<(usize, [i32; 3], [i32; 3])>) -> BTreeSet<(usize, [i32; 3])> {
        let mut cells = BTreeSet::new();
        for (piece, low, high) in all {
            for x in (low[0]..high[0]).step_by(32) {
                for y in (low[1]..high[1]).step_by(32) {
                    for z in (low[2]..high[2]).step_by(32) {
                        assert!(cells.insert((piece, [x, y, z])), "a side is there twice");
                    }
                }
            }
        }
        cells
    }

    #[test]
    fn far_sides_are_together_and_cover_the_same() {
        let app = world(
            "export on_start = |me, msg|
  me.fill {box: (12, 3, 12), at: (0, -3, 0)}, 'a'
  me.fill {ball: 3, at: (2, 1, 2)}, 'b'
  me.dig {ball: 2, at: (-3, 0, -3)}",
        );
        let far = Near {
            eyes: vec![(DVec3::new(0.0, 500.0, 0.0), 64.0)],
            until: f64::INFINITY,
        };
        let (all, few) = (sides(&app, None), sides(&app, Some(&far)));
        assert!(few.len() * 2 < all.len(), "{} of {}", few.len(), all.len());
        // And so are those that are ready to be drawn.
        let mut ready = Vec::new();
        let (things, _) = app.things_for(0.0, 0.0, Some(&far), Some(&mut ready));
        assert!(things.is_empty());
        let ready = ready.iter().flat_map(|far| {
            assert!(far.near.is_empty());
            let chunks = far.chunks.iter();
            let all = chunks.flat_map(|(chunk, own)| own.iter().map(move |p| (chunk, p)));
            all.flat_map(|(chunk, plain)| {
                plain.all.iter().map(|side| {
                    let pose = at_chunk(far.pose, chunk)
                        * DMat4::from_translation(side.at.as_dvec3())
                        * DMat4::from_scale(side.size.as_dvec3());
                    let ends = [[-16.0, 0.0, -16.0], [16.0, 32.0, 16.0]];
                    let ends = ends.map(|e| pose.transform_point3(DVec3::from(e)) * VOXELS);
                    let [low, high] = ends.map(|e| e.to_array().map(|v| v.round() as i32));
                    (plain.piece, low, high)
                })
            })
        });
        assert_eq!(single(ready.collect()), single(few.clone()));
        assert_eq!(single(few), single(all));
    }

    #[test]
    fn sides_of_round_ground_meet_at_their_corners() {
        let app = round_world(
            "export on_start = |me, msg|
  me.fill {box: (16, 4, 16), at: (0, -4, 0)}, 'a'
  me.fill {ball: 4, at: (0, 0, 0)}, 'a'
  me.dig {box: (2, 3, 2), at: (6, -3, 6)}
  me.put (-6.5, 0.5, -6.5), 'b'",
        );
        let (things, _) = app.things_for(0.0, 0.0, None, None);
        let bent = things.iter().filter(|t| !t.bend.is_none()).count();
        assert!(bent > 100 && bent < things.len(), "{bent}");
        // Each edge of a closed surface is there once in each direction.
        let mut edges: BTreeMap<[[i32; 3]; 2], i32> = BTreeMap::new();
        for thing in &things {
            let moved = std::array::from_fn(|i| thing.bend.corner(i));
            let corners = bends::corners((TILE, [-16, 0, -16]), &moved);
            let ring = bends::ring(thing.piece).map(|i| {
                let at = thing.pose.transform_point3(corners[i]) * VOXELS * 100.0;
                at.to_array().map(|v| v.round() as i32)
            });
            for i in 0..4 {
                let (a, b) = (ring[i], ring[(i + 1) % 4]);
                *edges.entry([a, b]).or_default() += 1;
                *edges.entry([b, a]).or_default() -= 1;
            }
        }
        assert!(edges.values().all(|n| *n == 0));
    }

    #[test]
    fn near_sides_come_a_few_at_a_time() {
        let app =
            world("export on_start = |me, msg| me.fill {box: (40, 1, 40), at: (0, 0, 0)}, 'a'");
        let eyes = |until| Near {
            eyes: vec![(DVec3::ZERO, 200.0)],
            until,
        };
        let (few, late) = app.things_for(0.0, 0.0, Some(&eyes(f64::NEG_INFINITY)), None);
        assert!(late);
        let (all, late) = app.things_for(0.0, 0.0, Some(&eyes(f64::INFINITY)), None);
        assert!(!late && few.len() * 4 < all.len());
        assert_eq!(all.len(), 2 * 1600 + 4 * 40);
    }

    #[test]
    fn light_goes_on_over_round_ground_but_not_onto_walls() {
        let app = round_world(
            "export on_start = |me, msg|
  for i in 0..6
    me.fill {box: (3, i + 1, 12), at: (i * 3 - 7.5, 0, 0)}, 'a'
  me.fill {box: (10, 6, 12), at: (14, 0, 0)}, 'a'
  me.fill {box: (1, 4, 1), at: (14.5, 6, 0.5)}, 'b'",
        );
        let world = app.world();
        let field = world.fields.values().next().unwrap();
        let mut bends = Bends::new(&field.state, &world.blocks);
        let mut looks = |x: i32, y: i32, z: i32| bends.looks((TILE, [x, y, z].map(|v| v * 32)));
        // Each third metre goes up by one, and all of it is lit as a slope.
        for x in -2..6 {
            let at = looks(x, (x + 9).div_euclid(3) + 1, 3);
            assert!(at.x < -0.1 && at.y > 0.8 && at.z.abs() < 1e-6, "{x}: {at}");
        }
        // Where the wall stands every side looks its own way, and beside it the ground is flat.
        assert_eq!(looks(14, 6, 0), Vec3::ZERO);
        assert_eq!(looks(13, 6, 0), Vec3::Y);
    }

    #[test]
    fn colours_of_round_blocks_go_over_into_each_other() {
        let blocks = format!("{A}round = 0.75\n{B}round = 0.75\n");
        let app = world_of(
            &blocks,
            "export on_start = |me, msg|
  me.fill {box: (8, 1, 8), at: (-4, 0, 0)}, 'a'
  me.fill {box: (8, 1, 8), at: (4, 0, 0)}, 'b'",
        );
        let (things, _) = app.things_for(0.0, 0.0, None, None);
        let top = |x: f64| {
            let mut all = things.iter().filter(|t| t.piece == 3);
            let is_there =
                |t: &&Thing| t.pose.w_axis.truncate().distance(DVec3::new(x, 0.0, 0.5)) < 0.1;
            all.find(is_there).unwrap().bend
        };
        // Along z first, then along x: half way at the edge that they share, each from its side.
        let [dark, light] = [top(-0.5), top(0.5)].map(|b| b.tones());
        assert!(dark[0] == Vec3::ZERO && dark[1] == Vec3::ZERO && dark[2].x < -0.05);
        assert!(light[2] == Vec3::ZERO && light[3] == Vec3::ZERO && light[0].x > 0.05);
        assert!((dark[2] + light[0]).length() < 0.02);
        assert!(top(-2.5).is_none() && top(2.5).is_none());
    }

    #[test]
    fn round_ground_that_changes_looks_as_if_it_had_been_so() {
        let ground = "me.fill {box: (16, 4, 16), at: (0, -4, 0)}, 'a'";
        let dig = "for x, z in ((-4, 0), (3, 3), (-1, -5), (4, 4))
    me.dig {box: (1, 2, 1), at: (x + 0.5, -2, z + 0.5)}";
        let all = |app: &App| {
            let (things, _) = app.things_for(0.0, 0.0, None, None);
            let one = |t: &Thing| format!("{} {:.3} {:?}", t.piece, t.pose.w_axis, t.bend);
            things.iter().map(one).collect::<BTreeSet<_>>()
        };
        let at_once = round_world(&format!("export on_start = |me, msg|\n  {ground}\n  {dig}"));
        let mut later = round_world(&format!(
            "export on_start = |me, msg|\n  {ground}\n  me.after 0.1, 'go'\nexport on_go = |me, msg|\n  {dig}"
        ));
        let before = all(&later);
        (0..20).for_each(|_| _ = later.step());
        let after = all(&later);
        assert!(before != after && after == all(&at_once));
    }
}
