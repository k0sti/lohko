//! An app that has been read and checked: its own files and those of its kits as one.

use std::{collections::BTreeMap, ops::Range, sync::Arc};

use holodeck_vehicle::CarParams;
use koto::{
    prelude::{CompilerSettings, ModuleLoader},
    runtime,
};
use koto_lexer::{Lexer, Token};
use lohko_models::{Material, Materials, Pattern, detail::Rule, figure::Figure};
use lohko_sound::Sound;
use lohko_terrain::drawn::Map;
use toml::{
    Spanned,
    de::{DeTable, DeValue},
};

use crate::{
    blocks::Row,
    cars::Sheets,
    components::{self, Owner, Who},
    details,
    files::{Fault, Files, LAND},
    follow::{self, Sum},
    host::DEEPEST,
    input, land,
    outside::is_path,
    palette,
    sounds::{self, Sounds},
    style::{self, Pixels, Style},
    together::digest,
    tree,
    value::Value,
};

pub(crate) const APP: &str = "app.toml";
pub(crate) const KIT: &str = "share.toml";
/// The version of the interface.
const API: i64 = 1;

#[derive(Clone, Debug, Default)]
pub struct Manifest {
    pub id: String,
    pub name: String,
    pub version: String,
    /// The fewest and the most who use it at once.
    pub people: [i64; 2],
    /// Can people on other machines come in?
    pub shared: bool,
    /// The server through which it is opened to others, as `https://play.example.org`.
    pub server: Option<String>,
    /// Does time stand still while nobody is there?
    pub rests: bool,
    /// The kind of the node that all others are below.
    pub root: String,
    pub uses: Vec<String>,
    /// Folders of the person that it wants to read, and to write. Nothing gives them yet.
    pub reads: Vec<String>,
    pub writes: Vec<String>,
    /// What else it asks for, as `voice`, and why. The person reads it.
    pub reasons: BTreeMap<String, String>,
    /// Heavy parts of the engine that it uses.
    pub modules: Vec<String>,
}

/// What a node is made from.
#[derive(Clone, Debug, Default)]
pub struct Kind {
    pub name: String,
    pub properties: BTreeMap<String, Value>,
    pub below: Vec<Kind>,
    /// What parts of its model get, and the line of each.
    pub(crate) parts: BTreeMap<String, (Option<u32>, Kind)>,
}

impl Kind {
    /// How many nodes are below each other in it.
    pub(crate) fn height(&self) -> usize {
        1 + self.below.iter().map(Self::height).max().unwrap_or(0)
    }

    /// Itself, and all kinds that are only in it.
    pub(crate) fn all(&self) -> Vec<&Self> {
        let parts = self.parts.values().map(|(_, kind)| kind);
        let below = self.below.iter().chain(parts).flat_map(Self::all);
        std::iter::once(self).chain(below).collect()
    }
}

/// Something that a person can do, and what does it.
#[derive(Clone, Debug, Default)]
pub struct Action {
    pub name: String,
    pub hint: String,
    pub axis: bool,
    pub keys: Vec<String>,
    pub pad: Option<String>,
    pub touch: Option<String>,
    pub mouse: Option<String>,
}

#[derive(Clone, Debug)]
pub struct Package {
    pub manifest: Manifest,
    pub kinds: BTreeMap<String, Kind>,
    pub actions: Vec<Action>,
    /// Those of the app itself. The palette is there too: see `all_materials`.
    pub(crate) materials: BTreeMap<String, Material>,
    /// Names of the app for materials of the palette.
    pub(crate) named: BTreeMap<String, String>,
    /// The rules for details that materials name.
    pub(crate) detailed: BTreeMap<String, String>,
    /// Rules for details, from data/details.toml.
    pub(crate) details: BTreeMap<String, Rule>,
    /// The kinds of blocks, in the order of the files.
    pub(crate) blocks: Vec<Row>,
    /// The files with rules, by their names.
    pub(crate) rules: BTreeMap<String, Vec<Row>>,
    pub(crate) sounds: Sounds,
    /// Bodies that bend, by the names of their files.
    pub(crate) figures: Figures,
    /// Maps that land follows, by the names of their files.
    pub(crate) maps: Maps,
    /// The kinds of cars, from data/cars/.
    pub(crate) cars: Sheets,
    pub(crate) style: Style,
    /// What this version of the engine leaves alone.
    pub notes: Vec<String>,
    /// Which folder each file is from, and its text.
    pub(crate) files: BTreeMap<String, (String, String)>,
    /// The same for the same files in models/, for saves: the parts of nodes come from them.
    pub(crate) digest: u64,
}

impl Package {
    /// All faults at once. `kits` are those that the app uses.
    pub fn load(mut app: Files, mut kits: Vec<Files>) -> Result<Self, Vec<Fault>> {
        let mut faults = Vec::new();
        let Some(text) = app.texts.get(APP) else {
            return Err(vec![Fault::new(APP, "is not there")]);
        };
        let manifest = manifest(text, &mut faults)?;
        let (heard, pictures, letters, figures, maps) =
            heard(&mut app, &mut kits, &manifest.uses, &mut faults);
        let files = merge(app, kits, &manifest.uses, &mut faults);
        let models = files.iter().filter(|(path, _)| path.starts_with("models/"));
        let texts = models.flat_map(|(path, (_, text))| [path.as_bytes(), text.as_bytes()]);
        let shapes = figures
            .iter()
            .map(|(name, (_, bytes))| [name.as_bytes(), bytes]);
        let digest = digest(texts.chain(shapes.flatten()));
        let figures = figures
            .into_iter()
            .map(|(name, (own, _))| (name, own))
            .collect();
        let mut package = Self {
            manifest,
            kinds: BTreeMap::new(),
            actions: Vec::new(),
            materials: BTreeMap::new(),
            named: BTreeMap::new(),
            detailed: BTreeMap::new(),
            details: BTreeMap::new(),
            blocks: Vec::new(),
            cars: Sheets::new(),
            rules: BTreeMap::new(),
            sounds: Sounds {
                files: heard,
                ..Sounds::default()
            },
            figures,
            maps,
            style: Style {
                pictures,
                letters,
                ..Style::default()
            },
            notes: Vec::new(),
            digest,
            files,
        };
        package.read(&mut faults);
        if faults.is_empty() {
            Ok(package)
        } else {
            faults.sort();
            Err(faults)
        }
    }

