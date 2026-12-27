//! What was done, and how it is taken back.

use lohko_app::{App, Id, Kept, Past, Value};

use crate::select::Selection;

/// How many steps are kept.
const MOST: usize = 500;

#[derive(Clone, Debug)]
pub enum Step {
    Bricks(Past),
    Property {
        id: Id,
        name: String,
        old: Option<Value>,
        new: Option<Value>,
    },
    /// A node came. It is known what it was once it has gone.
    Planted(Id, Option<Kept>),
    Pulled(Kept),
}

#[derive(Clone, Debug)]
pub struct Entry {
    pub name: String,
    pub steps: Vec<Step>,
    /// Changes of the same thing by one drag are one entry.
    pub drag: Option<u64>,
    /// What was selected before and after it, if it moves that.
    pub selected: Option<[Option<Selection>; 2]>,
}

#[derive(Default)]
pub struct History {
    pub entries: Vec<Entry>,
    /// So many of them are done.
    pub at: usize,
    /// Another one after each change.
    pub stamp: u64,
}

impl History {
    pub fn add(&mut self, name: impl Into<String>, steps: Vec<Step>) {
        if steps.is_empty() {
            return;
        }
        self.entries.truncate(self.at);
        self.entries.push(Entry {
            name: name.into(),
            steps,
            drag: None,
            selected: None,
        });
        if self.entries.len() > MOST {
            self.entries.remove(0);
        }
        self.at = self.entries.len();
        self.stamp += 1;
    }

    /// A property was changed. While a drag goes on, only its first and last values count.
    pub fn set(&mut self, step: Step, drag: u64) {
        let Step::Property { id, name, new, .. } = &step else {
            return;
        };
        self.stamp += 1;
        let last = self.entries.last_mut().filter(|_| self.at > 0);
        if let Some(entry) = last.filter(|e| e.drag == Some(drag))
            && let [
                Step::Property {
                    id: i,
                    name: n,
                    new: end,
                    ..
                },
            ] = entry.steps.as_mut_slice()
            && (&*i, &*n) == (id, name)
        {
            end.clone_from(new);
            return;
        }
        let title = format!("Set {name}");
        self.add(title, vec![step]);
        if let Some(entry) = self.entries.last_mut() {
            entry.drag = Some(drag);
        }
    }

    pub fn undo(&mut self, app: &mut App) -> Result<Option<String>, String> {
        let Some(entry) = self.at.checked_sub(1).map(|at| &mut self.entries[at]) else {
            return Ok(None);
        };
        // What can't be taken back would be tried for ever.
        self.at -= 1;
        self.stamp += 1;
        for step in entry.steps.iter_mut().rev() {
            match step {
                Step::Bricks(past) => app.go(past, true)?,
                Step::Property { id, name, old, .. } => {
                    app.set(*id, name, old.clone())?;
                }
                Step::Planted(id, kept) => *kept = Some(app.pull(*id)?),
                Step::Pulled(kept) => app.plant_again(kept)?,
            }
        }
        Ok(Some(entry.name.clone()))
    }

    pub fn redo(&mut self, app: &mut App) -> Result<Option<String>, String> {
        let Some(entry) = self.entries.get_mut(self.at) else {
            return Ok(None);
        };
        self.at += 1;
        self.stamp += 1;
        for step in &mut entry.steps {
            match step {
                Step::Bricks(past) => app.go(past, false)?,
                Step::Property { id, name, new, .. } => {
                    app.set(*id, name, new.clone())?;
                }
                Step::Planted(_, Some(kept)) => app.plant_again(kept)?,
                Step::Planted(..) => {}
                Step::Pulled(kept) => *kept = app.pull(kept.id())?,
            }
        }
        Ok(Some(entry.name.clone()))
    }

    /// To the moment when so many steps were done.
    pub fn go(&mut self, app: &mut App, to: usize) -> Result<(), String> {
        while self.at > to {
            self.undo(app)?;
        }
        while self.at < to.min(self.entries.len()) {
            self.redo(app)?;
        }
        Ok(())
    }
}
