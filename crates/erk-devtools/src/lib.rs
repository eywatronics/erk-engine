//! Erk's DevTools (M7): an Erk host that inspects the page of another
//! app, drawn by Erk in a window attached to it (p1-contract §1.2, §8.1).
//!
//! DevTools uses only `erk`'s public API (M7 plan, decision 1; CI checks
//! that it depends on nothing else of the project): what it needs, any
//! host's tool may use. Its interface is HTML and CSS compiled into the
//! crate, and its logic reads the page with the inspection queries and
//! writes it only where any host could (a highlight, the pick mode).
//!
//! [`enable`] binds DevTools to an app: a key (F12 by default) opens and
//! closes it, in the page's window and in its own, and never reaches the
//! page. The host may also open and close it itself ([`DevTools::toggle`]).
//! Its app is attached to the page's: a window when the page has one,
//! windowless when it is windowless, which is how the tests drive it.
//!
//! [`watch`] is for hosts that serve files: a polling watcher that says
//! which of them changed, for hot reload (M7.5).
//!
//! ```
//! use erk::{App, Config, Input, Key, KeyInput, KeyState, Modifiers};
//!
//! let mut app = App::headless(Config { system_fonts: false, ..Config::default() }).unwrap();
//! app.load_html("<p>Hello</p>");
//! let devtools = erk_devtools::enable(&mut app, erk_devtools::Options::default());
//! let f12 = |state| Input::Key(KeyInput { key: Key::Function(12), state, modifiers: Modifiers::default() });
//! app.input(f12(KeyState::Down));
//! app.input(f12(KeyState::Up));
//! assert!(devtools.is_open(&app));
//! app.tick(0);
//! ```

mod panels;
mod ui;
pub mod watch;

use std::cell::RefCell;
use std::rc::Rc;

use erk::{
    App, Attachment, Capacities, Config, Context, Input, Key, KeyInput, KeyState, LogLevel, Node,
    Status,
};

use crate::panels::computed::Computed;
use crate::panels::elements::Elements;
use crate::panels::layout::Layout;
use crate::panels::monitors::Monitors;
use crate::panels::styles::Styles;
use crate::panels::{Panel, Shared};

/// How DevTools opens, and what its own app is.
#[derive(Clone, Debug, PartialEq)]
pub struct Options {
    /// The key that opens and closes DevTools, in the page's window and in
    /// its own (Chrome's F12 by default); `None` for a host that opens it
    /// itself ([`DevTools::toggle`]).
    pub key: Option<Key>,
    /// DevTools' own app: its window's size and title, or, when the page
    /// is windowless, its viewport, scale and fonts.
    pub config: Config,
}

impl Default for Options {
    fn default() -> Self {
        Self {
            key: Some(Key::Function(12)),
            config: Config {
                width: 900,
                height: 560,
                title: "Erk DevTools".to_owned(),
                ..Config::default()
            },
        }
    }
}

/// DevTools as [`enable`] bound it to an app. Cloning gives another handle
/// to the same DevTools.
#[derive(Clone)]
pub struct DevTools(Rc<RefCell<Tool>>);

/// Bind DevTools to `app` (M7 plan, decisions 6 and 7): the key of
/// `options` opens and closes it (p1-contract §7, before the page gets the
/// key), and it follows the page after each of the app's turns. Nothing
/// more happens until it opens: the page is neither observed nor changed.
/// Once per app; binding it twice gives two DevTools on one key.
pub fn enable(app: &mut App, options: Options) -> DevTools {
    let key = options.key.clone();
    let devtools = DevTools(Rc::new(RefCell::new(Tool {
        options,
        open: None,
    })));
    if let Some(key) = key {
        let toggled = devtools.clone();
        app.intercept_input(move |app, input| {
            let Some(state) = pressed(input, &key) else {
                return false;
            };
            if state == KeyState::Down
                && let Err(status) = toggled.toggle(app)
            {
                app.log(
                    LogLevel::Error,
                    &format!("DevTools could not open: {status}"),
                );
            }
            // Up as well as down: the page gets neither half of the key.
            true
        });
    }
    let followed = devtools.clone();
    app.on_turn(move |app| followed.0.borrow_mut().turn(app));
    devtools
}

