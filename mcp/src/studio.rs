//! `paint` and `make`: new things for the shelf. The studio does the work, on this computer or on
//! another one, in its own time. An AI goes on meanwhile, and hears by `wait` what is ready.

use std::{
    collections::BTreeMap,
    fs,
    os::unix::process::CommandExt,
    path::{Path, PathBuf},
    process::{Command, Stdio},
    sync::{Arc, Condvar, Mutex, MutexGuard, PoisonError},
    thread,
    time::{Duration, Instant},
};

use serde_json::{Value as Json, json};

use crate::{
    drawer, sight, things,
    tools::{Asked, Told},
    world::World,
};

/// Pictures and things that wait at once.
const MOST_WAITING: usize = 12;
const MOST_WORDS: usize = 500;
/// Pixels along a side of a picture, as an AI sees it.
const SEEN: usize = 512;
/// Where the shelf has its pictures, so no thing can have this name.
const PICTURES: &str = "pictures";
/// How the studio is asked, in its folder.
const ASK: &str = "LD_LIBRARY_PATH=\"/run/opengl-driver/lib:${LD_LIBRARY_PATH:-}\" \
                   uv run --locked python make.py";

/// What the studio is asked with. Files are in the folder of what goes in, or of what comes out.
enum Arg {
    Text(String),
    In(String),
    Out(&'static str),
}

/// Where the studio is, and what it is asked with.
pub struct Studio {
    host: Option<String>,
    folder: String,
    ask: String,
}

impl Studio {
    /// `FOLDER`, or `HOST:FOLDER` for another computer that `ssh` gets into without a question.
    pub fn new(at: &str) -> Result<Self, String> {
        let (host, folder) = match at.split_once(':') {
            Some((host, folder)) => (Some(host.to_owned()), folder.to_owned()),
            None => {
                let folder = fs::canonicalize(at).map_err(|e| format!("{at}: {e}"))?;
                (None, folder.to_string_lossy().into_owned())
            }
        };
        if folder.is_empty()
            || host
                .as_ref()
                .is_some_and(|h| h.is_empty() || h.starts_with('-'))
        {
            return Err("a studio is FOLDER or HOST:FOLDER".into());
        }
        let ask = ASK.to_owned();
        Ok(Self { host, folder, ask })
    }

    /// With another program in place of the usual one.
    pub fn asked_with(self, ask: &str) -> Self {
        Self {
            ask: ask.to_owned(),
            ..self
        }
    }

    /// Asks it with the files of the folder `with`, and gets what it made into the folder `out`.
    fn command(&self, with: &Path, out: &Path, args: &[Arg]) -> Command {
        let place = |arg: &Arg| match arg {
            Arg::Text(text) => quoted(text),
            Arg::In(file) => format!("\"$at\"/in/{}", quoted(file)),
            Arg::Out(file) => format!("\"$at\"/out/{}", quoted(file)),
        };
        let args: Vec<String> = args.iter().map(place).collect();
        // What it says goes the way of faults, as the files come on its output.
        let there = format!(
            "set -e; at=$(mktemp -d); trap 'rm -rf \"$at\"' EXIT; mkdir \"$at/in\" \"$at/out\"; \
             tar x -C \"$at/in\"; cd {}; {} {} </dev/null >&2; tar c -C \"$at/out\" .",
            quoted(&self.folder),
            self.ask,
            args.join(" ")
        );
        let there = format!("bash -c {}", quoted(&there));
        let there = match &self.host {
            Some(host) => format!(
                "ssh -o BatchMode=yes -o ServerAliveInterval=30 {} {}",
                quoted(host),
                quoted(&there)
            ),
            None => there,
        };
        let mut command = Command::new("bash");
        command.arg("-c").arg(format!(
            "set -o pipefail; tar c -C {} . | {there} | tar x -C {}",
            quoted(&with.to_string_lossy()),
            quoted(&out.to_string_lossy())
        ));
        command
    }
}

/// As one word of a shell.
fn quoted(text: &str) -> String {
    format!("'{}'", text.replace('\'', r"'\''"))
}

enum What {
    /// One picture for each number.
    Pictures {
        numbers: Vec<usize>,
        words: String,
        old: Option<usize>,
    },
    Thing {
        name: String,
        picture: usize,
        high: f64,
        words: String,
    },
}

enum State {
    Waits,
    Runs(Instant),
    Ready,
    Failed(String),
}

struct Job {
    what: What,
    state: State,
    /// Has the AI heard how it ended?
    told: bool,
}

impl Job {
    fn is_open(&self) -> bool {
        matches!(self.state, State::Waits | State::Runs(_))
    }

