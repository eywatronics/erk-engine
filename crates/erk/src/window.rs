//! An app's window and its event loop (p1-contract §7: Erk's own loop):
//! winit for the window and its input, the raster drawing into it on the
//! GPU, or softbuffer putting the raster's CPU frames on screen.
//!
//! The loop runs on the UI thread, the app's. Input goes to the app as it
//! comes; once the loop has nothing left to do it ticks the app, which
//! prepares a frame if something that shows has changed and hands it to the
//! raster. What the raster paints, and messages other threads send the app,
//! come back as user events that wake the loop.
//!
//! The process has one event loop (winit makes a second fail), so the apps
//! attached to the one that runs it (M7.0) have their windows in it: each
//! window's events go to its own app, by the window's id.

use std::num::NonZeroU32;
use std::panic::{AssertUnwindSafe, catch_unwind, resume_unwind};
use std::sync::Arc;
use std::time::{Duration, Instant};

use erk_renderer::{CaretRect, Cursor, Frame, Painted, Raster, RasterThread};
use softbuffer::{Context as SoftContext, Surface};
use winit::application::ApplicationHandler;
use winit::dpi::{LogicalPosition, LogicalSize};
use winit::event::{ElementState, Ime, MouseButton, MouseScrollDelta, StartCause, WindowEvent};
use winit::event_loop::{ActiveEventLoop, ControlFlow, EventLoop, EventLoopProxy};
use winit::keyboard::{Key as WinitKey, NamedKey};
use winit::platform::pump_events::{EventLoopExtPumpEvents, PumpStatus};
use winit::window::{CursorIcon, Window, WindowId};

use crate::{
    App, Attachment, Clipboard, Context, Input, Key, KeyInput, KeyState, LogLevel, Modifiers,
    Output, PointerButton, PointerInput, PointerKind, RunError, Slot,
};

/// A panic in the host's callbacks, carried out of the loop.
type Panic = Box<dyn std::any::Any + Send>;

/// Whose window something happened to: the app that runs the loop, or an
/// app attached to it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Target {
    Owner,
    Attached(Attachment),
}

enum UserEvent {
    /// What a window's raster painted.
    Painted(Target, Painted),
    /// Another thread sent an app a message: tick it.
    Wake,
    /// A screen reader asked a window for its tree, asked for an action, or
    /// went away (M5.11).
    Access(accesskit_winit::Event),
}

impl From<accesskit_winit::Event> for UserEvent {
    fn from(event: accesskit_winit::Event) -> Self {
        UserEvent::Access(event)
    }
}

/// Run `app`'s window, and its attached apps', until it closes.
pub(crate) fn run(app: &mut App) -> Result<(), RunError> {
    let (event_loop, mut session) = open(app)?;
    let mut host = Host {
        app,
        s: &mut session,
        panic: None,
    };
    let result = event_loop.run_app(&mut host);
    let panic = host.panic.take();
    // The raster stops with the window, and the attached apps go with it.
    host.app.output = Output::Window(None);
    host.app.attached.clear();
    if let Some(panic) = panic {
        resume_unwind(panic);
    }
    result.map_err(|error| RunError(error.to_string()))
}

/// A window driven a turn at a time from the host's loop (`App::pump`):
/// what lasts from one turn to the next. The session before the loop, so
/// the window goes before the loop it belongs to.
pub(crate) struct Pumped {
    session: Session,
    event_loop: EventLoop<UserEvent>,
    /// The window closed: every later turn says so and does nothing.
    closed: bool,
}

/// A turn of `app`'s window, and its attached apps'; the first opens it.
/// Whether it is still open.
pub(crate) fn pump(app: &mut App, timeout: Option<Duration>) -> Result<bool, RunError> {
    let mut pumped = match app.pumped.take() {
        Some(pumped) => pumped,
        None => {
            let (event_loop, session) = open(app)?;
            Box::new(Pumped {
                session,
                event_loop,
                closed: false,
            })
        }
    };
    let mut panic = None;
    if !pumped.closed {
        let Pumped {
            session,
            event_loop,
            closed,
        } = &mut *pumped;
        let mut host = Host {
            app,
            s: session,
            panic: None,
        };
        let status = event_loop.pump_app_events(timeout, &mut host);
        if let PumpStatus::Exit(_) = status {
            *closed = true;
            // The raster stops, and the window closes with it; the attached
            // apps go with it.
            host.app.output = Output::Window(None);
            host.app.attached.clear();
            host.s.frame = None;
            host.s.window = None;
        }
        panic = host.panic.take();
    }
    let open = !pumped.closed;
    app.pumped = Some(pumped);
    if let Some(panic) = panic {
        resume_unwind(panic);
    }
    Ok(open)
}

/// The process's event loop for `app`'s window, and the window's session
/// before it opens.
fn open(app: &mut App) -> Result<(EventLoop<UserEvent>, Session), RunError> {
    let event_loop = EventLoop::<UserEvent>::with_user_event()
        .build()
        .map_err(|error| RunError(error.to_string()))?;
    let session = Session::new(event_loop.create_proxy(), Instant::now());
    session.join(app);
    Ok((event_loop, session))
}

/// The clipboard a window copies to and pastes from: the host's if it set
/// one, or else the system's, `system` (made only then). Where the system
/// has none (no display server) the app keeps its own, and says so.
fn window_clipboard(app: &mut App, system: impl FnOnce() -> Result<Box<dyn Clipboard>, String>) {
    if app.host_clipboard {
        return;
    }
    match system() {
        Ok(system) => app.clipboard = system,
        Err(error) => app.log(
            LogLevel::Warning,
            &format!("no system clipboard ({error}): copying within the app"),
        ),
    }
}

/// The system's clipboard, text only. Holding it keeps what was copied on
/// offer where the system needs its owner alive (X11). A failure to read is
/// an empty clipboard; a failure to write leaves it as it was, as a paste
/// that finds nothing would.
struct SystemClipboard(arboard::Clipboard);

impl Clipboard for SystemClipboard {
    fn read(&mut self) -> Option<String> {
        retried(|| self.0.get_text()).ok()
    }

