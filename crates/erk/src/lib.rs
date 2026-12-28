//! Erk: an embedded HTML/CSS UI engine, and its Rust API.
//!
//! An [`App`] is one document and one window (p1-contract §1.2). The thread
//! that makes it is its UI thread: the document, its styles and its layout
//! live there, so a change applies at once and a question is answered at
//! once. Only painting has a thread of its own, the raster, which gets each
//! frame as plain data (p1-contract §1.1). `App` is not `Send`: a call from
//! another thread does not compile. [`AppHandle`] is the way in from other
//! threads.
//!
//! The host subscribes to events on nodes; the callbacks run on the UI
//! thread between frames, with a [`Context`]: the document API, without the
//! loop. An `App` dereferences to its context.
//!
//! [`App::new`] makes an app with a window, which [`App::run`] opens;
//! [`App::headless`] one without, which the host ticks and gives input.
//! A second window is a second app attached to the first
//! ([`App::attach`]): the process has one event loop, and the owner's
//! drives both.
//!
//! ```
//! use std::cell::Cell;
//! use std::rc::Rc;
//!
//! let mut app = erk::App::headless(erk::Config::default()).unwrap();
//! // Buttons get their native look in M5; until then a style sizes them.
//! app.load_html(r#"<button id="b" style="display: inline-block; width: 80px; height: 30px">0</button>"#);
//! let button = app.query(None, "#b").unwrap().unwrap();
//! let count = Rc::new(Cell::new(0));
//! let counted = count.clone();
//! app.on(button, erk::EventKind::Click, move |cx, event| {
//!     counted.set(counted.get() + 1);
//!     cx.set_text(event.target, &counted.get().to_string()).unwrap();
//! })
//! .unwrap();
//! app.tick(0);
//! app.click(20.0, 15.0);
//! assert_eq!(count.get(), 1);
//! assert_eq!(app.text(button).unwrap(), "1");
//! ```
//!
//! A windowed app, as the README shows it: errors are `std::error::Error`s.
//!
//! ```no_run
//! use erk::{App, Config, EventKind};
//!
//! fn main() -> Result<(), Box<dyn std::error::Error>> {
//!     let mut app = App::new(Config { title: "Hello".to_owned(), ..Config::default() })?;
//!     app.load_html(r#"<button id="b">Click</button><p id="label">Not yet.</p>"#);
//!     let button = app.query(None, "#b")?.expect("the page has a button");
//!     let label = app.query(None, "#label")?.expect("the page has a label");
//!     app.on(button, EventKind::Click, move |cx, _event| {
//!         cx.set_text(label, "Clicked.").unwrap();
//!     })?;
//!     app.run()?;
//!     Ok(())
//! }
//! ```
//!
//! ```compile_fail
//! fn on_another_thread<T: Send>(_: T) {}
//! on_another_thread(erk::App::headless(erk::Config::default()).unwrap());
//! ```

mod access;
mod context;
mod events;
mod fonts;
mod handle;
mod ids;
mod records;
mod window;

use std::marker::PhantomData;
use std::ops::{Deref, DerefMut};
use std::panic::{AssertUnwindSafe, catch_unwind, resume_unwind};
use std::sync::Arc;
use std::sync::mpsc::Receiver;
use std::time::{Duration, Instant};

use erk_renderer::{ClipboardRequest, Engine, Painted, Prepared, RasterThread, Stage};

pub use context::{AccessNode, BatchError, Context, MatchedRule, Mutation, Ref, RuleOrigin};
pub use erk_renderer::{
    AccessRole, BoxModel, CaretRect, ForcedState, Frame, FrameStats, KeyInput, KeyState,
    MatchedDeclaration, NodeKind, PointerButton, PointerInput, PointerKind, ResourceKind,
    ResourceRequest,
};
pub use events::{Event, EventKind, Key, Modifiers, Phase, Subscription};
pub use handle::{AppHandle, Responder};
pub use ids::Node;
pub use records::{
    Capacities, Cause, CauseRecord, EventRecord, LogRecord, Records, ResourceRecord,
    ResourceStatus, Ring,
};

use crate::fonts::SystemFonts;

/// How long a windowless app waits for its raster to paint a frame before
/// it takes the raster to be gone.
const PAINT_PATIENCE: Duration = Duration::from_secs(60);

/// How many times a tick prepares a frame again when answers to its
/// resource requests arrive at once: an image, then a font its alt text
/// would use.
const ROUNDS: usize = 4;