    fn name(&self) -> String {
        match &self.what {
            What::Pictures { numbers, .. } => {
                let all: Vec<String> = numbers.iter().map(usize::to_string).collect();
                format!("picture {}", all.join(" and "))
            }
            What::Thing { name, .. } => format!("thing `{name}`"),
        }
    }
}

#[derive(Default)]
struct Desk {
    jobs: Vec<Job>,
    /// The program that runs now.
    runs: Option<u32>,
    ends: bool,
}

type Shared = Arc<(Mutex<Desk>, Condvar)>;

fn lock(shared: &Shared) -> MutexGuard<'_, Desk> {
    shared.0.lock().unwrap_or_else(PoisonError::into_inner)
}

/// What asks the studio, one thing after the other.
pub struct Maker {
    shelf: PathBuf,
    shared: Shared,
}

impl Maker {
    pub fn new(studio: Studio, shelf: &Path) -> Result<Self, String> {
        let shelf = fs::canonicalize(shelf).map_err(|e| format!("{}: {e}", shelf.display()))?;
        let shared = Shared::default();
        let (work, at) = (shared.clone(), shelf.clone());
        thread::spawn(move || run(&work, &studio, &at));
        Ok(Self { shelf, shared })
    }

    fn add(&self, all: Vec<What>) -> Result<(), String> {
        let mut desk = lock(&self.shared);
        let waiting = desk.jobs.iter().filter(|j| j.is_open()).count();
        if waiting + all.len() > MOST_WAITING {
            return Err(format!(
                "{waiting} are waiting already. `wait` until some are ready"
            ));
        }
        desk.jobs.extend(all.into_iter().map(|what| Job {
            what,
            state: State::Waits,
            told: false,
        }));
        self.shared.1.notify_all();
        Ok(())
    }
}

impl Drop for Maker {
    /// Nobody would hear of what still runs.
    fn drop(&mut self) {
        let mut desk = lock(&self.shared);
        desk.ends = true;
        if let Some(id) = desk.runs {
            // It leads a group, with all that it has started.
            _ = Command::new("kill")
                .args(["--", &format!("-{id}")])
                .status();
        }
        self.shared.1.notify_all();
    }
}

fn run(shared: &Shared, studio: &Studio, shelf: &Path) {
    let mut desk = lock(shared);
    while !desk.ends {
        // Pictures first: they are quick, and an AI has to see them before it goes on.
        let waits = |j: &Job| matches!(j.state, State::Waits);
        let next = desk
            .jobs
            .iter()
            .position(|j| waits(j) && matches!(j.what, What::Pictures { .. }))
            .or_else(|| desk.jobs.iter().position(waits));
        let Some(at) = next else {
            desk = shared.1.wait(desk).unwrap_or_else(PoisonError::into_inner);
            continue;
        };
        desk.jobs[at].state = State::Runs(Instant::now());
        let done = begin(&desk.jobs[at].what, studio, shelf).map(|(child, folder)| {
            desk.runs = Some(child.id());
            (child, folder)
        });
        drop(desk);
        let done = done.and_then(|(child, folder)| {
            let done = child.wait_with_output().map_err(|e| e.to_string());
            lock(shared).runs = None;
            let done = done?;
            if !done.status.success() {
                let said = String::from_utf8_lossy(&done.stderr);
                let last = said
                    .lines()
                    .rfind(|l| !l.trim().is_empty() && !l.starts_with("tar: "))
                    .unwrap_or("it didn't say why");
                return Err(sight::short(last, 300));
            }
            Ok(folder)
        });
        desk = lock(shared);
        let done = done.and_then(|folder| keep(&desk.jobs[at].what, &folder, shelf));
        _ = fs::remove_dir_all(shelf.join(PICTURES).join("work"));
        desk.jobs[at].state = match done {
            Ok(()) => State::Ready,
            Err(text) => State::Failed(text),
        };
        shared.1.notify_all();
    }
}