    fn write(&mut self, text: &str) {
        let _ = retried(|| self.0.set_text(text));
    }
}

/// How many times the clipboard is tried while another program holds it,
/// and how long apart. Programs that watch the clipboard (Windows' own
/// clipboard history among them) open it for a moment to read what was
/// copied: a paste at that moment would find nothing. At most 95 ms in
/// all, once, for a key the user pressed; a program that holds it longer
/// (seconds, seen on a desktop with a clipboard watcher) is not waited
/// for, and the paste finds nothing.
const CLIPBOARD_TRIES: u32 = 20;
const CLIPBOARD_WAIT: Duration = Duration::from_millis(5);

/// `attempt`, tried again while another program holds the clipboard.
fn retried<T>(mut attempt: impl FnMut() -> Result<T, arboard::Error>) -> Result<T, arboard::Error> {
    let mut tries = 1;
    loop {
        match attempt() {
            Err(arboard::Error::ClipboardOccupied) if tries < CLIPBOARD_TRIES => {
                std::thread::sleep(CLIPBOARD_WAIT);
                tries += 1;
            }
            result => return result,
        }
    }
}

struct WindowState {
    window: Arc<Window>,
    /// The platform's accessibility adapter, made before the window
    /// showed, as AccessKit requires.
    access: accesskit_winit::Adapter,
    /// softbuffer's surface, made when the first CPU frame arrives: on the
    /// GPU path the raster draws into the window itself.
    surface: Option<Surface<Arc<Window>, Arc<Window>>>,
}

/// What a window keeps from one event to the next, and, when the host
/// pumps it, from one turn to the next.
pub(crate) struct Session {
    proxy: EventLoopProxy<UserEvent>,
    window: Option<WindowState>,
    /// A CPU frame not yet in the window's buffer. Once there it goes: the
    /// buffer holds the pixels, the raster a copy of its own for the next
    /// frame, and a third would only grow the app by a frame (M5.13).
    frame: Option<Frame>,
    /// The window's size in device pixels when its buffer last showed a
    /// CPU frame: `None` before the first, and once the GPU draws.
    shown: Option<(u32, u32)>,
    /// Where the pointer is, in CSS pixels, and the modifier keys held: a
    /// button event carries neither.
    pointer: (f32, f32),
    modifiers: Modifiers,
    /// The loop's clock, the one the apps' ticks get.
    started: Instant,
    /// The cursor the window shows.
    cursor: Option<Cursor>,
    /// Where the window last told the system the caret is.
    caret: Option<CaretRect>,
    /// Whether the window lets the input method work: while the focus is
    /// in a text field that takes a composition.
    ime: bool,
    /// What the screen reader was last told, while one listens (M5.11).
    access: Option<crate::access::AccessSync>,
}

impl Session {
    /// A window's session before it opens, in the loop `proxy` reaches, on
    /// the loop's clock.
    fn new(proxy: EventLoopProxy<UserEvent>, started: Instant) -> Self {
        Self {
            proxy,
            window: None,
            frame: None,
            shown: None,
            pointer: (0.0, 0.0),
            modifiers: Modifiers::default(),
            started,
            cursor: None,
            caret: None,
            ime: false,
            access: None,
        }
    }

    /// `app` gets what a window gives it: the system's clipboard, and
    /// messages from other threads waking the loop.
    fn join(&self, app: &mut App) {
        window_clipboard(app, || {
            arboard::Clipboard::new()
                .map(|system| Box::new(SystemClipboard(system)) as Box<dyn Clipboard>)
                .map_err(|error| error.to_string())
        });
        let waker = self.proxy.clone();
        // Fails harmlessly once the loop has ended.
        app.cx.wake_with(move || {
            let _ = waker.send_event(UserEvent::Wake);
        });
    }
}

/// The event loop's handler for a run of it, or a turn: the app that runs
/// it, its window's session, and a panic in a callback of any window.
struct Host<'a> {
    app: &'a mut App,
    s: &'a mut Session,
    panic: Option<Panic>,
}

impl Host<'_> {
    /// The owner's window.
    fn owner(&mut self) -> Win<'_> {
        Win {
            app: self.app,
            s: self.s,
            owner: None,
            panic: &mut self.panic,
            target: Target::Owner,
        }
    }

    /// The window of the app attached as `id`, once it has a session.
    fn attached(&mut self, id: Attachment) -> Option<Win<'_>> {
        let App { cx, attached, .. } = &mut *self.app;
        let Slot { app, window, .. } = attached.iter_mut().find(|slot| slot.id == id)?;
        Some(Win {
            app,
            s: window.as_mut()?,
            owner: Some(cx),
            panic: &mut self.panic,
            target: Target::Attached(id),
        })
    }

    fn win(&mut self, target: Target) -> Option<Win<'_>> {
        match target {
            Target::Owner => Some(self.owner()),
            Target::Attached(id) => self.attached(id),
        }
    }

    /// Whose window the window `id` is.
    fn target(&self, id: WindowId) -> Option<Target> {
        let is = |session: &Session| {
            session
                .window
                .as_ref()
                .is_some_and(|state| state.window.id() == id)
        };
        if is(self.s) {
            return Some(Target::Owner);
        }
        self.app
            .attached
            .iter()
            .find(|slot| slot.window.as_ref().is_some_and(is))
            .map(|slot| Target::Attached(slot.id))
    }

    /// Open the windows of the apps attached since the last turn, once the
    /// owner's is open. One that cannot be made ends its attachment, as
    /// closing it would.
    fn open_attached(&mut self, event_loop: &ActiveEventLoop) {
        while let Some(slot) = self
            .app
            .attached
            .iter_mut()
            .find(|slot| slot.window.is_none())
        {
            let id = slot.id;
            let session = Session::new(self.s.proxy.clone(), self.s.started);
            session.join(&mut slot.app);
            slot.window = Some(session);
            if !self
                .attached(id)
                .is_some_and(|mut win| win.create(event_loop))
            {
                self.close(id);
            }
        }
    }

    /// Close the window of the app attached as `id`: its attachment ends,
    /// and the app goes, its raster before its window.
    fn close(&mut self, id: Attachment) {
        self.app.attached.retain(|slot| slot.id != id);
    }
}