/// What an app starts with.
#[derive(Clone, Debug, PartialEq)]
pub struct Config {
    /// The viewport in logical (CSS) pixels: the window's inner size, or a
    /// windowless app's frame at `scale`.
    pub width: u32,
    pub height: u32,
    /// Device pixels per CSS pixel of a windowless app; a window has its
    /// screen's.
    pub scale: f32,
    /// The window's title.
    pub title: String,
    /// The least severe messages the log callback gets.
    pub log_level: LogLevel,
    /// Draw text with the system's fonts (p1-contract §6.2). Without them
    /// every family is the embedded Noto Sans, the same on every machine,
    /// as tests want.
    pub system_fonts: bool,
    /// Draw the window on the GPU when the machine can; it falls back to the
    /// CPU when it cannot.
    pub gpu: bool,
    /// With `gpu`, draw through OpenGL rather than the platform's own
    /// graphics API (on Windows DX12). Measured on Windows (M5.13), the
    /// process held some 95 MB less on a small page and the whole page
    /// painted 3–5 times slower, still faster than the CPU. Without GL the
    /// window is drawn on the CPU.
    pub gl: bool,
}

impl Default for Config {
    fn default() -> Self {
        Self {
            width: 800,
            height: 600,
            scale: 1.0,
            title: "Erk".to_owned(),
            log_level: LogLevel::Warning,
            system_fonts: true,
            gpu: true,
            gl: false,
        }
    }
}

/// How severe a log message is; the numbers are `erk.h`'s.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
#[repr(u32)]
pub enum LogLevel {
    Error = 1,
    Warning = 2,
    Info = 3,
    Debug = 4,
}

/// Why a call failed (p1-contract §8). The numbers are `erk.h`'s
/// `ERK_ERR_*`; `ERK_OK` (0) is `Ok`.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
#[repr(i32)]
pub enum Status {
    /// No node, a value out of range, a selector that does not parse.
    InvalidArgument = 1,
    /// The node was removed, belongs to a document since replaced, or to
    /// another app.
    StaleNode = 2,
    /// Called from a thread other than the app's UI thread (C ABI only:
    /// in Rust such a call does not compile).
    WrongThread = 3,
    /// The caller's buffer is too small (C ABI only).
    BufferTooSmall = 4,
    /// No such subscription; the app behind a handle is gone.
    NotFound = 5,
    /// Not allowed inside a callback (C ABI only: a Rust callback gets no
    /// way to call it).
    Reentrant = 6,
    /// The call panicked; the app is poisoned.
    Panic = 7,
    /// An earlier call panicked; only destroying the app works.
    Poisoned = 8,
}

impl std::fmt::Display for Status {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(match self {
            Self::InvalidArgument => "invalid argument",
            Self::StaleNode => "stale node",
            Self::WrongThread => "called from a thread other than the app's",
            Self::BufferTooSmall => "buffer too small",
            Self::NotFound => "not found",
            Self::Reentrant => "not allowed inside a callback",
            Self::Panic => "the call panicked",
            Self::Poisoned => "the app is poisoned",
        })
    }
}

impl std::error::Error for Status {}

impl From<erk_renderer::Status> for Status {
    fn from(status: erk_renderer::Status) -> Self {
        match status {
            erk_renderer::Status::InvalidArgument => Self::InvalidArgument,
            erk_renderer::Status::StaleNode => Self::StaleNode,
        }
    }
}

/// Why [`App::run`] could not run: no window could be made, the platform's
/// event loop failed, or the app has no window.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct RunError(pub String);

impl std::fmt::Display for RunError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.0)
    }
}

impl std::error::Error for RunError {}

/// Input a host gives an app that has no window of its own, or synthetic
/// input for a test. Positions are in CSS pixels.
#[derive(Clone, Debug, PartialEq)]
pub enum Input {
    Pointer(PointerInput),
    Key(KeyInput),
    /// The wheel scrolled by `dx`, `dy` CSS pixels at `x`, `y`; positive
    /// values scroll towards the end of the page.
    Wheel {
        dx: f32,
        dy: f32,
        x: f32,
        y: f32,
    },
    /// What an input method is composing in the focused text field (M5
    /// plan, decision 6): `text`, shown at the caret and underlined but not
    /// yet typed, with the caret `caret` bytes into it (at its end for
    /// `None`). Empty text ends the composition. Keys do not edit the field
    /// while it lasts: they are the input method's.
    Preedit {
        text: String,
        caret: Option<usize>,
    },
    /// Text an input method committed: the composition ends and the text is
    /// typed in at the caret, an `input` event, as a paste is.
    Commit(String),
}

/// How long the stages of a frame took (p1-contract §8.1), measured by
/// this crate around the engine's stages: the core reads no clock.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct FrameTimings {
    /// The frame's number, from 1, given when it goes to the raster: a
    /// window's frame replaced before it was painted keeps its number and
    /// has no timings.
    pub frame: u64,
    /// The host's clock (`now_ns`) at the turn that prepared it.
    pub time_ns: u64,
    pub style_ns: u64,
    pub layout_ns: u64,
    pub display_list_ns: u64,
    /// From handing the frame to the raster until it reports it painted.
    pub raster_ns: u64,
}

