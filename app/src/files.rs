//! The files of an app or a kit, as they were when it was opened.

use std::{
    collections::BTreeMap,
    fmt, fs,
    path::{Path, PathBuf},
    sync::Arc,
};

use serde::{Deserialize, Serialize};

use crate::package::{self, Package};

/// What is wrong in a file.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub struct Fault {
    pub file: String,
    pub line: Option<u32>,
    pub text: String,
}

impl Fault {
    pub(crate) fn new(file: impl Into<String>, text: impl Into<String>) -> Self {
        Self {
            file: file.into(),
            line: None,
            text: text.into(),
        }
    }
}

impl fmt::Display for Fault {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self.line {
            Some(line) => write!(f, "{}:{line}: {}", self.file, self.text),
            None => write!(f, "{}: {}", self.file, self.text),
        }
    }
}

/// Folders that belong to the interface. All else in the folder is left alone.
const FOLDERS: [&str; 10] = [
    "data", "input", "models", "nodes", "rules", "screen", "scripts", "shapes", "sounds", "tests",
];
const TEXTS: [&str; 3] = ["json", "koto", "toml"];
const SOUNDS: [&str; 2] = ["ogg", "wav"];
/// In screen/: pictures and fonts.
const SEEN: [&str; 2] = ["png", "ttf"];
/// In models/: bodies that bend.
pub(crate) const FIGURE: &str = "figure";
/// In data/: maps that land follows.
pub(crate) const LAND: &str = "land";
const MOST_SOUNDS: usize = 512;
/// Of sounds and pictures.
const MOST_BYTES: u64 = 64 << 20;
const MOST_FILES: usize = 128;
const MOST_IN_FILE: u64 = 64 << 10;
const MOST_IN_ALL: u64 = 4 << 20;
const DEEPEST: usize = 8;

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Files {
    /// What the folder is called, for faults.
    pub folder: String,
    pub texts: BTreeMap<String, String>,
    /// The bytes of those that are no text: in sounds/, pictures in screen/, figures in
    /// models/, and maps of land in data/.
    pub bytes: BTreeMap<String, Arc<[u8]>>,
}

impl Files {
    /// From paths, as `scripts/app.koto`, and their texts. Those outside the interface's folders
    /// are left out.
    pub fn from_texts(
        folder: &str,
        texts: impl IntoIterator<Item = (String, String)>,
    ) -> Result<Self, Vec<Fault>> {
        let texts = texts.into_iter().filter(|(path, _)| belongs(path));
        let files = Self {
            folder: folder.to_owned(),
            texts: texts.collect(),
            bytes: BTreeMap::new(),
        };
        let mut faults = Vec::new();
        let sizes = files.texts.iter().map(|(p, t)| (p.clone(), t.len() as u64));
        limits(folder, sizes, &mut faults);
        if faults.is_empty() {
            Ok(files)
        } else {
            Err(faults)
        }
    }

    /// With sounds and pictures, as `sounds/bell.ogg` and `screen/drill.png`. Other files are left
    /// out.
    pub fn with_bytes(
        mut self,
        all: impl IntoIterator<Item = (String, Vec<u8>)>,
    ) -> Result<Self, Vec<Fault>> {
        let all = all.into_iter().filter(|(path, _)| has_bytes(path));
        self.bytes = all.map(|(p, bytes)| (p, bytes.into())).collect();
        let mut faults = Vec::new();
        let sizes = self.bytes.values().map(|b| b.len() as u64);
        byte_limits(&self.folder, sizes, &mut faults);
        if faults.is_empty() {
            Ok(self)
        } else {
            Err(faults)
        }
    }

    /// Links are not followed: they could lead to any file of the person.
    pub fn from_folder(path: &Path) -> Result<Self, Vec<Fault>> {
        let folder = path.file_name().unwrap_or(path.as_os_str());
        let folder = folder.to_string_lossy().into_owned();
        let mut found = Vec::new();
        let mut faults = Vec::new();
        for name in [package::APP, package::KIT] {
            if fs::symlink_metadata(path.join(name)).is_ok_and(|m| m.is_file()) {
                found.push(name.to_owned());
            }
        }
        for name in FOLDERS {
            if let Err(error) = walk(path, name, 1, &mut found) {
                faults.push(Fault::new(name, error.to_string()));
            }
        }
        let size = |p: &String| fs::metadata(path.join(p)).map_or(0, |m| m.len());
        let heard: Vec<String> = found.extract_if(.., |p| has_bytes(p)).collect();
        byte_limits(&folder, heard.iter().map(size), &mut faults);
        limits(
            &folder,
            found.iter().map(|p| (p.clone(), size(p))),
            &mut faults,
        );
        if !faults.is_empty() {
            return Err(faults);
        }
        let mut texts = BTreeMap::new();
        for name in found {
            match fs::read_to_string(path.join(&name)) {
                Ok(text) => _ = texts.insert(name, text),
                Err(error) => faults.push(Fault::new(name, error.to_string())),
            }
        }
        let mut all = BTreeMap::new();
        for name in heard {
            match fs::read(path.join(&name)) {
                Ok(bytes) => _ = all.insert(name, bytes.into()),
                Err(error) => faults.push(Fault::new(name, error.to_string())),
            }
        }
        if faults.is_empty() {
            Ok(Self {
                folder,
                texts,
                bytes: all,
            })
        } else {
            Err(faults)
        }
    }
}