fn picture(shelf: &Path, number: usize) -> PathBuf {
    shelf.join(PICTURES).join(format!("{number}.png"))
}

/// Starts the studio on something. Gives the folder that it is made in, too.
fn begin(
    what: &What,
    studio: &Studio,
    shelf: &Path,
) -> Result<(std::process::Child, PathBuf), String> {
    let work = shelf.join(PICTURES).join("work");
    _ = fs::remove_dir_all(&work);
    let [with, out] = ["in", "out"].map(|n| work.join(n));
    for folder in [&with, &out] {
        fs::create_dir_all(folder).map_err(|e| e.to_string())?;
    }
    let copy = |number: usize, name: &str| {
        let from = picture(shelf, number);
        fs::copy(&from, with.join(format!("{name}.png"))).map_err(|e| e.to_string())?;
        // What it was made with goes along, if it is known.
        _ = fs::copy(
            from.with_extension("json"),
            with.join(format!("{name}.json")),
        );
        Ok::<_, String>(())
    };
    let text = |t: &str| Arg::Text(t.to_owned());
    let args = match what {
        What::Pictures {
            numbers,
            words,
            old,
        } => {
            let tries = numbers.len().to_string();
            let mut args = vec![text("picture"), Arg::Out("picture.png"), text(words)];
            args.extend([text("--tries"), Arg::Text(tries)]);
            if let Some(old) = old {
                copy(*old, "old")?;
                args.extend([text("--old"), Arg::In("old.png".into())]);
            }
            args
        }
        What::Thing {
            name,
            picture,
            high,
            words,
        } => {
            copy(*picture, name)?;
            let from = Arg::In(format!("{name}.png"));
            let high = Arg::Text(high.to_string());
            vec![
                text("model"),
                from,
                high,
                Arg::Out(""),
                text("--words"),
                text(words),
            ]
        }
    };
    let child = studio
        .command(&with, &out, &args)
        .process_group(0)
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::piped())
        .spawn()
        .map_err(|e| e.to_string())?;
    Ok((child, out))
}

/// Puts what came onto the shelf.
fn keep(what: &What, out: &Path, shelf: &Path) -> Result<(), String> {
    let put = |from: PathBuf, to: PathBuf| fs::rename(from, to).map_err(|e| e.to_string());
    match what {
        What::Pictures { numbers, .. } => {
            for (i, number) in numbers.iter().enumerate() {
                let from = match i {
                    0 => out.join("picture.png"),
                    _ => out.join(format!("picture-{}.png", i + 1)),
                };
                // Some may have failed.
                if from.exists() {
                    let to = picture(shelf, *number);
                    put(from.with_extension("json"), to.with_extension("json"))?;
                    put(from, to)?;
                }
            }
            Ok(())
        }
        What::Thing { name, .. } => {
            things::find(Some(out), name)?.files()?;
            put(out.join(name), shelf.join(name))
        }
    }
}

