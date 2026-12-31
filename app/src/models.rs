//! Model files: Koto that draws with the calls of `lohko-models`. What was made is kept, so a file
//! runs once for each material and accent.

use std::{
    cell::{Cell, RefCell},
    collections::BTreeMap,
    rc::Rc,
};

use glam::{DVec3, Mat3, Vec3};
use koto::{
    prelude::*,
    runtime::{self, Result as Koto, allow, left},
};
use lohko_models::{
    Axis, Hold, Kept, Maker, Mat, Material, Materials, Model, Motion, Work,
    detail::{Finest, Rule, block, pillar},
    figure::{self, Wish},
};

use crate::{
    clips::Clip,
    files::Fault,
    host,
    package::Package,
    place::Frame,
    solids::Shapes,
    tree::{Id, Tree},
    value::Value,
};

#[cfg(target_arch = "wasm32")]
mod background;

/// Most instructions for one model.
const MODEL: u64 = 200_000_000;
/// Most different ones in an app.
const MOST: usize = 512;
/// Of so many the voxels are kept.
const MOST_PASTED: usize = 16;
/// The material of each voxel.
pub(crate) type Voxels = BTreeMap<[i32; 3], String>;
/// How many voxels are a metre.
pub(crate) const VOXELS: f64 = 32.0;

/// Which model, of what.
#[derive(
    Clone, Debug, Default, PartialEq, Eq, PartialOrd, Ord, serde::Serialize, serde::Deserialize,
)]
pub(crate) struct Look {
    pub name: String,
    pub material: Option<String>,
    pub accent: Option<String>,
    pub finish: [Option<u8>; 2],
    /// Chance follows from it, for models that ask for some.
    pub seed: Option<i64>,
}

impl Look {
    pub fn finish(rough: Option<&Value>, metal: Option<&Value>) -> [Option<u8>; 2] {
        [rough, metal].map(|v| v.and_then(Value::number).map(|v| (v * 100.).round() as u8))
    }

    pub fn of(tree: &Tree, id: Id) -> Option<Self> {
        let text = |name| tree.get(id, name).and_then(Value::text).map(str::to_owned);
        Some(Self {
            name: text("model.name")?,
            material: text("model.material"),
            accent: text("model.accent"),
            finish: Self::finish(tree.get(id, "model.rough"), tree.get(id, "model.metal")),
            seed: whole(tree.get(id, "model.seed")),
        })
    }

    /// What a node shows on a screen.
    pub fn viewed(tree: &Tree, id: Id) -> Option<Self> {
        let text = |name| tree.get(id, name).and_then(Value::text).map(str::to_owned);
        Some(Self {
            name: text("view.model")?,
            material: text("view.material"),
            accent: text("view.accent"),
            finish: Self::finish(tree.get(id, "view.rough"), tree.get(id, "view.metal")),
            seed: whole(tree.get(id, "view.seed")),
        })
    }
}

pub(crate) fn whole(value: Option<&Value>) -> Option<i64> {
    match value {
        Some(Value::Int(n)) => Some(*n),
        _ => None,
    }
}

/// How a full block of a material looks.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub(crate) struct Detail {
    pub material: Rc<str>,
    /// If it is not that of the material.
    pub rule: Option<Rc<str>>,
    pub level: u8,
    /// Others look a little different.
    pub seed: u32,
    /// If it is cut through its middle: where that side looks. It is one more piece.
    pub slant: Option<[i8; 3]>,
    /// If it is a round pillar: what its ends are made of.
    pub pillar: Option<Rc<str>>,
    /// One sees through it. Then all of a material are the same, near and far.
    pub clear: bool,
}

/// All flat sides with the same one throw the same shadow, whatever they are made of.
pub(crate) type Casts = (u8, Option<[i8; 3]>, bool, bool);

impl Detail {
    pub fn casts(&self) -> Casts {
        (self.level, self.slant, self.pillar.is_some(), self.clear)
    }
}

/// A model that was made for an app.
pub struct Made {
    /// A number of its own among those of the app.
    pub(crate) number: usize,
    pub model: Model,
    pub(crate) clips: BTreeMap<String, Clip>,
    pub(crate) shapes: Shapes,
}

impl Made {
    /// `grip`, `bounce` and `hard` of all its materials together. None if it has nothing solid.
    pub(crate) fn touch(&self) -> Option<[f32; 3]> {
        let pieces = || self.model.pieces.iter().map(|p| &p.bulk);
        let known = || pieces().filter(|b| b.touch != [0.0; 3]);
        let all: f64 = known().map(|b| b.volume).sum();
        let of = |i: usize| known().map(|b| b.touch[i] * b.volume).sum::<f64>() / all;
        (all > 0.0).then(|| [0, 1, 2].map(|i| of(i) as f32))
    }