type ResourceProvider = Box<dyn FnMut(&mut Context, &ResourceRequest, Responder)>;
type Log = Box<dyn FnMut(LogLevel, &str)>;
/// What sees input before the page ([`App::intercept_input`]).
type Interceptor = Box<dyn FnMut(&mut App, &Input) -> bool>;
/// What runs after each of the app's turns ([`App::on_turn`]).
type TurnHook = Box<dyn FnMut(&mut App)>;

/// Where an app's frames go.
enum Output {
    /// Frames the host reads; the raster paints on the CPU.
    Headless {
        raster: RasterThread,
        painted: Receiver<Painted>,
        frame: Option<Frame>,
    },
    /// The window, once it is open; its raster draws into it.
    Window(Option<RasterThread>),
}

/// One document and its window. See the crate's documentation.
pub struct App {
    cx: Context,
    output: Output,
    config: Config,
    fonts: Option<Arc<SystemFonts>>,
    resources: Option<ResourceProvider>,
    /// Where copied text goes and pasted text comes from.
    clipboard: Box<dyn Clipboard>,
    /// The host set the clipboard: a window keeps it.
    host_clipboard: bool,
    log: Option<Log>,
    /// The frame with the raster, and when it went there.
    painting: Option<(FrameTimings, Instant)>,
    /// The last frame painted.
    timings: Option<FrameTimings>,
    /// How many frames went to the raster: the last one's number.
    frames: u64,
    /// How many frames were prepared: a window's screen reader is told
    /// again only after one.
    pub(crate) prepared: u64,
    /// The apps attached to this one ([`App::attach`]), in the order they
    /// were attached; their windows belong to this app's event loop, so
    /// they go before it.
    attached: Vec<Slot>,
    /// The number the next attached app gets.
    next_attachment: u64,
    /// Attached to another app: its owner's loop drives it, and it has no
    /// apps of its own.
    has_owner: bool,
    /// The window and its event loop, between turns of the host's loop
    /// ([`App::pump`]). After `output`: the raster stops before the window
    /// goes.
    pumped: Option<Box<window::Pumped>>,
    /// The host's hooks in the loop (M7.2, p1-contract §7): before the
    /// page gets input, and after each turn.
    interceptors: Vec<Interceptor>,
    turn_hooks: Vec<TurnHook>,
    /// Not `Send`, not `Sync`: the UI thread's alone.
    _ui_thread: PhantomData<*const ()>,
}

impl App {
    /// An app with a window, which [`App::run`] opens. `InvalidArgument` for
    /// an empty viewport.
    pub fn new(config: Config) -> Result<Self, Status> {
        if config.width == 0 || config.height == 0 {
            return Err(Status::InvalidArgument);
        }
        Ok(Self::with_output(
            config,
            Engine::new(),
            Output::Window(None),
        ))
    }

    /// An app without a window: it paints on the CPU into frames the host
    /// reads with [`App::frame`], and takes its input from [`App::input`].
    /// For tests, offscreen rendering and hosts that draw the frames
    /// themselves. `InvalidArgument` for a viewport that is empty, larger
    /// than 65535 device pixels a side, or a scale that is not a positive
    /// number.
    pub fn headless(config: Config) -> Result<Self, Status> {
        let (width, height) = device_size(config.width, config.height, config.scale)?;
        let mut engine = Engine::new();
        engine.set_scale(config.scale);
        engine.resize(width, height);
        let (sink, painted) = std::sync::mpsc::channel();
        let raster = RasterThread::cpu(move |frame| {
            let _ = sink.send(frame);
        });
        let output = Output::Headless {
            raster,
            painted,
            frame: None,
        };
        Ok(Self::with_output(config, engine, output))
    }

    /// A windowless app's viewport is now `width` × `height` CSS pixels, at
    /// its scale: the next tick lays the document out again at that size
    /// and paints a frame of it. `InvalidArgument` for a size
    /// [`App::headless`] would refuse, and for an app with a window, whose
    /// size is the window's.
    pub fn resize(&mut self, width: u32, height: u32) -> Result<(), Status> {
        if !matches!(self.output, Output::Headless { .. }) {
            return Err(Status::InvalidArgument);
        }
        let (device_width, device_height) = device_size(width, height, self.config.scale)?;
        self.cx.engine.resize(device_width, device_height);
        self.config.width = width;
        self.config.height = height;
        Ok(())
    }

