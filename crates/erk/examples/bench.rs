//! M5's measurements (p2-incremental §4, B1–B20). Their baseline is this
//! example at dc72296, which recomputed the whole frame every frame: M5's
//! acceptance publishes the two side by side, measured in one session
//! (B9 is B1's ratio), in docs/plans/m5-incremental-forms.md.
//!
//! ```text
//! cargo run --release -p erk --example bench            # every scenario
//! cargo run --release -p erk --example bench -- B1 B6   # some of them
//! ```
//!
//! Each scenario builds its page in a windowless app, warms it up, then
//! times `tick` after each change: the frame prepared and painted on the
//! CPU. It prints the median, the 95th percentile and the slowest frame,
//! and what the last frame did (elements styled, boxes laid out,
//! paragraphs shaped, display list items and how many of them were made
//! that frame rather than moved).
//!
//! An example, not engine code: it reads the clock, which the core never
//! does.

use std::collections::HashMap;
use std::time::{Duration, Instant};

use erk::{
    AccessNode, App, Config, FrameStats, FrameTimings, Input, Key, KeyInput, KeyState, Modifiers,
    Mutation, Node, Ref,
};

const WIDTH: u32 = 800;
const HEIGHT: u32 = 600;

fn app(html: &str) -> App {
    let mut app = App::headless(Config {
        width: WIDTH,
        height: HEIGHT,
        system_fonts: false,
        ..Config::default()
    })
    .expect("a windowless app");
    app.load_html(html);
    app.tick(0);
    app
}

fn node(app: &App, selector: &str) -> Node {
    app.query(None, selector)
        .expect("a valid selector")
        .unwrap_or_else(|| panic!("no {selector}"))
}

/// `rows` rows of a div and four spans of text: five elements a row.
fn rows(rows: usize) -> String {
    let mut html = String::from(
        "<style>body { margin: 0; font-family: 'Noto Sans'; font-size: 12px } \
         .row { display: flex; gap: 4px } .on { color: #dc2626 }</style><body>",
    );
    for i in 0..rows {
        html.push_str(&format!(
            "<div class=row><span id=s{i}>satır {i}</span><span>bir</span><span>iki</span><span>üç</span></div>"
        ));
    }
    html
}

struct Result {
    name: &'static str,
    what: &'static str,
    times: Vec<Duration>,
    stages: Vec<FrameTimings>,
    stats: FrameStats,
    /// What each frame spent after its tick, inside its time: B8's tree.
    after: Vec<Duration>,
}

/// Time `runs` frames, each after `change` with the run's number.
fn measure(
    app: &mut App,
    runs: usize,
    name: &'static str,
    what: &'static str,
    change: impl FnMut(&mut App, usize),
) -> Result {
    let mut result = measure_then(app, runs, name, what, change, |_| {});
    result.after.clear();
    result
}

/// Time `runs` frames, each after `change` with the run's number and with
/// `then` after its tick, as part of its time.
fn measure_then(
    app: &mut App,
    runs: usize,
    name: &'static str,
    what: &'static str,
    mut change: impl FnMut(&mut App, usize),
    mut then: impl FnMut(&mut App),
) -> Result {
    // Each turn half a second after the last on the host's clock: what
    // moves by itself (a caret's blink) moves once a turn.
    let at = |run: usize| run as u64 * 500_000_000;
    // Warm up: caches and the frame thread.
    for run in 0..3 {
        change(app, run);
        app.tick(at(run));
        then(app);
    }
    let mut times = Vec::with_capacity(runs);
    let mut stages = Vec::with_capacity(runs);
    let mut after = Vec::with_capacity(runs);
    for run in 0..runs {
        change(app, run + 3);
        let start = Instant::now();
        app.tick(at(run + 3));
        let ticked = Instant::now();
        then(app);
        times.push(start.elapsed());
        after.push(ticked.elapsed());
        stages.extend(app.last_frame_timings());
    }
    Result {
        name,
        what,
        times,
        stages,
        stats: app.frame_stats(),
        after,
    }
}

