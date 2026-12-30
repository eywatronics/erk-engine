//! DevTools' measurements (M7 plan, B22 and B23): what DevTools costs the
//! page while it is open, and how fast it is itself.
//!
//! ```text
//! cargo run --release -p erk-devtools --example devtools_bench          # both
//! cargo run --release -p erk-devtools --example devtools_bench -- B23   # one
//! ```
//!
//! The page and DevTools are windowless and painted on the CPU, as in
//! `erk`'s bench (B1–B20): no window is opened and no input of the system
//! is used. A turn paints DevTools' frame after the page's, so a turn's
//! time holds both. Each scenario checks that what it timed happened.
//!
//! An example, not DevTools' code: it reads the clock, which DevTools
//! never does.

use std::time::{Duration, Instant};

use erk::{App, Config, Input, Modifiers, Node, PointerButton, PointerInput, PointerKind, Status};
use erk_devtools::{DevTools, Options};

const WIDTH: u32 = 800;
const HEIGHT: u32 = 600;

/// `examples/erk-10000.html`'s page as B15 makes it: 10 000 cards, 30 000
/// elements.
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

/// How many rows B1's page has: five elements each.
const ROWS: usize = 2000;

/// B1's page: 10 000 elements.
fn rows() -> String {
    let mut html = String::from(
        "<style>body { margin: 0; font-family: 'Noto Sans'; font-size: 12px } \
         .row { display: flex; gap: 4px } .on { color: #dc2626 }</style><body>",
    );
    for i in 0..ROWS {
        html.push_str(&format!(
            "<div class=row><span id=s{i}>satır {i}</span><span>bir</span><span>iki</span><span>üç</span></div>"
        ));
    }
    html
}

/// A page with DevTools bound to it, and the clock its turns get.
struct Page {
    app: App,
    devtools: DevTools,
    now: u64,
}

impl Page {
    fn new(html: &str) -> Self {
        let mut app = App::headless(Config {
            width: WIDTH,
            height: HEIGHT,
            system_fonts: false,
            ..Config::default()
        })
        .expect("a windowless app");
        app.load_html(html);
        let mut options = Options::default();
        options.config.system_fonts = false;
        let devtools = erk_devtools::enable(&mut app, options);
        let mut page = Self {
            app,
            devtools,
            now: 0,
        };
        page.tick();
        page
    }

    fn tick(&mut self) {
        self.now += 16_666_667;
        self.app.tick(self.now);
    }

    fn open(&mut self) {
        self.devtools.open(&mut self.app).expect("DevTools opens");
    }

    /// DevTools' own app.
    fn tool(&self) -> &App {
        let attachment = self.devtools.attachment().expect("DevTools is open");
        self.app.attached(attachment).expect("attached")
    }

    fn tool_input(&mut self, input: Input) -> Result<(), Status> {
        let attachment = self.devtools.attachment().expect("DevTools is open");
        self.app.input_attached(attachment, input)
    }

    /// The middle of DevTools' element `selector`.
    fn tool_middle(&self, selector: &str) -> (f32, f32) {
        let tool = self.tool();
        let node = tool
            .query(None, selector)
            .expect("a valid selector")
            .unwrap_or_else(|| panic!("no {selector} in DevTools"));
        middle(tool, node)
    }

    /// Where the thumb of the tree's scroll bar is: the tree's lines may
    /// read the same after a notch, its thumb is not where it was.
    fn thumb(&self) -> f32 {
        let tool = self.tool();
        let thumb = tool
            .query(None, ".thumb")
            .expect("a valid selector")
            .expect("the tree's thumb");
        tool.node_box(thumb).expect("a tree that scrolls").y
    }
}

fn middle(app: &App, node: Node) -> (f32, f32) {
    let found = app.node_box(node).expect("on screen");
    (found.x + found.width / 2.0, found.y + found.height / 2.0)
}

fn wheel(dy: f32, (x, y): (f32, f32)) -> Input {
    Input::Wheel { dx: 0.0, dy, x, y }
}

/// The wheel's notch of a run, B15's: down, and back up now and then.
fn notch(run: usize) -> f32 {
    if run % 10 == 9 { -300.0 } else { 100.0 }
}

fn ms(duration: Duration) -> f64 {
    duration.as_secs_f64() * 1000.0
}

fn percentile(sorted: &[Duration], p: f64) -> f64 {
    let at = ((sorted.len() as f64 - 1.0) * p).round() as usize;
    ms(sorted[at.min(sorted.len() - 1)])
}

/// Print a scenario's row; its 95th percentile.
fn report(name: &str, what: &str, mut times: Vec<Duration>) -> f64 {
    times.sort();
    let p95 = percentile(&times, 0.95);
    println!(
        "| {name} | {what} | {} | {:.2} ms | {p95:.2} ms | {:.2} ms |",
        times.len(),
        percentile(&times, 0.5),
        ms(*times.last().expect("runs")),
    );
    p95
}