    /// Does any of it bend?
    pub(crate) fn bends(&self) -> bool {
        self.model.pieces.iter().any(|p| p.skin.is_some())
    }

    pub(crate) fn part(&self, name: &str) -> Option<usize> {
        self.model.parts.iter().position(|p| p.name == name)
    }

    /// Where a part is on the one that it hangs on, without clips.
    pub(crate) fn rest(&self, number: usize) -> Frame {
        let part = &self.model.parts[number];
        // Rows, where glam has columns.
        let turn = part.turn.transpose().to_cols_array_2d();
        Frame::of_model((part.place / VOXELS).to_array(), turn, 1.0)
    }
}

/// Cuts a block through its middle. What the upper side was, turned and stretched, is its new side.
fn cut(model: &mut Model, wide: f32, way: [i8; 3]) {
    let out = Vec3::from(way.map(f32::from)).normalize();
    let middle = Vec3::Y * wide / 2.0;
    // The upper side, as wide as before along the axis that stays level.
    let long = std::f32::consts::SQRT_2;
    let (x, z, size) = if way[0] == 0 {
        (Vec3::X, Vec3::X.cross(out), Vec3::new(1.0, 1.0, long))
    } else {
        (out.cross(Vec3::Z), Vec3::Z, Vec3::new(long, 1.0, 1.0))
    };
    let turn = Mat3::from_cols(x, out, z);
    let mut slanted = model.pieces[3].clone();
    for v in &mut slanted.vertices {
        let at = (Vec3::from(v.position) - Vec3::Y * wide) * size;
        v.position = (middle + turn * at).to_array();
        let [x, y, z, w] = v.normal;
        let normal = turn * (Vec3::new(x.into(), y.into(), z.into()) / size).normalize_or_zero();
        let [x, y, z] = (normal * 127.0).to_array().map(|v| v.round() as i8);
        v.normal = [x, y, z, w];
    }
    for piece in &mut model.pieces {
        let mut left = Vec::new();
        for corners in piece.vertices.as_chunks::<3>().0 {
            let far = |i: usize| (Vec3::from(corners[i % 3].position) - middle).dot(out);
            let mut kept = Vec::with_capacity(4);
            for i in 0..3 {
                let (a, b) = (far(i), far(i + 1));
                if a <= 0.0 {
                    kept.push(corners[i]);
                }
                if a.min(b) < 0.0 && a.max(b) > 0.0 {
                    let [from, to] = [i, (i + 1) % 3].map(|i| Vec3::from(corners[i].position));
                    let mut new = corners[i];
                    new.position = from.lerp(to, a / (a - b)).to_array();
                    kept.push(new);
                }
            }
            for i in 2..kept.len() {
                left.extend([kept[0], kept[i - 1], kept[i]]);
            }
        }
        piece.vertices = left;
    }
    model.pieces.push(slanted);
}

/// All models of an app.
#[derive(Default)]
pub(crate) struct Models {
    #[cfg(target_arch = "wasm32")]
    jobs: RefCell<background::Jobs>,
    materials: Rc<Materials>,
    vm: RefCell<KotoVm>,
    /// What each file exports, by the name of the model.
    files: BTreeMap<String, KMap>,
    made: RefCell<BTreeMap<Look, Rc<Made>>>,
    /// Those that have drawn, and whose shapes are being made in parts.
    begun: RefCell<BTreeMap<Look, Work<Result<Model, String>>>>,
    /// Of those that were written into the world last.
    voxels: RefCell<Vec<(Look, Rc<Voxels>)>>,
    /// Sides of blocks.
    cubes: RefCell<BTreeMap<(Detail, Finest), Rc<Made>>>,
    log: Rc<RefCell<Vec<String>>>,
    package: Option<Rc<Package>>,
    /// Each is made when something asks for it, as a host has made and checked them all.
    pub waiting: bool,
}

/// A kit can list materials for several games. Only those in this app have a surface here.
fn surfaces(package: &Package, faults: &mut Vec<Fault>) -> Materials {
    #[derive(serde::Deserialize)]
    #[serde(deny_unknown_fields)]
    struct Group {
        #[serde(default)]
        cells: bool,
        round: f32,
        materials: Vec<String>,
    }
    let mut all = package.all_materials();
    let path = "data/model-round.toml";
    if let Some((_, text)) = package.files.get(path) {
        let fault = |why: String| Fault::new(package.label(path), why);
        match toml::from_str::<BTreeMap<String, Group>>(text) {
            Err(why) => faults.push(fault(why.to_string())),
            Ok(groups) => {
                for (group, how) in groups {
                    if !(0.0..=1.0).contains(&how.round) {
                        faults.push(fault(format!("{group}: round must be between 0 and 1")));
                        continue;
                    }
                    for name in how.materials {
                        if let Some(m) = all.get_mut(&name) {
                            m.cells = how.cells;
                            if m.model_round.replace(how.round).is_some() {
                                faults.push(fault(format!("{name} is in two groups")));
                            }
                        }
                    }
                }
            }
        }
        // A material that was already round gets the same shading as the listed ones.
        for m in all.values_mut().filter(|m| m.round > 0.0) {
            m.model_round.get_or_insert(m.round);
        }
    }
    Materials::new(all).also(&package.named)
}