fn b1() -> Result {
    // 2000 rows: 10 000 elements; one text changes, as a keystroke would.
    let mut app = app(&rows(2000));
    let span = node(&app, "#s1000");
    measure(
        &mut app,
        30,
        "B1",
        "10 000 elements, one text changes",
        |app, run| {
            app.set_text(span, &format!("satır {run}")).unwrap();
        },
    )
}

fn b8() -> Result {
    // B1 with a screen reader listening: after each frame the tree is
    // taken and compared with the one sent last, node by node, as Erk's
    // window does after a turn that prepared a frame (`access.rs`); B1 is
    // the same without it.
    let mut app = app(&rows(2000));
    let span = node(&app, "#s1000");
    let mut sent: HashMap<Node, AccessNode> = HashMap::new();
    let mut changed = 0;
    let result = measure_then(
        &mut app,
        30,
        "B8",
        "B1, the accessibility tree taken and compared each frame",
        |app, run| {
            app.set_text(span, &format!("satır {run}")).unwrap();
        },
        |app| {
            // Kept node by node, as the window keeps it; nothing leaves
            // this page's tree.
            changed = 0;
            for node in app.access_tree() {
                if sent.get(&node.node) != Some(&node) {
                    changed += 1;
                    sent.insert(node.node, node);
                }
            }
        },
    );
    // The tree holds every element and text, and the frame changed one.
    assert!(
        sent.len() > 10_000 && changed > 0,
        "{} {changed}",
        sent.len()
    );
    result
}

fn b2() -> Result {
    let mut app = app(&rows(2000));
    let spans: Vec<Node> = (0..100)
        .map(|i| node(&app, &format!("#s{}", i * 20)))
        .collect();
    measure(
        &mut app,
        30,
        "B2",
        "100 texts change in one frame",
        |app, run| {
            for (i, span) in spans.iter().enumerate() {
                app.set_text(*span, &format!("{run}.{i}")).unwrap();
            }
        },
    )
}

fn b3() -> Result {
    // 1000 levels; ten above the leaf a box of fixed size with
    // `contain: size layout` (a boundary from M5.4 on).
    let mut html =
        String::from("<style>.on { color: #dc2626 } div { padding-left: 0 }</style><body>");
    for depth in 0..1000 {
        if depth == 990 {
            html.push_str("<div style='contain: size layout; width: 300px; height: 40px'>");
        } else {
            html.push_str("<div>");
        }
    }
    html.push_str("<span id=leaf>yaprak</span>");
    html.push_str(&"</div>".repeat(1000));
    let mut app = app(&html);
    let leaf = node(&app, "#leaf");
    measure(
        &mut app,
        30,
        "B3",
        "1000 levels, a class on the leaf",
        |app, run| {
            let _ = if run % 2 == 0 {
                app.add_class(leaf, "on")
            } else {
                app.remove_class(leaf, "on")
            };
        },
    )
}

fn b4() -> Result {
    // `.card:has(input:checked)` was the case, but Stylo 0.20 does not
    // parse `:has()` in Servo mode (M5.3): the card carries the class, and
    // what it holds follows it.
    let mut html = String::from(
        "<style>.card { padding: 4px; margin: 2px; background: #f1f5f9 } \
         .card.checked { background: #bbf7d0 } .checked span { font-weight: bold }</style><body>",
    );
    for i in 0..1000 {
        html.push_str(&format!(
            "<div class=card id=c{i}><span>kart {i}</span></div>"
        ));
    }
    let mut app = app(&html);
    let mark = node(&app, "#c500");
    measure(
        &mut app,
        30,
        "B4",
        "a class on one of 1000 cards, its content following",
        |app, run| {
            let _ = if run % 2 == 0 {
                app.add_class(mark, "checked")
            } else {
                app.remove_class(mark, "checked")
            };
        },
    )
}

fn b5() -> Result {
    let mut html = rows(2000);
    html.push_str(
        "<div style='contain: size layout; width: 200px; height: 40px'><span id=inside>içeride</span></div>",
    );
    let mut app = app(&html);
    let inside = node(&app, "#inside");
    measure(
        &mut app,
        30,
        "B5",
        "a change inside contain: size layout, 10 000 elements",
        |app, run| {
            app.set_text(inside, &format!("içeride {run}")).unwrap();
        },
    )
}