/// Whether `input` is `key`, and whether it went down or up.
fn pressed(input: &Input, key: &Key) -> Option<KeyState> {
    match input {
        Input::Key(KeyInput {
            key: got, state, ..
        }) if got == key => Some(*state),
        _ => None,
    }
}

impl DevTools {
    /// Open DevTools if it is closed, close it if it is open.
    pub fn toggle(&self, app: &mut App) -> Result<(), Status> {
        if self.is_open(app) {
            self.close(app);
            Ok(())
        } else {
            self.open(app)
        }
    }

    /// Open DevTools on `app`'s page, the app it was bound to: its own app
    /// is made, attached to `app` and shows the page's tree. Nothing if it
    /// is open. DevTools observes the page while it is open
    /// ([`Context::observe`]); a page the host observes already keeps its
    /// records. An error when DevTools' app cannot be made with the
    /// options' config, or attached.
    pub fn open(&self, app: &mut App) -> Result<(), Status> {
        if self.is_open(app) {
            return Ok(());
        }
        let mut tool = self.0.borrow_mut();
        // Closed by the user since the last turn: what it left on the page
        // goes first.
        if let Some(gone) = tool.open.take() {
            gone.session.leave(app);
        }
        let config = tool.options.config.clone();
        let mut own = if app.has_window() {
            App::new(config)?
        } else {
            App::headless(config)?
        };
        let mut session = Session::mount(&mut own, &self.0, &tool.options, app)?;
        session.follow(app);
        session.show(&mut own);
        let attachment = match app.attach(own) {
            Ok(attachment) => attachment,
            Err(status) => {
                session.leave(app);
                return Err(status);
            }
        };
        tool.open = Some(Open {
            attachment,
            session,
        });
        Ok(())
    }

    /// Close DevTools: what it left on the page (the highlight, the pick
    /// mode, the observation it started) goes, and its app with its
    /// window. Nothing if it is closed.
    pub fn close(&self, app: &mut App) {
        self.0.borrow_mut().close(app);
    }

    /// Whether DevTools is open on `app`: its app is attached to it, its
    /// window not closed by the user.
    pub fn is_open(&self, app: &App) -> bool {
        self.attachment()
            .is_some_and(|attachment| app.attached(attachment).is_some())
    }

    /// DevTools' app as it is attached to the page's, while it is open: for
    /// a host that gives a windowless DevTools its input
    /// ([`App::input_attached`]) or reads its frames.
    pub fn attachment(&self) -> Option<Attachment> {
        self.0.borrow().open.as_ref().map(|open| open.attachment)
    }

    /// Show the panel whose tab is titled `title` (`"Console"`): whether
    /// DevTools is open and has it.
    pub fn show_panel(&self, app: &mut App, title: &str) -> bool {
        let mut tool = self.0.borrow_mut();
        let Some(open) = tool.open.as_mut() else {
            return false;
        };
        let Some(own) = app.attached_mut(open.attachment) else {
            return false;
        };
        open.session.activate(own, title)
    }

    /// The node selected in Elements: in the tree, or picked on the page.
    pub fn selected(&self) -> Option<Node> {
        let tool = self.0.borrow();
        tool.open
            .as_ref()
            .and_then(|open| open.session.shared.selected)
    }
}

/// DevTools bound to an app: its options, and what is open.
pub(crate) struct Tool {
    options: Options,
    open: Option<Open>,
}

impl Tool {
    /// The open session, for DevTools' callbacks.
    pub(crate) fn session(&mut self) -> Option<&mut Session> {
        self.open.as_mut().map(|open| &mut open.session)
    }

    fn close(&mut self, app: &mut App) {
        if let Some(open) = self.open.take() {
            open.session.leave(app);
            drop(app.detach(open.attachment));
        }
    }

