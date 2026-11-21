// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.

//! A logger for one thread, for tests.
//!
//! Each thread has a list of scoped loggers; the newest is the one in
//! use. A guard holds the number of its entry and takes exactly that
//! entry out when it is dropped, so guards may be dropped in any order.
//!
//! `LIVE` counts the entries of all threads. While it is above zero the
//! fast level of `global.rs` is held open, because the atomic that
//! `log::enabled` reads cannot know which thread is asking.

use core::marker::PhantomData;
use std::cell::{Cell, RefCell};
use std::sync::atomic::{AtomicUsize, Ordering};

use super::global;
use super::level::LevelFilter;
use super::logger::Logger;

/// How many scoped loggers are alive in the whole program.
static LIVE: AtomicUsize = AtomicUsize::new(0);

/// The scoped loggers of one thread, oldest first.
struct Stack {
    entries: RefCell<Vec<(u64, Logger)>>,
    next_id: Cell<u64>,
}

thread_local! {
    static STACK: Stack = const {
        Stack {
            entries: RefCell::new(Vec::new()),
            next_id: Cell::new(0),
        }
    };
}

impl Stack {
    /// Adds a logger on top and returns the number of its entry. The
    /// logger comes back when the list is in use, which cannot happen:
    /// no borrow outlives a method of this type.
    fn push(&self, logger: Logger) -> Result<u64, Logger> {
        let Ok(mut entries) = self.entries.try_borrow_mut() else {
            return Err(logger);
        };
        let id = self.next_id.get();
        self.next_id.set(id.wrapping_add(1));
        entries.push((id, logger));
        Ok(id)
    }

    /// Takes out the entry with this number, wherever it is.
    fn remove(&self, id: u64) -> Option<Logger> {
        let mut entries = self.entries.try_borrow_mut().ok()?;
        let index = entries.iter().rposition(|(entry, _)| *entry == id)?;
        Some(entries.remove(index).1)
    }

    /// A handle to the newest logger.
    fn top(&self) -> Option<Logger> {
        let entries = self.entries.try_borrow().ok()?;
        entries.last().map(|(_, logger)| logger.clone())
    }

    /// The level of the newest logger.
    fn top_level(&self) -> Option<LevelFilter> {
        let entries = self.entries.try_borrow().ok()?;
        entries.last().map(|(_, logger)| logger.level())
    }
}

/// Runs when the thread ends. Entries are left only when a guard was
/// leaked; they must not hold the fast level open for ever.
impl Drop for Stack {
    fn drop(&mut self) {
        let entries = core::mem::take(self.entries.get_mut());
        if entries.is_empty() {
            return;
        }
        ended(entries.len());
        for (_, logger) in entries {
            logger.discard();
        }
    }
}

/// Takes `count` scopes off the number of live ones.
fn ended(count: usize) {
    let _ = LIVE.fetch_update(Ordering::SeqCst, Ordering::SeqCst, |live| {
        Some(live.saturating_sub(count))
    });
    global::refresh();
}

/// How many scoped loggers are alive in the whole program. A thread
/// always sees its own.
pub(super) fn live() -> usize {
    LIVE.load(Ordering::SeqCst)
}

/// What the list of this thread says.
pub(super) enum Top {
    /// The newest scoped logger of this thread.
    Logger(Logger),
    /// This thread has no scope.
    None,
    /// The thread is ending and its list is already gone.
    Gone,
}

/// The newest scoped logger of this thread.
pub(super) fn top() -> Top {
    match STACK.try_with(Stack::top) {
        Ok(Some(logger)) => Top::Logger(logger),
        Ok(None) => Top::None,
        Err(_) => Top::Gone,
    }
}

/// The level of the newest scoped logger of this thread: `Some(None)`
/// when the thread has no scope, `None` when its list is already gone.
pub(super) fn top_level() -> Option<Option<LevelFilter>> {
    STACK.try_with(Stack::top_level).ok()
}

