//! What DevTools reads back (M7.1, M7 plan decision 3): rings of frame
//! timings, the log, events, resource requests and why nodes became
//! dirty, kept only while someone observes, the oldest dropped when full.

use std::cell::RefCell;
use std::rc::Rc;

use erk::{
    App, Capacities, Cause, CauseRecord, Config, EventKind, EventRecord, LogLevel, LogRecord,
    ResourceKind, ResourceStatus,
};

const PAGE: &str = r#"<!DOCTYPE html><style>body { margin: 0 } p { margin: 0; height: 20px }</style>
<body><div id="list"><p id="a" class="x">a</p><p id="b">b</p></div></body>"#;

fn app(html: &str) -> App {
    let mut app = App::headless(Config {
        width: 200,
        height: 120,
        system_fonts: false,
        ..Config::default()
    })
    .unwrap();
    app.load_html(html);
    app.tick(0);
    app
}

fn node(app: &App, selector: &str) -> erk::Node {
    app.query(None, selector).unwrap().unwrap()
}

fn capacities(each: usize) -> Capacities {
    Capacities {
        frames: each,
        log: each,
        events: each,
        resources: each,
        causes: each,
    }
}

#[test]
fn nothing_is_recorded_without_an_observer() {
    let mut app = app(PAGE);
    let a = node(&app, "#a");
    assert!(app.records().is_none());
    app.set_text(a, "x").unwrap();
    app.log(LogLevel::Warning, "unseen");
    app.click(5.0, 5.0);
    app.tick(1);
    app.observe(Capacities::default());
    let records = app.records().unwrap();
    assert!(records.frames.is_empty());
    assert!(records.log.is_empty());
    assert!(records.events.is_empty());
    assert!(records.causes.is_empty());
    assert_eq!(records.frames.capacity(), 600);
    app.stop_observing();
    assert!(app.records().is_none());
}

#[test]
fn the_frames_ring_keeps_the_last_frames_timings() {
    let mut app = app(PAGE);
    let a = node(&app, "#a");
    app.observe(capacities(3));
    for at in 1..=5 {
        app.set_text(a, &at.to_string()).unwrap();
        app.tick(at);
    }
    let frames = &app.records().unwrap().frames;
    assert_eq!(frames.len(), 3);
    assert_eq!(frames.dropped(), 2);
    let numbers: Vec<u64> = frames.iter().map(|timings| timings.frame).collect();
    assert_eq!(numbers, [4, 5, 6], "the first frame was painted before");
    // Each at the host's clock of the turn that prepared it.
    let times: Vec<u64> = frames.iter().map(|timings| timings.time_ns).collect();
    assert_eq!(times, [3, 4, 5]);
    assert_eq!(frames.iter().last().copied(), app.last_frame_timings());
    // A tick that paints nothing records nothing.
    app.tick(6);
    assert_eq!(app.records().unwrap().frames.len(), 3);
    assert_eq!(app.records().unwrap().frames.dropped(), 2);
}

