//! Forms of trees take long to grow, some of them half a second. Without this, the land grows each
//! one when it first needs it, and the picture stands still meanwhile. In a browser, workers do the
//! same: see `ahead` in web/app.js.

use std::{
    sync::{
        Arc,
        atomic::{AtomicUsize, Ordering},
        mpsc::{Receiver, channel},
    },
    thread,
};

use lohko_terrain::plants::cells;

/// Grows them in threads of its own.
pub struct Trees {
    grown: Receiver<(usize, Vec<u8>)>,
}

impl Trees {
    /// Begins at once. The threads end when all are grown, or when nobody waits for them.
    pub fn grow() -> Self {
        let (tell, grown) = channel();
        let next = Arc::new(AtomicUsize::new(0));
        // The picture and the sound need some of the computer, too.
        let cores = thread::available_parallelism().map_or(1, usize::from);
        for _ in 0..(cores / 2).clamp(1, 4) {
            let (tell, next) = (tell.clone(), next.clone());
            thread::spawn(move || {
                while let Some(packed) = {
                    let number = next.fetch_add(1, Ordering::Relaxed);
                    cells::grow_ahead(number).map(|packed| (number, packed))
                } {
                    if tell.send(packed).is_err() {
                        return;
                    }
                }
            });
        }
        Self { grown }
    }

    /// Gives those that have come to the lands of this thread, which is the one that draws.
    pub fn take(&self) {
        for (number, packed) in self.grown.try_iter() {
            if !cells::is_grown(number) {
                cells::grown_ahead(number, packed);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use std::time::{Duration, Instant};

    use super::*;

    #[test]
    fn all_trees_come_to_the_thread_that_draws() {
        let trees = Trees::grow();
        let began = Instant::now();
        while !(0..cells::AHEAD).all(cells::is_grown) {
            assert!(
                began.elapsed() < Duration::from_secs(120),
                "they don't come"
            );
            trees.take();
            thread::sleep(Duration::from_millis(5));
        }
    }
}
