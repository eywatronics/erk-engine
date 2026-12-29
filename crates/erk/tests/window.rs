//! A window driven from the host's own loop (p1-contract §7, M6.0): opened
//! by the first pump, woken by work from another thread, clicked, closed by
//! the host, and a panic in a callback carried out of the pump. Erk's own
//! loop, `run`, ended by work another thread posts: a close, a panic. Then
//! the windows of apps attached to the one that runs the loop (M7.0):
//! opened and painted with the owner's, clicked each on its own, one closed
//! while the owner goes on, all closed with the owner, by `run` and by
//! `pump`. And a turn hook (M7.2) that attaches an app as DevTools' F12
//! does: its window opens and paints under `run`.
//!
//! Its own binary without the test harness: the platform wants the event
//! loop on the main thread, and a process gets one event loop. Each case
//! after the first gets a process of its own (this binary, run again).
//!
//! It needs a display and runs only with `ERK_WINDOW_TESTS=1`: CI sets it on
//! Windows and on Linux under Xvfb, where the click is a real X input event
//! sent with `xdotool`. Elsewhere the host closes the window through work it
//! posts.

use std::cell::Cell;
use std::panic::{AssertUnwindSafe, catch_unwind};
use std::process::Command;
use std::rc::Rc;
use std::sync::atomic::{AtomicBool, AtomicU32, Ordering};
use std::sync::{Arc, Mutex, mpsc};
use std::time::{Duration, Instant};

use erk::{App, Attachment, Config, Context, EventKind};

const TITLE: &str = "erk-pump-test";
const OWNER: &str = "erk-owner-test";
const ATTACHED: &str = "erk-attached-test";
const SECOND: &str = "erk-second-test";

/// A button the size of the window, so a click anywhere lands on it.
const PAGE: &str = r#"<body style="margin: 0">
    <button id="close" style="display: block; width: 200px; height: 120px">kapat</button>"#;

/// A test that hangs has failed: no step waits longer than this.
const WATCHDOG: Duration = Duration::from_secs(60);

/// The step under way and when it began, for the watchdog to name.
static STEP: Mutex<(&str, Option<Instant>)> = Mutex::new(("starting", None));

/// From now on the watchdog times `name`.
fn step(name: &'static str) {
    *STEP.lock().unwrap() = (name, Some(Instant::now()));
}

/// Ends the process once a step has run longer than `limit`, naming it: a
/// hang says where it is.
fn watchdog(limit: Duration) {
    std::thread::spawn(move || {
        loop {
            std::thread::sleep(Duration::from_millis(250));
            let (name, start) = *STEP.lock().unwrap();
            if start.is_some_and(|start| start.elapsed() > limit) {
                eprintln!("window test: {name} still waiting after {limit:?}");
                std::process::exit(101);
            }
        }
    });
}