fn b6() -> Result {
    // A caret's blink on a 5000-element page: a 1 × 16 px box that shows
    // and hides.
    let mut html = rows(1000);
    html.push_str("<span id=caret style='display: inline-block; width: 1px; height: 16px; background: #111'></span>");
    let mut app = app(&html);
    let caret = node(&app, "#caret");
    measure(
        &mut app,
        30,
        "B6",
        "a caret blinks on 5000 elements",
        |app, run| {
            let visibility = if run % 2 == 0 { "hidden" } else { "visible" };
            app.set_attr(
            caret,
            "style",
            &format!("display: inline-block; width: 1px; height: 16px; background: #111; visibility: {visibility}"),
        )
        .unwrap();
        },
    )
}

fn b17() -> Result {
    // A real caret (M5.8): a focused field's caret blinks on the host's
    // clock on a 5000-element page, nothing else changing (B6's page).
    let mut html = String::from("<input id=field value=yazı>");
    html.push_str(&rows(1000));
    let mut app = app(&html);
    app.input(Input::Key(KeyInput {
        key: Key::Tab,
        state: KeyState::Down,
        modifiers: Modifiers::default(),
    }));
    measure(
        &mut app,
        30,
        "B17",
        "a field's caret blinks on 5000 elements",
        |_, _| {},
    )
}

fn b20() -> Result {
    // M5's acceptance: typing into a text field on a 10 000-element page
    // (B1's rows under a field), one key a frame, pressed and released as
    // a keyboard sends it. Turkish letters, as the shell's users type.
    let mut html = String::from("<input id=field>");
    html.push_str(&rows(2000));
    let mut app = app(&html);
    app.input(Input::Key(KeyInput {
        key: Key::Tab,
        state: KeyState::Down,
        modifiers: Modifiers::default(),
    }));
    let field = node(&app, "#field");
    let letters: Vec<char> = "yazı ğüşiöç ".chars().collect();
    let result = measure(
        &mut app,
        60,
        "B20",
        "a character typed into a field on 10 000 elements",
        |app, run| {
            let key = Key::Character(letters[run % letters.len()].to_string());
            for state in [KeyState::Down, KeyState::Up] {
                app.input(Input::Key(KeyInput {
                    key: key.clone(),
                    state,
                    modifiers: Modifiers::default(),
                }));
            }
        },
    );
    // Every key typed: the warm-up's three and the measured 60.
    let typed = app.value(field).unwrap().unwrap_or_default();
    assert_eq!(typed.chars().count(), 63, "{typed}");
    result
}

fn b18() -> Result {
    // Transitions (M5.12): 100 of B1's rows fade for a minute, nothing
    // else changing; each frame styles them again at its time.
    let html = rows(2000).replacen(
        "</style>",
        " .row { transition: opacity 60s linear } .row.fade { opacity: 0.2 }</style>",
        1,
    );
    let mut app = app(&html);
    let fading: Vec<Node> = app
        .query_all(None, ".row")
        .unwrap()
        .into_iter()
        .step_by(20)
        .collect();
    let result = measure(
        &mut app,
        30,
        "B18",
        "100 rows fade on 10 000 elements, nothing else changing",
        |app, run| {
            if run == 0 {
                for row in &fading {
                    app.add_class(*row, "fade").unwrap();
                }
            }
        },
    );
    // Still fading at the last frame, each row styled again.
    assert!(app.next_tick().is_some());
    assert!(result.stats.styled >= 100, "{}", result.stats.styled);
    result
}

fn b7() -> Result {
    // Dragging: a box follows the pointer every frame, at 120 Hz the
    // budget is 8.3 ms.
    let mut html = rows(1000);
    html.push_str("<div id=drag style='position: absolute; left: 0; top: 0; width: 40px; height: 40px; background: #2563eb'></div>");
    let mut app = app(&html);
    let drag = node(&app, "#drag");
    measure(
        &mut app,
        120,
        "B7",
        "a box dragged across 5000 elements (p99 below)",
        |app, run| {
            let (x, y) = (run * 3 % 700, run * 2 % 500);
            app.set_attr(
            drag,
            "style",
            &format!("position: absolute; left: {x}px; top: {y}px; width: 40px; height: 40px; background: #2563eb"),
        )
        .unwrap();
        },
    )
}