/// A picture as an AI sees it: not larger than it needs, and on grey where it is clear.
fn seen(file: &Path) -> Result<Vec<u8>, String> {
    let fault = |e: &dyn std::fmt::Display| format!("{}: {e}", file.display());
    let data = fs::File::open(file).map_err(|e| fault(&e))?;
    let mut decoder = png::Decoder::new(std::io::BufReader::new(data));
    decoder.set_transformations(png::Transformations::normalize_to_color8());
    let mut reader = decoder.read_info().map_err(|e| fault(&e))?;
    let size = reader
        .output_buffer_size()
        .ok_or_else(|| fault(&"too large"))?;
    let mut all = vec![0; size];
    let about = reader.next_frame(&mut all).map_err(|e| fault(&e))?;
    let signs = about.color_type.samples();
    let [wide, high] = [about.width, about.height].map(|n| n as usize);
    let step = wide.max(high).div_ceil(SEEN).max(1);
    let to = [wide / step, high / step];
    let mut rows = Vec::with_capacity(to[0] * to[1] * 3);
    for y in 0..to[1] {
        for x in 0..to[0] {
            let mut sum = [0; 3];
            for (dx, dy) in (0..step * step).map(|i| (i % step, i / step)) {
                let pixel = &all[((y * step + dy) * wide + x * step + dx) * signs..][..signs];
                let (colour, clear) = match pixel {
                    [g] => ([*g; 3], 255),
                    [g, a] => ([*g; 3], *a),
                    [r, g, b] => ([*r, *g, *b], 255),
                    [r, g, b, a, ..] => ([*r, *g, *b], *a),
                    [] => return Err(fault(&"it has no colours")),
                };
                for (sum, c) in sum.iter_mut().zip(colour) {
                    let clear = u32::from(clear);
                    *sum += (u32::from(c) * clear + 200 * (255 - clear)) / 255;
                }
            }
            rows.extend(sum.map(|s| (s / (step * step) as u32) as u8));
        }
    }
    drawer::png(&rows, to)
}

/// The pictures on the shelf, by number, with the words of each.
fn pictures(shelf: &Path) -> BTreeMap<usize, String> {
    let files = fs::read_dir(shelf.join(PICTURES))
        .into_iter()
        .flatten()
        .flatten();
    let one = |file: fs::DirEntry| {
        let path = file.path();
        let number = path.file_stem()?.to_str()?.parse().ok()?;
        if path.extension()? != "png" {
            return None;
        }
        let told = fs::read_to_string(path.with_extension("json")).unwrap_or_default();
        let told: Json = serde_json::from_str(&told).unwrap_or_default();
        let words = told.get("words").and_then(Json::as_str).unwrap_or("");
        Some((number, sight::short(words, 200)))
    };
    files.filter_map(one).collect()
}

/// Lines for `find`.
pub fn list(shelf: Option<&Path>) -> Vec<String> {
    let all = shelf.map(pictures).unwrap_or_default();
    all.iter()
        .rev()
        .map(|(n, words)| format!("picture {n}: \"{words}\""))
        .collect()
}

fn words(asked: &Asked) -> Result<Option<String>, String> {
    let Some(words) = asked.text("words")? else {
        return Ok(None);
    };
    if words.chars().count() > MOST_WORDS {
        return Err(format!("`words` has at most {MOST_WORDS} signs"));
    }
    let words: String = words
        .chars()
        .map(|c| if c.is_control() { ' ' } else { c })
        .collect();
    let words = words.trim();
    // It would be read as something else than words.
    if words.is_empty() || words.starts_with('-') {
        return Err("`words` says what it is, such as: a small red wooden boat".into());
    }
    Ok(Some(words.to_owned()))
}

fn whole(asked: &Asked, name: &str) -> Result<Option<usize>, String> {
    let number = asked.number(name)?;
    let whole = |n: f64| (n >= 1.0 && n.fract() == 0.0).then_some(n as usize);
    number
        .map(|n| whole(n).ok_or_else(|| format!("`{name}` is a whole number")))
        .transpose()
}

fn maker(world: &World) -> Result<&Maker, String> {
    let maker = world.maker.as_ref();
    maker.ok_or_else(|| "nothing can be painted or made here: this server has no studio".into())
}

/// The number of a picture that is there.
fn known(asked: &Asked, name: &str, maker: &Maker) -> Result<Option<usize>, String> {
    let number = whole(asked, name)?;
    match number.filter(|n| !picture(&maker.shelf, *n).exists()) {
        Some(n) => Err(format!(
            "there is no picture {n} yet. `find` pictures lists them"
        )),
        None => Ok(number),
    }
}