/// B15's scrolling with DevTools closed and open on each panel that can
/// cost the page something, in turns of ten frames so that they share the
/// machine's load.
fn b22() {
    const ROUNDS: usize = 15;
    const FRAMES: usize = 10;
    let html = cards();
    let cases = [None, Some("Elements"), Some("Performance")];
    let mut pages: Vec<Page> = cases
        .iter()
        .map(|panel| {
            let mut page = Page::new(&html);
            if let Some(title) = panel {
                page.open();
                page.tick();
                assert!(page.devtools.show_panel(&mut page.app, title), "{title}");
                page.tick();
            }
            page
        })
        .collect();
    let mut times = vec![Vec::with_capacity(ROUNDS * FRAMES); cases.len()];
    let middle = (WIDTH as f32 / 2.0, HEIGHT as f32 / 2.0);
    for round in 0..=ROUNDS {
        for step in 0..cases.len() {
            // Another case first each round.
            let case = (round + step) % cases.len();
            let page = &mut pages[case];
            let before = page
                .app
                .frame()
                .map(|frame| frame.to_png().expect("pixels"));
            for run in 0..FRAMES {
                page.app.input(wheel(notch(run), middle));
                let start = Instant::now();
                page.tick();
                // The first round warms up.
                if round > 0 {
                    times[case].push(start.elapsed());
                }
            }
            let after = page
                .app
                .frame()
                .map(|frame| frame.to_png().expect("pixels"));
            assert!(before != after, "the page did not scroll");
        }
    }
    let mut p95 = Vec::new();
    for (panel, times) in cases.iter().zip(times) {
        let what = match panel {
            None => "erk-10000.html scrolls, DevTools closed".to_owned(),
            Some(title) => format!("the same, DevTools open on {title}"),
        };
        p95.push(report("B22", &what, times));
    }
    println!(
        "B22: at p95 a frame costs {:+.2} ms with Elements open, {:+.2} ms with Performance",
        p95[1] - p95[0],
        p95[2] - p95[0],
    );
}

/// DevTools on B1's page: opening it, going to a node picked on the page,
/// and scrolling the tree.
fn b23() {
    let html = rows();

    let mut page = Page::new(&html);
    let mut times = Vec::new();
    for run in 0..33 {
        let start = Instant::now();
        page.open();
        page.tick();
        let took = start.elapsed();
        page.thumb();
        page.devtools.close(&mut page.app);
        page.tick();
        if run >= 3 {
            times.push(took);
        }
    }
    report("B23", "Elements opens on 10 000 elements", times);

    page.open();
    page.tick();
    let texts: Vec<Node> = (0..ROWS)
        .step_by(5)
        .map(|i| {
            let found = page.app.query(None, &format!("#s{i}"));
            found.expect("a valid selector").expect("the row's text")
        })
        .collect();
    let mut times = Vec::new();
    for run in 0..63 {
        // Another part of the page, and a text that is all on screen: its
        // row is closed in the tree and far from the last.
        let down = if run % 8 == 7 { -14_000.0 } else { 2_000.0 };
        page.app.input(wheel(down, (400.0, 300.0)));
        page.tick();
        let target = texts
            .iter()
            .copied()
            .find(|node| {
                page.app
                    .node_box(*node)
                    .is_ok_and(|found| found.y >= 0.0 && found.y + found.height < HEIGHT as f32)
            })
            .expect("a text on screen");
        let (x, y) = page.tool_middle("#pick");
        for kind in [PointerKind::Down, PointerKind::Up] {
            page.tool_input(Input::Pointer(PointerInput {
                kind,
                x,
                y,
                button: PointerButton::Primary,
                modifiers: Modifiers::default(),
            }))
            .expect("DevTools takes the click");
        }
        page.tick();
        let (x, y) = middle(&page.app, target);
        let start = Instant::now();
        page.app.click(x, y);
        page.tick();
        let took = start.elapsed();
        assert_eq!(page.devtools.selected(), Some(target), "picked");
        let tool = page.tool();
        let row = tool
            .query(None, ".row.selected")
            .expect("a valid selector")
            .expect("the tree shows the picked node");
        assert!(tool.text(row).expect("text").contains("satır"));
        if run >= 3 {
            times.push(took);
        }
    }
    report("B23", "the tree goes to a node picked on the page", times);

    let tree = page.tool_middle(".tree");
    let mut times = Vec::new();
    for run in 0..123 {
        let before = page.thumb();
        let start = Instant::now();
        page.tool_input(wheel(notch(run), tree))
            .expect("DevTools takes the wheel");
        page.tick();
        let took = start.elapsed();
        assert_ne!(page.thumb(), before, "the tree scrolled");
        if run >= 3 {
            times.push(took);
        }
    }
    report("B23", "the tree scrolls with the wheel", times);
}

fn main() {
    let wanted: Vec<String> = std::env::args().skip(1).collect();
    println!("{WIDTH}x{HEIGHT} page, DevTools at its default size, CPU raster");
    println!("| | Scenario | runs | median | p95 | max |");
    println!("|---|---|---|---|---|---|");
    for (name, run) in [("B22", b22 as fn()), ("B23", b23)] {
        if wanted.is_empty() || wanted.iter().any(|w| w == name) {
            run();
        }
    }
}