/// One window's share of a turn: its app, its session, and, for an app
/// attached to another, the owner's context its callbacks may get.
struct Win<'a> {
    app: &'a mut App,
    s: &'a mut Session,
    owner: Option<&'a mut Context>,
    /// The loop's, whichever window the panic came from.
    panic: &'a mut Option<Panic>,
    target: Target,
}

impl Win<'_> {
    /// Run `work` on the app, with the owner's context when it has one; a
    /// panic in it ends the loop and comes out of `run` (p1-contract §8),
    /// instead of unwinding through the platform's event loop.
    fn guarded(
        &mut self,
        event_loop: &ActiveEventLoop,
        work: impl FnOnce(&mut App, Option<&mut Context>),
    ) {
        if self.panic.is_some() {
            return;
        }
        let (app, owner) = (&mut *self.app, self.owner.as_deref_mut());
        if let Err(panic) = catch_unwind(AssertUnwindSafe(|| work(app, owner))) {
            *self.panic = Some(panic);
            event_loop.exit();
        }
    }

    fn input(&mut self, event_loop: &ActiveEventLoop, input: Input) {
        self.guarded(event_loop, |app, owner| app.input_from(input, owner));
    }

    fn pointer(&mut self, event_loop: &ActiveEventLoop, kind: PointerKind, button: PointerButton) {
        let input = Input::Pointer(PointerInput {
            kind,
            x: self.s.pointer.0,
            y: self.s.pointer.1,
            button,
            modifiers: self.s.modifiers,
        });
        self.input(event_loop, input);
    }

    /// Make the window, hidden until its accessibility adapter is made
    /// (AccessKit), and its raster. Whether it could be made.
    fn create(&mut self, event_loop: &ActiveEventLoop) -> bool {
        let config = &self.app.config;
        let attributes = Window::default_attributes()
            .with_title(&config.title)
            .with_inner_size(LogicalSize::new(config.width, config.height))
            .with_visible(false);
        let window = match event_loop.create_window(attributes) {
            Ok(window) => Arc::new(window),
            Err(error) => {
                let message = format!("cannot create a window: {error}");
                self.app.log(LogLevel::Error, &message);
                return false;
            }
        };
        let (proxy, target) = (self.s.proxy.clone(), self.target);
        let sink = move |painted| {
            let _ = proxy.send_event(UserEvent::Painted(target, painted));
        };
        // Made here, on the window's thread: some platforms give a window's
        // handle only there.
        let raster = if self.app.config.gpu && self.app.config.gl {
            RasterThread::on_window_gl(window.clone(), sink)
        } else if self.app.config.gpu {
            RasterThread::on_window(window.clone(), sink)
        } else {
            RasterThread::cpu(sink)
        };
        self.app.output = Output::Window(Some(raster));
        self.fit(&window);
        let access = accesskit_winit::Adapter::with_event_loop_proxy(
            event_loop,
            &window,
            self.s.proxy.clone(),
        );
        window.set_visible(true);
        self.s.window = Some(WindowState {
            window,
            access,
            surface: None,
        });
        true
    }

    /// The engine lays out at the window's scale (device pixels per CSS
    /// pixel), in its size in device pixels: a page laid out for 800 CSS
    /// pixels fills an 800-point window on any screen, sharply.
    fn fit(&mut self, window: &Window) {
        let clamp = |v: u32| u16::try_from(v).unwrap_or(u16::MAX);
        let size = window.inner_size();
        let engine = &mut self.app.cx.engine;
        engine.set_scale(window.scale_factor() as f32);
        engine.resize(clamp(size.width), clamp(size.height));
    }

    fn scale(&self) -> f64 {
        self.s
            .window
            .as_ref()
            .map_or(1.0, |state| state.window.scale_factor())
    }

    fn redraw(&mut self) {
        // Only frames the CPU painted are this window's to show.
        if self.s.frame.is_none() && self.s.shown.is_none() {
            return;
        }
        let Some(state) = &mut self.s.window else {
            return;
        };
        if state.surface.is_none() {
            let surface = SoftContext::new(state.window.clone())
                .and_then(|context| Surface::new(&context, state.window.clone()));
            match surface {
                Ok(surface) => state.surface = Some(surface),
                Err(error) => {
                    let message = format!("cannot draw into the window: {error}");
                    self.app.log(LogLevel::Error, &message);
                    return;
                }
            }
        }
        let Some(surface) = state.surface.as_mut() else {
            return;
        };
        let size = state.window.inner_size();
        let (Some(width), Some(height)) =
            (NonZeroU32::new(size.width), NonZeroU32::new(size.height))
        else {
            return; // minimised
        };
        if surface.resize(width, height).is_err() {
            return;
        }
        let Ok(mut buffer) = surface.buffer_mut() else {
            return;
        };
        let now = (size.width, size.height);
        match redraw_plan(self.s.frame.is_some(), self.s.shown, now, buffer.age()) {
            Redraw::Show => {
                let _ = buffer.present();
            }
            Redraw::Blit => {
                let frame = self.s.frame.take().expect("a frame arrived");
                let (width, height) = (size.width as usize, size.height as usize);
                // White until the raster has caught up with the window's size.
                buffer.fill(0x00ff_ffff);
                blit(&frame, &mut buffer, width, height);
                if buffer.present().is_ok() {
                    self.s.shown = Some(now);
                } else {
                    self.s.frame = Some(frame);
                }
            }
            Redraw::Ask => {
                buffer.fill(0x00ff_ffff);
                let _ = buffer.present();
                self.app.frame_again();
            }
        }
    }

    /// What happened to the window; whether the user asked to close it.
    fn window_event(&mut self, event_loop: &ActiveEventLoop, event: WindowEvent) -> bool {
        if let Some(state) = &mut self.s.window {
            state.access.process_event(&state.window, &event);
        }
        match event {
            WindowEvent::CloseRequested => return true,
            WindowEvent::Resized(_) | WindowEvent::ScaleFactorChanged { .. } => {
                if let Some(window) = self.s.window.as_ref().map(|state| state.window.clone()) {
                    self.fit(&window);
                    window.request_redraw();
                }
            }
            WindowEvent::RedrawRequested => self.redraw(),
            WindowEvent::CursorMoved { position, .. } => {
                // The engine works in CSS pixels.
                let scale = self.scale();
                self.s.pointer = ((position.x / scale) as f32, (position.y / scale) as f32);
                self.pointer(event_loop, PointerKind::Move, PointerButton::None);
            }
            WindowEvent::MouseWheel { delta, .. } => {
                let (dx, dy) = wheel_delta(delta, self.scale(), self.s.modifiers.shift);
                let (x, y) = self.s.pointer;
                self.input(event_loop, Input::Wheel { dx, dy, x, y });
            }
            WindowEvent::CursorLeft { .. } => {
                self.pointer(event_loop, PointerKind::Leave, PointerButton::None);
            }
            WindowEvent::MouseInput { state, button, .. } => {
                let button = match button {
                    MouseButton::Left => PointerButton::Primary,
                    MouseButton::Right => PointerButton::Secondary,
                    MouseButton::Middle => PointerButton::Middle,
                    _ => return false,
                };
                let kind = match state {
                    ElementState::Pressed => PointerKind::Down,
                    ElementState::Released => PointerKind::Up,
                };
                self.pointer(event_loop, kind, button);
            }
            // Synthetic presses are keys already held when the window
            // gained the focus: not typed on the page.
            WindowEvent::KeyboardInput {
                event,
                is_synthetic: false,
                ..
            } => {
                let input = Input::Key(KeyInput {
                    key: key(&event.logical_key),
                    state: match event.state {
                        ElementState::Pressed => KeyState::Down,
                        ElementState::Released => KeyState::Up,
                    },
                    modifiers: self.s.modifiers,
                });
                self.input(event_loop, input);
            }
            WindowEvent::Ime(ime) => {
                if let Some(input) = ime_input(ime) {
                    self.input(event_loop, input);
                }
            }
            WindowEvent::ModifiersChanged(modifiers) => {
                let state = modifiers.state();
                self.s.modifiers = Modifiers {
                    shift: state.shift_key(),
                    control: state.control_key(),
                    alt: state.alt_key(),
                    meta: state.super_key(),
                };
            }
            _ => {}
        }
        false
    }

    /// What the window's raster painted.
    fn painted(&mut self, painted: Painted) {
        match painted {
            Painted::Frame(frame) => {
                self.app.painted();
                self.s.frame = Some(frame);
                if let Some(state) = &self.s.window {
                    state.window.request_redraw();
                }
            }
            Painted::Presented { .. } => self.app.painted(),
            Painted::Raster(Raster::Gpu { adapter }) => {
                self.app
                    .log(LogLevel::Info, &format!("drawing on the GPU: {adapter}"));
                // The raster draws into the window from now on: a CPU frame
                // kept from before would be blitted over it.
                self.s.frame = None;
                self.s.shown = None;
                if let Some(state) = &mut self.s.window {
                    state.surface = None;
                }
            }
            Painted::Raster(Raster::Cpu { reason }) => {
                self.app
                    .log(LogLevel::Info, &format!("drawing on the CPU: {reason}"));
            }
        }
    }

    /// What a screen reader asked (M5.11): the whole tree when it starts
    /// listening, a click on a node, or nothing more once it has gone.
    fn access_event(&mut self, event: accesskit_winit::WindowEvent) {
        let scale = self.scale();
        let Some(state) = &mut self.s.window else {
            return;
        };
        match event {
            accesskit_winit::WindowEvent::InitialTreeRequested => {
                let mut sync = crate::access::AccessSync::default();
                let update = sync.full(self.app.cx.engine.access_tree(), scale, self.app.prepared);
                state.access.update_if_active(|| update);
                self.s.access = Some(sync);
            }
            accesskit_winit::WindowEvent::ActionRequested(request) => {
                if let Some(sync) = &self.s.access {
                    let owner = self.owner.as_deref_mut();
                    sync.act(self.app, owner, request.action, request.target_node.0);
                }
            }
            accesskit_winit::WindowEvent::AccessibilityDeactivated => self.s.access = None,
        }
    }

    /// After the app's turn: what the window shows of it besides the frame.
    fn after_turn(&mut self) {
        self.show_cursor();
        self.show_caret();
        self.tell_screen_reader();
    }

    /// While a screen reader listens, tell it what changed this turn. The
    /// tree comes from the last frame: a turn that prepared none, and
    /// kept the scale, has nothing new to tell.
    fn tell_screen_reader(&mut self) {
        let (scale, frame) = (self.scale(), self.app.prepared);
        let (Some(sync), Some(state)) = (&mut self.s.access, &mut self.s.window) else {
            return;
        };
        if !sync.behind(frame, scale) {
            return;
        }
        if let Some(update) = sync.changes(self.app.cx.engine.access_tree(), scale, frame) {
            state.access.update_if_active(|| update);
        }
    }

    /// Show the cursor the page asks for, when it changes.
    fn show_cursor(&mut self) {
        let now = self.app.cx.engine.cursor();
        if self.s.cursor == Some(now) {
            return;
        }
        self.s.cursor = Some(now);
        if let Some(state) = &self.s.window {
            match icon(now) {
                Some(icon) => {
                    state.window.set_cursor(icon);
                    state.window.set_cursor_visible(true);
                }
                None => state.window.set_cursor_visible(false),
            }
        }
    }

    /// Tell the system where the caret is, when it moves: an input method
    /// puts its candidate window there (M5 plan, decision 6).
    fn show_caret(&mut self) {
        // The input method works only where it may compose.
        let ime = self.app.cx.engine.takes_composition();
        if ime != self.s.ime {
            self.s.ime = ime;
            if let Some(state) = &self.s.window {
                state.window.set_ime_allowed(ime);
            }
        }
        let now = self.app.caret_rect();
        if self.s.caret == now {
            return;
        }
        self.s.caret = now;
        if let (Some(state), Some(rect)) = (&self.s.window, now) {
            let (position, size) = ime_area(rect);
            state.window.set_ime_cursor_area(position, size);
        }
    }
}

