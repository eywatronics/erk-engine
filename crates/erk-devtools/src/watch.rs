//! A polling file watcher for hosts that read their resources from files
//! (M7.5, hot reload; M7 plan, decision 5).
//!
//! Erk reads no file and does not know where a resource came from: the
//! host does. A host that serves files watches them with a [`Watcher`]
//! and tells Erk what changed: a style sheet or an image through
//! [`erk::Context::resource_changed`], the document itself by loading it
//! again ([`erk::Context::load_html`]). `erk-shell --watch` does that.
//!
//! The watcher polls: each [`Watcher::poll`] reads the watched files'
//! metadata (length and modification time), at most every [`INTERVAL`] on
//! the clock the host passes in. It starts no thread and asks the platform
//! for nothing; the host calls it from its own loop. A file is reported
//! once its new state held for two polls in a row: an editor's save is
//! often several writes, or a write to another file and a rename over the
//! old one, and a poll between them would otherwise report a half-written
//! file, or a missing one, and then the change again.
//!
//! ```
//! use std::path::Path;
//!
//! use erk_devtools::watch::{Stamp, Stat, Watcher, INTERVAL};
//!
//! /// A file system of one file whose length the example changes.
//! struct One(u64);
//! impl Stat for One {
//!     fn stat(&mut self, _: &Path) -> Option<Stamp> {
//!         Some(Stamp { len: self.0, modified: None })
//!     }
//! }
//!
//! let interval = INTERVAL.as_nanos() as u64;
//! let mut watcher = Watcher::with_stat(One(10));
//! watcher.watch("app.css");
//! assert!(watcher.poll(0).is_empty());
//! watcher.stat_mut().0 = 12; // saved
//! assert!(watcher.poll(interval).is_empty()); // seen once
//! assert_eq!(watcher.poll(2 * interval), [Path::new("app.css")]);
//! assert!(watcher.poll(3 * interval).is_empty());
//! ```

use std::path::{Path, PathBuf};
use std::time::{Duration, SystemTime};

/// How often [`Watcher::poll`] reads the files (M7 plan, decision 5): a
/// save shows within half a second (two polls), and a page's few files
/// cost nothing to read four times a second.
pub const INTERVAL: Duration = Duration::from_millis(250);

/// What a file looked like at a poll.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Stamp {
    /// Its length in bytes.
    pub len: u64,
    /// When it was last written, where the file system says.
    pub modified: Option<SystemTime>,
}

/// Where a [`Watcher`] reads a file's [`Stamp`]: the file system
/// ([`Files`]), or a test's own.
pub trait Stat {
    /// `path`'s stamp now; `None` when there is no file.
    fn stat(&mut self, path: &Path) -> Option<Stamp>;
}

/// The file system's metadata.
#[derive(Clone, Copy, Debug, Default)]
pub struct Files;

impl Stat for Files {
    fn stat(&mut self, path: &Path) -> Option<Stamp> {
        let metadata = std::fs::metadata(path).ok()?;
        Some(Stamp {
            len: metadata.len(),
            modified: metadata.modified().ok(),
        })
    }
}

/// A watched file: what was last reported of it, and what the last poll
/// saw.
struct Entry {
    path: PathBuf,
    reported: Option<Stamp>,
    seen: Option<Stamp>,
}

/// Watches files by polling their metadata (see the module).
pub struct Watcher<S = Files> {
    stat: S,
    entries: Vec<Entry>,
    /// When the next poll is due on the host's clock; `None` before the
    /// first.
    next_ns: Option<u64>,
}

impl Watcher {
    /// A watcher of files on the file system.
    pub fn new() -> Self {
        Self::with_stat(Files)
    }
}

impl Default for Watcher {
    fn default() -> Self {
        Self::new()
    }
}

impl<S: Stat> Watcher<S> {
    /// A watcher that reads the files' stamps with `stat`.
    pub fn with_stat(stat: S) -> Self {
        Self {
            stat,
            entries: Vec::new(),
            next_ns: None,
        }
    }

    /// Where the stamps come from, to change a test's files.
    pub fn stat_mut(&mut self) -> &mut S {
        &mut self.stat
    }

    /// Watch `path` from now on: a change from its present state is
    /// reported, and so is a file made there if there is none yet. A path
    /// already watched keeps its state, a change not reported yet too.
    pub fn watch(&mut self, path: impl Into<PathBuf>) {
        let path = path.into();
        if self.entries.iter().any(|entry| entry.path == path) {
            return;
        }
        let now = self.stat.stat(&path);
        self.entries.push(Entry {
            path,
            reported: now,
            seen: now,
        });
    }

    /// When the next [`Watcher::poll`] reads the files, on the host's
    /// clock: a host's loop waits until then. `None` before the first.
    pub fn next_poll(&self) -> Option<u64> {
        self.next_ns
    }

    /// The watched files that changed, were removed or were made, at
    /// `now_ns` on the host's monotonic clock in nanoseconds. Reads the
    /// files only when [`INTERVAL`] passed since the last poll that read
    /// them; otherwise nothing changed. A file is reported once its new
    /// state held for two polls, once per change however many writes made
    /// it, in the order it was watched.
    pub fn poll(&mut self, now_ns: u64) -> Vec<PathBuf> {
        if self.next_ns.is_some_and(|next| now_ns < next) {
            return Vec::new();
        }
        let interval = u64::try_from(INTERVAL.as_nanos()).unwrap_or(u64::MAX);
        self.next_ns = Some(now_ns.saturating_add(interval));
        let mut changed = Vec::new();
        for entry in &mut self.entries {
            let now = self.stat.stat(&entry.path);
            if now != entry.reported && now == entry.seen {
                entry.reported = now;
                changed.push(entry.path.clone());
            }
            entry.seen = now;
        }
        changed
    }
}
