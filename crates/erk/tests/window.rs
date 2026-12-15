//! A window driven from the host's own loop (p1-contract §7, M6.0): opened
//! by the first pump, woken by work from another thread, clicked, closed by
//! the host, and a panic in a callback carried out of the pump.
//!
//! Its own binary without the test harness: the platform wants the event
//! loop on the main thread, and a process gets one event loop, so one
//! window. The panic gets a second process (this binary, run again).
//!
//! It needs a display and runs only with `ERK_WINDOW_TESTS=1`: CI sets it on
//! Windows and on Linux under Xvfb, where the click is a real X input event
//! sent with `xdotool`. Elsewhere the host closes the window through work it
//! posts.

use std::cell::Cell;
use std::panic::{AssertUnwindSafe, catch_unwind};
use std::process::Command;
use std::rc::Rc;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant};

use erk::{App, Config, EventKind};

const TITLE: &str = "erk-pump-test";

/// A button the size of the window, so a click anywhere lands on it.
const PAGE: &str = r#"<body style="margin: 0">
    <button id="close" style="display: block; width: 200px; height: 120px">kapat</button>"#;

/// A test that hangs has failed: no step waits longer than this.
const WATCHDOG: Duration = Duration::from_secs(60);

fn main() {
    if std::env::var_os("ERK_WINDOW_TESTS").is_none() {
        eprintln!("window tests skipped: set ERK_WINDOW_TESTS=1 where there is a display");
        return;
    }
    std::thread::spawn(|| {
        std::thread::sleep(WATCHDOG);
        eprintln!("window test: still waiting after {WATCHDOG:?}");
        std::process::exit(101);
    });
    if std::env::args().any(|arg| arg == "--panicking") {
        a_panic_in_a_callback_comes_out_of_the_pump();
        return;
    }
    a_pumped_window_opens_wakes_clicks_and_closes();
    let child = Command::new(std::env::current_exe().unwrap())
        .arg("--panicking")
        .output()
        .unwrap();
    let out = String::from_utf8_lossy(&child.stdout);
    assert!(
        child.status.success() && out.contains("the panic came out of the pump"),
        "{}\n{out}\n{}",
        child.status,
        String::from_utf8_lossy(&child.stderr)
    );
    println!("window tests passed");
}

fn window() -> App {
    let mut app = App::new(Config {
        width: 200,
        height: 120,
        title: TITLE.to_owned(),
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

/// A real click on the window called `title`, at (`x`, `y`) inside it,
/// through X's input extension: what the window gets is what a mouse sends.
fn click(title: &str, x: u32, y: u32) {
    let found = Command::new("xdotool")
        .args(["search", "--sync", "--name", &format!("^{title}$")])
        .output()
        .expect("xdotool, to click the window");
    assert!(found.status.success(), "{found:?}");
    let id = String::from_utf8(found.stdout).unwrap();
    let id = id.lines().next().expect("the window").trim().to_owned();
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
    println!("the panic came out of the pump");
}