    fn with_output(config: Config, mut engine: Engine, output: Output) -> Self {
        let fonts = config.system_fonts.then(|| Arc::new(SystemFonts::scan()));
        if let Some(fonts) = &fonts {
            engine.set_fonts(fonts.catalogue().clone());
        }
        Self {
            cx: Context::new(engine, ids::new_app_key()),
            output,
            config,
            fonts,
            resources: None,
            clipboard: Box::new(OwnClipboard::default()),
            host_clipboard: false,
            log: None,
            painting: None,
            timings: None,
            frames: 0,
            prepared: 0,
            attached: Vec::new(),
            next_attachment: 0,
            has_owner: false,
            pumped: None,
            interceptors: Vec::new(),
            turn_hooks: Vec::new(),
            _ui_thread: PhantomData,
        }
    }

    /// Open the window and run until it closes (p1-contract §7: Erk's own
    /// event loop). A panic in a callback closes the window and comes out of
    /// here. One window at a time: the platform gives a process one event
    /// loop.
    pub fn run(&mut self) -> Result<(), RunError> {
        self.not_attached()?;
        if !matches!(self.output, Output::Window(None)) {
            return Err(RunError(
                "only an app made with App::new runs a window".to_owned(),
            ));
        }
        if self.pumped.is_some() {
            return Err(RunError(
                "the window is driven by App::pump: the process has one event loop".to_owned(),
            ));
        }
        window::run(self)
    }

    /// A turn of the window from the host's own event loop (p1-contract
    /// §7), for hosts that cannot give their thread to [`App::run`]: Node.js
    /// and Bun, whose timers and I/O would stop, or Python, whose signals
    /// would wait. The first turn opens the window. Each handles what came
    /// in (input, posted work, the raster's frames) and prepares a frame if
    /// something that shows changed; with nothing to do it waits until
    /// something comes, at most `timeout` (`None`: no limit) and no later
    /// than the page's next turn (the caret's blink).
    ///
    /// Whether the window is still open: once closed ([`Context::close`],
    /// or by the user) every later turn says so without waiting. A panic in
    /// a callback closes the window and comes out of here. Not for an app
    /// made with [`App::headless`], nor for one whose window [`App::run`]
    /// ran: the process has one event loop. On Windows a turn lasts while
    /// the user drags the window's edge, the platform's own loop running.
    pub fn pump(&mut self, timeout: Option<Duration>) -> Result<bool, RunError> {
        self.not_attached()?;
        if matches!(self.output, Output::Headless { .. }) {
            return Err(RunError(
                "only an app made with App::new has a window to pump".to_owned(),
            ));
        }
        window::pump(self, timeout)
    }

    /// An attached app has no loop of its own: refused before one is made,
    /// since the process gets one, its owner's.
    fn not_attached(&self) -> Result<(), RunError> {
        if self.has_owner {
            return Err(RunError(
                "an attached app is driven by its owner's loop".to_owned(),
            ));
        }
        Ok(())
    }

    /// Attach `app` to this one (M7.0, p1-contract §1.2): a second window
    /// driven by this app's loop, or, for two windowless apps, a second
    /// document this app's [`App::tick`] paints. The way to a second window:
    /// the platform gives a process one event loop, and each app run on its
    /// own would make one.
    ///
    /// The owner's turns drive it: its window opens with the owner's, or at
    /// the next turn when attached to an open one; [`App::tick`] ticks it
    /// too, and [`App::next_tick`] counts its turns. Its window's input
    /// reaches only its document, and its subscriptions made with
    /// [`Context::on_with_owner`] get the owner's context with their own.
    /// Closing its window ([`Context::close`], or by the user) ends the
    /// attachment and drops the app; the owner goes on. Closing the owner's
    /// window closes them all. [`App::detach`] gives it back to the host.
    ///
    /// `InvalidArgument` for a windowless app attached to one with a
    /// window or the other way round, for an app whose window has opened
    /// already, and for nesting: an attached app has no apps of its own,
    /// and an app with attached apps is attached to none.
    pub fn attach(&mut self, mut app: App) -> Result<Attachment, Status> {
        let windowed = |app: &App| matches!(app.output, Output::Window(_));
        let opened = !matches!(app.output, Output::Window(None) | Output::Headless { .. })
            || app.pumped.is_some();
        if self.has_owner || !app.attached.is_empty() || windowed(self) != windowed(&app) || opened
        {
            return Err(Status::InvalidArgument);
        }
        self.next_attachment += 1;
        let id = Attachment(self.next_attachment);
        app.has_owner = true;
        self.attached.push(Slot {
            id,
            app,
            window: None,
        });
        Ok(id)
    }