pub fn paint(world: &mut World, asked: &Asked) -> Result<String, String> {
    let maker = maker(world)?;
    let words = words(asked)?.ok_or("it needs `words`")?;
    let old = known(asked, "old", maker)?;
    let tries = whole(asked, "tries")?.unwrap_or(1);
    if tries > 4 {
        return Err("`tries` is from 1 to 4".into());
    }
    let last = pictures(&maker.shelf).into_keys().last().unwrap_or(0);
    // Also after those that wait.
    let given = lock(&maker.shared)
        .jobs
        .iter()
        .fold(last, |last, job| match &job.what {
            What::Pictures { numbers, .. } => numbers.iter().copied().fold(last, usize::max),
            What::Thing { .. } => last,
        });
    let numbers: Vec<usize> = (given + 1..=given + tries).collect();
    let what = What::Pictures {
        numbers,
        words,
        old,
    };
    let job = Job {
        what,
        state: State::Waits,
        told: false,
    };
    let name = job.name();
    maker.add(vec![job.what])?;
    Ok(format!(
        "It will be {name}. That takes from some seconds to some minutes, or longer if others use \
         the graphics card. Go on with something else, and `wait` to see it."
    ))
}

pub fn make(world: &mut World, asked: &Asked) -> Result<String, String> {
    let maker = maker(world)?;
    let number = known(asked, "picture", maker)?.ok_or("it needs `picture`, a number")?;
    let name = asked.text("name")?.ok_or("it needs `name`")?;
    if !things::is_name(name) || name == PICTURES {
        return Err("`name` has small letters, digits and hyphens, such as red-boat".into());
    }
    let high = asked.number("high")?.ok_or("it needs `high`, in metres")?;
    if !(0.05..=100.0).contains(&high) {
        return Err("`high` is from 0.05 to 100 metres".into());
    }
    let is_same =
        |j: &Job| j.is_open() && matches!(&j.what, What::Thing { name: n, .. } if n == name);
    let taken = maker.shelf.join(name).exists()
        || world.has_kind(name)
        || lock(&maker.shared).jobs.iter().any(is_same);
    if taken {
        return Err(format!("there is a `{name}` already. Take another name"));
    }
    let words = match words(asked)? {
        Some(words) => words,
        None => pictures(&maker.shelf)
            .remove(&number)
            .filter(|w| !w.is_empty() && !w.starts_with('-'))
            .unwrap_or_else(|| name.to_owned()),
    };
    maker.add(vec![What::Thing {
        name: name.to_owned(),
        picture: number,
        high,
        words,
    }])?;
    Ok(format!(
        "`{name}` is being made of picture {number}. That takes some minutes, or longer if others \
         use the graphics card. Go on with something else, and `wait` to see it."
    ))
}

/// A thing on the shelf in words, and drawn from its front corner and from the corner behind.
fn show(shelf: &Path, name: &str) -> Result<Told, String> {
    let text = things::find(Some(shelf), name)?.about();
    let all = ["drawn.png", "behind.png"].map(|f| shelf.join(name).join(f));
    let pictures: Vec<_> = all.iter().filter_map(|f| seen(f).ok()).collect();
    let how = match pictures.len() {
        2 => ". Drawn from its front corner, and then from behind",
        _ => ". There are no drawings of it",
    };
    Ok(Told {
        text: text + how,
        pictures,
    })
}

/// What `look` shows from the shelf.
pub fn look(world: &World, asked: &Asked) -> Result<Option<Told>, String> {
    let shelf = || world.shelf().ok_or("this server has no shelf");
    if let Some(name) = asked.text("thing")? {
        return show(shelf()?, name).map(Some);
    }
    let Some(number) = whole(asked, "picture")? else {
        return Ok(None);
    };
    let file = picture(shelf()?, number);
    if !file.exists() {
        return Err(format!(
            "there is no picture {number}. `find` pictures lists them"
        ));
    }
    let words = pictures(shelf()?).remove(&number).unwrap_or_default();
    Ok(Some(Told {
        text: format!("Picture {number}: \"{words}\""),
        pictures: vec![seen(&file)?],
    }))
}