/// 500 paragraphs of 20 words: 10 000 words, as a long document.
fn words() -> String {
    let mut html = String::from(
        "<style>body { margin: 8px; font-family: 'Noto Sans'; font-size: 13px; width: 760px }</style><body>",
    );
    for i in 0..500 {
        html.push_str(&format!("<p id=p{i}>"));
        for w in 0..20 {
            html.push_str(&format!("kelime{} ", i * 20 + w));
        }
        html.push_str("</p>");
    }
    html
}

fn b12() -> Result {
    // A keystroke: one character more at the end of a paragraph in the
    // middle of a 10 000-word document (the host has no text field before
    // M5.8; this is what typing into one does to the document).
    let mut app = app(&words());
    let p = node(&app, "#p250");
    let start = app.text(p).unwrap();
    measure(
        &mut app,
        30,
        "B12",
        "one character typed into a paragraph of 10 000 words",
        |app, run| {
            let mut text = start.clone();
            text.extend(std::iter::repeat_n('a', run + 1));
            app.set_text(p, &text).unwrap();
        },
    )
}

fn b13() -> Result {
    // A change only paint needs: an inline colour, 10 000 elements.
    let mut app = app(&rows(2000));
    let span = node(&app, "#s1000");
    measure(
        &mut app,
        30,
        "B13",
        "an inline style colour changes, 10 000 elements",
        |app, run| {
            let color = if run % 2 == 0 { "#dc2626" } else { "#2563eb" };
            app.set_attr(span, "style", &format!("color: {color}"))
                .unwrap();
        },
    )
}

fn b2b() -> Result {
    // Typing: the same text a hundred times in a frame, one change left.
    let mut app = app(&rows(2000));
    let span = node(&app, "#s1000");
    measure(
        &mut app,
        30,
        "B2b",
        "one text set 100 times in one frame",
        |app, run| {
            for i in 0..100 {
                app.set_text(span, &format!("{run}.{i}")).unwrap();
            }
        },
    )
}

fn b10() -> Result {
    // 100 transactions in a frame; before M5.1 each is applied at once.
    let mut app = app(&rows(2000));
    let spans: Vec<Node> = (0..100)
        .map(|i| node(&app, &format!("#s{}", i * 20)))
        .collect();
    measure(
        &mut app,
        30,
        "B10",
        "100 batches of one change each, one frame",
        |app, run| {
            for (i, span) in spans.iter().enumerate() {
                app.apply(&[Mutation::SetText(Ref::Node(*span), format!("{run}:{i}"))])
                    .unwrap();
            }
        },
    )
}

/// `examples/erk-10000.html`'s page, made here: 10 000 cards of a title
/// and a description, 30 000 elements.
fn cards() -> String {
    let mut html = String::from(
        "<!doctype html><html lang=tr><style>\
         body { font-family: sans-serif; margin: 16px; color: #222222; background: #f5f5f5 }\
         h1 { font-size: 24px }\
         .card { padding: 8px; margin: 4px; border: 1px solid #cccccc; background: #ffffff }\
         .title { font-size: 16px } .description { font-size: 12px }\
         </style><body><h1>10.000 Kart Performans Testi</h1><main>",
    );
    for i in 0..10_000 {
        html.push_str(&format!(
            "<div class=card id=card-{i}><div class=title>Kart {i}</div>\
             <div class=description>Bu, Erk yerleşim benchmark testi için örnek içeriktir. Kart numarası: {i}.</div></div>"
        ));
    }
    html.push_str("</main>");
    html
}

fn b14() -> Result {
    // Opening the page: parsing, the first style, layout, display list and
    // paint, every time from nothing.
    let html = cards();
    let mut app = app(&html);
    measure(
        &mut app,
        5,
        "B14",
        "erk-10000.html opens (10 000 cards)",
        |app, _| app.load_html(&html),
    )
}

