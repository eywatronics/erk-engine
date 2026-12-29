//! `erk --watch` (M7.5, hot reload): the shell watches the page's HTML and
//! every file its provider served, and when one changes on disk shows it.
//!
//! A style sheet or an image goes through `resource_changed`: Erk asks the
//! provider for it again and the page keeps its state (the text typed in a
//! field, the focus, the selection). The HTML is the document itself: the
//! shell loads it again, and the counter demo finds its nodes anew. The
//! files are polled with DevTools' watcher from the window's own loop: no
//! thread, no platform watcher.

use std::cell::RefCell;
use std::collections::{BTreeSet, HashMap};
use std::path::{Path, PathBuf};
use std::rc::Rc;
use std::time::Duration;

use erk::{App, LogLevel, RunError};
use erk_devtools::watch::Watcher;

use crate::{counter, read_page};

/// Each URL the provider served from a file, and the file, since the last
/// turn.
pub(crate) type Served = Rc<RefCell<Vec<(String, PathBuf)>>>;

/// What `--watch` watches, and what each file is to the page.
pub(crate) struct Reload {
    /// The page's HTML file.
    page: PathBuf,
    served: Served,
    /// The URLs the page named each served file by.
    urls: HashMap<PathBuf, BTreeSet<String>>,
    watcher: Watcher,
}

impl Reload {
    /// Watch `page`, and the files the provider notes in `served`.
    pub(crate) fn new(page: &Path, served: Served) -> Self {
        let page = page.to_path_buf();
        let mut watcher = Watcher::new();
        watcher.watch(&page);
        Self {
            page,
            served,
            urls: HashMap::new(),
            watcher,
        }
    }

    /// How long the window may wait for input before the files are due to
    /// be read again, at `now_ns`.
    pub(crate) fn wait(&self, now_ns: u64) -> Duration {
        Duration::from_nanos(
            self.watcher
                .next_poll()
                .map_or(0, |next| next.saturating_sub(now_ns)),
        )
    }

    /// After a turn of the window, at `now_ns`: watch what was served since
    /// the last, and show what changed. A changed page is loaded again;
    /// one that cannot be read leaves the document as it is, and says so.
    pub(crate) fn turn(&mut self, app: &mut App, now_ns: u64) {
        for (url, path) in self.served.borrow_mut().drain(..) {
            self.watcher.watch(&path);
            self.urls.entry(path).or_default().insert(url);
        }
        let changed = self.watcher.poll(now_ns);
        if changed.contains(&self.page) {
            // The new document asks for its resources anew: a change of
            // one in the same poll is then nothing to it.
            match read_page(&self.page) {
                Ok(html) => {
                    app.load_html(&html);
                    counter::install(app);
                }
                Err(message) => app.log(LogLevel::Warning, &message),
            }
        }
        for path in changed {
            for url in self.urls.get(&path).into_iter().flatten() {
                app.resource_changed(url);
            }
        }
    }
}

/// Run `app`'s window with `pump` until it closes, `reload` taking a turn
/// after each of the window's: the window waits for input no longer than
/// until the files are due, on the clock `now` reads.
pub(crate) fn drive(
    app: &mut App,
    reload: &mut Reload,
    mut now: impl FnMut() -> u64,
    mut pump: impl FnMut(&mut App, Duration) -> Result<bool, RunError>,
) -> Result<(), RunError> {
    loop {
        let wait = reload.wait(now());
        if !pump(app, wait)? {
            return Ok(());
        }
        reload.turn(app, now());
    }
}

#[cfg(test)]
mod tests {
    use std::cell::Cell;

    use erk::{Config, Input, Key, KeyInput, KeyState, Modifiers, Node};
    use erk_devtools::watch::INTERVAL;

    use super::*;
    use crate::open;

    const STEP: u64 = INTERVAL.as_nanos() as u64;