impl Models {
    /// Runs all model files once. They draw nothing yet.
    pub fn load(package: &Rc<Package>, faults: &mut Vec<Fault>) -> Self {
        let sources = package.clone();
        let vm = KotoVm::with_settings(KotoVmSettings {
            run_import_tests: false,
            sources: Some(Box::new(move |name| {
                let path = path(name);
                let text = sources.files.get(&path)?.1.clone();
                Some((path, text))
            })),
            ..Default::default()
        });
        let log = Rc::new(RefCell::new(Vec::new()));
        host::bare(vm.prelude(), &log);
        let mut models = Self {
            #[cfg(target_arch = "wasm32")]
            jobs: RefCell::default(),
            materials: Rc::new(surfaces(package, faults)),
            files: BTreeMap::new(),
            made: RefCell::default(),
            begun: RefCell::default(),
            voxels: RefCell::default(),
            cubes: RefCell::default(),
            log,
            package: Some(package.clone()),
            waiting: false,
            vm: RefCell::new(vm),
        };
        let vm = models.vm.get_mut();
        for file in package.files.keys() {
            let name = file.strip_prefix("models/");
            let Some(name) = name.and_then(|n| n.strip_suffix(".koto")) else {
                continue;
            };
            match host::exports(vm, name) {
                Ok(exports) => _ = models.files.insert(name.to_owned(), exports),
                Err(error) => faults.push(package.fault(file, &error)),
            }
        }
        for held in [vm.prelude(), vm.exports()] {
            runtime::fix(&held.clone().into());
        }
        for (name, exports) in &models.files {
            if !runtime::fix(&exports.clone().into()) {
                faults.push(Fault::new(package.label(&path(name)), host::ITERATOR));
            }
        }
        models
    }

    /// What a material is, or one that is like water if it has no name.
    pub fn material(&self, name: Option<&str>) -> Material {
        let found = name.and_then(|n| self.materials.find(n));
        found.map_or_else(Material::default, |m| *self.materials.get(m))
    }

    /// Of a whole model, as one sees it from far away.
    pub fn colour(&self, look: &Look) -> Option<[u8; 3]> {
        let made = self.get(look).ok()?;
        let (mut sum, mut all) = (Vec3::ZERO, 0.0);
        for piece in &made.model.pieces {
            let corners: Vec<_> = piece.corners().collect();
            for [a, b, c] in corners.as_chunks::<3>().0 {
                let [from, to, other] = [a, b, c].map(|v| Vec3::from(v.position));
                let area = (to - from).cross(other - from).length();
                let [r, g, b, _] = a.color;
                sum += Vec3::new(r.into(), g.into(), b.into()) * area;
                all += area;
            }
        }
        (all > 0.0).then(|| (sum / all).to_array().map(|v| v as u8))
    }

    pub fn take_log(&self) -> Vec<String> {
        self.log.take()
    }

    /// One that is there, or that was only waiting for someone to ask.
    pub fn known(&self, look: &Look) -> Option<Rc<Made>> {
        if self.waiting {
            return self.get(look).ok();
        }
        self.made.borrow().get(look).cloned()
    }

    /// Would it take a while to get this one?
    pub fn waits(&self, look: &Look) -> bool {
        self.waiting && !self.made.borrow().contains_key(look)
    }

    /// Goes on making one that waits, by one part at least and then while there is `time`. Is there nothing
    /// more to wait for? If it can't be made, there isn't either.
    pub fn go_on(&self, look: &Look, time: impl Fn() -> bool) -> bool {
        if !self.waits(look) {
            return true;
        }
        #[cfg(target_arch = "wasm32")]
        if self.jobs.borrow_mut().schedule(look) {
            return false;
        }
        let known = self.begun.borrow_mut().remove(look);
        let mut work = match known {
            Some(work) => work,
            None => {
                let begin = |maker: Maker, _: &KMap| Ok(Work::new(maker.build_in_parts()));
                match self.with(look, begin) {
                    Ok(work) => work,
                    Err(_) => return true,
                }
            }
        };
        let Some(model) = work.go_on(time) else {
            self.begun.borrow_mut().insert(look.clone(), work);
            return false;
        };
        _ = self.keep(look, model);
        true
    }