fn main() {
    if std::env::var_os("ERK_WINDOW_TESTS").is_none() {
        eprintln!("window tests skipped: set ERK_WINDOW_TESTS=1 where there is a display");
        return;
    }
    let cases: [(&str, fn(), &str); 7] = [
        (
            "--panicking",
            a_panic_in_a_callback_comes_out_of_the_pump,
            "the panic came out of the pump",
        ),
        (
            "--run-closed",
            a_running_window_closed_from_another_thread_ends,
            "the closed run ended",
        ),
        (
            "--run-panicked",
            a_panic_posted_to_a_running_window_ends_it,
            "the panicked run ended",
        ),
        (
            "--attached-pump",
            a_pumped_owner_drives_the_windows_attached_to_it,
            "the attached windows were pumped",
        ),
        (
            "--attached-run",
            a_running_owner_drives_the_windows_attached_to_it,
            "the attached windows ran",
        ),
        (
            "--attached-panicking",
            a_panic_in_an_attached_apps_callback_comes_out_of_the_pump,
            "the attached app's panic came out of the pump",
        ),
        (
            "--hooked",
            a_turn_hook_attaches_a_window_that_runs_with_its_owner,
            "the hook's window ran",
        ),
    ];
    if let Some(case) = std::env::args().nth(1) {
        let (arg, run, done) = cases
            .iter()
            .find(|(arg, ..)| *arg == case)
            .expect("a known case");
        watchdog(WATCHDOG);
        step(arg);
        run();
        println!("{done}");
        return;
    }
    // A case in a child process has its own watchdog, which names it; this
    // one gives the child time to say so.
    watchdog(WATCHDOG + Duration::from_secs(10));
    step("the pumped window");
    a_pumped_window_opens_wakes_clicks_and_closes();
    for (arg, _, done) in cases {
        step(arg);
        let child = Command::new(std::env::current_exe().unwrap())
            .arg(arg)
            .output()
            .unwrap();
        let out = String::from_utf8_lossy(&child.stdout);
        assert!(
            child.status.success() && out.contains(done),
            "{arg}: {}\n{out}\n{}",
            child.status,
            String::from_utf8_lossy(&child.stderr)
        );
    }
    println!("window tests passed");
}

fn window() -> App {
    titled(TITLE)
}

fn titled(title: &str) -> App {
    let mut app = App::new(Config {
        width: 200,
        height: 120,
        title: title.to_owned(),
        system_fonts: false,
        gpu: false,
        ..Config::default()
    })
    .unwrap();
    app.load_html(PAGE);
    app
}

/// Pump until `done`, a turn at most `turn` long each; fails after `limit`.
fn pump_until(app: &mut App, turn: Duration, limit: Duration, done: impl Fn(&App) -> bool) {
    let start = Instant::now();
    while !done(app) {
        assert_eq!(app.pump(Some(turn)), Ok(true), "the window closed early");
        assert!(start.elapsed() < limit, "not done after {limit:?}");
    }
}

fn a_pumped_window_opens_wakes_clicks_and_closes() {
    let mut app = window();
    let button = app.query(None, "#close").unwrap().unwrap();
    let clicked = Rc::new(Cell::new(false));
    let seen = Rc::clone(&clicked);
    app.on(button, EventKind::Click, move |cx, _| {
        seen.set(true);
        cx.close();
    })
    .unwrap();

    // The first pump opens the window and comes back without waiting.
    let start = Instant::now();
    assert_eq!(app.pump(Some(Duration::ZERO)), Ok(true));
    assert!(
        start.elapsed() < Duration::from_secs(10),
        "{:?}",
        start.elapsed()
    );

    // Its first frame is painted, a turn at a time.
    pump_until(
        &mut app,
        Duration::from_millis(10),
        Duration::from_secs(10),
        |app| app.last_frame_timings().is_some(),
    );

    // A pump told to wait comes back by then. Twenty turns in a row: a
    // window just opened still gets events, the last turns get none, and
    // one that waited without a limit would wait for the watchdog.
    let start = Instant::now();
    for _ in 0..20 {
        assert_eq!(app.pump(Some(Duration::from_millis(100))), Ok(true));
    }
    assert!(
        start.elapsed() < Duration::from_secs(10),
        "{:?}",
        start.elapsed()
    );

    // A pump that waits for anything is woken by work another thread
    // posts: without the wake it would wait for the watchdog.
    let ran = Arc::new(AtomicBool::new(false));
    let (handle, flag) = (app.handle(), Arc::clone(&ran));
    std::thread::spawn(move || {
        std::thread::sleep(Duration::from_millis(100));
        handle
            .post(move |_| flag.store(true, Ordering::SeqCst))
            .unwrap();
    });
    while !ran.load(Ordering::SeqCst) {
        assert_eq!(app.pump(None), Ok(true));
    }

    // Closed by the click's callback, or by the host from posted work. The
    // turn that handles either already says the window has closed.
    if cfg!(target_os = "linux") {
        click(TITLE, 100, 60);
    } else {
        app.handle().post(|cx| cx.close()).unwrap();
    }
    let start = Instant::now();
    while app.pump(Some(Duration::from_millis(50))) == Ok(true) {
        assert!(start.elapsed() < Duration::from_secs(10), "still open");
    }
    // On Linux it was the click that closed it.
    assert_eq!(clicked.get(), cfg!(target_os = "linux"));

    // Once closed it stays closed, and a pump says so without waiting.
    let start = Instant::now();
    assert_eq!(app.pump(None), Ok(false));
    assert!(start.elapsed() < Duration::from_secs(1));
    // The process's one event loop was this window's.
    assert!(app.run().is_err());
}