    /// One of the app's own, or of the palette by its name there or here.
    pub(crate) fn material(&self, name: &str) -> Option<&Material> {
        let own = self.materials.get(name);
        own.or_else(|| palette::all().get(self.named.get(name).map_or(name, String::as_str)))
    }

    /// The materials of the palette, and those of the app. An app's own goes before one with the
    /// same name.
    pub(crate) fn all_materials(&self) -> BTreeMap<String, Material> {
        let mut all = palette::all().clone();
        all.extend(self.materials.clone());
        all
    }

    /// The name of a file for faults: with its kit's id, if it is from one.
    pub(crate) fn label(&self, path: &str) -> String {
        match self.files.get(path) {
            Some((kit, _)) if !kit.is_empty() => format!("{kit}/{path}"),
            _ => path.to_owned(),
        }
    }

    /// The file that a kind is from, for faults.
    pub(crate) fn home(&self, kind: &str) -> String {
        let flat = format!("screen/{kind}.toml");
        if self.files.contains_key(&flat) {
            return self.label(&flat);
        }
        self.label(&format!("nodes/{kind}.toml"))
    }

    /// Is what a property names there?
    pub(crate) fn check(&self, name: &str, value: &Value) -> Result<(), String> {
        self.sounds.check(name, value)?;
        self.style.check(name, value)?;
        if name.starts_with("terrain.") && !self.manifest.has("terrain") {
            return Err(TERRAIN.into());
        }
        match value.text() {
            Some(car) if name == "car.name" && !self.cars.contains_key(car) => {
                Err(format!("`car.name`: there is no data/cars/{car}.toml"))
            }
            Some(map) if name == "terrain.map" && !self.maps.contains_key(map) => {
                Err(format!("`terrain.map`: there is no data/{map}.{LAND}"))
            }
            Some(kind) if name == "list.kind" && !self.kinds.contains_key(kind) => {
                Err(format!("`list.kind`: there is no kind `{kind}`"))
            }
            _ => Ok(()),
        }
    }

    /// An error of Koto, with the file and the line where it came up.
    pub(crate) fn fault(&self, path: &str, error: &runtime::Error) -> Fault {
        let place = error.trace.iter().find_map(|frame| {
            let path = frame.chunk.path.as_ref()?;
            let span = frame.chunk.debug_info.get_source_span(frame.instruction)?;
            Some((path.to_string(), span.start.line + 1))
        });
        let text = error.error.to_string();
        let text: Vec<&str> = text.split_whitespace().collect();
        let (path, line) = match place {
            Some((path, line)) => (path, Some(line)),
            None => (path.to_owned(), None),
        };
        Fault {
            file: self.label(&path),
            line,
            text: text.join(" "),
        }
    }

    fn read(&mut self, faults: &mut Vec<Fault>) {
        let files = std::mem::take(&mut self.files);
        let mut named = Vec::new();
        for (path, (kit, text)) in &files {
            let label = if kit.is_empty() {
                path.clone()
            } else {
                format!("{kit}/{path}")
            };
            let (folder, name) = path.split_once('/').unwrap_or(("", path));
            let (name, end) = name.rsplit_once('.').unwrap_or((name, ""));
            let mut reader = Reader {
                file: label,
                text,
                faults,
            };
            match (folder, end) {
                ("nodes" | "screen", "toml") => {
                    if folder == "screen" && files.contains_key(&format!("nodes/{name}.toml")) {
                        reader.fault(None, format!("there is a nodes/{name}.toml too"));
                    }
                    if let Some(table) = reader.table() {
                        let kind = reader.kind(name, &table, &files);
                        self.kinds.insert(name.to_owned(), kind);
                    }
                }
                ("input", "toml") if name == "actions" => {
                    if let Some(table) = reader.table() {
                        self.actions = reader.actions(&table);
                    }
                }
                ("sounds", "toml") if name == "groups" => {
                    let rows = reader.table().map(|table| reader.rows(&table));
                    self.sounds.groups = sounds::groups(rows.unwrap_or_default(), faults);
                }
                ("scripts" | "models" | "tests", "koto") => reader.script(path),
                ("data", "toml") => {
                    let table = reader.table();
                    if name == "materials" || name.starts_with("materials/") {
                        let table = table.unwrap_or_default();
                        reader.materials(&table, &mut self.materials, &mut self.named);
                        named.extend(reader.detailed(&table));
                    } else if name == "details" || name.starts_with("details/") {
                        let rows = reader.rows(&table.unwrap_or_default());
                        details::read(rows, &mut self.details, faults);
                    } else if name == "blocks" || name.starts_with("blocks/") {
                        self.blocks.extend(reader.rows(&table.unwrap_or_default()));
                    } else if let Some(car) = name.strip_prefix("cars/")
                        && self.manifest.has("cars")
                        && table.is_some()
                    {
                        match CarParams::from_toml("", text) {
                            Ok(sheet) => _ = self.cars.insert(car.to_owned(), sheet),
                            Err(why) => reader.car(&why),
                        }
                    }
                }
                ("rules", "toml") => {
                    let rows = reader.table().map(|table| reader.rows(&table));
                    self.rules.insert(name.to_owned(), rows.unwrap_or_default());
                }
                ("data", "json") => _ = reader.json(),
                ("screen", "json") if name == "style" => {
                    if let Some(json) = reader.json()
                        && let Err(text) = self.style.read(&json)
                    {
                        reader.fault(None, text);
                    }
                }
                _ => {
                    let note = format!("{folder}/ has files that are not used yet");
                    if !self.notes.contains(&note) {
                        self.notes.push(note);
                    }
                }
            }
        }
        self.files = files;
        for (material, detail, fault) in named {
            if self.details.contains_key(&detail) {
                self.detailed.insert(material, detail);
            } else {
                faults.push(fault);
            }
        }
        for (file, kind) in &self.kinds {
            for kind in kind.all() {
                let car = kind.properties.keys().any(|name| name.starts_with("car."));
                if car && !self.manifest.has("cars") {
                    let text = "`car` needs `modules = [\"cars\"]` in app.toml";
                    faults.push(Fault::new(self.home(file), text));
                    continue;
                }
                if kind
                    .properties
                    .keys()
                    .any(|name| name.starts_with("terrain."))
                {
                    let fits = if self.manifest.has("terrain") {
                        land::fits(|name| kind.properties.get(name))
                    } else {
                        Err(TERRAIN)
                    };
                    if let Err(text) = fits {
                        faults.push(Fault::new(self.home(file), text));
                        continue;
                    }
                }
                for (name, value) in &kind.properties {
                    if let Err(text) = self.check(name, value) {
                        faults.push(Fault::new(self.home(file), text));
                    }
                }
                let Some(Value::Map(links)) = kind.properties.get("node.links") else {
                    continue;
                };
                for name in links.values().filter_map(Value::text) {
                    if !self.actions.iter().any(|a| a.name == name) {
                        let text = format!("there is no action `{name}` in input/actions.toml");
                        faults.push(Fault::new(self.home(file), text));
                    }
                }
            }
        }
        if !self.kinds.contains_key(&self.manifest.root) {
            let file = format!("nodes/{}.toml", self.manifest.root);
            let other = format!("screen/{}.toml", self.manifest.root);
            // It may be there, with faults of its own.
            if !self.files.contains_key(&file) && !self.files.contains_key(&other) {
                faults.push(Fault::new(file, "is not there, and is the root"));
            }
        }
    }
}

