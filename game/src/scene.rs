//! What is drawn around the marbles: a course that floats in the sky, or one in the land.

use std::{
    collections::HashSet,
    sync::{
        Arc,
        mpsc::{self, Receiver, Sender},
    },
};

use atom_demo::{
    now_ms,
    params::Biome,
    plants::models::{Forms, Models},
    terrain::WORLD_METRES,
    world::World,
};
use atom_game::{
    course::{Course, SIDE},
    levels,
    music::MOODS,
    place::{self, Site},
    play::Game,
    view::{self, Eye, Who},
};
use atom_render::{
    draw::{Chunks, Pass, Renderer},
    mesh::Mesh,
    stored::Stored,
    stream::{Key, Sink, Stream},
};
use glam::{DVec3, Vec3};

/// Which courses are played.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub enum Kind {
    /// By chance, in the sky.
    #[default]
    Sky,
    /// By chance, in the land.
    World,
    /// No race: the marbles go where they like in the land.
    Roam,
    /// No race: all live on a ship off a shore.
    Ship,
    /// The one that is always the same.
    Classic,
}

/// The land is as fine as the course up to so many cells away.
const DETAIL: f64 = 112.0;
/// Farther if the marbles are far away, up to this.
const MOST_DETAIL: f64 = 300.0;
/// Milliseconds in which land is made before it is handed over.
const PORTION: f64 = 20.0;
/// Milliseconds in a frame for taking land over: before a race, and in it.
const BUSY: f64 = 12.0;
const CALM: f64 = 3.0;
/// So many views at once have grass and flowers.
const GRASSY: usize = 4;
/// Height of the start of a course in the sky.
const TOP: f32 = 200.0;

/// What changes about the land that is drawn.
#[derive(Default)]
struct Portion {
    new: Vec<(Key, Mesh)>,
    old: Vec<Key>,
    drawn: Vec<Key>,
    borders: Vec<u8>,
    /// For where it was made, and whether nothing is missing there.
    eye: DVec3,
    whole: bool,
}

impl Sink for Portion {
    fn insert(&mut self, key: Key, mesh: &Mesh) {
        self.new.push((key, mesh.clone()));
    }

    fn remove(&mut self, key: Key) {
        self.old.push(key);
    }
}

/// Where the camera is, and how far the finest cells go from there.
type View = (DVec3, f64);

/// Land that grows on a thread of its own, around the camera or the start of its course.
struct Growing {
    seed: u32,
    site: Receiver<Arc<Site>>,
    portions: Receiver<Portion>,
    /// It ends when this does.
    eyes: Sender<View>,
}

impl Growing {
    fn new(kind: Kind, seed: u32, biomes: &'static [Biome]) -> Self {
        let (to_site, site) = mpsc::channel();
        let (to_portions, portions) = mpsc::channel();
        let (eyes, from_eyes) = mpsc::channel();
        std::thread::spawn(move || {
            let found = Arc::new(match kind {
                Kind::Ship => Site::shore(seed, biomes),
                _ => Site::find(seed),
            });
            // From where a race begins, or nearly.
            let eye = match found.berth {
                Some((place, _)) => place + Vec3::new(0.0, 14.0, 24.0),
                None => {
                    let start = Game::upon(found.course.clone(), Some(found.clone()));
                    Eye::new(&start, 16.0 / 9.0).place()
                }
            };
            let eye = found.origin() + eye.as_dvec3();
            let world = World::inlaid(&place::params(), Some(&Forms::default()), found.clone());
            if to_site.send(found).is_ok() {
                grow(world, (eye, DETAIL), &from_eyes, &to_portions);
            }
        });
        Self {
            seed,
            site,
            portions,
            eyes,
        }
    }
}