    /// The app attached as `id`; `None` once it is detached or its window
    /// has closed.
    pub fn attached(&self, id: Attachment) -> Option<&App> {
        self.attached
            .iter()
            .find(|slot| slot.id == id)
            .map(|slot| &slot.app)
    }

    /// The app attached as `id`, to change its document or subscribe to
    /// its nodes. Input given to it here has no owner to pass: its
    /// [`Context::on_with_owner`] subscriptions get input through
    /// [`App::input_attached`].
    pub fn attached_mut(&mut self, id: Attachment) -> Option<&mut App> {
        self.attached
            .iter_mut()
            .find(|slot| slot.id == id)
            .map(|slot| &mut slot.app)
    }

    /// Give the app attached as `id` back to the host: its window closes,
    /// and it is an app of its own again. `None` if it is not attached.
    pub fn detach(&mut self, id: Attachment) -> Option<App> {
        let at = self.attached.iter().position(|slot| slot.id == id)?;
        let Slot {
            mut app, window, ..
        } = self.attached.remove(at);
        // The raster stops before the window goes.
        if let Output::Window(raster) = &mut app.output {
            *raster = None;
        }
        drop(window);
        app.has_owner = false;
        Some(app)
    }

    /// Give the app attached as `id` input, as its window would: through
    /// this app, so its [`Context::on_with_owner`] subscriptions get this
    /// app's context. `NotFound` if it is not attached.
    pub fn input_attached(&mut self, id: Attachment, input: Input) -> Result<(), Status> {
        let slot = self
            .attached
            .iter_mut()
            .find(|slot| slot.id == id)
            .ok_or(Status::NotFound)?;
        slot.app.input_from(input, Some(&mut self.cx));
        Ok(())
    }

    /// Answer the document's resource requests (p1-contract §6): `provide`
    /// is called on the UI thread, between frames, once per URL, and may use
    /// the document as any callback may. Without a provider no resource
    /// loads. Font faces come from the system's fonts and never reach it.
    pub fn set_resource_provider(
        &mut self,
        provide: impl FnMut(&mut Context, &ResourceRequest, Responder) + 'static,
    ) {
        self.resources = Some(Box::new(provide));
    }

    /// Where copied text goes and pasted text comes from (M5 plan,
    /// decision 5), in place of the default: a window uses the system's
    /// clipboard, a windowless app (or a window where the system has none)
    /// its own, which copies and pastes within the app.
    pub fn set_clipboard(&mut self, clipboard: impl Clipboard + 'static) {
        self.clipboard = Box::new(clipboard);
        self.host_clipboard = true;
    }

    /// Where Erk's own messages go (a refused resource, how the window
    /// draws), as severe as the config's `log_level` or more.
    pub fn set_log(&mut self, log: impl FnMut(LogLevel, &str) + 'static) {
        self.log = Some(Box::new(log));
    }

    /// Give the page input, as a window would. Events it causes reach their
    /// subscriptions before this returns; a panic in one of them comes out
    /// of here. A key does what it does by default (Tab moves the focus,
    /// Enter clicks a button) after its event, unless a subscription
    /// prevented it ([`Context::prevent_default`]).
    pub fn input(&mut self, input: Input) {
        self.input_from(input, None);
    }

    /// Let `hook` see every input this app gets before its page does
    /// (M7.2, p1-contract §7): from its window, from [`App::input`], or
    /// through its owner's [`App::input_attached`]. Hooks are asked in the
    /// order they were added, before DevTools' pick mode; one that returns
    /// `true` takes the input, and neither the page nor a later hook gets
    /// it. For a shortcut of the whole app (DevTools' F12), or a list that
    /// scrolls itself. A hook gets the whole app, so it may attach an app
    /// to it or detach one. Hooks stay as long as the app; a panic in one
    /// comes out where the input went in.
    pub fn intercept_input(&mut self, hook: impl FnMut(&mut App, &Input) -> bool + 'static) {
        self.interceptors.push(Box::new(hook));
    }

    /// Run `hook` after each of this app's turns (M7.2, p1-contract §7):
    /// once its own frame is prepared, before the turns of the apps
    /// attached to it. Without a window [`App::tick`] is a turn; with one,
    /// each turn of its loop. A tool's window follows its page there in
    /// the same turn: what changed on the page this turn is known
    /// ([`Context::records`]), and its attached app is not painted yet.
    /// What a hook changes in this app shows in the same turn: when hooks
    /// ran, the app takes its turn once more, which prepares a frame only if
    /// something changed. Hooks run in the order they were added and stay
    /// as long as the app; a panic in one comes out of the turn.
    pub fn on_turn(&mut self, hook: impl FnMut(&mut App) + 'static) {
        self.turn_hooks.push(Box::new(hook));
    }

