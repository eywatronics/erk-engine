//! The polling file watcher (M7.5): which watched files changed, on the
//! host's clock, without sleeping.

use std::cell::Cell;
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::rc::Rc;
use std::time::{Duration, SystemTime};

use erk_devtools::watch::{Files, INTERVAL, Stamp, Stat, Watcher};

/// A test's file system: a stamp per path, and how many times it was read.
#[derive(Default)]
struct Disk {
    files: HashMap<PathBuf, Stamp>,
    reads: Rc<Cell<usize>>,
}

impl Stat for Disk {
    fn stat(&mut self, path: &Path) -> Option<Stamp> {
        self.reads.set(self.reads.get() + 1);
        self.files.get(path).copied()
    }
}

/// The `n`th write: a stamp no earlier write had.
fn written(n: u64) -> Stamp {
    Stamp {
        len: 100 + n,
        modified: Some(SystemTime::UNIX_EPOCH + Duration::from_secs(n)),
    }
}

fn write(watcher: &mut Watcher<Disk>, path: &str, n: u64) {
    watcher.stat_mut().files.insert(path.into(), written(n));
}

fn remove(watcher: &mut Watcher<Disk>, path: &str) {
    watcher.stat_mut().files.remove(Path::new(path));
}

const STEP: u64 = INTERVAL.as_nanos() as u64;

/// A watcher of `paths`, each written once, polled once at 0.
fn watching(paths: &[&str]) -> Watcher<Disk> {
    let mut watcher = Watcher::with_stat(Disk::default());
    for path in paths {
        write(&mut watcher, path, 0);
        watcher.watch(*path);
    }
    assert!(watcher.poll(0).is_empty());
    watcher
}

/// Poll at `step` intervals after 0, collecting what each poll reported.
fn polls(watcher: &mut Watcher<Disk>, steps: std::ops::RangeInclusive<u64>) -> Vec<Vec<PathBuf>> {
    steps.map(|step| watcher.poll(step * STEP)).collect()
}

fn paths(paths: &[&str]) -> Vec<PathBuf> {
    paths.iter().map(PathBuf::from).collect()
}

#[test]
fn an_unchanged_file_is_never_reported() {
    let mut watcher = watching(&["a.css", "b.png"]);
    assert!(polls(&mut watcher, 1..=10).iter().all(Vec::is_empty));
}

#[test]
fn a_changed_file_is_reported_once_its_new_state_held_for_two_polls() {
    let mut watcher = watching(&["a.css", "b.css", "c.png"]);
    write(&mut watcher, "b.css", 1);
    assert_eq!(
        polls(&mut watcher, 1..=4),
        [vec![], paths(&["b.css"]), vec![], vec![]]
    );
    // Two at once, in the order they were watched.
    write(&mut watcher, "c.png", 2);
    write(&mut watcher, "a.css", 2);
    assert_eq!(
        polls(&mut watcher, 5..=6),
        [vec![], paths(&["a.css", "c.png"])]
    );
}

#[test]
fn several_writes_between_two_polls_are_one_change() {
    let mut watcher = watching(&["a.css"]);
    for n in 1..=5 {
        write(&mut watcher, "a.css", n);
    }
    let reported = polls(&mut watcher, 1..=6);
    assert_eq!(reported.concat(), paths(&["a.css"]));
}

#[test]
fn a_save_seen_half_done_is_one_change() {
    // Writes that a poll falls between.
    let mut watcher = watching(&["a.css"]);
    write(&mut watcher, "a.css", 1);
    let mut reported = polls(&mut watcher, 1..=1);
    write(&mut watcher, "a.css", 2);
    reported.extend(polls(&mut watcher, 2..=5));
    assert_eq!(reported.concat(), paths(&["a.css"]));
    // An editor that writes another file and renames it over this one: a
    // poll sees no file, the next the new one.
    remove(&mut watcher, "a.css");
    let mut reported = polls(&mut watcher, 6..=6);
    write(&mut watcher, "a.css", 3);
    reported.extend(polls(&mut watcher, 7..=10));
    assert_eq!(
        reported,
        [vec![], vec![], paths(&["a.css"]), vec![], vec![]]
    );
}