/// What an input method's event is to the page: its composition (the
/// caret where the method's cursor starts), its committed text, or, once
/// it is turned off, an end to what it was composing.
fn ime_input(ime: Ime) -> Option<Input> {
    match ime {
        Ime::Preedit(text, cursor) => Some(Input::Preedit {
            text,
            caret: cursor.map(|(start, _)| start),
        }),
        Ime::Commit(text) => Some(Input::Commit(text)),
        Ime::Disabled => Some(Input::Preedit {
            text: String::new(),
            caret: None,
        }),
        Ime::Enabled => None,
    }
}

/// The caret's box as winit takes it: CSS pixels are the window's logical
/// pixels (the engine's scale is the window's).
fn ime_area(rect: CaretRect) -> (LogicalPosition<f64>, LogicalSize<f64>) {
    (
        LogicalPosition::new(f64::from(rect.x), f64::from(rect.y)),
        LogicalSize::new(f64::from(rect.width), f64::from(rect.height)),
    )
}

impl ApplicationHandler<UserEvent> for Host<'_> {
    fn new_events(&mut self, event_loop: &ActiveEventLoop, _: StartCause) {
        // Apps attached between turns of a pumped window open now.
        if self.s.window.is_some() {
            self.open_attached(event_loop);
        }
    }

    fn resumed(&mut self, event_loop: &ActiveEventLoop) {
        if self.s.window.is_some() {
            return;
        }
        if !self.owner().create(event_loop) {
            event_loop.exit();
            return;
        }
        self.open_attached(event_loop);
    }

    fn window_event(&mut self, event_loop: &ActiveEventLoop, id: WindowId, event: WindowEvent) {
        let Some(target) = self.target(id) else {
            return;
        };
        let close = self
            .win(target)
            .is_some_and(|mut win| win.window_event(event_loop, event));
        match (close, target) {
            (true, Target::Owner) => event_loop.exit(),
            (true, Target::Attached(id)) => self.close(id),
            (false, _) => {}
        }
    }

    fn user_event(&mut self, _: &ActiveEventLoop, event: UserEvent) {
        match event {
            UserEvent::Painted(target, painted) => {
                if let Some(mut win) = self.win(target) {
                    win.painted(painted);
                }
            }
            // The tick after this event handles what arrived.
            UserEvent::Wake => {}
            UserEvent::Access(event) => {
                if let Some(target) = self.target(event.window_id)
                    && let Some(mut win) = self.win(target)
                {
                    win.access_event(event.window_event);
                }
            }
        }
    }

    /// Everything that came in is handled: a turn of the app, and of the
    /// apps attached to it.
    fn about_to_wait(&mut self, event_loop: &ActiveEventLoop) {
        // Apps attached during this turn (a key the host's hook took, a
        // callback) open now and are painted in it; those attached by a
        // turn hook open once the turn is done (M7.2).
        let open = self.s.window.is_some();
        if open {
            self.open_attached(event_loop);
        }
        let now = u64::try_from(self.s.started.elapsed().as_nanos()).unwrap_or(u64::MAX);
        self.owner().guarded(event_loop, |app, _| app.tick(now));
        if open && !event_loop.exiting() {
            self.open_attached(event_loop);
        }
        // The host asked for a window to close, in a callback or before:
        // the owner's ends the loop, an attached app's only its own.
        if self.app.cx.closing() {
            event_loop.exit();
        }
        while let Some(id) = self
            .app
            .attached
            .iter()
            .find(|slot| slot.app.cx.closing())
            .map(|slot| slot.id)
        {
            self.close(id);
        }
        self.owner().after_turn();
        for at in 0..self.app.attached.len() {
            let id = self.app.attached[at].id;
            if let Some(mut win) = self.attached(id) {
                win.after_turn();
            }
        }
        event_loop.set_control_flow(control_flow(
            event_loop.exiting(),
            self.app.next_tick(),
            self.s.started,
        ));
    }
}