    /// Whether this app was made with [`App::new`] and has a window to
    /// open, rather than with [`App::headless`]: an app attached to it must
    /// be of the same kind.
    pub fn has_window(&self) -> bool {
        matches!(self.output, Output::Window(_))
    }

    /// Pass `input` through the interceptors; whether one took it.
    fn intercepted(&mut self, input: &Input) -> bool {
        if self.interceptors.is_empty() {
            return false;
        }
        let mut hooks = std::mem::take(&mut self.interceptors);
        let taken = catch_unwind(AssertUnwindSafe(|| {
            hooks.iter_mut().any(|hook| hook(self, input))
        }));
        // Hooks added while these ran come after them.
        hooks.append(&mut self.interceptors);
        self.interceptors = hooks;
        taken.unwrap_or_else(|panic| resume_unwind(panic))
    }

    /// Run the turn hooks; whether there were any.
    fn turned(&mut self) -> bool {
        if self.turn_hooks.is_empty() {
            return false;
        }
        let mut hooks = std::mem::take(&mut self.turn_hooks);
        let ran = catch_unwind(AssertUnwindSafe(|| {
            hooks.iter_mut().for_each(|hook| hook(self));
        }));
        hooks.append(&mut self.turn_hooks);
        self.turn_hooks = hooks;
        if let Err(panic) = ran {
            resume_unwind(panic);
        }
        true
    }

    /// [`App::input`], from the owner `owner` when it came through one.
    pub(crate) fn input_from(&mut self, input: Input, mut owner: Option<&mut Context>) {
        if self.intercepted(&input) {
            return;
        }
        // DevTools' pick mode takes the pointer from the page (M7.1).
        if let Input::Pointer(pointer) = &input
            && self.cx.pick_input(pointer)
        {
            return;
        }
        let events = match input {
            Input::Pointer(pointer) => self.cx.engine.pointer(&pointer),
            Input::Key(key) => {
                let prevented = self
                    .cx
                    .engine
                    .key(&key)
                    .is_some_and(|event| self.cx.dispatch(event, owner.as_deref_mut()));
                if prevented {
                    Vec::new()
                } else {
                    let mut events = self.cx.engine.key_default(&key);
                    // Copy, cut or paste: the clipboard is the host's.
                    match self.cx.engine.take_clipboard() {
                        Some(ClipboardRequest::Write(text)) => self.clipboard.write(&text),
                        Some(ClipboardRequest::Read) => {
                            if let Some(text) = self.clipboard.read() {
                                events.extend(self.cx.engine.paste(&text));
                            }
                        }
                        None => {}
                    }
                    events
                }
            }
            Input::Wheel { dx, dy, x, y } => {
                self.cx.engine.wheel((dx, dy), (x, y));
                Vec::new()
            }
            Input::Preedit { text, caret } => self.cx.engine.compose(&text, caret),
            Input::Commit(text) => self.cx.engine.commit_composition(&text),
        };
        for event in events {
            self.deliver(event, &mut owner);
        }
    }

    /// Move the focus to `node` without a pointer, as a screen reader does
    /// when it asks (DOM's `focus()`): a focusable element takes it and
    /// shows it (`:focus-visible`); any other node leaves it where it is.
    /// The blur and focus events reach their subscriptions before this
    /// returns.
    pub fn focus(&mut self, node: Node) -> Result<(), Status> {
        self.focus_from(node, None)
    }

    /// [`App::focus`], from the owner `owner` when it came through one.
    pub(crate) fn focus_from(
        &mut self,
        node: Node,
        mut owner: Option<&mut Context>,
    ) -> Result<(), Status> {
        let node = self.cx.inward(node);
        for event in self.cx.engine.focus(node)? {
            self.deliver(event, &mut owner);
        }
        Ok(())
    }

    /// Dispatch `event`, then what follows it, each the same way: a click
    /// does what it does by default (a summary opens its `details`, a
    /// button its popover) unless a subscription prevented it, and a
    /// popover opens after its `beforetoggle` unless one prevented that.
    fn deliver(&mut self, event: erk_renderer::Event, owner: &mut Option<&mut Context>) {
        let prevented = self.cx.dispatch(event.clone(), owner.as_deref_mut());
        for follow in self.cx.engine.follow(&event, prevented) {
            self.deliver(follow, owner);
        }
    }

    /// A primary-button click at `x`, `y`: down, then up.
    pub fn click(&mut self, x: f32, y: f32) {
        for kind in [PointerKind::Down, PointerKind::Up] {
            self.input(Input::Pointer(PointerInput {
                kind,
                x,
                y,
                button: PointerButton::Primary,
                modifiers: Modifiers::default(),
            }));
        }
    }