    /// A full block of a material with a piece for each side, as fine as is asked.
    pub fn cube(&self, detail: &Detail, finest: Finest) -> Option<Rc<Made>> {
        let finest = if detail.clear { Finest::Block } else { finest };
        let key = (detail.clone(), finest);
        if let Some(made) = self.cubes.borrow().get(&key) {
            return Some(made.clone());
        }
        let mat = self.materials.find(&detail.material)?;
        let rule = self.package.as_ref().and_then(|p| {
            let name = detail.rule.as_deref();
            let name = name.or_else(|| p.detailed.get(&*detail.material).map(String::as_str));
            p.details.get(name?)
        });
        let own;
        let rule = match rule {
            Some(rule) => rule,
            None => {
                own = Rule::built_in(self.materials.get(mat).pattern);
                &own
            }
        };
        let (level, seed) = (detail.level, detail.seed);
        let model = match &detail.pillar {
            Some(ends) => {
                let both = (mat, self.materials.find(ends)?);
                pillar(&self.materials, both, rule, level, seed, finest)
            }
            None => block(&self.materials, mat, rule, level, seed, finest),
        };
        let mut model = model.ok()?;
        if let Some(way) = detail.slant {
            cut(&mut model, f32::from(1u16 << detail.level), way);
        }
        let made = Rc::new(Made {
            // Those of files count from the other end.
            number: usize::MAX - self.cubes.borrow().len(),
            model,
            clips: BTreeMap::new(),
            shapes: Shapes::default(),
        });
        self.cubes.borrow_mut().insert(key, made.clone());
        Some(made)
    }

    /// Is it made already?
    pub fn has_cube(&self, detail: &Detail, finest: Finest) -> bool {
        detail.clear || self.cubes.borrow().contains_key(&(detail.clone(), finest))
    }

    /// Makes a model, unless it is there. An error has the file and the line.
    pub fn get(&self, look: &Look) -> Result<Rc<Made>, Fault> {
        if let Some(made) = self.made.borrow().get(look) {
            return Ok(made.clone());
        }
        // What others wait for is wanted now.
        let begun = self.begun.borrow_mut().remove(look);
        let model = match begun.and_then(|mut work| work.go_on(|| true)) {
            Some(model) => model,
            None => self.with(look, |maker, _| Ok(maker.build()))?,
        };
        self.keep(look, model)
    }

    /// Keeps a model with what its file says of it.
    fn keep(&self, look: &Look, model: Result<Model, String>) -> Result<Rc<Made>, Fault> {
        let fault = |text| self.fault(look, Error::Text(text));
        let number = self.made.borrow().len();
        if number >= MOST {
            return Err(fault(format!("there are {MOST} different models already")));
        }
        let model = model.map_err(fault)?;
        // Different seeds can give exactly the same animal. Share its shapes and its place
        // on the graphics card, but keep counting each look towards the limit.
        if look.seed.is_some() {
            let mut first = look.clone();
            first.seed = None;
            let mut last = look.clone();
            last.seed = Some(i64::MAX);
            let mut made = self.made.borrow_mut();
            let same = made.range(first..=last).find(|(_, old)| old.model == model);
            if let Some((_, old)) = same {
                let old = old.clone();
                made.insert(look.clone(), old.clone());
                return Ok(old);
            }
        }
        let exports = self.files.get(&look.name);
        let clips = exports.map_or(Ok(BTreeMap::new()), |e| Self::clips(&model, e));
        let clips = clips.map_err(fault)?;
        let made = Rc::new(Made {
            number,
            model,
            clips,
            shapes: Shapes::default(),
        });
        self.made.borrow_mut().insert(look.clone(), made.clone());
        Ok(made)
    }

    /// The voxels of a model, by their lowest corners in its file.
    pub fn voxels(&self, look: &Look) -> Result<Rc<Voxels>, Fault> {
        if let Some((_, known)) = self.voxels.borrow().iter().find(|(l, _)| l == look) {
            return Ok(known.clone());
        }
        let all = self.with(look, |maker, _| maker.voxels().map_err(Error::Text))?;
        let all = Rc::new(all);
        let mut known = self.voxels.borrow_mut();
        if known.len() == MOST_PASTED {
            known.remove(0);
        }
        known.push((look.clone(), all.clone()));
        Ok(all)
    }