    /// A fresh directory with `page.html` and `app.css` in it.
    fn site(name: &str, html: &str, css: &str) -> (PathBuf, PathBuf) {
        let directory =
            std::env::temp_dir().join(format!("erk-shell-watch-{}-{name}", std::process::id()));
        let _ = std::fs::remove_dir_all(&directory);
        std::fs::create_dir_all(&directory).unwrap();
        let page = directory.join("page.html");
        std::fs::write(&page, html).unwrap();
        std::fs::write(directory.join("app.css"), css).unwrap();
        (directory, page)
    }

    /// The shell's windowless app on `page`, as `--watch` opens it.
    fn watching(page: &Path) -> (App, Reload) {
        let mut app = App::headless(Config {
            width: 200,
            height: 100,
            system_fonts: false,
            ..Config::default()
        })
        .unwrap();
        let served = Served::default();
        open(
            &mut app,
            page,
            &read_page(page).unwrap(),
            Some(served.clone()),
        );
        settle(&mut app);
        let mut reload = Reload::new(page, served);
        reload.turn(&mut app, 0);
        (app, reload)
    }

    /// Turns until no resource request is waiting.
    fn settle(app: &mut App) {
        for turn in 0..8 {
            app.tick(turn);
            if app.frame().is_some_and(|frame| !frame.resources_pending()) {
                return;
            }
        }
        panic!("resources still pending");
    }

    /// The watcher's turns over two intervals after `step`, the window
    /// painting after each: long enough for a change to be reported.
    fn two_polls(app: &mut App, reload: &mut Reload, step: &mut u64) {
        for _ in 0..2 {
            *step += 1;
            reload.turn(app, *step * STEP);
            settle(app);
        }
    }

    fn node(app: &App, selector: &str) -> Option<Node> {
        app.query(None, selector).unwrap()
    }

    fn pixel(app: &App, x: usize, y: usize) -> [u8; 3] {
        let frame = app.frame().unwrap();
        let at = (y * usize::from(frame.width()) + x) * 4;
        let rgba = frame.rgba();
        [rgba[at], rgba[at + 1], rgba[at + 2]]
    }

    fn type_text(app: &mut App, text: &str) {
        for letter in text.chars() {
            for state in [KeyState::Down, KeyState::Up] {
                app.input(Input::Key(KeyInput {
                    key: Key::Character(letter.to_string()),
                    state,
                    modifiers: Modifiers::default(),
                }));
            }
        }
    }

    const PAGE: &str = "<link rel=stylesheet href=app.css><input id=t><div id=box></div>";
    const BLUE: &str = "#box { width: 50px; height: 20px; background: rgb(0, 0, 255) }";
    const RED: &str = "#box { width: 50px; height: 20px; background: rgb(255, 0, 0) } p {}";

    #[test]
    fn a_changed_sheet_shows_and_the_page_keeps_its_state() {
        let (directory, page) = site("sheet", PAGE, BLUE);
        let (mut app, mut reload) = watching(&page);
        let field = node(&app, "#t").unwrap();
        let center = |app: &App| {
            let found = app.node_box(node(app, "#box").unwrap()).unwrap();
            (
                (found.x + found.width / 2.0) as usize,
                (found.y + found.height / 2.0) as usize,
            )
        };
        let (x, y) = center(&app);
        assert_eq!(pixel(&app, x, y), [0, 0, 255]);
        app.focus(field).unwrap();
        type_text(&mut app, "hi");
        settle(&mut app);

        std::fs::write(directory.join("app.css"), RED).unwrap();
        let mut step = 0;
        two_polls(&mut app, &mut reload, &mut step);
        assert_eq!(pixel(&app, x, y), [255, 0, 0]);
        // The same document, its field's value and focus.
        assert_eq!(node(&app, "#t"), Some(field));
        type_text(&mut app, "!");
        assert_eq!(app.value(field).unwrap().as_deref(), Some("hi!"));

        // Saved again, the same text: nothing to show, and nothing breaks.
        std::fs::write(directory.join("app.css"), RED).unwrap();
        two_polls(&mut app, &mut reload, &mut step);
        assert_eq!(pixel(&app, x, y), [255, 0, 0]);
        let _ = std::fs::remove_dir_all(&directory);
    }