fn belongs(path: &str) -> bool {
    let known = match path.split_once('/') {
        Some((folder, _)) => FOLDERS.contains(&folder),
        None => path == package::APP || path == package::KIT,
    };
    let text = path
        .rsplit_once('.')
        .is_some_and(|(_, end)| TEXTS.contains(&end));
    known && text && path.split('/').all(|part| !part.starts_with('.'))
}

impl Files {
    pub(crate) fn is_kit_of(&self, uses: &[String]) -> bool {
        let id = self.texts.get(package::KIT).and_then(|t| package::id_of(t));
        id.is_some_and(|id| uses.contains(&id))
    }
}

fn has_bytes(path: &str) -> bool {
    let end = path.rsplit_once('.').map_or("", |(_, end)| end);
    let sound = path.starts_with("sounds/") && SOUNDS.contains(&end);
    let figure = path.starts_with("models/") && end == FIGURE;
    let map = path.starts_with("data/") && end == LAND;
    (sound || figure || map || path.starts_with("screen/") && SEEN.contains(&end))
        && path.split('/').all(|part| !part.starts_with('.'))
}

fn byte_limits(folder: &str, sizes: impl Iterator<Item = u64>, faults: &mut Vec<Fault>) {
    let sizes: Vec<u64> = sizes.collect();
    if sizes.len() > MOST_SOUNDS {
        let count = sizes.len();
        let text = format!("has {count} sounds, pictures and figures, and can have {MOST_SOUNDS}");
        faults.push(Fault::new(folder, text));
    }
    let all: u64 = sizes.iter().sum();
    if all > MOST_BYTES {
        let text =
            format!("has {all} bytes of sounds, pictures and figures, and can have {MOST_BYTES}");
        faults.push(Fault::new(folder, text));
    }
}

fn walk(root: &Path, at: &str, depth: usize, found: &mut Vec<String>) -> std::io::Result<()> {
    let path = root.join(at);
    if !fs::symlink_metadata(&path).is_ok_and(|m| m.is_dir()) || depth > DEEPEST {
        return Ok(());
    }
    for entry in fs::read_dir(path)? {
        let entry = entry?;
        let Ok(name) = entry.file_name().into_string() else {
            continue;
        };
        let name = format!("{at}/{name}");
        let kind = entry.file_type()?;
        if kind.is_dir() {
            walk(root, &name, depth + 1, found)?;
        } else if kind.is_file() && (belongs(&name) || has_bytes(&name)) {
            found.push(name);
        }
    }
    Ok(())
}

fn limits(folder: &str, files: impl Iterator<Item = (String, u64)>, faults: &mut Vec<Fault>) {
    let (mut count, mut all) = (0, 0);
    for (path, size) in files {
        count += 1;
        all += size;
        if size > MOST_IN_FILE {
            let text = format!("is {size} bytes, and can have {MOST_IN_FILE}");
            faults.push(Fault::new(path, text));
        }
    }
    if count > MOST_FILES {
        let text = format!("has {count} text files, and can have {MOST_FILES}");
        faults.push(Fault::new(folder, text));
    }
    if all > MOST_IN_ALL {
        let text = format!("has {all} bytes of text, and can have {MOST_IN_ALL}");
        faults.push(Fault::new(folder, text));
    }
}

/// The folders beside the app's that are kits with one of these ids.
pub fn find_kits(app: &Path, ids: &[String]) -> Result<Vec<Files>, Vec<Fault>> {
    let full = fs::canonicalize(app).unwrap_or(app.to_owned());
    let Some(Ok(beside)) = full.parent().map(fs::read_dir) else {
        return Ok(Vec::new());
    };
    let mut folders: Vec<PathBuf> = beside.flatten().map(|e| e.path()).collect();
    folders.sort();
    let mut kits = Vec::new();
    let mut faults = Vec::new();
    for folder in folders {
        let path = folder.join(package::KIT);
        let small = fs::symlink_metadata(&path).is_ok_and(|m| m.is_file() && m.len() < 1 << 16);
        let text = small.then(|| fs::read_to_string(path).ok()).flatten();
        let Some(id) = text.and_then(|t| package::id_of(&t)) else {
            continue;
        };
        if ids.contains(&id) {
            match Files::from_folder(&folder) {
                Ok(files) => kits.push(files),
                Err(more) => faults.extend(more.into_iter().map(|f| Fault {
                    file: format!("{id}/{}", f.file),
                    ..f
                })),
            }
        }
    }
    if faults.is_empty() {
        Ok(kits)
    } else {
        Err(faults)
    }
}

/// An app with the kits it uses, which are looked for beside it.
pub fn open_folder(path: &Path) -> Result<Package, Vec<Fault>> {
    let (app, kits) = open_files(path)?;
    Package::load(app, kits)
}

/// Writes a save. There is never half of one, whatever happens meanwhile.
pub fn write_save(file: &Path, app: &crate::App) -> std::io::Result<()> {
    write_copied(file, &app.copied())
}

/// The same of a copy.
pub fn write_copied(file: &Path, copied: &crate::Copied) -> std::io::Result<()> {
    let new = file.with_extension("new");
    fs::write(&new, copied.text())?;
    fs::rename(new, file)
}

/// The files of an app, and of the kits it uses.
pub fn open_files(path: &Path) -> Result<(Files, Vec<Files>), Vec<Fault>> {
    let app = Files::from_folder(path)?;
    let uses = app.texts.get(package::APP).map(|t| package::uses_of(t));
    let kits = find_kits(path, &uses.unwrap_or_default())?;
    Ok((app, kits))
}
