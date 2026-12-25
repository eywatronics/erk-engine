//! Without an observer the rings cost nothing (M7.1): the same steps
//! allocate as often before anyone observes as after observing stopped,
//! and observing allocates more, so the count can see the records. Its own
//! test binary, with dhat as the global allocator counting every
//! allocation (the crate forbids the `unsafe` a counting allocator of its
//! own would need) and one test, so nothing else allocates meanwhile but
//! the engine's own threads, which a tick waits for.

use erk::{App, Capacities, Config, EventKind, LogLevel};

#[global_allocator]
static ALLOC: dhat::Alloc = dhat::Alloc;

/// Allocations since the profiler started.
fn allocations() -> u64 {
    dhat::HeapStats::get().total_blocks
}

/// The fewest allocations one step took over `steps` steps: a frame for a
/// changed text, a click that sends an event, and a log line.
fn fewest(app: &mut App, steps: u64, at: &mut u64) -> u64 {
    let a = app.query(None, "#a").unwrap().unwrap();
    let text = app.child_at(a, 0).unwrap().unwrap();
    let mut fewest = u64::MAX;
    for _ in 0..steps {
        *at += 1;
        let before = allocations();
        app.set_text(text, if at.is_multiple_of(2) { "even" } else { "odd!" })
            .unwrap();
        app.click(5.0, 5.0);
        app.log(LogLevel::Info, "a step");
        app.tick(*at);
        fewest = fewest.min(allocations() - before);
    }
    fewest
}

#[test]
fn the_rings_allocate_only_while_observed() {
    let _profiler = dhat::Profiler::builder().testing().build();
    let mut app = App::headless(Config {
        width: 200,
        height: 120,
        system_fonts: false,
        ..Config::default()
    })
    .unwrap();
    app.load_html(
        r#"<!DOCTYPE html><style>body { margin: 0 } p { margin: 0; height: 20px }</style>
<body><div><p id="a">odd!</p><p>b</p></div></body>"#,
    );
    let a = app.query(None, "#a").unwrap().unwrap();
    app.on(a, EventKind::Click, |_, _| {}).unwrap();
    let mut at = 0;
    // Warm: the caches the steps fill are full.
    fewest(&mut app, 30, &mut at);
    let unobserved = fewest(&mut app, 30, &mut at);
    // Small rings, full after the warm-up: the observed steps drop as
    // many as they add.
    app.observe(Capacities {
        frames: 4,
        log: 4,
        events: 4,
        resources: 4,
        causes: 16,
    });
    fewest(&mut app, 30, &mut at);
    let observed = fewest(&mut app, 30, &mut at);
    app.stop_observing();
    fewest(&mut app, 30, &mut at);
    let after = fewest(&mut app, 30, &mut at);
    assert!(
        observed > unobserved,
        "observing allocates no more ({observed} against {unobserved}): the count cannot see the records"
    );
    assert_eq!(
        after, unobserved,
        "after observing, a step allocates as before ({after} against {unobserved})"
    );
}
