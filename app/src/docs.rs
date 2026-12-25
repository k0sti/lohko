//! The person's own files, for apps that they allow it. Only text, and only in one folder.

use std::{
    fs, io,
    path::{Path, PathBuf},
};

use crate::{
    App,
    outside::{Answer, MOST_TEXT, Wish, is_path, version_of},
};

/// Names of one folder that an app gets.
const MOST_NAMES: usize = 10_000;

/// The folder that all paths count from.
pub struct Docs(PathBuf);

impl Docs {
    pub fn new(folder: &Path) -> io::Result<Self> {
        Ok(Self(fs::canonicalize(folder)?))
    }

    /// Lets an app have the folders of these names, which it must ask for. Where it asks and gets
    /// nothing, the person is told how to allow it.
    pub fn for_app(
        app: &mut App,
        folder: Option<&Path>,
        names: &[&str],
    ) -> Result<Option<Self>, String> {
        let asks = app.asks();
        let known = |n: &str| asks.contains_key(n) || app.reasons().contains_key(n);
        if let Some(name) = names.iter().find(|n| !known(n)) {
            return Err(format!("the app doesn't ask for `{name}`"));
        }
        for (name, why) in app
            .reasons()
            .iter()
            .filter(|(n, _)| !names.contains(&n.as_str()))
        {
            eprintln!("It asks for {name}: {why}. --allow {name} lets it.");
        }
        for (name, writes) in asks.iter().filter(|(n, _)| !names.contains(&n.as_str())) {
            let does = if *writes { "read and write" } else { "read" };
            eprintln!(
                "It would like to {does} files in `{name}`: --docs FOLDER --allow {name} lets it."
            );
        }
        if folder.is_none() && names.iter().any(|n| asks.contains_key(*n)) {
            return Err("--docs says where your files are".into());
        }
        let docs = folder
            .map(|folder| Self::new(folder).map_err(|e| format!("{}: {e}", folder.display())));
        names.iter().for_each(|name| app.allow(name, true));
        docs.transpose()
    }

    /// Does what the scripts of an app have asked for. For those that ask for nothing but files.
    pub fn tend(&self, app: &mut App) {
        for (number, wish) in app.take_wishes() {
            app.answer(number, self.fulfil(&wish));
        }
    }

    pub fn fulfil(&self, wish: &Wish) -> Answer {
        let done = match wish {
            Wish::Read { path } => self.read(path).map(|text| Answer::Read {
                version: text.as_deref().map(version_of),
                text,
            }),
            Wish::Write {
                path,
                text,
                version,
            } => self.write(path, text, version.as_deref()),
            Wish::List { folder } => self.list(folder),
            _ => Err("that is not a file".into()),
        };
        done.unwrap_or_else(Answer::Refused)
    }

    /// Where it is on the disk. Links could lead anywhere, so none is followed.
    fn find(&self, path: &str) -> Result<PathBuf, String> {
        if !is_path(path) {
            return Err(format!("`{path}` is not a path"));
        }
        let mut all = self.0.clone();
        for part in path.split('/') {
            all.push(part);
            if fs::symlink_metadata(&all).is_ok_and(|m| m.is_symlink()) {
                return Err(format!("`{path}` is a link to somewhere else"));
            }
        }
        Ok(all)
    }

    fn read(&self, path: &str) -> Result<Option<String>, String> {
        let file = self.find(path)?;
        let named = |e: io::Error| format!("`{path}`: {e}");
        match fs::metadata(&file) {
            Err(e) if e.kind() == io::ErrorKind::NotFound => return Ok(None),
            Err(e) => return Err(named(e)),
            Ok(m) if !m.is_file() => return Err(format!("`{path}` is not a file")),
            Ok(m) if m.len() > MOST_TEXT as u64 => return Err(format!("`{path}` is too large")),
            Ok(_) => {}
        }
        let bytes = fs::read(&file).map_err(named)?;
        let text = String::from_utf8(bytes).map_err(|_| format!("`{path}` is not text"))?;
        Ok(Some(text))
    }

    fn write(&self, path: &str, text: &str, version: Option<&str>) -> Result<Answer, String> {
        let now = self.read(path)?.map(|t| version_of(&t));
        if now.as_deref() != version {
            return Err(format!("`{path}` has changed meanwhile"));
        }
        let file = self.find(path)?;
        let named = |e: io::Error| format!("`{path}`: {e}");
        if let Some(folder) = file.parent() {
            fs::create_dir_all(folder).map_err(named)?;
        }
        // There is never half of one.
        let name = file.file_name().unwrap_or_default().to_string_lossy();
        let new = file.with_file_name(format!(".{name}.new"));
        fs::write(&new, text)
            .and_then(|()| fs::rename(&new, &file))
            .map_err(named)?;
        Ok(Answer::Written {
            version: version_of(text),
        })
    }

    fn list(&self, folder: &str) -> Result<Answer, String> {
        let path = self.find(folder)?;
        let entries = match fs::read_dir(path) {
            Err(e) if e.kind() == io::ErrorKind::NotFound => {
                return Ok(Answer::Listed { names: Vec::new() });
            }
            other => other.map_err(|e| format!("`{folder}`: {e}"))?,
        };
        let mut names = Vec::new();
        for entry in entries.flatten() {
            let (Ok(kind), Ok(name)) = (entry.file_type(), entry.file_name().into_string()) else {
                continue;
            };
            if is_path(&name) && !kind.is_symlink() && names.len() < MOST_NAMES {
                names.push(if kind.is_dir() { name + "/" } else { name });
            }
        }
        names.sort();
        Ok(Answer::Listed { names })
    }
}