/// Makes `logger` the logger of this thread until the guard is dropped.
/// Records from other threads still go to the logger of the program.
///
/// This is for tests, which run side by side and cannot share one
/// program-wide logger. Scopes may nest: the newest one is in use, and
/// when its guard is dropped the one before it is in use again. Guards
/// may be dropped in any order; each takes away its own logger. The
/// scoped logger gets every record of its thread, and nothing of it
/// goes to the logger of the program.
///
/// While any scope is alive in the program, [`enabled`](super::enabled)
/// says yes to every level on every thread; see there.
///
/// On a thread that is ending, where the list of scopes is already
/// gone, the logger is dropped and the guard does nothing.
///
/// # Examples
///
/// ```
/// use std::sync::{Arc, Mutex};
/// use xbase::log::{Logger, Record, Sink};
///
/// #[derive(Clone, Default)]
/// struct Messages(Arc<Mutex<Vec<String>>>);
///
/// impl Sink for Messages {
///     fn write(&self, record: &Record<'_>) -> xbase::Result<()> {
///         let mut list = self.0.lock().unwrap_or_else(|e| e.into_inner());
///         list.push(record.message().to_string());
///         Ok(())
///     }
/// }
///
/// let outer = Messages::default();
/// let inner = Messages::default();
/// {
///     let _outer = xbase::log::scoped(Logger::new(outer.clone()));
///     xbase::info!("one");
///     {
///         let _inner = xbase::log::scoped(Logger::new(inner.clone()));
///         xbase::info!("two");
///     }
///     xbase::info!("three");
/// }
/// xbase::info!("nobody hears this: no logger is set");
///
/// assert_eq!(*outer.0.lock().unwrap(), ["one", "three"]);
/// assert_eq!(*inner.0.lock().unwrap(), ["two"]);
/// ```
pub fn scoped(logger: Logger) -> ScopeGuard {
    let mut slot = Some(logger);
    let pushed = STACK.try_with(|stack| match slot.take() {
        Some(logger) => stack.push(logger).map_err(Some),
        None => Err(None),
    });
    let id = match pushed {
        Ok(Ok(id)) => {
            LIVE.fetch_add(1, Ordering::SeqCst);
            global::refresh();
            Some(id)
        }
        Ok(Err(logger)) => {
            slot = logger;
            None
        }
        Err(_) => None,
    };
    if let Some(unused) = slot {
        unused.discard();
    }
    ScopeGuard {
        id,
        _not_send: PhantomData,
    }
}

/// Ends a scope when dropped. Made by [`scoped`]. It belongs to the
/// thread that made it and cannot be sent to another.
///
/// # Examples
///
/// ```
/// use xbase::log::{Level, Logger, Record, ScopeGuard, Sink};
///
/// struct Nowhere;
/// impl Sink for Nowhere {
///     fn write(&self, _: &Record<'_>) -> xbase::Result<()> {
///         Ok(())
///     }
/// }
///
/// assert!(!xbase::log::enabled(Level::Info));
/// let guard: ScopeGuard = xbase::log::scoped(Logger::new(Nowhere));
/// assert!(xbase::log::enabled(Level::Info));
/// drop(guard);
/// assert!(!xbase::log::enabled(Level::Info));
/// ```
#[must_use = "the scope ends when the guard is dropped"]
#[derive(Debug)]
pub struct ScopeGuard {
    /// The number of the entry, or `None` when nothing was added.
    id: Option<u64>,
    _not_send: PhantomData<*const ()>,
}

impl Drop for ScopeGuard {
    fn drop(&mut self) {
        let Some(id) = self.id.take() else {
            return;
        };
        // When the list is gone, its own destructor has done the work.
        if let Ok(Some(logger)) = STACK.try_with(|stack| stack.remove(id)) {
            ended(1);
            logger.discard();
        }
    }
}