#[test]
fn the_log_ring_keeps_the_hosts_lines_and_erks_warnings() {
    let mut app = app(r#"<!DOCTYPE html><body><img src="bad.png"></body>"#);
    let logged: Rc<RefCell<Vec<String>>> = Rc::default();
    let into = logged.clone();
    app.set_log(move |_, message| into.borrow_mut().push(message.to_owned()));
    app.set_resource_provider(|_, _, responder| responder.respond("image/png", b"no png".to_vec()));
    app.observe(capacities(2));
    app.log(LogLevel::Debug, "below the log level");
    app.load_html(r#"<!DOCTYPE html><body><img src="bad.png"></body>"#);
    app.tick(1);
    app.tick(2);
    let log: Vec<LogRecord> = app.records().unwrap().log.iter().cloned().collect();
    assert_eq!(log.len(), 2, "{log:?}");
    assert_eq!(
        log[0],
        LogRecord {
            level: LogLevel::Debug,
            message: "below the log level".to_owned()
        }
    );
    assert_eq!(log[1].level, LogLevel::Warning);
    assert!(log[1].message.contains("bad.png"), "{log:?}");
    // The host's callback has its level: the debug line is not its.
    assert_eq!(*logged.borrow(), [log[1].message.clone()]);
    app.log(LogLevel::Error, "third");
    let log = &app.records().unwrap().log;
    assert_eq!(log.dropped(), 1);
    assert_eq!(log.iter().last().unwrap().message, "third");
}

#[test]
fn the_events_ring_keeps_what_was_sent_and_whether_it_was_prevented() {
    let mut app = app(PAGE);
    let (a, b) = (node(&app, "#a"), node(&app, "#b"));
    app.on(b, EventKind::Click, |cx, _| cx.prevent_default())
        .unwrap();
    app.observe(Capacities::default());
    app.click(5.0, 5.0);
    app.click(5.0, 25.0);
    let events =
        |app: &App| -> Vec<EventRecord> { app.records().unwrap().events.iter().copied().collect() };
    let click = |target, prevented, time_ns| EventRecord {
        kind: EventKind::Click,
        target,
        prevented,
        time_ns,
    };
    // No turn has handled them yet: no time.
    assert_eq!(events(&app), [click(a, false, None), click(b, true, None)]);
    // The next turn's clock is theirs, and a later one leaves it.
    app.tick(7);
    assert_eq!(
        events(&app),
        [click(a, false, Some(7)), click(b, true, Some(7))]
    );
    app.click(5.0, 5.0);
    app.tick(9);
    assert_eq!(
        events(&app),
        [
            click(a, false, Some(7)),
            click(b, true, Some(7)),
            click(a, false, Some(9))
        ]
    );
}

#[test]
fn the_resources_ring_keeps_each_request_and_its_answer() {
    let mut app = app(PAGE);
    let held = Rc::new(RefCell::new(Vec::new()));
    let keep = held.clone();
    app.set_resource_provider(move |_, request, responder| match request.url.as_str() {
        "missing.png" => responder.missing(),
        "late.png" => keep.borrow_mut().push(responder),
        _ => responder.respond("image/png", png()),
    });
    app.observe(Capacities::default());
    app.load_html(
        r#"<!DOCTYPE html><body><img src="one.png"><img src="missing.png"><img src="late.png"></body>"#,
    );
    app.tick(1);
    app.tick(2);
    let resources: Vec<_> = app
        .records()
        .unwrap()
        .resources
        .iter()
        .map(|record| {
            (
                record.url.as_str(),
                record.kind,
                record.status,
                record.duration_ns.is_some(),
            )
        })
        .collect();
    assert_eq!(
        resources,
        [
            (
                "one.png",
                ResourceKind::Image,
                ResourceStatus::Loaded { size: png().len() },
                true
            ),
            (
                "missing.png",
                ResourceKind::Image,
                ResourceStatus::Missing,
                true
            ),
            (
                "late.png",
                ResourceKind::Image,
                ResourceStatus::Pending,
                false
            ),
        ]
    );
    held.borrow_mut().pop().unwrap().missing();
    app.tick(3);
    let late = app.records().unwrap().resources.iter().last().unwrap();
    assert_eq!(late.status, ResourceStatus::Missing);
    assert!(late.duration_ns.is_some());
}

/// A 2 × 2 PNG.
fn png() -> Vec<u8> {
    let mut out = Vec::new();
    {
        let mut encoder = png::Encoder::new(&mut out, 2, 2);
        encoder.set_color(png::ColorType::Rgba);
        encoder.set_depth(png::BitDepth::Eight);
        let mut writer = encoder.write_header().unwrap();
        writer
            .write_image_data(&[255, 0, 0, 255].repeat(4))
            .unwrap();
    }
    out
}

/// The records of the last frame's causes.
fn causes(app: &App) -> Vec<CauseRecord> {
    app.records().unwrap().causes.iter().copied().collect()
}

#[test]
fn the_causes_ring_reads_back_from_a_node_to_its_change() {
    let mut app = app(PAGE);
    let (a, list) = (node(&app, "#a"), node(&app, "#list"));
    let (body, html, root) = (node(&app, "body"), node(&app, "html"), app.root());
    let text = app.child_at(a, 0).unwrap().unwrap();
    app.observe(Capacities::default());
    app.set_text(text, "changed").unwrap();
    app.tick(1);
    // p2-incremental §3.3's chain: each ancestor's layout because of its
    // child's, down to the text that changed.
    assert_eq!(
        causes(&app),
        [
            CauseRecord {
                node: text,
                cause: Cause::Text,
                frame: 2
            },
            CauseRecord {
                node: a,
                cause: Cause::ChildLayout(text),
                frame: 2
            },
            CauseRecord {
                node: list,
                cause: Cause::ChildLayout(a),
                frame: 2
            },
            CauseRecord {
                node: body,
                cause: Cause::ChildLayout(list),
                frame: 2
            },
            CauseRecord {
                node: html,
                cause: Cause::ChildLayout(body),
                frame: 2
            },
            CauseRecord {
                node: root,
                cause: Cause::ChildLayout(html),
                frame: 2
            },
        ]
    );
}

#[test]
fn an_ancestor_is_explained_once_a_frame() {
    // Two texts changed under one list: the first explains the list and
    // what is above it, the second only its own paragraph.
    let mut app = app(PAGE);
    let (a, b, list) = (node(&app, "#a"), node(&app, "#b"), node(&app, "#list"));
    let (text_a, text_b) = (
        app.child_at(a, 0).unwrap().unwrap(),
        app.child_at(b, 0).unwrap().unwrap(),
    );
    app.observe(Capacities::default());
    app.set_text(text_a, "1").unwrap();
    app.set_text(text_b, "2").unwrap();
    app.tick(1);
    let found = causes(&app);
    let of = |node| found.iter().filter(|record| record.node == node).count();
    assert_eq!(
        (of(a), of(b), of(list), of(app.root())),
        (1, 1, 1, 1),
        "{found:?}"
    );
    assert!(found.contains(&CauseRecord {
        node: b,
        cause: Cause::ChildLayout(text_b),
        frame: 2
    }));
}

#[test]
fn each_change_has_its_cause() {
    let mut app = app(
        r#"<!DOCTYPE html><style>.y { color: red } .z { width: 50px }</style>
<body><div id="list"><p id="a" class="x">a</p><p id="b">b</p></div></body>"#,
    );
    let (a, b, list) = (node(&app, "#a"), node(&app, "#b"), node(&app, "#list"));
    app.observe(Capacities::default());
    let seen = |app: &mut App, change: &dyn Fn(&mut App)| {
        let before = app.records().unwrap().causes.len();
        change(app);
        app.tick(1);
        app.records()
            .unwrap()
            .causes
            .iter()
            .skip(before)
            .copied()
            .collect::<Vec<_>>()
    };

    // A class that only paints: its style changed, no layout above it.
    let painted = seen(&mut app, &|app| app.set_attr(a, "class", "y").unwrap());
    assert_eq!(
        painted[..2],
        [
            CauseRecord {
                node: a,
                cause: Cause::Class,
                frame: 2
            },
            CauseRecord {
                node: a,
                cause: Cause::Style,
                frame: 2
            },
        ]
    );
    // An attribute builds its element again, and so its ancestors' layout.
    assert!(
        painted.contains(&CauseRecord {
            node: list,
            cause: Cause::ChildLayout(a),
            frame: 2
        }),
        "{painted:?}"
    );

    let inline = seen(&mut app, &|app| {
        app.set_attr(b, "style", "width: 10px").unwrap()
    });
    assert_eq!(
        inline[0],
        CauseRecord {
            node: b,
            cause: Cause::InlineStyle,
            frame: 3
        }
    );
    assert!(inline.contains(&CauseRecord {
        node: b,
        cause: Cause::Style,
        frame: 3
    }));

    let other = seen(&mut app, &|app| app.set_attr(b, "data-x", "1").unwrap());
    assert_eq!(
        other[0],
        CauseRecord {
            node: b,
            cause: Cause::Attribute,
            frame: 4
        }
    );

    let removed = seen(&mut app, &|app| app.remove(b).unwrap());
    assert_eq!(
        removed[0],
        CauseRecord {
            node: list,
            cause: Cause::Children,
            frame: 5
        }
    );

    let resized = seen(&mut app, &|app| app.resize(300, 120).unwrap());
    assert_eq!(
        resized[0],
        CauseRecord {
            node: app.root(),
            cause: Cause::Viewport,
            frame: 6
        }
    );
}

#[test]
fn observing_again_starts_empty_and_a_new_document_is_observed() {
    let mut app = app(PAGE);
    let a = node(&app, "#a");
    app.observe(Capacities::default());
    app.set_text(a, "x").unwrap();
    app.tick(1);
    assert!(!causes(&app).is_empty());
    app.observe(Capacities::default());
    assert!(causes(&app).is_empty());
    app.tick(2);
    assert!(causes(&app).is_empty(), "a frame with nothing to do");
    // Frames made while no one observed leave nothing behind.
    app.stop_observing();
    app.set_text(a, "y").unwrap();
    app.tick(3);
    app.observe(Capacities::default());
    app.tick(4);
    assert!(causes(&app).is_empty(), "{:?}", causes(&app));

    app.load_html(PAGE);
    app.tick(5);
    let a = node(&app, "#a");
    app.set_attr(a, "class", "q").unwrap();
    app.tick(6);
    assert!(causes(&app).contains(&CauseRecord {
        node: a,
        cause: Cause::Class,
        frame: 5
    }));
}

#[test]
fn each_cause_names_the_frame_that_shows_it() {
    let mut app = app(PAGE);
    let (a, b) = (node(&app, "#a"), node(&app, "#b"));
    app.set_resource_provider(|_, _, responder| responder.respond("image/png", png()));
    app.observe(Capacities::default());
    app.set_attr(a, "class", "y").unwrap();
    app.tick(1);
    app.set_attr(b, "class", "y").unwrap();
    app.tick(2);
    let frames: Vec<u64> = app
        .records()
        .unwrap()
        .frames
        .iter()
        .map(|timings| timings.frame)
        .collect();
    assert_eq!(frames, [2, 3]);
    let frame_of = |node| {
        causes(&app)
            .iter()
            .find(|record| record.node == node && record.cause == Cause::Class)
            .map(|record| record.frame)
    };
    assert_eq!((frame_of(a), frame_of(b)), (Some(2), Some(3)));

    // An image answered at once: the turn prepares a frame without it,
    // which never goes to the raster, then the one it sends. Every cause
    // of the turn is that frame's.
    let before = causes(&app).len();
    app.load_html(r#"<!DOCTYPE html><body><p id="c">c</p><img src="one.png"></body>"#);
    let c = node(&app, "#c");
    app.tick(3);
    app.set_attr(c, "class", "y").unwrap();
    app.tick(4);
    let records = app.records().unwrap();
    let numbers: Vec<u64> = records.frames.iter().map(|timings| timings.frame).collect();
    assert_eq!(numbers, [2, 3, 4, 5], "one frame for the load");
    let turn: Vec<u64> = causes(&app)[before..]
        .iter()
        .map(|record| record.frame)
        .collect();
    assert!(turn.contains(&4) && turn.contains(&5), "{turn:?}");
    assert!(
        turn.iter().all(|frame| [4, 5].contains(frame)),
        "a cause of a frame never sent: {turn:?}"
    );
    assert!(turn.windows(2).all(|pair| pair[0] <= pair[1]), "{turn:?}");
}