fn b15() -> Result {
    // The wheel on the same page: a notch scrolls the document.
    let mut app = app(&cards());
    measure(
        &mut app,
        30,
        "B15",
        "erk-10000.html scrolls with the wheel",
        |app, run| {
            // Down the page, and back up now and then.
            let dy = if run % 10 == 9 { -300.0 } else { 100.0 };
            app.input(Input::Wheel {
                dx: 0.0,
                dy,
                x: 400.0,
                y: 300.0,
            });
        },
    )
}

fn b19() -> Result {
    // The window narrows and widens on the same page: every paragraph is
    // broken into lines again at the new width. What putting far text to
    // sleep (M5.13) would cost here, it costs against this.
    let mut app = app(&cards());
    measure(
        &mut app,
        10,
        "B19",
        "erk-10000.html, the window's width changes",
        |app, run| {
            let width = if run % 2 == 0 { WIDTH - 100 } else { WIDTH };
            app.resize(width, HEIGHT).unwrap();
        },
    )
}

/// A scenario's name and how to run it.
type Scenario = (&'static str, fn() -> Result);

fn ms(duration: Duration) -> f64 {
    duration.as_secs_f64() * 1000.0
}

fn percentile(sorted: &[Duration], p: f64) -> Duration {
    let at = ((sorted.len() as f64 - 1.0) * p).round() as usize;
    sorted[at.min(sorted.len() - 1)]
}

fn main() {
    let wanted: Vec<String> = std::env::args().skip(1).collect();
    let all: [Scenario; 18] = [
        ("B1", b1),
        ("B2", b2),
        ("B2b", b2b),
        ("B3", b3),
        ("B4", b4),
        ("B5", b5),
        ("B6", b6),
        ("B7", b7),
        ("B8", b8),
        ("B10", b10),
        ("B12", b12),
        ("B13", b13),
        ("B14", b14),
        ("B15", b15),
        ("B17", b17),
        ("B18", b18),
        ("B19", b19),
        ("B20", b20),
    ];
    let mut afters = Vec::new();
    println!("{WIDTH}x{HEIGHT}, incremental, CPU raster");
    println!(
        "| | Scenario | median | p95 | p99 | max | style | layout | display list | raster | styled | laid out | shaped | items | listed | recorded | changes |"
    );
    println!("|---|---|---|---|---|---|---|---|---|---|---|---|---|---|---|---|---|");
    for (name, run) in all {
        if !wanted.is_empty() && !wanted.iter().any(|w| w == name) {
            continue;
        }
        let mut result = run();
        result.times.sort();
        let t = &result.times;
        let s = result.stats;
        // The median of each stage on its own.
        let stage = |pick: fn(&FrameTimings) -> u64| {
            let mut ns: Vec<u64> = result.stages.iter().map(pick).collect();
            ns.sort_unstable();
            ns.get(ns.len() / 2).map_or(0.0, |ns| *ns as f64 / 1e6)
        };
        println!(
            "| {} | {} | {:.2} ms | {:.2} ms | {:.2} ms | {:.2} ms | {:.2} | {:.2} | {:.2} | {:.2} | {} | {} | {} | {} | {} | {} | {} |",
            result.name,
            result.what,
            ms(percentile(t, 0.5)),
            ms(percentile(t, 0.95)),
            ms(percentile(t, 0.99)),
            ms(*t.last().expect("runs")),
            stage(|f| f.style_ns),
            stage(|f| f.layout_ns),
            stage(|f| f.display_list_ns),
            stage(|f| f.raster_ns),
            s.styled,
            s.laid_out,
            s.shaped,
            s.items,
            s.listed,
            s.recorded,
            s.changes
        );
        if !result.after.is_empty() {
            result.after.sort();
            afters.push((
                result.name,
                ms(percentile(&result.after, 0.5)),
                ms(percentile(&result.after, 0.95)),
            ));
        }
    }
    for (name, median, p95) in afters {
        println!(
            "{name}: the accessibility tree took {median:.2} ms (median), {p95:.2} ms (p95) of each frame"
        );
    }
    println!("B9 is B1 against the baseline (dc72296); B11 (tile sizes) was measured with M5.6.");
}