/// How the loop waits after a turn. Wake for what moves by itself (the
/// caret's blink), else for input; once told to exit (a close, a panic in
/// the turn), not at all. On Windows winit waits after `about_to_wait` by
/// the control flow it set, exiting or not (winit 0.30.13,
/// `wait_for_messages`): a loop left to wait for input waited for the
/// next message before `run` returned, and in an idle window there is
/// none.
fn control_flow(exiting: bool, next_tick: Option<u64>, started: Instant) -> ControlFlow {
    if exiting {
        return ControlFlow::Poll;
    }
    match next_tick {
        Some(at) => ControlFlow::WaitUntil(started + Duration::from_nanos(at)),
        None => ControlFlow::Wait,
    }
}

/// The engine's name for a key winit reports.
fn key(logical: &WinitKey) -> Key {
    match logical {
        WinitKey::Named(NamedKey::Tab) => Key::Tab,
        WinitKey::Named(NamedKey::Enter) => Key::Enter,
        WinitKey::Named(NamedKey::Space) => Key::Space,
        WinitKey::Named(NamedKey::Escape) => Key::Escape,
        WinitKey::Named(NamedKey::Backspace) => Key::Backspace,
        WinitKey::Named(NamedKey::Delete) => Key::Delete,
        WinitKey::Named(NamedKey::ArrowLeft) => Key::ArrowLeft,
        WinitKey::Named(NamedKey::ArrowRight) => Key::ArrowRight,
        WinitKey::Named(NamedKey::ArrowUp) => Key::ArrowUp,
        WinitKey::Named(NamedKey::ArrowDown) => Key::ArrowDown,
        WinitKey::Named(NamedKey::Home) => Key::Home,
        WinitKey::Named(NamedKey::End) => Key::End,
        // Some platforms report the space bar as the character it types.
        WinitKey::Character(text) if text.as_str() == " " => Key::Space,
        WinitKey::Character(text) => Key::Character(text.to_string()),
        WinitKey::Named(named) => function_key(*named).map_or(Key::Other, Key::Function),
        _ => Key::Other,
    }
}