    fn fault(&self, look: &Look, error: Error) -> Fault {
        let path = path(&look.name);
        let label = |text: String| {
            let label = self.package.as_ref().map(|p| p.label(&path));
            Fault::new(label.unwrap_or(path.clone()), text)
        };
        match (&self.package, error) {
            (Some(package), Error::Koto(error)) => package.fault(&path, &error),
            (_, Error::Koto(error)) => label(error.to_string()),
            (_, Error::Text(text)) => label(text),
        }
    }

    /// Lets the file of a model draw, and makes something of that.
    fn with<T>(
        &self,
        look: &Look,
        make: impl FnOnce(Maker, &KMap) -> Result<T, Error>,
    ) -> Result<T, Fault> {
        let odd = |text: &str| self.fault(look, Error::Text(text.into()));
        let Some(exports) = self.files.get(&look.name) else {
            return Err(odd("is not there"));
        };
        let Some(function) = exports.get("make") else {
            return Err(odd("has no `export make = |m|`"));
        };
        for name in [&look.material, &look.accent].into_iter().flatten() {
            if self.materials.find(name).is_none() {
                return Err(odd(&format!("there is no material `{name}`")));
            }
        }
        // It may be called while a script runs, which has its own limit.
        let before = left();
        allow(MODEL);
        let drawn = self.draw(look, function);
        let done = drawn.and_then(|maker| make(maker, exports));
        allow(before);
        done.map_err(|error| self.fault(look, error))
    }

    fn draw(&self, look: &Look, function: KValue) -> Result<Maker, Error> {
        let mut materials = self.materials.clone();
        if look.finish != [None; 2] {
            let [rough, metal] = look.finish.map(|v| v.map(|x| f32::from(x) / 100.));
            Rc::make_mut(&mut materials).finish(rough, metal);
        }
        let maker = Rc::new(RefCell::new(Maker::new(materials)));
        let m = calls(&maker);
        let text = |name: &Option<String>| match name {
            Some(name) => name.as_str().into(),
            None => KValue::Null,
        };
        m.insert("material", text(&look.material));
        m.insert("accent", text(&look.accent));
        let seed = look.seed;
        m.insert("seed", seed.map_or(KValue::Null, |n| n.into()));
        m.add_fn("chance", move |ctx| match ctx.args() {
            [KValue::Str(word)] => Ok(figure::chance(seed.unwrap_or(0) as u64, word).into()),
            _ => runtime_error!("m.chance: a word was expected"),
        });
        self.figures(&m, &maker);
        let result = self.vm.borrow_mut().call_function(function, &[m.into()]);
        result.map_err(Error::Koto)?;
        // A function of `m` that a script has kept draws into this empty one.
        Ok(maker.replace(Maker::new(self.materials.clone())))
    }

    /// `m.figure 'people', {shapes: {'body-1': 0.5}, wears: {shirt: 'red', skin: {main: 'pale'}}}`.
    fn figures(&self, m: &KMap, maker: &Shared) {
        let (package, maker) = (self.package.clone(), maker.clone());
        m.add_fn("figure", move |ctx| {
            let (KValue::Str(name), how) = (match ctx.args() {
                [name, how] => (name.clone(), how.clone()),
                _ => return runtime_error!("m.figure: a name and a map were expected"),
            }) else {
                return runtime_error!("m.figure: the name of a file was expected");
            };
            let found = package.as_ref().and_then(|p| p.figures.get(name.as_str()));
            let Some(figure) = found else {
                return runtime_error!("m.figure: there is no models/{name}.figure");
            };
            let wish = wish(&how, maker.borrow().materials());
            let wish = wish.map_err(|text| format!("m.figure: {text}"))?;
            maker.borrow_mut().figure(figure, &wish)?;
            Ok(KValue::Null)
        });
    }

    fn clips(model: &Model, exports: &KMap) -> Result<BTreeMap<String, Clip>, String> {
        let mut clips = BTreeMap::new();
        if let Some(value) = exports.get("clips") {
            let Value::Map(all) = host::from_koto(&value)? else {
                return Err("`clips` is a map of clips".into());
            };
            let parts: Vec<&str> = model.parts.iter().map(|p| p.name.as_str()).collect();
            for (name, value) in all {
                let clip = Clip::read(&value, &parts);
                let clip = clip.map_err(|text| format!("clip `{name}`: {text}"))?;
                clips.insert(name, clip);
            }
        }
        Ok(clips)
    }
}