#[test]
fn a_removed_file_is_reported_once_and_again_when_it_is_made_again() {
    let mut watcher = watching(&["a.css", "b.css"]);
    remove(&mut watcher, "a.css");
    assert_eq!(
        polls(&mut watcher, 1..=4),
        [vec![], paths(&["a.css"]), vec![], vec![]]
    );
    write(&mut watcher, "a.css", 1);
    assert_eq!(
        polls(&mut watcher, 5..=7),
        [vec![], paths(&["a.css"]), vec![]]
    );
}

#[test]
fn a_file_watched_before_it_exists_is_reported_when_it_is_made() {
    let mut watcher = watching(&[]);
    watcher.watch("later.css");
    assert!(polls(&mut watcher, 1..=2).iter().all(Vec::is_empty));
    write(&mut watcher, "later.css", 1);
    assert_eq!(polls(&mut watcher, 3..=4), [vec![], paths(&["later.css"])]);
}

#[test]
fn watching_a_watched_file_again_keeps_its_change() {
    let mut watcher = watching(&["a.css"]);
    write(&mut watcher, "a.css", 1);
    assert!(watcher.poll(STEP).is_empty());
    // The host serves the file again and watches it again.
    watcher.watch("a.css");
    assert_eq!(watcher.poll(2 * STEP), paths(&["a.css"]));
    // Still one file: the next change is reported once.
    watcher.watch("a.css");
    write(&mut watcher, "a.css", 2);
    assert_eq!(polls(&mut watcher, 3..=4).concat(), paths(&["a.css"]));
}

#[test]
fn files_are_read_only_once_an_interval_passed() {
    let mut watcher = Watcher::with_stat(Disk::default());
    let reads = Rc::clone(&watcher.stat_mut().reads);
    write(&mut watcher, "a.css", 0);
    watcher.watch("a.css");
    assert_eq!(watcher.next_poll(), None);
    reads.set(0);
    // The first poll reads at once, whenever it is.
    watcher.poll(7);
    assert_eq!(reads.get(), 1);
    assert_eq!(watcher.next_poll(), Some(7 + STEP));
    write(&mut watcher, "a.css", 1);
    for now in [8, STEP, 6 + STEP] {
        assert!(watcher.poll(now).is_empty());
    }
    assert_eq!(reads.get(), 1, "polled before the interval passed");
    watcher.poll(7 + STEP);
    assert_eq!(reads.get(), 2);
    assert_eq!(watcher.poll(7 + 2 * STEP), paths(&["a.css"]));
}

/// A fresh directory for one test's files.
fn directory(name: &str) -> PathBuf {
    let directory = std::env::temp_dir().join(format!("erk-watch-{}-{name}", std::process::id()));
    let _ = std::fs::remove_dir_all(&directory);
    std::fs::create_dir_all(&directory).unwrap();
    directory
}

/// Write `text` to `path` and give it `modified` as its time.
fn write_file(path: &Path, text: &str, modified: SystemTime) {
    std::fs::write(path, text).unwrap();
    let file = std::fs::File::options().write(true).open(path).unwrap();
    file.set_modified(modified).unwrap();
}

#[test]
fn files_on_disk_change_by_length_or_by_time() {
    let directory = directory("disk");
    let path = directory.join("a.css");
    let then = SystemTime::UNIX_EPOCH + Duration::from_secs(1_700_000_000);
    write_file(&path, "p { color: red }", then);
    let mut watcher = Watcher::new();
    watcher.watch(&path);
    assert!(watcher.poll(0).is_empty());
    let mut now = 0;
    let mut two_polls = |watcher: &mut Watcher| {
        now += STEP;
        let first = watcher.poll(now);
        now += STEP;
        [first, watcher.poll(now)].concat()
    };
    // The same length, written later.
    write_file(&path, "p { color: tan }", then + Duration::from_secs(5));
    assert_eq!(two_polls(&mut watcher), std::slice::from_ref(&path));
    // Another length, with the same time.
    write_file(&path, "p { color: blue }", then + Duration::from_secs(5));
    assert_eq!(two_polls(&mut watcher), std::slice::from_ref(&path));
    std::fs::remove_file(&path).unwrap();
    assert_eq!(two_polls(&mut watcher), std::slice::from_ref(&path));
    assert!(two_polls(&mut watcher).is_empty());
    assert_eq!(Files.stat(&path), None);
    let _ = std::fs::remove_dir_all(&directory);
}