/// The number of function key `named`, F1 to F24.
fn function_key(named: NamedKey) -> Option<u8> {
    const KEYS: [NamedKey; 24] = [
        NamedKey::F1,
        NamedKey::F2,
        NamedKey::F3,
        NamedKey::F4,
        NamedKey::F5,
        NamedKey::F6,
        NamedKey::F7,
        NamedKey::F8,
        NamedKey::F9,
        NamedKey::F10,
        NamedKey::F11,
        NamedKey::F12,
        NamedKey::F13,
        NamedKey::F14,
        NamedKey::F15,
        NamedKey::F16,
        NamedKey::F17,
        NamedKey::F18,
        NamedKey::F19,
        NamedKey::F20,
        NamedKey::F21,
        NamedKey::F22,
        NamedKey::F23,
        NamedKey::F24,
    ];
    let at = KEYS.iter().position(|key| *key == named)?;
    u8::try_from(at + 1).ok()
}

/// What a redraw does with the window's buffer.
#[derive(Debug, PartialEq, Eq)]
enum Redraw {
    /// Copy the frame that arrived into it, and let the frame go.
    Blit,
    /// It still holds the frame shown last, at the window's size: show it.
    Show,
    /// It lost the frame (a new size, or a platform's other buffer): white,
    /// and the raster sends its frame again.
    Ask,
}

/// What a redraw does: with a frame that `arrived`, the size the window
/// had when its buffer last `shown` one, its size `now`, and the buffer's
/// age as softbuffer gives it (1: it holds what was presented last).
fn redraw_plan(arrived: bool, shown: Option<(u32, u32)>, now: (u32, u32), age: u8) -> Redraw {
    if arrived {
        Redraw::Blit
    } else if age == 1 && shown == Some(now) {
        Redraw::Show
    } else {
        Redraw::Ask
    }
}

/// Copy the overlapping part of `frame` into a softbuffer buffer of
/// `width` × `height`. Frames are opaque, so premultiplied RGBA is also
/// straight RGBA, and softbuffer wants `0x00RRGGBB`.
fn blit(frame: &Frame, buffer: &mut [u32], width: usize, height: usize) {
    let frame_width = usize::from(frame.width());
    let rows = height.min(usize::from(frame.height()));
    let columns = width.min(frame_width);
    let pixels = frame.rgba().as_chunks::<4>().0;
    for y in 0..rows {
        let source = &pixels[y * frame_width..][..columns];
        let target = &mut buffer[y * width..][..columns];
        for (out, [r, g, b, _]) in target.iter_mut().zip(source) {
            *out = u32::from(*r) << 16 | u32::from(*g) << 8 | u32::from(*b);
        }
    }
}

/// The window system's pointer for a CSS cursor; `None` hides it.
fn icon(cursor: Cursor) -> Option<CursorIcon> {
    Some(match cursor {
        Cursor::None => return None,
        Cursor::Default => CursorIcon::Default,
        Cursor::ContextMenu => CursorIcon::ContextMenu,
        Cursor::Help => CursorIcon::Help,
        Cursor::Pointer => CursorIcon::Pointer,
        Cursor::Progress => CursorIcon::Progress,
        Cursor::Wait => CursorIcon::Wait,
        Cursor::CellSelect => CursorIcon::Cell,
        Cursor::Crosshair => CursorIcon::Crosshair,
        Cursor::Text => CursorIcon::Text,
        Cursor::VerticalText => CursorIcon::VerticalText,
        Cursor::Alias => CursorIcon::Alias,
        Cursor::Copy => CursorIcon::Copy,
        Cursor::Move => CursorIcon::Move,
        Cursor::NoDrop => CursorIcon::NoDrop,
        Cursor::NotAllowed => CursorIcon::NotAllowed,
        Cursor::Grab => CursorIcon::Grab,
        Cursor::Grabbing => CursorIcon::Grabbing,
        Cursor::EResize => CursorIcon::EResize,
        Cursor::NResize => CursorIcon::NResize,
        Cursor::NeResize => CursorIcon::NeResize,
        Cursor::NwResize => CursorIcon::NwResize,
        Cursor::SResize => CursorIcon::SResize,
        Cursor::SeResize => CursorIcon::SeResize,
        Cursor::SwResize => CursorIcon::SwResize,
        Cursor::WResize => CursorIcon::WResize,
        Cursor::EwResize => CursorIcon::EwResize,
        Cursor::NsResize => CursorIcon::NsResize,
        Cursor::NeswResize => CursorIcon::NeswResize,
        Cursor::NwseResize => CursorIcon::NwseResize,
        Cursor::ColResize => CursorIcon::ColResize,
        Cursor::RowResize => CursorIcon::RowResize,
        Cursor::AllScroll => CursorIcon::AllScroll,
        Cursor::ZoomIn => CursorIcon::ZoomIn,
        Cursor::ZoomOut => CursorIcon::ZoomOut,
    })
}

/// How far a wheel turn scrolls per line it reports, in CSS pixels.
const LINE: f32 = 40.0;