/// Make land until nobody wants it any more.
fn grow(mut world: World, mut eye: View, eyes: &Receiver<View>, portions: &Sender<Portion>) {
    loop {
        let mut portion = Portion::default();
        world.update(eye.0, eye.1, PORTION, &mut portion);
        portion.drawn.clone_from(&world.stream.drawn);
        portion.borders.clone_from(&world.stream.borders);
        let whole = world.stream.stats.pending == 0;
        (portion.eye, portion.whole) = (eye.0, whole);
        if portions.send(portion).is_err() {
            return;
        }
        if whole {
            // Nothing to do until the camera moves.
            match eyes.recv() {
                Ok(next) => eye = next,
                Err(_) => return,
            }
        }
        loop {
            match eyes.try_recv() {
                Ok(next) => eye = next,
                Err(mpsc::TryRecvError::Empty) => break,
                Err(mpsc::TryRecvError::Disconnected) => return,
            }
        }
    }
}

struct Land {
    site: Arc<Site>,
    growing: Growing,
    /// The last that was taken over.
    now: Portion,
    uploaded: HashSet<Key>,
}

impl Land {
    fn take(&mut self, mut portion: Portion, renderer: &mut Renderer) {
        for key in portion.old.drain(..) {
            self.uploaded.remove(&key);
            renderer.remove(key);
        }
        for (key, mesh) in portion.new.drain(..) {
            self.uploaded.insert(key);
            renderer.insert(key, &mesh);
        }
        self.now = portion;
    }

    fn update(&mut self, (eye, detail): View, whole: bool, budget: f64, renderer: &mut Renderer) {
        let start = now_ms();
        // If the thread is gone, the land stays as it is.
        _ = self.growing.eyes.send((eye, detail));
        while whole && !(self.now.whole && self.now.eye == eye) {
            let Ok(portion) = self.growing.portions.recv() else {
                return;
            };
            self.take(portion, renderer);
        }
        while now_ms() - start < budget {
            let Ok(portion) = self.growing.portions.try_recv() else {
                return;
            };
            self.take(portion, renderer);
        }
    }
}

enum Around {
    Sky(Box<(Stored, Stream)>),
    Land(Box<Land>),
}

pub struct Scene {
    pub kind: Kind,
    pub seed: u32,
    around: Around,
    /// The land of the next course, while there is a race on this one.
    next: Option<Growing>,
    /// Grass, flowers and so on, which are the same everywhere.
    plants: Option<Models>,
    /// Where one sees through the land, in each view.
    holes: Vec<Vec<(DVec3, f32)>>,
}

/// The game goes on with the course of this number, which may have begun to grow.
fn open(kind: Kind, seed: u32, next: Option<Growing>, game: &mut Game) -> Around {
    let sky = |course: Course, game: &mut Game| {
        let around = Around::Sky(Box::new((course.stored(), Stream::new(SIDE as f64))));
        game.change(course, None);
        around
    };
    // The mood of the land, or any.
    let mut mood = seed as usize % MOODS.len();
    let around = match kind {
        Kind::Classic => sky(Course::new(), game),
        Kind::Sky => sky(Course::built(levels::plan(seed, TOP)), game),
        Kind::World | Kind::Roam | Kind::Ship => {
            let grown = next.filter(|n| n.seed == seed);
            let growing = grown.unwrap_or_else(|| {
                let here = game.ship.as_ref().map(|s| s.rules.here());
                let here = here.unwrap_or(atom_rules::game::HOME.into());
                Growing::new(kind, seed, place::biomes(&here))
            });
            let site = growing
                .site
                .recv()
                .expect("there is a place for each course");
            mood = place::mood(site.biome);
            match kind {
                Kind::Roam | Kind::Ship => game.roam(site.clone()),
                _ => game.change(site.course.clone(), Some(site.clone())),
            }
            Around::Land(Box::new(Land {
                site,
                growing,
                now: Portion::default(),
                uploaded: HashSet::new(),
            }))
        }
    };
    game.tune = (mood, seed);
    around
}

impl Scene {
    pub fn new(kind: Kind, seed: u32, game: &mut Game) -> Self {
        Self {
            kind,
            seed,
            around: open(kind, seed, None, game),
            next: None,
            plants: matches!(kind, Kind::World | Kind::Roam | Kind::Ship)
                .then(|| Models::new(&Forms::default())),
            holes: Vec::new(),
        }
    }