type Heard = BTreeMap<String, Arc<Sound>>;
type Seen = BTreeMap<String, Arc<Pixels>>;
type Letters = BTreeMap<String, Arc<[u8]>>;
type Figures = BTreeMap<String, Arc<Figure>>;
pub(crate) type Maps = BTreeMap<String, Arc<Map>>;
/// With the bytes that they are from.
type Bodies = BTreeMap<String, (Arc<Figure>, Arc<[u8]>)>;

/// Reads the sounds, pictures, fonts, figures and maps of the app and of the kits that it uses.
fn heard(
    app: &mut Files,
    kits: &mut [Files],
    uses: &[String],
    faults: &mut Vec<Fault>,
) -> (Heard, Seen, Letters, Bodies, Maps) {
    let (mut all, mut pictures) = (Heard::new(), Seen::new());
    let (mut letters, mut figures) = (Letters::new(), Bodies::new());
    let mut maps = Maps::new();
    let mut read = |id: &str, path: String, bytes: Arc<[u8]>, faults: &mut Vec<Fault>| {
        let label = format!("{id}{}{path}", if id.is_empty() { "" } else { "/" });
        let font = path
            .strip_prefix("screen/")
            .filter(|name| name.ends_with(".ttf"));
        let body = path.strip_prefix("models/");
        let body = body.and_then(|name| name.strip_suffix(".figure"));
        let map = path.strip_prefix("data/");
        let map = map.and_then(|name| name.strip_suffix(LAND)?.strip_suffix('.'));
        let result = if let Some(name) = map {
            Map::read(&bytes)
                .map(|map| _ = maps.insert(name.to_owned(), Arc::new(map)))
                .ok_or_else(|| {
                    "is not a map of land (lohko-land/2 to 5, or lohko-real/1)".to_owned()
                })
        } else if let Some(name) = body {
            Figure::read(&bytes)
                .map(|own| _ = figures.insert(name.to_owned(), (Arc::new(own), bytes.clone())))
        } else if let Some(name) = font {
            style::font(&bytes).map(|()| _ = letters.insert(name.to_owned(), bytes))
        } else if let Some(name) = path.strip_prefix("screen/") {
            Pixels::read(&bytes).map(|pixels| {
                let number = pictures.len();
                let pixels = Pixels { number, ..pixels };
                pictures.insert(name.to_owned(), Arc::new(pixels));
            })
        } else {
            Sound::read(bytes).map(|sound| _ = all.insert(path, Arc::new(sound)))
        };
        if let Err(text) = result {
            faults.push(Fault::new(label, text));
        }
    };
    let own = std::mem::take(&mut app.bytes);
    let mut from: BTreeMap<String, String> = BTreeMap::new();
    for kit in kits {
        let id = kit.texts.get(KIT).and_then(|t| id_of(t));
        let Some(id) = id.filter(|id| uses.contains(id)) else {
            continue;
        };
        for (path, bytes) in std::mem::take(&mut kit.bytes) {
            // The app can settle it with a file of its own.
            if own.contains_key(&path) {
                continue;
            }
            if let Some(other) = from.get(&path) {
                let text = format!("is in `{other}` too, and only one can be used");
                faults.push(Fault::new(format!("{id}/{path}"), text));
                continue;
            }
            from.insert(path.clone(), id.clone());
            read(&id, path, bytes, faults);
        }
    }
    for (path, bytes) in own {
        read("", path, bytes, faults);
    }
    (all, pictures, letters, figures, maps)
}