fn wish(how: &KValue, materials: &Materials) -> Result<Wish, String> {
    let Value::Map(how) = host::from_koto(how)? else {
        return Err("a map with `shapes` and `wears` was expected".into());
    };
    let mut wish = Wish::default();
    let mat = |value: &Value| {
        let name = value
            .text()
            .ok_or("a layer has materials, by their names")?;
        let found = materials.find(name);
        found.ok_or_else(|| format!("there is no material `{name}`"))
    };
    for (what, value) in how {
        let Value::Map(all) = value else {
            return Err(format!("`{what}` is a map"));
        };
        match what.as_str() {
            "shapes" => {
                for (name, much) in all {
                    let much = much.number().ok_or("a shape has a number")?;
                    wish.shapes.push((name, much as f32));
                }
            }
            "wears" => {
                for (name, of) in all {
                    let groups = match &of {
                        Value::Map(groups) => {
                            let groups = groups.iter();
                            let one = |(g, m): (&String, &Value)| Ok((g.clone(), mat(m)?));
                            groups.map(one).collect::<Result<_, String>>()?
                        }
                        one => BTreeMap::from([("main".to_owned(), mat(one)?)]),
                    };
                    wish.wears.push((name, groups));
                }
            }
            _ => return Err(format!("it has `shapes` and `wears`, and no `{what}`")),
        }
    }
    Ok(wish)
}

enum Error {
    Koto(runtime::Error),
    Text(String),
}

fn path(name: &str) -> String {
    format!("models/{name}.koto")
}

/// What a call was given, one after another.
struct Given<'a> {
    values: &'a [KValue],
    maker: &'a RefCell<Maker>,
    /// How it is called, for errors.
    usage: &'static str,
    next: Cell<usize>,
}

impl Given<'_> {
    fn next(&self, expected: &str) -> Koto<&KValue> {
        let at = self.next.replace(self.next.get() + 1);
        match self.values.get(at) {
            Some(value) => Ok(value),
            None => self.odd(expected, None),
        }
    }

    fn odd<T>(&self, expected: &str, got: Option<&KValue>) -> Koto<T> {
        let got = got.map_or("nothing".into(), |v| v.type_as_string());
        runtime_error!("m.{}: {expected} was expected, not {got}", self.usage)
    }

    fn float(&self) -> Koto<f64> {
        match self.next("a number")? {
            KValue::Number(n) => Ok(f64::from(n)),
            other => self.odd("a number", Some(other)),
        }
    }

    fn number(&self) -> Koto<f32> {
        Ok(self.float()? as f32)
    }

    fn numbers<const N: usize>(&self) -> Koto<[f32; N]> {
        let mut all = [0.0; N];
        for n in &mut all {
            *n = self.number()?;
        }
        Ok(all)
    }

    fn count(&self) -> Koto<usize> {
        let n = self.float()?;
        if n.fract() != 0.0 || !(0.0..=1e9).contains(&n) {
            return runtime_error!("m.{}: a whole number was expected, not {n}", self.usage);
        }
        Ok(n as usize)
    }

    fn place(&self) -> Koto<DVec3> {
        let value = self.next("three numbers")?;
        match host::from_koto(value).ok().as_ref().and_then(Value::three) {
            Some(three) => Ok(DVec3::from_array(three)),
            None => self.odd("three numbers", Some(value)),
        }
    }

    fn at(&self) -> Koto<Vec3> {
        Ok(self.place()?.as_vec3())
    }

    fn text(&self, expected: &str) -> Koto<&str> {
        match self.next(expected)? {
            KValue::Str(text) => Ok(text.as_str()),
            other => self.odd(expected, Some(other)),
        }
    }

    fn axis(&self) -> Koto<Axis> {
        match self.text("an axis")? {
            "x" => Ok(Axis::X),
            "y" => Ok(Axis::Y),
            "z" => Ok(Axis::Z),
            other => runtime_error!("m.{}: an axis is x, y or z, not `{other}`", self.usage),
        }
    }

    fn material(&self) -> Koto<Mat> {
        let value = self.next("a material")?;
        let KValue::Str(name) = value else {
            let more = "a material (is `model.material` or `model.accent` set?)";
            return self.odd(more, Some(value));
        };
        match self.maker.borrow().materials().find(name) {
            Some(m) => Ok(m),
            None => runtime_error!("there is no material `{name}`"),
        }
    }

    fn function(&self) -> Koto<KValue> {
        let value = self.next("a function")?;
        if value.is_callable() {
            Ok(value.clone())
        } else {
            self.odd("a function", Some(value))
        }
    }

    fn end(&self) -> Koto<()> {
        if self.values.len() > self.next.get() {
            return runtime_error!("m.{}: it was given too much", self.usage);
        }
        Ok(())
    }
}

type Shared = Rc<RefCell<Maker>>;

/// Lets a function draw within something.
fn within(vm: &KotoVm, maker: &Shared, kept: Kept, f: KValue) -> Koto<()> {
    let result = vm.spawn_shared_vm().call_function(f, &[]);
    maker.borrow_mut().close(kept);
    result.map(|_| ())
}

