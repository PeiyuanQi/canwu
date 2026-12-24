//! Marks where each stage of a continuation restore ends, for the
//! performance harness (gap G-148).
//!
//! A restore of a large run takes tens of seconds, and a host can time only
//! the whole call. With the `restore-stages` feature the restore names each
//! stage as it ends to the observer [`observe_restore_stages`] installed on
//! the thread, which reads its own clock and its own heap counter. The marks
//! follow each other without a gap, so the stages add up to the whole call
//! but for what follows the last mark. The engine reads neither time nor
//! memory here, no decision reads the observer, and a restore gives the same
//! run with it and without it.
//!
//! The feature is a measuring aid, not part of the supported API, and no
//! crate enables it by default. Without it the marks are empty.

#[cfg(feature = "restore-stages")]
mod observed {
    use std::cell::RefCell;

    type Observer = Box<dyn FnMut(&'static str, &str)>;

    thread_local! {
        static OBSERVER: RefCell<Option<Observer>> = const { RefCell::new(None) };
    }

    /// Runs `run` with `observer` told of each restore stage that ends on
    /// this thread: the stage, and the plugin it worked for or an empty
    /// string. The observer must not restore a run itself.
    pub fn observe_restore_stages<T>(
        observer: impl FnMut(&'static str, &str) + 'static,
        run: impl FnOnce() -> T,
    ) -> T {
        struct Remove;
        impl Drop for Remove {
            fn drop(&mut self) {
                OBSERVER.with(|cell| *cell.borrow_mut() = None);
            }
        }
        OBSERVER.with(|cell| *cell.borrow_mut() = Some(Box::new(observer)));
        let _remove = Remove;
        run()
    }

    /// The work since the last mark was `stage`, for `plugin`.
    pub(in crate::runtime) fn ended_for(stage: &'static str, plugin: &str) {
        OBSERVER.with(|cell| {
            if let Some(observer) = cell.borrow_mut().as_mut() {
                observer(stage, plugin);
            }
        });
    }

    /// The work since the last mark was `stage`.
    pub(in crate::runtime) fn ended(stage: &'static str) {
        ended_for(stage, "");
    }
}

#[cfg(feature = "restore-stages")]
pub use observed::observe_restore_stages;
#[cfg(feature = "restore-stages")]
pub(super) use observed::{ended, ended_for};

/// Nothing observes a restore without the `restore-stages` feature.
#[cfg(not(feature = "restore-stages"))]
pub(super) const fn ended_for(_stage: &'static str, _plugin: &str) {}

/// Nothing observes a restore without the `restore-stages` feature.
#[cfg(not(feature = "restore-stages"))]
pub(super) const fn ended(_stage: &'static str) {}