    /// Go on with the next course.
    pub fn next(&mut self, game: &mut Game, renderer: &mut Renderer) {
        if self.kind == Kind::Classic {
            game.restart();
            return;
        }
        self.seed = self.seed.wrapping_add(1);
        self.reopen(game, renderer);
    }

    /// Make all of it anew, as where the ship has gone to.
    pub fn reopen(&mut self, game: &mut Game, renderer: &mut Renderer) {
        let around = open(self.kind, self.seed, self.next.take(), game);
        match std::mem::replace(&mut self.around, around) {
            Around::Sky(sky) => sky.1.clear(renderer),
            Around::Land(land) => land.uploaded.into_iter().for_each(|k| renderer.remove(k)),
        }
    }

    pub fn name(&self) -> String {
        match &self.around {
            Around::Land(land) => {
                let what = match self.kind {
                    Kind::Roam => "place",
                    Kind::Ship => "shore",
                    _ => "course",
                };
                format!("{what} {}  ·  {}", self.seed, Biome::name(land.site.biome))
            }
            _ if self.kind == Kind::Classic => "the classic course".into(),
            _ => format!("course {}", self.seed),
        }
    }

    /// Bring it up to date for the camera: all of it if `whole`, or else for a while.
    pub fn update(&mut self, game: &mut Game, eyes: &[Eye], whole: bool, renderer: &mut Renderer) {
        let (moving, around) = view::moving(game);
        // One land is enough for all views, if it is as fine as here around all of them.
        let place = eyes.iter().map(Eye::place).sum::<Vec3>() / eyes.len() as f32;
        match &mut self.around {
            // All of the course at its finest: it is small.
            Around::Sky(sky) => {
                let (stored, stream) = &mut **sky;
                stream.update(stored, place.as_dvec3(), f64::INFINITY, None, renderer);
                renderer.set_loose_triangles(&moving, around);
            }
            Around::Land(land) => {
                let budget = if game.ready { CALM } else { BUSY };
                let origin = land.site.origin();
                let far = view::holes(game, Who::ALL).map(|(p, _)| p.distance(place));
                let far = far.fold(0.0, f32::max) as f64;
                let place = place.as_dvec3();
                let detail = (1.2 * far + 20.0).clamp(DETAIL, MOST_DETAIL);
                land.update((origin + place, detail), whole, budget, renderer);
                let holes = |eye: &Eye| {
                    let holes = view::holes(game, eye.who);
                    holes
                        .map(|(p, wide)| (origin + p.as_dvec3(), wide))
                        .collect()
                };
                self.holes = eyes.iter().map(holes).collect();
                game.ready |= land.now.whole;
                let budget = if whole { f64::INFINITY } else { budget };
                if let Some(library) = self.plants.as_mut().and_then(|p| p.work(budget)) {
                    renderer.set_models(library);
                }
                // Not both at once, so that this one is done sooner.
                if self.next.is_none() && !whole && game.ready && self.kind == Kind::World {
                    self.next = Some(Growing::new(self.kind, self.seed.wrapping_add(1), &[]));
                }
                renderer.set_loose_triangles(&moving, origin + around);
            }
        }
    }

    /// What a view shows, by its number.
    pub fn pass(&self, view: usize, eye: &Eye, aspect: f32) -> Pass<'_> {
        let (drawn, size, origin, wide) = match &self.around {
            Around::Sky(sky) => {
                let stream = &sky.1;
                let drawn = (&stream.drawn, &stream.borders);
                (drawn, stream.size(), DVec3::ZERO, false)
            }
            Around::Land(land) => {
                let drawn = (&land.now.drawn, &land.now.borders);
                (drawn, WORLD_METRES, land.site.origin(), true)
            }
        };
        Pass {
            view_projection: eye.view_projection(aspect),
            chunks: Some(Chunks {
                keys: drawn.0,
                size,
                borders: drawn.1,
                eye: origin + eye.place().as_dvec3(),
                haze: wide,
                tint_lod: false,
                edges: false,
                smooth: 1.0,
                // In more and smaller views they would cost more than they show.
                plants: wide && self.holes.len() <= GRASSY,
                walls: wide,
                holes: self.holes.get(view).map_or(&[], Vec::as_slice),
            }),
        }
    }
}