/// The X window called `title`, once it is there.
fn x_window(title: &str) -> String {
    let found = Command::new("xdotool")
        .args(["search", "--sync", "--name", &format!("^{title}$")])
        .output()
        .expect("xdotool, to find the window");
    assert!(found.status.success(), "{found:?}");
    let id = String::from_utf8(found.stdout).unwrap();
    id.lines().next().expect("the window").trim().to_owned()
}

/// Whether a window called `title` is on the X display, without waiting.
fn x_window_shown(title: &str) -> bool {
    Command::new("xdotool")
        .args(["search", "--name", &format!("^{title}$")])
        .output()
        .expect("xdotool, to find the window")
        .status
        .success()
}

/// What a user does to the windows, for the cases that click.
enum Gesture {
    /// Move the window called this to (x, y) on the screen: two windows
    /// must not cover each other where they are clicked (Xvfb has no
    /// window manager to place them, Windows cascades them).
    Place(&'static str, u32, u32),
    /// A real click on the window called this, at (x, y) inside it.
    Click(&'static str, u32, u32),
    /// Ask the window called this to close, as its close button does
    /// (Windows only: Xvfb has no window manager to ask).
    Close(&'static str),
}

/// Where a real click can be made: Linux under Xvfb (X's input extension)
/// and Windows (the system's mouse input, on CI the runner's desktop).
const REAL_CLICKS: bool = cfg!(any(target_os = "linux", windows));

/// Do `gestures` on another thread, while the caller pumps the windows:
/// moving a window waits for the thread that owns it.
fn perform(gestures: Vec<Gesture>) -> std::thread::JoinHandle<()> {
    std::thread::spawn(move || {
        if cfg!(windows) {
            windows_gestures(&gestures);
            return;
        }
        for gesture in gestures {
            match gesture {
                Gesture::Place(title, x, y) => {
                    let id = x_window(title);
                    let status = Command::new("xdotool")
                        .args(["windowmove", "--sync", &id, &x.to_string(), &y.to_string()])
                        .status()
                        .unwrap();
                    assert!(status.success());
                }
                Gesture::Click(title, x, y) => click(title, x, y),
                Gesture::Close(_) => unreachable!("closed by the user on Windows only"),
            }
        }
    })
}

/// `gestures` on Windows, in one PowerShell (its start is slow): the
/// windows found by title, the cursor moved and checked, then pressed and
/// released as a mouse would.
fn windows_gestures(gestures: &[Gesture]) {
    let mut script = String::from(WINDOWS_INPUT);
    for gesture in gestures {
        script.push_str(&match gesture {
            Gesture::Place(title, x, y) => format!("[ErkInput]::Place('{title}', {x}, {y})\n"),
            Gesture::Click(title, x, y) => format!("[ErkInput]::Click('{title}', {x}, {y})\n"),
            Gesture::Close(title) => format!("[ErkInput]::Close('{title}')\n"),
        });
    }
    let out = Command::new("powershell")
        .args(["-NoProfile", "-NonInteractive", "-Command", &script])
        .output()
        .expect("PowerShell, to click the window");
    assert!(
        out.status.success(),
        "{}\n{}",
        String::from_utf8_lossy(&out.stdout),
        String::from_utf8_lossy(&out.stderr)
    );
}

const WINDOWS_INPUT: &str = r#"$ErrorActionPreference = 'Stop'
Add-Type @'
using System;
using System.Runtime.InteropServices;
public static class ErkInput {
    [StructLayout(LayoutKind.Sequential)] public struct Point { public int X; public int Y; }
    [DllImport("user32.dll", CharSet = CharSet.Unicode)] static extern IntPtr FindWindow(string c, string t);
    [DllImport("user32.dll")] static extern bool SetWindowPos(IntPtr h, IntPtr after, int x, int y, int cx, int cy, uint flags);
    [DllImport("user32.dll")] static extern bool ClientToScreen(IntPtr h, ref Point p);
    [DllImport("user32.dll")] static extern bool SetCursorPos(int x, int y);
    [DllImport("user32.dll")] static extern bool GetCursorPos(out Point p);
    [DllImport("user32.dll")] static extern void mouse_event(uint flags, int dx, int dy, uint data, UIntPtr extra);
    [DllImport("user32.dll")] static extern bool PostMessage(IntPtr h, uint message, IntPtr w, IntPtr l);
    static IntPtr Find(string title) {
        for (int i = 0; i < 100; i++) {
            IntPtr h = FindWindow(null, title);
            if (h != IntPtr.Zero) return h;
            System.Threading.Thread.Sleep(100);
        }
        throw new Exception("no window called " + title);
    }
    public static void Place(string title, int x, int y) {
        // No size, no change of order.
        if (!SetWindowPos(Find(title), IntPtr.Zero, x, y, 0, 0, 0x0001 | 0x0004))
            throw new Exception("cannot move " + title);
    }
    public static void Click(string title, int x, int y) {
        Point p = new Point { X = x, Y = y };
        if (!ClientToScreen(Find(title), ref p)) throw new Exception("no client area in " + title);
        if (!SetCursorPos(p.X, p.Y)) throw new Exception("cannot move the cursor");
        Point at;
        GetCursorPos(out at);
        if (at.X != p.X || at.Y != p.Y)
            throw new Exception("the cursor is at " + at.X + "," + at.Y + ", not " + p.X + "," + p.Y);
        mouse_event(0x0002, 0, 0, 0, UIntPtr.Zero); // left button down
        mouse_event(0x0004, 0, 0, 0, UIntPtr.Zero); // left button up
    }
    public static void Close(string title) {
        // WM_CLOSE, what the window's close button sends.
        if (!PostMessage(Find(title), 0x0010, IntPtr.Zero, IntPtr.Zero))
            throw new Exception("cannot ask " + title + " to close");
    }
}
'@
"#;

/// A real click on the window called `title`, at (`x`, `y`) inside it,
/// through X's input extension: what the window gets is what a mouse sends.
fn click(title: &str, x: u32, y: u32) {
    let id = x_window(title);
    let status = Command::new("xdotool")
        .args(["mousemove", "--sync", "--window", &id])
        .args([x.to_string(), y.to_string()])
        .args(["click", "1"])
        .status()
        .unwrap();
    assert!(status.success());
}

fn a_panic_in_a_callback_comes_out_of_the_pump() {
    let mut app = window();
    assert_eq!(app.pump(Some(Duration::ZERO)), Ok(true));
    app.handle()
        .post(|_| panic!("a host's callback panicked"))
        .unwrap();
    let unwound = catch_unwind(AssertUnwindSafe(|| {
        loop {
            assert_eq!(app.pump(Some(Duration::from_millis(50))), Ok(true));
        }
    }));
    let payload = unwound.expect_err("the panic reached the pump's caller");
    assert_eq!(
        payload.downcast_ref::<&str>(),
        Some(&"a host's callback panicked")
    );
    // The window closed with it.
    assert_eq!(app.pump(None), Ok(false));
}

/// The owner's window and one attached to it, each counting the clicks on
/// its button; the attached one's subscription gets the owner's context
/// and writes on the owner's button.
struct Pair {
    owner: App,
    id: Attachment,
    mine: Rc<Cell<u32>>,
    theirs: Rc<Cell<u32>>,
}

fn pair() -> Pair {
    let mut owner = titled(OWNER);
    let button = owner.query(None, "#close").unwrap().unwrap();
    let mine = Rc::new(Cell::new(0));
    let counted = Rc::clone(&mine);
    owner
        .on(button, EventKind::Click, move |_, _| {
            counted.set(counted.get() + 1);
        })
        .unwrap();
    let mut attached = titled(ATTACHED);
    let theirs = Rc::new(Cell::new(0));
    let counted = Rc::clone(&theirs);
    let target = attached.query(None, "#close").unwrap().unwrap();
    attached
        .on_with_owner(target, EventKind::Click, move |_, owner, _| {
            counted.set(counted.get() + 1);
            owner.set_text(button, "from the other window").unwrap();
        })
        .unwrap();
    let id = owner.attach(attached).unwrap();
    Pair {
        owner,
        id,
        mine,
        theirs,
    }
}

/// Whether `app` and the app attached to it as `id` have each painted a
/// frame.
fn both_painted(app: &App, id: Attachment) -> bool {
    app.last_frame_timings().is_some()
        && app
            .attached(id)
            .is_some_and(|attached| attached.last_frame_timings().is_some())
}

fn a_pumped_owner_drives_the_windows_attached_to_it() {
    let Pair {
        mut owner,
        id,
        mine,
        theirs,
    } = pair();
    let button = owner.query(None, "#close").unwrap().unwrap();
    let limit = Duration::from_secs(10);

    // Both windows open with the first pump, and each paints its frame.
    assert_eq!(owner.pump(Some(Duration::ZERO)), Ok(true));
    pump_until(&mut owner, Duration::from_millis(10), limit, |app| {
        both_painted(app, id)
    });

    // A real click on each window reaches its own document; the attached
    // one's callback wrote on the owner's page.
    if REAL_CLICKS {
        let clicking = Duration::from_secs(30);
        let done = perform(vec![
            Gesture::Place(OWNER, 0, 0),
            Gesture::Place(ATTACHED, 300, 0),
            Gesture::Click(ATTACHED, 100, 60),
        ]);
        pump_until(&mut owner, Duration::from_millis(10), clicking, |_| {
            theirs.get() == 1
        });
        done.join().unwrap();
        assert_eq!(mine.get(), 0);
        assert_eq!(owner.text(button).unwrap(), "from the other window");
        let done = perform(vec![Gesture::Click(OWNER, 100, 60)]);
        pump_until(&mut owner, Duration::from_millis(10), clicking, |_| {
            mine.get() == 1
        });
        done.join().unwrap();
        assert_eq!(theirs.get(), 1);
    }

    // The attached window is closed, by the user where it can be (its
    // host's close is `run`'s case): the attachment ends, the app goes,
    // and the owner goes on.
    let handle = owner.attached(id).unwrap().handle();
    let closing = if cfg!(windows) {
        Some(perform(vec![Gesture::Close(ATTACHED)]))
    } else {
        handle.post(|cx| cx.close()).unwrap();
        None
    };
    pump_until(
        &mut owner,
        Duration::from_millis(10),
        Duration::from_secs(30),
        |app| app.attached(id).is_none(),
    );
    if let Some(closing) = closing {
        closing.join().unwrap();
    }
    assert!(handle.post(|_| {}).is_err(), "the attached app is gone");
    if cfg!(target_os = "linux") {
        // Its window goes with the loop's next requests to the display:
        // winit asks X to destroy it without sending the request at once.
        pump_until(&mut owner, Duration::from_millis(10), limit, |_| {
            !x_window_shown(ATTACHED)
        });
        assert!(x_window_shown(OWNER));
    }
    for _ in 0..5 {
        assert_eq!(owner.pump(Some(Duration::from_millis(10))), Ok(true));
    }

    // An app attached between turns opens at the next one.
    let second = owner.attach(titled(SECOND)).unwrap();
    pump_until(&mut owner, Duration::from_millis(10), limit, |app| {
        both_painted(app, second)
    });

    // Closing the owner's window closes them all.
    let handle = owner.attached(second).unwrap().handle();
    owner.handle().post(|cx| cx.close()).unwrap();
    let start = Instant::now();
    while owner.pump(Some(Duration::from_millis(50))) == Ok(true) {
        assert!(start.elapsed() < limit, "still open");
    }
    assert!(owner.attached(second).is_none());
    assert!(handle.post(|_| {}).is_err(), "the attached app is gone");
    assert_eq!(owner.pump(None), Ok(false));
}

fn a_running_owner_drives_the_windows_attached_to_it() {
    let Pair { mut owner, id, .. } = pair();
    let second = owner.attach(titled(SECOND)).unwrap();
    let handles = [
        owner.handle(),
        owner.attached(id).unwrap().handle(),
        owner.attached(second).unwrap().handle(),
    ];
    let done = Arc::new(AtomicU32::new(0));
    let steps = Arc::clone(&done);
    std::thread::spawn(move || {
        let [owner, attached, second] = handles;
        let limit = Duration::from_secs(10);
        // Work posted to an attached app runs in the owner's loop.
        let (ran, wait) = std::sync::mpsc::channel();
        attached
            .post(move |cx| {
                ran.send(()).unwrap();
                cx.close();
            })
            .unwrap();
        wait.recv_timeout(limit)
            .expect("the attached app's work ran");
        steps.fetch_add(1, Ordering::SeqCst);
        // Its window closed and the app went, while the owner's loop goes
        // on: the other attached app's work still runs.
        let start = Instant::now();
        while attached.post(|_| {}).is_ok() {
            assert!(start.elapsed() < limit, "the attached app is still there");
            std::thread::sleep(Duration::from_millis(10));
        }
        if cfg!(target_os = "linux") {
            // Off the display with the loop's next requests to it, which
            // the other app's work keeps coming; that app's window stays.
            let start = Instant::now();
            while x_window_shown(ATTACHED) {
                assert!(start.elapsed() < limit, "its window is still shown");
                second.post(|_| {}).unwrap();
                std::thread::sleep(Duration::from_millis(50));
            }
            assert!(x_window_shown(SECOND));
        }
        let (ran, wait) = std::sync::mpsc::channel();
        second.post(move |_| ran.send(()).unwrap()).unwrap();
        wait.recv_timeout(limit).expect("the second app's work ran");
        steps.fetch_add(1, Ordering::SeqCst);
        // The owner closes, the second app's window still open.
        owner.post(|cx| cx.close()).unwrap();
    });
    assert_eq!(owner.run(), Ok(()));
    assert_eq!(done.load(Ordering::SeqCst), 2);
    // `run` returned, and the second app went with the owner's window.
    assert!(owner.attached(id).is_none());
    assert!(owner.attached(second).is_none());
    // Not checked on the display: winit keeps its connection to X for the
    // whole process and sends the windows' destroy requests with a later
    // turn's, which no loop takes after `run`; the owner's own window is
    // the same.
}

fn a_panic_in_an_attached_apps_callback_comes_out_of_the_pump() {
    let Pair { mut owner, id, .. } = pair();
    assert_eq!(owner.pump(Some(Duration::ZERO)), Ok(true));
    owner
        .attached(id)
        .unwrap()
        .handle()
        .post(|_| panic!("an attached app's callback panicked"))
        .unwrap();
    let unwound = catch_unwind(AssertUnwindSafe(|| {
        loop {
            assert_eq!(owner.pump(Some(Duration::from_millis(50))), Ok(true));
        }
    }));
    let payload = unwound.expect_err("the panic reached the pump's caller");
    assert_eq!(
        payload.downcast_ref::<&str>(),
        Some(&"an attached app's callback panicked")
    );
    // Every window closed with it.
    assert_eq!(owner.pump(None), Ok(false));
    assert!(owner.attached(id).is_none());
}

/// How long a running window is left before work posted from another
/// thread ends it: long enough to open, paint and fall idle, so that the
/// work's wake is the last thing the loop gets.
const IDLE: Duration = Duration::from_secs(2);

/// How long after that work the loop is woken once more, by more work: a
/// loop that missed its end then ends late and fails the test by its
/// measure, not at the watchdog.
const LATE: Duration = Duration::from_secs(5);

/// Run a window, ended by `end`, work posted from another thread once the
/// window is idle: what `run` gave, and how long after the work was posted
/// it gave it.
///
/// On Windows winit asks for `about_to_wait` before it waits, and waits by
/// the control flow set there whether or not the loop was told to exit
/// (winit 0.30.13, `wait_for_messages`). The work's wake is handled before
/// that turn, which runs the work: a loop left to wait for anything after
/// it waited until the next message, in an idle window none (Go's window
/// cases on CI, 2026-12).
fn ended_from_another_thread(
    end: impl FnOnce(&mut Context) + Send + 'static,
) -> (std::thread::Result<Result<(), erk::RunError>>, Duration) {
    let mut app = window();
    let handle = app.handle();
    let (sent, posted) = mpsc::channel();
    std::thread::spawn(move || {
        std::thread::sleep(IDLE);
        sent.send(Instant::now()).unwrap();
        handle.post(end).unwrap();
        std::thread::sleep(LATE);
        let _ = handle.post(|_| {});
    });
    let ran = catch_unwind(AssertUnwindSafe(|| app.run()));
    let posted = posted.recv_timeout(WATCHDOG).expect("the work was posted");
    (ran, posted.elapsed())
}

fn a_running_window_closed_from_another_thread_ends() {
    let (ran, waited) = ended_from_another_thread(|cx| cx.close());
    assert!(matches!(ran, Ok(Ok(()))), "{ran:?}");
    assert!(waited < Duration::from_secs(1), "ended {waited:?} after");
}

fn a_panic_posted_to_a_running_window_ends_it() {
    let (ran, waited) = ended_from_another_thread(|_| panic!("posted to the window"));
    let payload = ran.expect_err("the panic came out of run");
    assert_eq!(
        payload.downcast_ref::<&str>(),
        Some(&"posted to the window")
    );
    assert!(waited < Duration::from_secs(1), "ended {waited:?} after");
}

/// A turn hook attaches an app at the first turn of a running window, as
/// DevTools opens on F12 (M7.2): its window opens and both paint, under
/// `run`, which waits for events between turns. The hook ends the run once
/// both have painted; a run where that never happens is ended from
/// another thread, and fails.
fn a_turn_hook_attaches_a_window_that_runs_with_its_owner() {
    let mut owner = titled(OWNER);
    let attached: Rc<Cell<Option<Attachment>>> = Rc::new(Cell::new(None));
    let painted = Rc::new(Cell::new(false));
    let (hooked, seen) = (Rc::clone(&attached), Rc::clone(&painted));
    owner.on_turn(move |app| match hooked.get() {
        None => hooked.set(Some(app.attach(titled(ATTACHED)).unwrap())),
        Some(id) if !seen.get() && both_painted(app, id) => {
            seen.set(true);
            app.handle().post(|cx| cx.close()).unwrap();
        }
        Some(_) => {}
    });
    let handle = owner.handle();
    std::thread::spawn(move || {
        std::thread::sleep(Duration::from_secs(20));
        let _ = handle.post(|cx| cx.close());
    });
    assert!(matches!(owner.run(), Ok(())));
    assert!(attached.get().is_some(), "the hook ran");
    assert!(painted.get(), "both windows painted before the run ended");
}