fn merge(
    app: Files,
    kits: Vec<Files>,
    uses: &[String],
    faults: &mut Vec<Fault>,
) -> BTreeMap<String, (String, String)> {
    let mut all: BTreeMap<String, (String, String)> = BTreeMap::new();
    let mut found = Vec::new();
    for kit in kits {
        // Nothing of a kit that isn't used matters, not even its faults.
        let id = kit.texts.get(KIT).and_then(|t| id_of(t));
        if !id.is_some_and(|id| uses.contains(&id)) {
            continue;
        }
        let mut own = Vec::new();
        let text = kit.texts.get(KIT).map_or("", String::as_str);
        let Some(id) = share(text, &mut own) else {
            faults.extend(own.into_iter().map(|f| Fault {
                file: format!("{}/{}", kit.folder, f.file),
                ..f
            }));
            continue;
        };
        if found.contains(&id) {
            let text = format!("there are two kits with the id `{id}`");
            faults.push(Fault::new(APP, text));
            continue;
        }
        found.push(id.clone());
        for (path, text) in kit.texts {
            if path == KIT || path == APP {
                continue;
            }
            if let Some((other, _)) = all.get(&path) {
                // The app can settle it with a file of its own.
                if !app.texts.contains_key(&path) {
                    let text = format!("is in `{other}` too, and only one can be used");
                    faults.push(Fault::new(format!("{id}/{path}"), text));
                }
            } else {
                all.insert(path, (id.clone(), text));
            }
        }
    }
    for id in uses {
        if !found.contains(id) {
            let text = format!("the kit `{id}` was not found beside the app");
            faults.push(Fault::new(APP, text));
        }
    }
    for (path, text) in app.texts {
        if path != APP && path != KIT {
            all.insert(path, (String::new(), text));
        }
    }
    all
}

/// The kits that an app names, if its file can be read that far.
pub(crate) fn uses_of(text: &str) -> Vec<String> {
    let mut faults = Vec::new();
    manifest(text, &mut faults).map_or(Vec::new(), |m| m.uses)
}

pub(crate) fn id_of(text: &str) -> Option<String> {
    let table = DeTable::parse(text).ok()?;
    Some(table.get_ref().get("id")?.get_ref().as_str()?.to_owned())
}

const TERRAIN: &str = "`terrain` needs `modules = [\"terrain\"]` in app.toml";

/// Heavy parts of the engine. Only apps that name them get them.
const MODULES: [&str; 5] = ["cars", "terrain", "voice", "speech", "mind"];
/// Those that reach beyond the app. The person has to allow them.
const REACHING: [&str; 3] = ["voice", "speech", "mind"];

type Table<'a> = DeTable<'a>;

struct Reader<'a> {
    file: String,
    text: &'a str,
    faults: &'a mut Vec<Fault>,
}

fn manifest(text: &str, faults: &mut Vec<Fault>) -> Result<Manifest, Vec<Fault>> {
    let mut reader = Reader {
        file: APP.into(),
        text,
        faults,
    };
    let Some(table) = reader.table() else {
        return Err(std::mem::take(faults));
    };
    if !table.contains_key("api") && table.contains_key("app") {
        let text = "is written for Kota's planned `kota:app`. An app of Lohko has `api = 1` first.";
        return Err(vec![Fault::new(APP, text)]);
    }
    let known = [
        "api", "id", "name", "version", "people", "shared", "server", "rests", "root", "uses",
        "modules", "asks",
    ];
    reader.only(&table, &known, "");
    reader.api(&table);
    let mut all = Manifest {
        id: reader.id(&table),
        name: reader.text(&table, "name", true).unwrap_or_default(),
        version: reader.text(&table, "version", true).unwrap_or_default(),
        people: [1, 1],
        shared: reader.flag(&table, "shared"),
        server: reader.text(&table, "server", false),
        rests: reader.flag(&table, "rests"),
        root: reader
            .text(&table, "root", false)
            .unwrap_or_else(|| "app".into()),
        uses: reader.texts(&table, "uses"),
        reads: Vec::new(),
        writes: Vec::new(),
        reasons: BTreeMap::new(),
        modules: reader.texts(&table, "modules"),
    };
    if let Some(value) = table.get("people") {
        match reader.value(value) {
            Some(Value::List(list)) => match list.as_slice() {
                [Value::Int(least), Value::Int(most)] if 1 <= *least && least <= most => {
                    all.people = [*least, *most];
                }
                _ => reader.at(value, "`people` is the fewest and the most, as [1, 4]"),
            },
            Some(_) => reader.at(value, "`people` is the fewest and the most, as [1, 4]"),
            None => {}
        }
    }
    if all
        .server
        .as_ref()
        .is_some_and(|s| !s.starts_with("https://"))
    {
        reader.at(
            &table["server"],
            "`server` looks like https://play.example.org",
        );
    }
    for module in all
        .modules
        .iter()
        .filter(|m| !MODULES.contains(&m.as_str()))
    {
        let text = format!("there is no module `{module}` in this version of the engine");
        reader.at(&table["modules"], &text);
    }
    if let Some(asks) = table.get("asks") {
        if let Some(inner) = asks.get_ref().as_table() {
            reader.only(
                inner,
                &["read", "write", "voice", "speech", "mind"],
                "asks.",
            );
            all.reads = reader.texts(inner, "read");
            all.writes = reader.texts(inner, "write");
            for name in REACHING.into_iter().filter(|n| inner.contains_key(*n)) {
                if !all.has(name) {
                    let text = format!("`{name}` is not in `modules`");
                    reader.at(&inner[name], &text);
                }
                let why = reader.text(inner, name, false).unwrap_or_default();
                all.reasons
                    .insert(name.into(), why.chars().take(200).collect());
            }
            let odd = |path: &String| !is_path(path);
            for path in all.reads.iter().chain(&all.writes).filter(|p| odd(p)) {
                reader.at(asks, &format!("`{path}` is not the path of a folder"));
            }
        } else {
            reader.at(asks, "`asks` is a table with `read` and `write`");
        }
    }
    let silent = |n: &&str| all.has(n) && all.reasons.get(*n).is_none_or(String::is_empty);
    for name in REACHING.into_iter().filter(silent) {
        let text = format!("`{name}` needs a reason in `[asks]`, which the person reads");
        reader.at(&table["modules"], &text);
    }
    Ok(all)
}

