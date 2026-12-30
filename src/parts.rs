//! Long work done in parts, so that a program with one core can draw pictures in between. Such work is an
//! `async` function that calls `pause` now and then. Nothing wakes it: whoever wants it goes on with it.

use std::{
    future::{Future, poll_fn},
    pin::{Pin, pin},
    task::{Context, Poll, Waker},
};

/// The end of a part. What is long calls it often enough that no part takes more than a millisecond or two.
pub async fn pause() {
    let mut over = false;
    poll_fn(|_| {
        if std::mem::replace(&mut over, true) {
            Poll::Ready(())
        } else {
            Poll::Pending
        }
    })
    .await;
}

/// All parts at once.
pub fn finish<T>(work: impl Future<Output = T>) -> T {
    let mut work = pin!(work);
    let mut none = Context::from_waker(Waker::noop());
    loop {
        if let Poll::Ready(done) = work.as_mut().poll(&mut none) {
            return done;
        }
    }
}

/// Work that was begun.
pub struct Work<T>(Pin<Box<dyn Future<Output = T>>>);

impl<T> Work<T> {
    pub fn new(work: impl Future<Output = T> + 'static) -> Self {
        Self(Box::pin(work))
    }

    /// Does one part, and then more while there is `time`. What comes of it is given once, and after that
    /// it must not go on.
    pub fn go_on(&mut self, time: impl Fn() -> bool) -> Option<T> {
        let mut none = Context::from_waker(Waker::noop());
        loop {
            if let Poll::Ready(done) = self.0.as_mut().poll(&mut none) {
                return Some(done);
            }
            if !time() {
                return None;
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use std::cell::Cell;

    use super::*;

    async fn count(to: u32) -> u32 {
        let mut n = 0;
        while n < to {
            n += 1;
            pause().await;
        }
        n
    }

    #[test]
    fn work_goes_on_where_it_was() {
        assert_eq!(finish(count(5)), 5);
        let mut work = Work::new(count(5));
        // One part each time without time for more.
        for _ in 0..5 {
            assert_eq!(work.go_on(|| false), None);
        }
        assert_eq!(work.go_on(|| false), Some(5));
        let left = Cell::new(3);
        let time = || left.replace(left.get() - 1) > 1;
        let mut work = Work::new(count(5));
        assert_eq!(work.go_on(time), None);
        assert_eq!(work.go_on(|| true), Some(5));
    }
}