/// `m`, with all that a model file can call.
fn calls(maker: &Shared) -> KMap {
    let m = KMap::with_type("m");
    macro_rules! shape {
        ($name:literal, $usage:literal, |$m:ident, $a:ident| $do:expr) => {{
            let maker = maker.clone();
            m.add_fn($name, move |ctx| {
                let values = ctx.args().to_vec();
                let $a = Given {
                    values: &values,
                    maker: &maker,
                    usage: concat!($name, " ", $usage),
                    next: Cell::new(0),
                };
                // The values are read before the maker is borrowed.
                let draw = $do;
                $a.end()?;
                let mut $m = maker.borrow_mut();
                draw(&mut $m)?;
                Ok(KValue::Null)
            });
        }};
    }
    type M<'a> = &'a mut Maker;
    shape!("box", "at, size, material", |m, a| {
        let (at, size, of) = (a.at()?, a.at()?, a.material()?);
        move |m: M| m.cuboid(at, size, of)
    });
    shape!("bevel", "at, size, cut, material", |m, a| {
        let (at, size, k, of) = (a.at()?, a.at()?, a.number()?, a.material()?);
        move |m: M| m.bevel(at, size, k, of)
    });
    shape!("rounded", "at, size, radius, material", |m, a| {
        let (at, size, r, of) = (a.at()?, a.at()?, a.number()?, a.material()?);
        move |m: M| m.rounded(at, size, r, of)
    });
    shape!("taper", "at, size, top, material", |m, a| {
        let (at, size, top, of) = (a.at()?, a.at()?, a.number()?, a.material()?);
        move |m: M| m.taper(at, size, top, of)
    });
    shape!("rod", "axis, at, radius, length, material", |m, a| {
        let (axis, at) = (a.axis()?, a.at()?);
        let ([r, long], of) = (a.numbers()?, a.material()?);
        move |m: M| m.cone(axis, at, [r, r, long], of)
    });
    shape!("cone", "axis, at, radius, end, length, material", |m, a| {
        let (axis, at, numbers, of) = (a.axis()?, a.at()?, a.numbers()?, a.material()?);
        move |m: M| m.cone(axis, at, numbers, of)
    });
    shape!("ring", "axis, at, radius, thick, wide, material", |m, a| {
        let (axis, at, numbers, of) = (a.axis()?, a.at()?, a.numbers()?, a.material()?);
        move |m: M| m.ring(axis, at, numbers, of)
    });
    shape!("tube", "axis, at, radius, thick, material", |m, a| {
        let (axis, at, numbers, of) = (a.axis()?, a.at()?, a.numbers()?, a.material()?);
        move |m: M| m.tube(axis, at, numbers, of)
    });
    shape!("ball", "at, radius, material", |m, a| {
        let (at, r, of) = (a.at()?, a.number()?, a.material()?);
        move |m: M| m.ball(at, r, of)
    });
    shape!("egg", "at, radii, material", |m, a| {
        let (at, radii, of) = (a.at()?, a.at()?, a.material()?);
        move |m: M| m.egg(at, radii, of)
    });
    shape!("bar", "from, to, radius, material", |m, a| {
        let (from, to, r, of) = (a.at()?, a.at()?, a.number()?, a.material()?);
        move |m: M| m.bar(from, to, r, of)
    });
    shape!(
        "prism",
        "sides, at, radius, end, length, material",
        |m, a| {
            let (sides, at, numbers, of) = (a.count()?, a.at()?, a.numbers()?, a.material()?);
            move |m: M| m.prism(sides, at, numbers, of)
        }
    );
    shape!("limb", "from, to, radius, other, material", |m, a| {
        let ([from, to], sizes, of) = ([a.at()?, a.at()?], a.numbers()?, a.material()?);
        move |m: M| m.limb(from, to, sizes, of)
    });
    shape!("lump", "at, radius, seed, material", |m, a| {
        let (at, r, seed, of) = (a.at()?, a.number()?, a.count()?, a.material()?);
        move |m: M| m.lump(at, r, seed as u32, of)
    });
    shape!("socket", "name, at", |m, a| {
        let name = a.text("a name")?.to_owned();
        let at = a.place()?;
        move |m: M| m.socket(&name, at)
    });

    let own = maker.clone();
    m.add_fn("land", move |ctx| {
        let values = ctx.args().to_vec();
        let a = Given {
            values: &values,
            maker: &own,
            usage: "land half, top, material, height",
            next: Cell::new(0),
        };
        let ([half, top], of, height) = (a.numbers()?, a.material()?, a.function()?);
        a.end()?;
        let (wide, from) = Maker::heights(half)?;
        let mut vm = ctx.vm.spawn_shared_vm();
        let mut heights = Vec::with_capacity(wide * wide);
        for z in 0..wide {
            for x in 0..wide {
                let place = [x, z].map(|i| KValue::from(f64::from(from) + i as f64 / 2.0));
                match vm.call_function(height.clone(), &place)? {
                    KValue::Number(n) => heights.push(f64::from(n) as f32),
                    other => return a.odd("a height", Some(&other)),
                }
            }
        }
        own.borrow_mut().land(half, top, of, heights)?;
        Ok(KValue::Null)
    });

    macro_rules! holds {
        ($name:literal, $usage:literal, |$a:ident| $hold:expr) => {{
            let maker = maker.clone();
            m.add_fn($name, move |ctx| {
                let values = ctx.args().to_vec();
                let $a = Given {
                    values: &values,
                    maker: &maker,
                    usage: concat!($name, " ", $usage),
                    next: Cell::new(0),
                };
                let hold = $hold;
                let f = $a.function()?;
                $a.end()?;
                let kept = maker.borrow_mut().open(hold)?;
                within(ctx.vm, &maker, kept, f)?;
                Ok(KValue::Null)
            });
        }};
    }
    holds!("cut", "function", |a| Hold::Cut);
    holds!("paint", "function", |a| Hold::Paint);
    holds!("turn", "axis, degrees, at, function", |a| Hold::Turn(
        a.axis()?,
        a.float()?,
        a.place()?
    ));
    holds!("blend", "soft, function", |a| Hold::Blend(a.number()?));
    holds!("fine", "times, function", |a| Hold::Fine(a.count()?));
    holds!("spin", "axis, at, speed, function", |a| Hold::Motion(
        Motion::Spin(a.axis()?, a.at()?, a.number()?)
    ));
    holds!("swing", "axis, at, far, speed, function", |a| Hold::Motion(
        Motion::Swing(a.axis()?, a.at()?, a.number()?, a.number()?)
    ));
    holds!("bob", "far, speed, function", |a| Hold::Motion(
        Motion::Bob(a.number()?, a.number()?)
    ));
    holds!("flame", "at, phase, function", |a| Hold::Motion(
        Motion::Flame(a.at()?, a.number()?)
    ));
    holds!("blink", "speed, phase, function", |a| Hold::Motion(
        Motion::Blink(a.number()?, a.number()?)
    ));

    let own = maker.clone();
    m.add_fn("around", move |ctx| {
        let values = ctx.args().to_vec();
        let a = Given {
            values: &values,
            maker: &own,
            usage: "around axis, count, at, function",
            next: Cell::new(0),
        };
        let (axis, count, at, f) = (a.axis()?, a.count()?, a.place()?, a.function()?);
        a.end()?;
        for i in 0..count {
            let degrees = i as f64 * 360.0 / count as f64;
            let kept = own.borrow_mut().open(Hold::Turn(axis, degrees, at))?;
            within(ctx.vm, &own, kept, f.clone())?;
        }
        Ok(KValue::Null)
    });

    let own = maker.clone();
    m.add_fn("part", move |ctx| {
        let values = ctx.args().to_vec();
        let a = Given {
            values: &values,
            maker: &own,
            usage: "part name, pivot, function",
            next: Cell::new(0),
        };
        let name = a.text("a name")?;
        let (pivot, f) = (a.place()?, a.function()?);
        a.end()?;
        if name == "seconds" {
            return runtime_error!("a part can't be called `seconds`: clips use that word");
        }
        let kept = own.borrow_mut().part(name, pivot)?;
        within(ctx.vm, &own, kept, f)?;
        Ok(KValue::Null)
    });
    m
}

#[cfg(test)]
mod tests {
    use super::*;
    use lohko_models::{Bulk, Piece};
    use lohko_render::mesh::Vertex;

    #[test]
    fn seeds_share_only_identical_models() {
        let models = Models::default();
        let make = |seed, red| {
            let look = Look {
                name: "bird".into(),
                seed: Some(seed),
                ..Look::default()
            };
            let vertex = Vertex {
                position: [1.0; 3],
                normal: [0; 4],
                color: [red, 0, 0, 255],
            };
            let piece = Piece::still(vec![vertex; 3], Bulk::default());
            let made = models
                .keep(&look, Ok(Model::rigid(vec![piece], 1)))
                .unwrap();
            assert!(Rc::ptr_eq(&made, &models.get(&look).unwrap()));
            made
        };
        let red = make(1, 255);
        assert!(Rc::ptr_eq(&red, &make(2, 255)));
        let dark = make(3, 10);
        assert_ne!(red.number, dark.number);
        assert_eq!(models.made.borrow().len(), 3);
    }
}