/// The id of a kit, from its own file.
fn share(text: &str, faults: &mut Vec<Fault>) -> Option<String> {
    let mut reader = Reader {
        file: KIT.into(),
        text,
        faults,
    };
    let table = reader.table()?;
    reader.only(&table, &["api", "id", "name", "version"], "");
    reader.api(&table);
    let id = reader.id(&table);
    reader.text(&table, "name", true);
    reader.text(&table, "version", true);
    faults.is_empty().then_some(id)
}

impl Manifest {
    /// Does the app use a module of the engine?
    pub(crate) fn has(&self, module: &str) -> bool {
        self.modules.iter().any(|m| m == module)
    }
}

impl<'a> Reader<'a> {
    /// What is wrong with a car: `:LINE: text`, or an error over several lines from its TOML.
    fn car(&mut self, why: &str) {
        let why = why.trim_start_matches(':');
        let (line, text) = match why.split_once(": ") {
            Some((line, text)) if line.parse::<u32>().is_ok() => (line.parse().ok(), text),
            _ => (None, why),
        };
        // The last line of an error of TOML says what is wrong.
        let line = line.or_else(|| {
            let from = why.split_once("at line ")?.1;
            from.split(|c: char| !c.is_ascii_digit())
                .next()?
                .parse()
                .ok()
        });
        let text = text.trim().lines().last().unwrap_or_default().to_owned();
        self.fault(line, text);
    }

    fn fault(&mut self, line: Option<u32>, text: impl Into<String>) {
        self.faults.push(Fault {
            file: self.file.clone(),
            line,
            text: text.into(),
        });
    }

    fn line(&self, span: Range<usize>) -> Option<u32> {
        let before = self.text.as_bytes().get(..span.start)?;
        Some(before.iter().filter(|b| **b == b'\n').count() as u32 + 1)
    }

    fn at<T>(&mut self, value: &Spanned<T>, text: &str) {
        let line = self.line(value.span());
        self.fault(line, text);
    }