    /// When, on the clock [`App::tick`] is given, the page next looks
    /// different with nothing done to it: the caret's next blink, or the
    /// next frame while a transition runs. A host running its own loop
    /// ticks then, or at its next input; `None` while nothing on the page
    /// moves by itself. The earliest of this app's and its attached apps'.
    pub fn next_tick(&self) -> Option<u64> {
        let attached = self.attached.iter().filter_map(|slot| slot.app.next_tick());
        attached.chain(self.cx.engine.next_tick()).min()
    }

    /// Where the focused text field's caret is, in CSS pixels on the
    /// viewport, as of the last frame; `None` without one. The box around
    /// it once its field's transforms have moved it, there while it blinks
    /// off too: an input method's candidate window goes there (M5 plan,
    /// decision 6). A window tells the system itself; a host that draws the
    /// frames reads it after each tick.
    pub fn caret_rect(&self) -> Option<CaretRect> {
        self.cx.engine.caret_rect()
    }

    /// Run a turn of the app at `now_ns`, the host's monotonic clock in
    /// nanoseconds (p1-contract §7: the core reads no clock). Work posted
    /// from other threads and answers to resource requests are handled
    /// first; then, if something that shows has changed, the frame is
    /// prepared and painted, and a windowless app waits for its pixels.
    /// The caret's blink (M5.8) and transitions (M5.12) go by this clock;
    /// [`App::next_tick`] says when the next turn is due for them. The
    /// hooks of [`App::on_turn`] run after it, and the apps attached to
    /// this one ([`App::attach`]) get a turn after them.
    pub fn tick(&mut self, now_ns: u64) {
        self.tick_own(now_ns);
        if self.turned() {
            // What the hooks changed shows in this turn.
            self.tick_own(now_ns);
        }
        for slot in &mut self.attached {
            slot.app.tick(now_ns);
        }
    }

    fn tick_own(&mut self, now_ns: u64) {
        self.cx.engine.set_time(now_ns);
        // The events since the last turn are this one's: its frame shows
        // what they did.
        if let Some(records) = &mut self.cx.records {
            records.stamp(now_ns);
        }
        // A window not yet open has no raster to paint with.
        if matches!(self.output, Output::Window(None)) {
            self.cx.drain();
            self.flush_log();
            return;
        }
        let prepared = self.turn(now_ns);
        self.flush_log();
        let Some((prepared, mut timings)) = prepared else {
            return;
        };
        self.frames += 1;
        timings.frame = self.frames;
        self.painting = Some((timings, Instant::now()));
        match &mut self.output {
            Output::Headless {
                raster,
                painted,
                frame,
            } => {
                raster.paint(prepared);
                // While the raster paints.
                self.cx.engine.warm();
                while let Ok(done) = painted.recv_timeout(PAINT_PATIENCE) {
                    if let Painted::Frame(done) = done {
                        *frame = Some(done);
                        self.painted();
                        return;
                    }
                }
                panic!("the raster thread stopped");
            }
            Output::Window(Some(raster)) => {
                raster.paint(prepared);
                self.cx.engine.warm();
            }
            Output::Window(None) => unreachable!("checked above"),
        }
    }

    /// Handle what arrived, then prepare the frame if something that shows
    /// has changed. Resource requests go to the system's fonts and the
    /// host's provider; when answers arrive at once the frame is prepared
    /// again with them, and the one prepared without them only brings the
    /// raster's tables up to date.
    fn turn(&mut self, now_ns: u64) -> Option<(Prepared, FrameTimings)> {
        for round in 1..=ROUNDS {
            self.cx.drain();
            self.flush_log();
            let start = Instant::now();
            let mut ends = [Duration::ZERO; 3];
            let (prepared, requests) = self.cx.engine.prepare_marked(&mut |stage| {
                let at = match stage {
                    Stage::Style => 0,
                    Stage::Layout => 1,
                    Stage::DisplayList => 2,
                };
                ends[at] = start.elapsed();
            });
            // This round's frame, or the one the turn sends after it.
            self.cx.take_causes(self.frames + 1);
            let nanos = |d: Duration| u64::try_from(d.as_nanos()).unwrap_or(u64::MAX);
            let timings = FrameTimings {
                frame: 0,
                time_ns: now_ns,
                style_ns: nanos(ends[0]),
                layout_ns: nanos(ends[1].saturating_sub(ends[0])),
                display_list_ns: nanos(ends[2].saturating_sub(ends[1])),
                raster_ns: 0,
            };
            for request in requests {
                self.request(&request);
            }
            let answered = self.cx.collect();
            let last = round == ROUNDS || !answered;
            self.prepared += u64::from(prepared.is_some());
            match prepared {
                Some(prepared) if !last => self.skip(prepared),
                Some(prepared) => return Some((prepared, timings)),
                None if last => return None,
                None => {}
            }
        }
        None
    }