/// A wheel turn as CSS pixels to scroll towards the end of the page: winit
/// reports lines (a wheel) or physical pixels (a touchpad), positive when
/// the content should move down, the other way round.
///
/// With Shift held a vertical turn scrolls sideways, as in browsers: a plain
/// wheel has no other way to reach a horizontal scroller. macOS turns it
/// itself and reports it sideways already, so only a purely vertical turn is
/// turned.
fn wheel_delta(delta: MouseScrollDelta, scale: f64, shift: bool) -> (f32, f32) {
    let (dx, dy) = match delta {
        MouseScrollDelta::LineDelta(x, y) => (-x * LINE, -y * LINE),
        MouseScrollDelta::PixelDelta(position) => {
            ((-position.x / scale) as f32, (-position.y / scale) as f32)
        }
    };
    if shift && dx == 0.0 {
        (dy, 0.0)
    } else {
        (dx, dy)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::Config;

    const PAGE: &str = r#"<html style="background: #123456"></html>"#;

    #[test]
    fn a_window_shows_what_its_buffer_holds_and_asks_for_what_it_lost() {
        let size = (800, 600);
        // A frame that arrived is copied in, whatever the buffer holds.
        for (shown, age) in [(None, 0), (Some(size), 1), (Some((10, 10)), 1)] {
            assert_eq!(redraw_plan(true, shown, size, age), Redraw::Blit);
        }
        // The buffer still holds the frame, at the size it was shown at.
        assert_eq!(redraw_plan(false, Some(size), size, 1), Redraw::Show);
        // Resized, a platform's fresh buffer, or one two presents old: the
        // raster sends its frame again.
        assert_eq!(redraw_plan(false, Some((640, 480)), size, 1), Redraw::Ask);
        assert_eq!(redraw_plan(false, Some(size), size, 0), Redraw::Ask);
        assert_eq!(redraw_plan(false, Some(size), size, 2), Redraw::Ask);
    }

    #[test]
    fn a_wheel_turn_scrolls_towards_the_end_in_css_pixels() {
        use winit::dpi::PhysicalPosition;
        // A notch towards the user scrolls down.
        assert_eq!(
            wheel_delta(MouseScrollDelta::LineDelta(0.0, -1.0), 2.0, false),
            (0.0, LINE)
        );
        assert_eq!(
            wheel_delta(MouseScrollDelta::LineDelta(1.0, 0.0), 1.0, false),
            (-LINE, 0.0)
        );
        // A touchpad's physical pixels, at scale 2.
        assert_eq!(
            wheel_delta(
                MouseScrollDelta::PixelDelta(PhysicalPosition::new(10.0, -30.0)),
                2.0,
                false
            ),
            (-5.0, 15.0)
        );
    }

    #[test]
    fn shift_turns_a_vertical_wheel_sideways() {
        let notch = MouseScrollDelta::LineDelta(0.0, -1.0);
        assert_eq!(wheel_delta(notch, 1.0, true), (LINE, 0.0));
        assert_eq!(wheel_delta(notch, 1.0, false), (0.0, LINE));
        // A turn that is already sideways (a tilt wheel, a touchpad, or
        // macOS, which turns it itself) keeps its direction.
        let sideways = MouseScrollDelta::LineDelta(-1.0, 0.0);
        assert_eq!(wheel_delta(sideways, 1.0, true), (LINE, 0.0));
    }

    #[test]
    fn a_loop_told_to_exit_does_not_wait() {
        let started = Instant::now();
        assert_eq!(control_flow(false, None, started), ControlFlow::Wait);
        assert_eq!(
            control_flow(false, Some(500), started),
            ControlFlow::WaitUntil(started + Duration::from_nanos(500))
        );
        // Not for input, nor for the caret's next blink.
        assert_eq!(control_flow(true, None, started), ControlFlow::Poll);
        assert_eq!(control_flow(true, Some(500), started), ControlFlow::Poll);
    }

    #[test]
    fn every_cursor_but_none_has_a_pointer() {
        assert_eq!(icon(Cursor::None), None);
        assert_eq!(icon(Cursor::Default), Some(CursorIcon::Default));
        assert_eq!(icon(Cursor::Pointer), Some(CursorIcon::Pointer));
        assert_eq!(icon(Cursor::Text), Some(CursorIcon::Text));
    }

    #[test]
    fn keys_reach_the_engine_by_the_names_it_acts_on() {
        for (logical, expected) in [
            (WinitKey::Named(NamedKey::Tab), Key::Tab),
            (WinitKey::Named(NamedKey::Enter), Key::Enter),
            (WinitKey::Named(NamedKey::Space), Key::Space),
            (WinitKey::Character(" ".into()), Key::Space),
            (WinitKey::Named(NamedKey::Escape), Key::Escape),
            (WinitKey::Named(NamedKey::Backspace), Key::Backspace),
            (WinitKey::Named(NamedKey::Delete), Key::Delete),
            (WinitKey::Named(NamedKey::ArrowLeft), Key::ArrowLeft),
            (WinitKey::Named(NamedKey::ArrowRight), Key::ArrowRight),
            (WinitKey::Named(NamedKey::ArrowUp), Key::ArrowUp),
            (WinitKey::Named(NamedKey::ArrowDown), Key::ArrowDown),
            (WinitKey::Named(NamedKey::Home), Key::Home),
            (WinitKey::Named(NamedKey::End), Key::End),
            (
                WinitKey::Character("ş".into()),
                Key::Character("ş".to_owned()),
            ),
            (WinitKey::Named(NamedKey::F1), Key::Function(1)),
            (WinitKey::Named(NamedKey::F12), Key::Function(12)),
            (WinitKey::Named(NamedKey::F24), Key::Function(24)),
            (WinitKey::Named(NamedKey::F25), Key::Other),
            (WinitKey::Named(NamedKey::PageDown), Key::Other),
        ] {
            assert_eq!(key(&logical), expected, "{logical:?}");
        }
    }

    /// A frame of `PAGE`, painted as a windowless app paints it.
    fn frame(width: u32, height: u32) -> Frame {
        let mut app = App::headless(Config {
            width,
            height,
            system_fonts: false,
            ..Config::default()
        })
        .unwrap();
        app.load_html(PAGE);
        app.tick(0);
        let Output::Headless { frame, .. } =
            std::mem::replace(&mut app.output, Output::Window(None))
        else {
            unreachable!("a windowless app");
        };
        frame.expect("a frame")
    }

    #[test]
    fn blit_converts_to_xrgb_and_clips_to_the_buffer() {
        let frame = frame(4, 4);
        let mut buffer = vec![0u32; 3 * 2];
        blit(&frame, &mut buffer, 3, 2);
        assert!(
            buffer.iter().all(|&pixel| pixel == 0x0012_3456),
            "{buffer:x?}"
        );
    }

    #[test]
    fn blit_leaves_the_rest_of_a_larger_buffer_alone() {
        let frame = frame(2, 1);
        let mut buffer = vec![0x00ff_ffffu32; 3 * 2];
        blit(&frame, &mut buffer, 3, 2);
        assert_eq!(
            buffer,
            [
                0x0012_3456,
                0x0012_3456,
                0x00ff_ffff,
                0x00ff_ffff,
                0x00ff_ffff,
                0x00ff_ffff
            ]
        );
    }

    /// A clipboard that writes down what it is given, as the system's would
    /// keep it.
    struct Recorded(std::rc::Rc<std::cell::RefCell<Vec<String>>>);

    impl Clipboard for Recorded {
        fn read(&mut self) -> Option<String> {
            self.0.borrow().last().cloned()
        }

        fn write(&mut self, text: &str) {
            self.0.borrow_mut().push(text.to_owned());
        }
    }

    fn windowless() -> App {
        App::headless(Config {
            system_fonts: false,
            ..Config::default()
        })
        .unwrap()
    }

    #[test]
    fn a_window_copies_to_the_systems_clipboard_unless_the_host_set_one() {
        // No clipboard from the host: the system's.
        let system = std::rc::Rc::default();
        let mut app = windowless();
        window_clipboard(&mut app, || {
            Ok(Box::new(Recorded(std::rc::Rc::clone(&system))) as Box<dyn Clipboard>)
        });
        app.clipboard.write("kopya");
        assert_eq!(*system.borrow(), ["kopya"]);

        // The host's: kept, and the system's is never made.
        let host = std::rc::Rc::default();
        let mut app = windowless();
        app.set_clipboard(Recorded(std::rc::Rc::clone(&host)));
        window_clipboard(&mut app, || panic!("the system's clipboard was made"));
        app.clipboard.write("host");
        assert_eq!(*host.borrow(), ["host"]);
    }

    #[test]
    fn without_a_system_clipboard_a_window_copies_within_the_app_and_says_so() {
        let said = std::rc::Rc::new(std::cell::RefCell::new(Vec::new()));
        let mut app = windowless();
        let log = std::rc::Rc::clone(&said);
        app.set_log(move |level, message| log.borrow_mut().push((level, message.to_owned())));
        window_clipboard(&mut app, || Err("no display".to_owned()));
        // The app's own clipboard: what is copied pastes back.
        app.clipboard.write("içeride");
        assert_eq!(app.clipboard.read().as_deref(), Some("içeride"));
        assert_eq!(
            *said.borrow(),
            [(
                LogLevel::Warning,
                "no system clipboard (no display): copying within the app".to_owned()
            )]
        );
    }

    #[test]
    fn a_clipboard_another_program_holds_is_tried_again_for_a_while() {
        // Held twice, then free: the third try reads it.
        let mut tries = 0;
        let read = retried(|| {
            tries += 1;
            if tries < 3 {
                Err(arboard::Error::ClipboardOccupied)
            } else {
                Ok("metin")
            }
        });
        assert_eq!((read.ok(), tries), (Some("metin"), 3));
        // Held throughout: given up after the last try.
        let mut tries = 0;
        let read = retried(|| {
            tries += 1;
            Err::<(), _>(arboard::Error::ClipboardOccupied)
        });
        assert!(matches!(read, Err(arboard::Error::ClipboardOccupied)));
        assert_eq!(tries, CLIPBOARD_TRIES);
        // Nothing to paste is not tried again.
        let mut tries = 0;
        let read = retried(|| {
            tries += 1;
            Err::<(), _>(arboard::Error::ContentNotAvailable)
        });
        assert!(matches!(read, Err(arboard::Error::ContentNotAvailable)));
        assert_eq!(tries, 1);
    }

    /// The system's clipboard itself, where CI has one: Windows always does
    /// (Linux runners have no display server). What it held before is put
    /// back.
    #[cfg(windows)]
    #[test]
    fn text_written_to_the_systems_clipboard_reads_back() {
        let mut clipboard = SystemClipboard(arboard::Clipboard::new().unwrap());
        let before = clipboard.read();
        let text = format!("erk {} ş 🇹🇷", std::process::id());
        clipboard.write(&text);
        // Another handle reads it: it is the system's, not this one's.
        let read = SystemClipboard(arboard::Clipboard::new().unwrap()).read();
        // Nothing read while another program still holds the clipboard
        // (a watcher on a desktop; CI's runner has none) says nothing.
        let held = read.is_none()
            && matches!(
                arboard::Clipboard::new().unwrap().get_text(),
                Err(arboard::Error::ClipboardOccupied)
            );
        if let Some(before) = before {
            clipboard.write(&before);
        }
        if held {
            eprintln!("another program holds the clipboard: not checked");
            return;
        }
        assert_eq!(read, Some(text));
    }

    #[test]
    fn an_input_methods_events_reach_the_page_as_composition_and_text() {
        assert_eq!(
            ime_input(Ime::Preedit("かな".to_owned(), Some((3, 6)))),
            Some(Input::Preedit {
                text: "かな".to_owned(),
                caret: Some(3)
            })
        );
        assert_eq!(
            ime_input(Ime::Preedit("か".to_owned(), None)),
            Some(Input::Preedit {
                text: "か".to_owned(),
                caret: None
            })
        );
        assert_eq!(
            ime_input(Ime::Commit("仮名".to_owned())),
            Some(Input::Commit("仮名".to_owned()))
        );
        // Turned off, what it was composing goes.
        assert_eq!(
            ime_input(Ime::Disabled),
            Some(Input::Preedit {
                text: String::new(),
                caret: None
            })
        );
        assert_eq!(ime_input(Ime::Enabled), None);
    }

    #[test]
    fn the_caret_reaches_the_system_in_the_windows_logical_pixels() {
        let (position, size) = ime_area(CaretRect {
            x: 12.5,
            y: 30.0,
            width: 1.0,
            height: 18.0,
        });
        assert_eq!((position.x, position.y), (12.5, 30.0));
        assert_eq!((size.width, size.height), (1.0, 18.0));
    }

    #[test]
    fn only_a_windowed_app_runs() {
        let mut app = App::headless(Config {
            system_fonts: false,
            ..Config::default()
        })
        .unwrap();
        assert!(app.run().is_err());
    }
}