    /// After the page's turn: follow the page, and show it in DevTools'
    /// document before its own turn paints it.
    fn turn(&mut self, app: &mut App) {
        let Some(open) = &mut self.open else {
            return;
        };
        if app.attached(open.attachment).is_none() {
            // Its window was closed, or the host detached it.
            if let Some(open) = self.open.take() {
                open.session.leave(app);
            }
            return;
        }
        if open.session.closing {
            self.close(app);
            return;
        }
        open.session.follow(app);
        if let Some(own) = app.attached_mut(open.attachment) {
            open.session.show(own);
        }
    }
}

/// DevTools while it is open: its app's attachment and the session.
struct Open {
    attachment: Attachment,
    session: Session,
}

/// What an open DevTools knows: its document's frame, its panels, and
/// what it follows of the page.
pub(crate) struct Session {
    frame: ui::Frame,
    pub(crate) shared: Shared,
    pub(crate) elements: Elements,
    pub(crate) styles: Styles,
    pub(crate) computed: Computed,
    pub(crate) layout: Layout,
    pub(crate) monitors: Monitors,
    /// The document node's children at the last turn. A new document
    /// keeps the document node's id but none of its children's: when
    /// every one of them is gone, the page shows another document.
    top: Vec<Node>,
    /// How many invalidation causes the page had recorded at the last turn
    /// (dropped ones too): the ones after it are this turn's.
    seen: u64,
    /// DevTools started observing the page, and stops when it closes.
    observing: bool,
    /// DevTools' key was pressed in its own window: it closes at the turn.
    pub(crate) closing: bool,
}

impl Session {
    /// Build DevTools' document in `own`, its app, and listen to it.
    fn mount(
        own: &mut App,
        tool: &Rc<RefCell<Tool>>,
        options: &Options,
        page: &mut Context,
    ) -> Result<Self, Status> {
        let mut elements = Elements::default();
        let mut styles = Styles::new(options.config.height);
        let mut computed = Computed::default();
        let mut layout = Layout::default();
        let window = (options.config.width, options.config.height);
        let mut monitors = Monitors::new(window);
        let mut titles = vec![
            elements.title(),
            styles.title(),
            computed.title(),
            layout.title(),
        ];
        let monitors_at = titles.len();
        titles.extend(monitors.titles());
        let frame = ui::Frame::mount(own, &titles)?;
        elements.mount(own, frame.panels[0])?;
        elements.guess_viewport(options.config.height);
        styles.mount(own, frame.panels[1])?;
        computed.mount(own, frame.panels[2])?;
        layout.mount(own, frame.panels[3])?;
        monitors.mount(own, &frame.panels[monitors_at..])?;
        let mut session = Self {
            frame,
            shared: Shared {
                active: titles[0],
                ..Shared::default()
            },
            elements,
            styles,
            computed,
            layout,
            monitors,
            top: page.children(page.root()).unwrap_or_default(),
            seen: 0,
            observing: false,
            closing: false,
        };
        session.listen(own, tool, options.key.clone())?;
        if page.records().is_none() {
            page.observe(Capacities::default());
            session.observing = true;
        }
        session.seen = causes_so_far(page).unwrap_or(0);
        Ok(session)
    }

    /// Subscribe to what the user does in DevTools' document.
    fn listen(
        &mut self,
        own: &mut App,
        tool: &Rc<RefCell<Tool>>,
        key: Option<Key>,
    ) -> Result<(), Status> {
        ui::listen(own, &self.frame, tool)?;
        panels::elements::listen(own, &self.elements, tool)?;
        panels::styles::listen(own, self.frame.panels[1], tool)?;
        panels::computed::listen(own, self.frame.panels[2], tool)?;
        panels::monitors::listen(own, &self.monitors, tool)?;
        // The key closes DevTools from its own window too; the wheel over
        // the tree or a list scrolls it (Erk has no scroll offset to read,
        // M7.2).
        let tool = Rc::clone(tool);
        own.intercept_input(move |own, input| {
            if let Some(key) = &key
                && let Some(state) = pressed(input, key)
            {
                if state == KeyState::Down
                    && let Some(session) = tool.borrow_mut().session()
                {
                    session.closing = true;
                }
                return true;
            }
            match input {
                Input::Wheel { dy, x, y, .. } => {
                    tool.borrow_mut().session().is_some_and(|session| {
                        session.elements.wheel(own, *x, *y, *dy)
                            || session.styles.wheel(own, *x, *y, *dy)
                            || session.computed.wheel(own, *x, *y, *dy)
                            || session.monitors.wheel(own, *x, *y, *dy)
                    })
                }
                _ => false,
            }
        });
        Ok(())
    }