    /// Ask for `request`: a font face of the system's, or the host's
    /// resource. With no one to answer, it is missing at once.
    fn request(&mut self, request: &ResourceRequest) {
        if let Some(records) = &mut self.cx.records {
            records.asked(request.id, &request.url, request.kind);
        }
        let responder = self.cx.responder(request.id);
        match (request.kind, &self.fonts, &mut self.resources) {
            (ResourceKind::Font, Some(fonts), _) => match fonts.data(&request.url) {
                // The bytes say what kind of font file it is.
                Some(data) => responder.respond("", data),
                None => responder.missing(),
            },
            (ResourceKind::Font, None, _) | (_, _, None) => responder.missing(),
            (_, _, Some(provide)) => provide(&mut self.cx, request, responder),
        }
    }

    fn skip(&self, prepared: Prepared) {
        match &self.output {
            Output::Headless { raster, .. } | Output::Window(Some(raster)) => raster.skip(prepared),
            Output::Window(None) => {}
        }
    }

    /// Pass the engine's warnings to the log.
    fn flush_log(&mut self) {
        for warning in self.cx.engine.take_warnings() {
            self.log(LogLevel::Warning, &warning);
        }
    }

    /// Send the host's own `message` to the log: the callback
    /// [`App::set_log`] gave, at the configured level, and DevTools'
    /// Console ([`Context::observe`]) whatever the level.
    pub fn log(&mut self, level: LogLevel, message: &str) {
        if let Some(records) = &mut self.cx.records {
            records.log(level, message);
        }
        if let Some(log) = &mut self.log
            && level <= self.config.log_level
        {
            log(level, message);
        }
    }

    /// Ask the window's raster for its last CPU frame again: the window
    /// let its copy go once it was on screen.
    pub(crate) fn frame_again(&self) {
        if let Output::Window(Some(raster)) = &self.output {
            raster.again();
        }
    }

    /// The raster has painted the frame it was given: its timings are
    /// complete.
    pub(crate) fn painted(&mut self) {
        if let Some((mut timings, sent)) = self.painting.take() {
            timings.raster_ns = u64::try_from(sent.elapsed().as_nanos()).unwrap_or(u64::MAX);
            self.timings = Some(timings);
            if let Some(records) = &mut self.cx.records {
                records.frame(timings);
            }
        }
    }

    /// How long the last painted frame's stages took (p1-contract §8.1,
    /// `erk_last_frame_timings`); `None` before the first.
    pub fn last_frame_timings(&self) -> Option<FrameTimings> {
        self.timings
    }

    /// The last frame a windowless app painted.
    pub fn frame(&self) -> Option<&Frame> {
        match &self.output {
            Output::Headless { frame, .. } => frame.as_ref(),
            Output::Window(_) => None,
        }
    }
}

/// An app attached to another ([`App::attach`]): the owner's name for it.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct Attachment(u64);

/// An attached app and, once its owner's loop has opened it, its window.
/// The app first: its raster stops before the window goes.
struct Slot {
    id: Attachment,
    app: App,
    window: Option<window::Session>,
}

/// A windowless viewport of `width` × `height` CSS pixels in device pixels
/// at `scale`: each side from 1 to 65535, or `InvalidArgument`. A scale
/// that is not a positive number gives no side in range.
fn device_size(width: u32, height: u32, scale: f32) -> Result<(u16, u16), Status> {
    let side = |logical: u32| {
        let device = (logical as f32 * scale).round();
        (1.0..=f32::from(u16::MAX))
            .contains(&device)
            .then_some(device as u16)
            .ok_or(Status::InvalidArgument)
    };
    Ok((side(width)?, side(height)?))
}

impl Deref for App {
    type Target = Context;

    fn deref(&self) -> &Context {
        &self.cx
    }
}

impl DerefMut for App {
    fn deref_mut(&mut self) -> &mut Context {
        &mut self.cx
    }
}

/// Where copied text goes and pasted text comes from: the system's
/// clipboard, or one the host keeps (M5 plan, decision 5; the core does no
/// I/O).
pub trait Clipboard {
    /// The clipboard's text, if it holds text.
    fn read(&mut self) -> Option<String>;
    /// Put `text` on the clipboard.
    fn write(&mut self, text: &str);
}

/// The clipboard an app has until its host sets one: its own, which copies
/// and pastes within the app.
#[derive(Default)]
struct OwnClipboard(Option<String>);

impl Clipboard for OwnClipboard {
    fn read(&mut self) -> Option<String> {
        self.0.clone()
    }

    fn write(&mut self, text: &str) {
        self.0 = Some(text.to_owned());
    }
}