    fn table(&mut self) -> Option<Table<'a>> {
        let (table, errors) = DeTable::parse_recoverable(self.text);
        for error in &errors {
            let line = error.span().and_then(|s| self.line(s));
            self.fault(line, error.message().trim());
        }
        errors.is_empty().then(|| table.into_inner())
    }

    fn json(&mut self) -> Option<serde_json::Value> {
        match serde_json::from_str(self.text) {
            Ok(json) => Some(json),
            Err(error) => {
                self.fault(Some(error.line() as u32), error.to_string());
                None
            }
        }
    }

    fn only(&mut self, table: &Table, known: &[&str], prefix: &str) {
        for (key, _) in table.iter() {
            if !known.contains(&key.get_ref().as_ref()) {
                self.at(key, &format!("there is no key `{prefix}{}`", key.get_ref()));
            }
        }
    }

    fn api(&mut self, table: &Table) {
        match table.get("api") {
            None => self.fault(None, format!("`api = {API}` is missing")),
            Some(value) => match self.value(value) {
                Some(Value::Int(API)) | None => {}
                _ => {
                    let text = format!("this version of the engine knows only `api = {API}`");
                    self.at(value, &text);
                }
            },
        }
    }

    fn id(&mut self, table: &Table) -> String {
        let id = self.text(table, "id", true).unwrap_or_default();
        let fits = |c: char| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '-';
        if table.contains_key("id") && !(id.chars().all(fits) && (1..=64).contains(&id.len())) {
            let text = "`id` has small letters, digits and hyphens, and at most 64 of them";
            self.at(&table["id"], text);
        }
        id
    }

    fn text(&mut self, table: &Table, key: &str, needed: bool) -> Option<String> {
        match table.get(key) {
            None => {
                if needed {
                    self.fault(None, format!("`{key}` is missing"));
                }
                None
            }
            Some(value) => {
                let text = value.get_ref().as_str().map(str::to_owned);
                if text.is_none() {
                    self.at(value, &format!("`{key}` is text"));
                }
                text
            }
        }
    }

    fn flag(&mut self, table: &Table, key: &str) -> bool {
        let Some(value) = table.get(key) else {
            return false;
        };
        let flag = value.get_ref().as_bool();
        if flag.is_none() {
            self.at(value, &format!("`{key}` is true or false"));
        }
        flag.unwrap_or(false)
    }

    fn texts(&mut self, table: &Table, key: &str) -> Vec<String> {
        let Some(value) = table.get(key) else {
            return Vec::new();
        };
        let list = value.get_ref().as_array();
        let texts = list.and_then(|l| {
            l.iter()
                .map(|v| Some(v.get_ref().as_str()?.into()))
                .collect()
        });
        texts.unwrap_or_else(|| {
            self.at(value, &format!("`{key}` is a list of texts"));
            Vec::new()
        })
    }

    /// None, with a fault, if there is no such value.
    fn value(&mut self, value: &Spanned<DeValue>) -> Option<Value> {
        let got = self.any(value)?;
        if got.depth() > DEEPEST {
            self.at(
                value,
                "the value has too many lists or maps within each other",
            );
            return None;
        }
        Some(got)
    }

    fn any(&mut self, value: &Spanned<DeValue>) -> Option<Value> {
        let odd = |reader: &mut Self, text: &str| {
            reader.at(value, text);
            None
        };
        Some(match value.get_ref() {
            DeValue::String(text) => Value::Text(text.to_string()),
            DeValue::Boolean(flag) => Value::Flag(*flag),
            DeValue::Integer(n) => match i64::from_str_radix(n.as_str(), n.radix()) {
                Ok(n) => Value::Int(n),
                Err(_) => return odd(self, "the number is too large"),
            },
            DeValue::Float(n) => match n.as_str().parse::<f64>() {
                Ok(n) if n.is_finite() => Value::Float(n),
                _ => return odd(self, "the number has no value"),
            },
            DeValue::Datetime(time) => Value::Text(time.to_string()),
            DeValue::Array(list) => {
                Value::List(list.iter().map(|v| self.any(v)).collect::<Option<_>>()?)
            }
            DeValue::Table(table) => {
                let all = table.iter().map(|(k, v)| {
                    let value = self.any(v)?;
                    Some((k.get_ref().to_string(), value))
                });
                Value::Map(all.collect::<Option<_>>()?)
            }
        })
    }

    fn kind(
        &mut self,
        name: &str,
        table: &Table,
        files: &BTreeMap<String, (String, String)>,
    ) -> Kind {
        let mut kind = Kind {
            name: name.to_owned(),
            ..Default::default()
        };
        for (key, value) in table.iter() {
            let (at, key) = (key, key.get_ref().as_ref());
            let Some(inner) = value.get_ref().as_table() else {
                let text = format!("`{key}` belongs under a component or under [properties]");
                self.at(at, &text);
                continue;
            };
            match key {
                "properties" => self.own(inner, "", &mut kind),
                "links" | "bind" => {
                    let mut all = BTreeMap::new();
                    for (name, value) in inner.iter() {
                        // `car.throttle` can be written with quotes or without.
                        let mut found = Vec::new();
                        texts(name.get_ref(), value, &mut found);
                        for (name, value, text) in found {
                            let Some(text) = text else {
                                self.at(value, "text was expected");
                                continue;
                            };
                            if let Err(why) = follow::can_follow(&name, key == "bind") {
                                self.at(value, &why);
                            }
                            if key == "bind"
                                && let Err(why) = Sum::read(&text)
                            {
                                self.at(value, &why);
                            }
                            all.insert(name, Value::Text(text));
                        }
                    }
                    let name = format!("node.{key}");
                    kind.properties.insert(name, Value::Map(all));
                }
                "child" => {
                    for (child, value) in inner.iter() {
                        let child = child.get_ref().as_ref();
                        let Some(table) = value.get_ref().as_table() else {
                            self.at(value, "a node below this one is a table");
                            continue;
                        };
                        let mut below = self.kind(&format!("{name}/{child}"), table, files);
                        let named = below.properties.entry("node.name".into());
                        named.or_insert_with(|| child.into());
                        kind.below.push(below);
                    }
                }
                "part" => {
                    for (part, value) in inner.iter() {
                        let (at, part) = (part, part.get_ref().as_ref());
                        let Some(table) = value.get_ref().as_table() else {
                            self.at(value, "a part of the model is a table");
                            continue;
                        };
                        for own in ["part", "model"].iter().filter(|k| table.contains_key(**k)) {
                            let text = format!("a part can't have `{own}`: put it into a child");
                            self.at(at, &text);
                        }
                        let below = self.kind(&format!("{name}/{part}"), table, files);
                        let line = self.line(at.span());
                        kind.parts.insert(part.to_owned(), (line, below));
                    }
                }
                _ if components::is_component(key) => {
                    if inner.is_empty()
                        && let Some((name, value)) = components::bare(key)
                    {
                        kind.properties.insert(name.to_owned(), value);
                    }
                    for (name, value) in inner.iter() {
                        let full = format!("{key}.{}", name.get_ref());
                        self.property(&full, value, &mut kind);
                    }
                }
                _ => self.at(at, &components::no_component(key)),
            }
        }
        if let Some(file) = kind.properties.get("script.file").and_then(Value::text)
            && !(file.starts_with("scripts/") && files.contains_key(file))
        {
            let inner = table["script"].get_ref().as_table();
            let at = inner.map(|t| &t["file"]).expect("it was read from there");
            self.at(at, &format!("there is no script `{file}`"));
        }
        if let Some((key, value)) = table.get_key_value("script")
            && value
                .get_ref()
                .as_table()
                .is_some_and(|t| !t.contains_key("file"))
        {
            self.at(key, "`script` needs a `file`");
        }
        if let Some((key, _)) = table.get_key_value("part")
            && !kind.properties.contains_key("model.name")
        {
            self.at(
                key,
                "`part` needs `model.name`: the parts are those of the model",
            );
        }
        if let Some((key, value)) = table.get_key_value("cells")
            && let Some(inner) = value.get_ref().as_table()
            && !inner.contains_key("size")
        {
            self.at(key, "`cells` needs a `size`");
        }
        if name.matches('/').count() > tree::DEEPEST {
            self.fault(None, "has too many nodes below each other");
        }
        kind
    }

    /// `hull.metal = 3` is the property `hull.metal`, however it is written.
    fn own(&mut self, table: &Table, before: &str, kind: &mut Kind) {
        for (key, value) in table.iter() {
            let name = format!("{before}{}", key.get_ref());
            match value.get_ref().as_table() {
                Some(inner) if !inner.is_empty() => self.own(inner, &format!("{name}."), kind),
                _ => match components::owner(&name) {
                    Ok(Owner::App) => {
                        if let Some(value) = self.value(value) {
                            kind.properties.insert(name, value);
                        }
                    }
                    Ok(Owner::Engine(p)) => {
                        let text = format!("`{}` belongs to the engine", p.name);
                        self.at(key, &text);
                    }
                    Err(text) => self.at(key, &text),
                },
            }
        }
    }

    fn property(&mut self, name: &str, value: &Spanned<DeValue>, kind: &mut Kind) {
        match components::owner(name) {
            Ok(Owner::Engine(property)) => {
                if property.who == Who::Engine {
                    return self.at(value, &format!("`{name}` is set by the engine"));
                }
                let Some(got) = self.value(value) else {
                    return;
                };
                match property.check(&got) {
                    Ok(()) => _ = kind.properties.insert(name.to_owned(), got),
                    Err(text) => self.at(value, &text),
                }
            }
            Ok(Owner::App) => unreachable!("a component is the engine's"),
            Err(text) => self.at(value, &text),
        }
    }

    /// Tables of tables, for what is understood only when all files are read.
    fn rows(&mut self, table: &Table) -> Vec<Row> {
        let mut rows = Vec::new();
        for (name, value) in table.iter() {
            let Some(inner) = value.get_ref().as_table() else {
                self.at(value, "only tables belong here, as [stone]");
                continue;
            };
            let keys = inner.iter().filter_map(|(key, value)| {
                let line = self.line(key.span());
                Some((key.get_ref().to_string(), (line, self.value(value)?)))
            });
            rows.push(Row {
                name: name.get_ref().to_string(),
                keys: keys.collect(),
                file: self.file.clone(),
                line: self.line(name.span()),
            });
        }
        rows
    }

    /// The materials that name a rule for details, the rule, and the fault if there is none.
    fn detailed(&mut self, table: &Table) -> Vec<(String, String, Fault)> {
        let mut all = Vec::new();
        for (key, value) in table.iter() {
            let Some(inner) = value.get_ref().as_table() else {
                continue;
            };
            if let Some(detail) = self.text(inner, "detail", false) {
                let name = key.get_ref().to_string();
                let fault = Fault {
                    file: self.file.clone(),
                    line: self.line(inner["detail"].span()),
                    text: format!("{name}: there is no detail `{detail}`"),
                };
                all.push((name, detail, fault));
            }
        }
        all
    }

    fn materials(
        &mut self,
        table: &Table,
        all: &mut BTreeMap<String, Material>,
        named: &mut BTreeMap<String, String>,
    ) {
        for (key, value) in table.iter() {
            let name = key.get_ref().to_string();
            if let Some(of) = value.get_ref().as_str() {
                if !palette::all().contains_key(of) {
                    self.at(value, &format!("there is no `{of}` in the palette"));
                } else if palette::all().contains_key(&name) {
                    self.at(key, &format!("the palette has a `{name}` of its own"));
                } else if all.contains_key(&name) || named.insert(name.clone(), of.into()).is_some()
                {
                    self.at(key, &format!("there are two materials called `{name}`"));
                }
                continue;
            }
            let Some(inner) = value.get_ref().as_table() else {
                self.at(
                    value,
                    "a material is a table, or the name of one in the palette",
                );
                continue;
            };
            let mut material = Material::default();
            let colour = self.text(inner, "colour", false);
            match colour.as_deref().and_then(colour_of) {
                Some(colour) => material.colour = colour,
                None => self.at(key, "a material needs a `colour`, as \"#8b949f\""),
            }
            if let Some(pattern) = self.text(inner, "pattern", false) {
                match Pattern::ALL.iter().find(|(name, _)| *name == pattern) {
                    Some((_, pattern)) => material.pattern = *pattern,
                    None => {
                        let all = Pattern::ALL.map(|(name, _)| name).join(", ");
                        self.at(&inner["pattern"], &format!("a pattern is one of {all}"));
                    }
                }
            }
            for (key, value) in inner.iter() {
                match (key.get_ref().as_ref(), self.value(value)) {
                    ("spread", Some(got)) => match got.number() {
                        Some(n) if (0.0..=0.5).contains(&n) => material.spread = n as f32,
                        _ => self.at(value, "`spread` is a number from 0 to 0.5"),
                    },
                    ("glows", Some(Value::Flag(glows))) => material.glows = glows,
                    ("glows", Some(_)) => self.at(value, "`glows` is true or false"),
                    ("clear", Some(got)) => match got.number() {
                        Some(n) if (0.0..=1.0).contains(&n) => material.clear = n as f32,
                        _ => self.at(value, "`clear` is a number from 0 to 1"),
                    },
                    ("wettable", Some(Value::Flag(wet))) => material.wettable = Some(wet),
                    ("wettable", Some(_)) => self.at(value, "`wettable` is true or false"),
                    ("crease", Some(got)) => match got.number() {
                        Some(n) if (0.0..=180.0).contains(&n) => material.crease = n as f32,
                        _ => self.at(value, "`crease` is an angle from 0 to 180 degrees"),
                    },
                    ("waves", Some(Value::Flag(waves))) => material.waves = waves,
                    ("waves", Some(_)) => self.at(value, "`waves` is true or false"),
                    ("weight", Some(got)) => match got.number() {
                        Some(n) if (0.01..=1e5).contains(&n) => material.weight = n as f32,
                        _ => self.at(
                            value,
                            "`weight` is kilograms in a cubic metre, from 0.01 to 100000",
                        ),
                    },
                    ("grip", Some(got)) => match got.number() {
                        Some(n) if (0.0..=10.0).contains(&n) => material.grip = n as f32,
                        _ => self.at(value, "`grip` is a number from 0 to 10"),
                    },
                    (name @ ("bounce" | "hard" | "rough" | "metal" | "round"), Some(got)) => {
                        match got.number() {
                            Some(n) if (0.0..=1.0).contains(&n) => {
                                let to = match name {
                                    "bounce" => &mut material.bounce,
                                    "hard" => &mut material.hard,
                                    "rough" => &mut material.rough,
                                    "metal" => &mut material.metal,
                                    _ => &mut material.round,
                                };
                                *to = n as f32;
                            }
                            _ => self.at(value, &format!("`{name}` is a number from 0 to 1")),
                        }
                    }
                    ("colour" | "pattern" | "detail", _) => {}
                    (odd, _) => self.at(key, &format!("a material has no `{odd}`")),
                }
            }
            // Start bare metal with smooth cut faces, retaining authored sharp edges.
            if material.metal >= 0.5 && !inner.contains_key("crease") {
                material.crease = 38.;
            }
            if all.insert(name.clone(), material).is_some() || named.contains_key(&name) {
                self.at(key, &format!("there are two materials called `{name}`"));
            }
        }
        let most = Materials::MOST - palette::all().len();
        if all.len() > most {
            self.fault(None, format!("there can be {most} materials"));
        }
    }

    fn actions(&mut self, table: &Table) -> Vec<Action> {
        let mut all = Vec::new();
        for (name, value) in table.iter() {
            let Some(inner) = value.get_ref().as_table() else {
                self.at(value, "an action is a table");
                continue;
            };
            self.only(
                inner,
                &["kind", "hint", "keys", "pad", "touch", "mouse"],
                "",
            );
            let kind = self.text(inner, "kind", false);
            if let Some(odd) = kind.as_ref().filter(|k| *k != "button" && *k != "axis") {
                let text = format!("`kind` is button or axis, not {odd}");
                self.at(&inner["kind"], &text);
            }
            let name = name.get_ref().to_string();
            let axis = kind.as_deref() == Some("axis");
            let keys: Vec<String> = self
                .texts(inner, "keys")
                .iter()
                .map(|k| input::key(k))
                .collect();
            if let Some(odd) = keys.iter().find(|k| !input::is_key(k)) {
                let text =
                    format!("there is no key `{odd}`. Keys are named as KeyW, Space or ArrowUp.");
                self.at(&inner["keys"], &text);
            }
            if axis && !matches!(keys.len(), 0 | 2) {
                self.at(&inner["keys"], "an axis has two keys: back and on");
            }
            let pad = self.text(inner, "pad", false);
            if let Some(odd) = pad.as_ref().filter(|p| !input::on_pad(p)) {
                let all = [&input::BUTTONS[..], &input::AXES[..]].concat().join(", ");
                self.at(
                    &inner["pad"],
                    &format!("there is no `{odd}`. There are {all}."),
                );
            }
            let touch = self.text(inner, "touch", false);
            if touch
                .as_ref()
                .is_some_and(|t| !input::TOUCH.contains(&t.as_str()))
            {
                self.at(
                    &inner["touch"],
                    &format!("`touch` is one of {}", input::TOUCH.join(", ")),
                );
            }
            let mouse = self.text(inner, "mouse", false);
            if mouse
                .as_ref()
                .is_some_and(|m| !input::MOUSE.contains(&m.as_str()))
            {
                self.at(
                    &inner["mouse"],
                    &format!("`mouse` is one of {}", input::MOUSE.join(", ")),
                );
            }
            all.push(Action {
                hint: self
                    .text(inner, "hint", false)
                    .unwrap_or_else(|| name.clone()),
                axis,
                keys,
                pad,
                touch,
                mouse,
                name,
            });
        }
        all
    }

    /// Looks at a script word by word, before Koto does. False if Koto would need too much of the
    /// machine's stack for it.
    fn words(&mut self) -> bool {
        let (mut depth, mut row, mut line) = (0usize, 0, Vec::new());
        for word in Lexer::new(self.text) {
            let (token, at) = (word.token, Some(word.line() + 1));
            match token {
                Token::Whitespace | Token::CommentSingle | Token::CommentMulti => continue,
                Token::RoundOpen | Token::SquareOpen | Token::CurlyOpen | Token::StringStart(_) => {
                    depth += 1;
                }
                Token::RoundClose | Token::SquareClose | Token::CurlyClose | Token::StringEnd => {
                    depth = depth.saturating_sub(1);
                }
                _ => {}
            }
            row = if matches!(token, Token::Comma | Token::NewLine) {
                0
            } else {
                row + 1
            };
            if depth > 50 || row > 400 || word.indent > 200 {
                self.fault(at, "too much is within each other here for Koto");
                return false;
            }
            if token == Token::NewLine {
                line.clear();
            } else if line.len() < 2 {
                line.push((token, word.slice(self.text), word.indent));
            }
            if let [(Token::Id, name, 0), (Token::Assign, ..)] = line[..]
                && name.starts_with("on_")
                && token == Token::Assign
            {
                let text = format!("no message would reach this: write `export {name} = …`");
                self.fault(at, text);
            }
        }
        true
    }

    fn script(&mut self, path: &str) {
        let fits = |c: char| c.is_ascii_alphanumeric() || "/_-.".contains(c);
        if !path.chars().all(fits) {
            self.fault(None, "the name of a script has letters, digits, - and _");
            return;
        }
        if !self.words() {
            return;
        }
        let settings = CompilerSettings::default();
        let path = Some(path.into());
        if let Err(error) = ModuleLoader::default().compile_script(self.text, path, settings) {
            let line = error.source.as_ref().map(|s| s.span.start.line + 1);
            self.fault(line, error.error.to_string());
        }
    }
}

/// The texts in tables within each other, by their whole names.
fn texts<'t, 'a>(
    name: &str,
    value: &'t Spanned<DeValue<'a>>,
    found: &mut Vec<(String, &'t Spanned<DeValue<'a>>, Option<String>)>,
) {
    match value.get_ref().as_table() {
        Some(inner) => inner.iter().for_each(|(key, value)| {
            texts(&format!("{name}.{}", key.get_ref()), value, found);
        }),
        None => {
            let text = value.get_ref().as_str().map(str::to_owned);
            found.push((name.to_owned(), value, text));
        }
    }
}

/// As #rrggbb.
pub(crate) fn colour_of(text: &str) -> Option<[u8; 3]> {
    let digits = text.strip_prefix('#')?;
    let fits = digits.len() == 6 && digits.bytes().all(|b| b.is_ascii_hexdigit());
    let all = u32::from_str_radix(digits, 16).ok().filter(|_| fits)?;
    Some([16, 8, 0].map(|by| (all >> by) as u8))
}