    /// What changed on the page since the last turn, as far as DevTools
    /// shows it, and what the panels read of it.
    fn follow(&mut self, page: &mut Context) {
        let top = page.children(page.root()).unwrap_or_default();
        let mut changed = false;
        if top != self.top {
            if self.top.iter().all(|node| page.kind(*node).is_err()) {
                // A new document: nothing of the old one is left to show.
                self.shared.selected = None;
                self.elements.reset();
                self.styles.reset();
                self.computed.reset();
                self.layout.reset();
            }
            self.top = top;
            changed = true;
        }
        let (shows, any) = self.changed(page);
        changed |= shows;
        self.shared.page_changed = changed || any;
        if !page.picking() {
            self.shared.picking = false;
        }
        self.elements.follow(page, &mut self.shared, changed);
        // After Elements: what it selected, they show.
        self.styles.follow(page, &mut self.shared, changed);
        self.computed.follow(page, &mut self.shared, changed);
        self.layout.follow(page, &mut self.shared, changed);
        self.monitors.follow(page, &mut self.shared, changed);
    }

    /// Whether the page recorded a change since the last turn: one the
    /// tree shows (its shape, a text, an attribute), and one of any kind.
    /// Without records (the host stopped observing) every turn may have
    /// changed anything.
    fn changed(&mut self, page: &Context) -> (bool, bool) {
        let Some(records) = page.records() else {
            return (true, true);
        };
        let causes = &records.causes;
        let total = causes.dropped() + causes.len() as u64;
        let new = total.checked_sub(self.seen);
        self.seen = total;
        match new.map(usize::try_from) {
            Some(Ok(0)) => (false, false),
            // More than the ring kept, or rings started anew: all of it.
            Some(Ok(new)) if new <= causes.len() => {
                let shows = causes
                    .iter()
                    .rev()
                    .take(new)
                    .any(|record| panels::elements::shows(record.cause));
                (shows, true)
            }
            _ => (true, true),
        }
    }

    /// Show what was followed in DevTools' document.
    fn show(&mut self, own: &mut App) {
        self.frame.show_picking(own, self.shared.picking);
        if let Some(title) = self.shared.show.take() {
            self.activate(own, title);
        }
        self.elements.show(own);
        self.styles.show(own);
        self.computed.show(own);
        self.layout.show(own);
        self.monitors.show(own);
    }

    /// Show the panel titled `title` and mark its tab; whether there is
    /// one.
    pub(crate) fn activate(&mut self, own: &mut Context, title: &str) -> bool {
        let Some(index) = self.frame.titles.iter().position(|t| *t == title) else {
            return false;
        };
        if self.frame.activate(own, index).is_err() {
            return false;
        }
        self.shared.active = self.frame.titles[index];
        true
    }

    /// Take back what DevTools left on the page.
    fn leave(self, page: &mut Context) {
        if self.shared.picking && page.picking() {
            page.cancel_pick();
        }
        if self.shared.highlighted {
            let _ = page.highlight(None);
        }
        for (node, state) in self.shared.forced {
            let _ = page.force_state(node, state, false);
        }
        if self.observing {
            page.stop_observing();
        }
    }
}

/// How many invalidation causes the page has recorded, dropped ones too.
fn causes_so_far(page: &Context) -> Option<u64> {
    let causes = &page.records()?.causes;
    Some(causes.dropped() + causes.len() as u64)
}