    #[test]
    fn a_changed_page_is_loaded_again_with_its_sheets() {
        let (directory, page) = site("page", PAGE, BLUE);
        let (mut app, mut reload) = watching(&page);
        let field = node(&app, "#t").unwrap();
        let html = "<link rel=stylesheet href=app.css><p id=new>new</p><div id=box></div>\
                    <span id=count>0</span><button id=increment>+</button>";
        std::fs::write(&page, html).unwrap();
        let mut step = 0;
        two_polls(&mut app, &mut reload, &mut step);
        assert!(
            node(&app, "#new").is_some(),
            "the page was not loaded again"
        );
        assert!(node(&app, "#t").is_none());
        assert!(
            app.kind(field).is_err(),
            "the old document's nodes are gone"
        );
        // The counter demo's host runs on the new document.
        let button = app.node_box(node(&app, "#increment").unwrap()).unwrap();
        app.click(
            button.x + button.width / 2.0,
            button.y + button.height / 2.0,
        );
        assert_eq!(app.text(node(&app, "#count").unwrap()).unwrap(), "1");
        // The new document's sheet is the file's, and still watched.
        let found = app.node_box(node(&app, "#box").unwrap()).unwrap();
        let (x, y) = (
            (found.x + found.width / 2.0) as usize,
            (found.y + found.height / 2.0) as usize,
        );
        assert_eq!(pixel(&app, x, y), [0, 0, 255]);
        std::fs::write(directory.join("app.css"), RED).unwrap();
        two_polls(&mut app, &mut reload, &mut step);
        assert_eq!(pixel(&app, x, y), [255, 0, 0]);
        let _ = std::fs::remove_dir_all(&directory);
    }

    #[test]
    fn a_page_that_cannot_be_read_leaves_the_document_and_says_so() {
        let (directory, page) = site("gone", PAGE, BLUE);
        let (mut app, mut reload) = watching(&page);
        let logged = Rc::new(RefCell::new(Vec::new()));
        let log = Rc::clone(&logged);
        app.set_log(move |level, message| log.borrow_mut().push((level, message.to_owned())));
        let field = node(&app, "#t").unwrap();
        std::fs::remove_file(&page).unwrap();
        let mut step = 0;
        two_polls(&mut app, &mut reload, &mut step);
        assert_eq!(node(&app, "#t"), Some(field));
        assert!(
            logged
                .borrow()
                .iter()
                .any(|(level, message)| *level == LogLevel::Warning
                    && message.starts_with("cannot read")),
            "{logged:?}"
        );
        let _ = std::fs::remove_dir_all(&directory);
    }

    #[test]
    fn the_window_waits_until_the_files_are_due_and_stops_when_closed() {
        let (directory, page) = site("drive", PAGE, BLUE);
        let (mut app, mut reload) = watching(&page);
        let found = app.node_box(node(&app, "#box").unwrap()).unwrap();
        let (x, y) = (
            (found.x + found.width / 2.0) as usize,
            (found.y + found.height / 2.0) as usize,
        );
        // A clock the pump moves on: each turn is input after 100 ms.
        let clock = Rc::new(Cell::new(0_u64));
        let mut waits = Vec::new();
        let mut turns = 0;
        let now = {
            let clock = Rc::clone(&clock);
            move || clock.get()
        };
        drive(&mut app, &mut reload, now, |app, wait| {
            waits.push(wait);
            turns += 1;
            assert!(turns <= 12, "the loop went on after the window closed");
            if turns == 2 {
                std::fs::write(directory.join("app.css"), RED).unwrap();
            }
            clock.set(clock.get() + 100_000_000);
            settle(app);
            Ok(turns < 12)
        })
        .unwrap();
        assert_eq!(turns, 12, "the loop goes on while the window is open");
        assert_eq!(pixel(&app, x, y), [255, 0, 0]);
        // Polled at 0 (when the app was opened), then due 250 ms after each
        // poll: at 300 ms, 600 and 900, the turns coming every 100 ms.
        let ms = Duration::from_millis;
        assert_eq!(waits, [ms(250), ms(150), ms(50)].repeat(4));
        let _ = std::fs::remove_dir_all(&directory);
    }
}