/// Tells what has become ready, or waits for it.
pub fn wait(world: &mut World, asked: &Asked) -> Result<Told, String> {
    let maker = maker(world)?;
    let until =
        Instant::now() + Duration::from_secs_f64(asked.within("seconds", [0.0, 25.0, 50.0])?);
    let mut desk = lock(&maker.shared);
    loop {
        let is_new = |j: &Job| !j.is_open() && !j.told;
        let left = until.saturating_duration_since(Instant::now());
        if desk.jobs.iter().any(is_new) || !desk.jobs.iter().any(Job::is_open) || left.is_zero() {
            break;
        }
        let woken = maker.shared.1.wait_timeout(desk, left);
        desk = woken.unwrap_or_else(PoisonError::into_inner).0;
    }
    let (mut rows, mut pictures) = (Vec::new(), Vec::new());
    for job in &mut desk.jobs {
        let name = job.name();
        match &job.state {
            State::Waits => rows.push(format!("{name} waits for its turn.")),
            State::Runs(since) => {
                rows.push(format!(
                    "{name} is being made, for {} s now.",
                    since.elapsed().as_secs()
                ));
            }
            _ if job.told => continue,
            State::Failed(text) => rows.push(format!("{name} failed: {text}")),
            State::Ready => match &job.what {
                What::Pictures { numbers, .. } => {
                    for number in numbers {
                        match seen(&picture(&maker.shelf, *number)) {
                            Ok(png) => {
                                rows.push(format!("Picture {number} is ready."));
                                pictures.push(png);
                            }
                            Err(_) => rows.push(format!("Picture {number} came to nothing.")),
                        }
                    }
                }
                What::Thing { name, .. } => match show(&maker.shelf, name) {
                    Ok(told) => {
                        rows.push(format!("Ready to build with: {}.", told.text));
                        pictures.extend(told.pictures);
                    }
                    Err(text) => rows.push(text),
                },
            },
        }
        job.told = !job.is_open();
    }
    if rows.is_empty() {
        rows.push("Nothing is being painted or made.".into());
    }
    if pictures.len() > 1 {
        rows.push("The pictures come in this order.".into());
    }
    Ok(Told {
        text: rows.join("\n"),
        pictures,
    })
}

/// What an AI is told of the tools here: name, title, words, what goes in and what is needed.
pub fn tools() -> [(&'static str, &'static str, &'static str, Json, Json); 3] {
    let words =
        |about: &str| json!({"type": "string", "maxLength": MOST_WORDS, "description": about});
    let number = |about: &str| json!({"type": "integer", "minimum": 1, "description": about});
    [
        (
            "paint",
            "Paint",
            "Paints pictures of one single thing on a clear background, from words, to `make` a \
             thing of. Answers at once with their numbers; `wait` shows them. Say plainly what it \
             is, its colours and its main parts. Smooth, thick, simple shapes work best, as of a \
             wooden toy. Ropes, thin sails, fine patterns and whole rooms don't. For blocks of \
             walls and houses that one can go into, use `build` alone.",
            json!({
                "words": words("One thing, such as: a small red wooden boat with a white cabin"),
                "tries": {"type": "integer", "minimum": 1, "maximum": 4, "description": "How many, to pick the best. 1 if not given"},
                "old": number("A picture to go by, by its number, to change it as the words say"),
            }),
            json!(["words"]),
        ),
        (
            "make",
            "Make a thing",
            "Makes a solid model of cells from a painted picture, for the shelf. Look at the picture \
             first: only a whole, clear thing becomes a good model. Answers at once; `wait` shows \
             the thing from two sides. Then place it by `build`, with the shape `thing`.",
            json!({
                "picture": number("The number of the picture"),
                "name": {"type": "string", "description": "Small letters, digits and hyphens, such as red-boat"},
                "high": {"type": "number", "minimum": 0.05, "maximum": 100, "description": "How high it is in the world, in metres"},
                "words": words("What it is. The words of the picture if not given"),
            }),
            json!(["picture", "name", "high"]),
        ),
        (
            "wait",
            "Wait",
            "Waits until something that you `paint` or `make` is ready, and shows it. If nothing is \
             within the time, it tells what is still being made: do something else and ask again.",
            json!({
                "seconds": {"type": "number", "minimum": 0, "maximum": 50, "description": "At most so long. 25 if not given"},
            }),
            json!([]),
        ),
    ]
}
