//! Golden images of DevTools' panels, over `examples/m2-demo.html` where
//! the page matters (M7.2, M7.4): Erk's own output, compared byte for byte
//! on every platform like the engine's goldens. `ERK_BLESS=1` writes them;
//! a mismatch leaves the frame under `target/golden-diff/`.

mod common;

use std::cell::RefCell;
use std::path::PathBuf;
use std::rc::Rc;

use common::{DEMO, Fixture, node, options, page};
use erk::{Key, LogLevel, Responder};

fn check_golden(png: &[u8], name: &str) {
    let golden = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join(format!("tests/golden/{name}.png"));
    if std::env::var("ERK_BLESS").is_ok_and(|value| value == "1") {
        std::fs::create_dir_all(golden.parent().unwrap()).unwrap();
        std::fs::write(&golden, png).unwrap();
        return;
    }
    let expected = std::fs::read(&golden).unwrap_or_else(|_| {
        panic!(
            "no golden image at {}; run with ERK_BLESS=1",
            golden.display()
        )
    });
    if expected != png {
        let actual = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
            .join(format!("../../target/golden-diff/{name}.actual.png"));
        std::fs::create_dir_all(actual.parent().unwrap()).unwrap();
        std::fs::write(&actual, png).unwrap();
        panic!(
            "{name} differs from its golden image; this frame is at {}",
            actual.display()
        );
    }
}

/// DevTools as it opens on the demo: the toolbar, the Elements tab, the
/// tree with `html` and `body` open.
#[test]
fn elements_as_it_opens() {
    let fixture = Fixture::open(DEMO);
    check_golden(&Fixture::png(fixture.tool()), "elements-open");
}

/// A node picked on the page: the tree opened down to it, its row
/// selected in the middle of the view; and the page with its highlight.
#[test]
fn elements_with_a_picked_node() {
    let mut fixture = Fixture::open(DEMO);
    let pick = fixture.pick_button();
    fixture.click_tool(pick);
    let count = node(&fixture.app, "#count");
    fixture.click_page(count);
    check_golden(&Fixture::png(fixture.tool()), "elements-picked");
    check_golden(&Fixture::png(&fixture.app), "elements-picked-page");
}

/// Durations are measured, not given: the same text and bars stand in
/// their place, so that a panel that shows them paints the same on every
/// run. The next turn leaves them: the page changed nothing, and the
/// panels paint a row again only when what it shows changes.
fn freeze_durations(fixture: &mut Fixture) {
    let attachment = fixture.attachment();
    let tool = fixture.app.attached_mut(attachment).unwrap();
    for span in tool.query_all(None, ".entry .ms").unwrap() {
        if tool.text(span).unwrap().ends_with(" ms") {
            tool.set_text(span, "1.00 ms").unwrap();
        }
    }
    for (at, bar) in tool
        .query_all(None, ".bar")
        .unwrap()
        .into_iter()
        .enumerate()
    {
        let height = 12 + (at * 17) % 50;
        tool.set_style_property(bar, "height", &format!("{height}px"))
            .unwrap();
        tool.set_style_property(
            bar,
            "background-image",
            "linear-gradient(to top, #9a7fe0 0% 20%, #6b4fc8 20% 45%, #61b764 45% 70%, #5b9bd5 70% 100%)",
        )
        .unwrap();
    }
    if let Some(budget) = tool.query(None, ".budget").unwrap() {
        tool.set_style_property(budget, "top", "30px").unwrap();
    }
    fixture.tick();
}

/// Events after clicks on the demo's counter: each event with its turn's
/// time, kind and target.
#[test]
fn events_after_clicks() {
    let mut fixture = Fixture::open(DEMO);
    fixture.show("Events");
    for id in ["#increment", "#increment", "#decrement"] {
        let button = node(&fixture.app, id);
        fixture.click_page(button);
    }
    check_golden(&Fixture::png(fixture.tool()), "events");
}

/// Performance after the counter's text changed with it selected: the
/// bars, the frame's stages, why the counter changed and every change.
#[test]
fn performance_with_a_frames_causes() {
    let mut fixture = Fixture::open(DEMO);
    let count = node(&fixture.app, "#count");
    fixture.pick(count);
    fixture.show("Performance");
    let text = fixture.app.child_at(count, 0).unwrap().unwrap();
    fixture.app.set_text(text, "1").unwrap();
    fixture.tick();
    freeze_durations(&mut fixture);
    check_golden(&Fixture::png(fixture.tool()), "performance");
}

/// Console with a line of each level the default filter shows; the
/// verbose one hidden.
#[test]
fn console_by_level() {
    let mut fixture = Fixture::open(DEMO);
    fixture.show("Console");
    fixture
        .app
        .log(LogLevel::Info, "Loaded examples/m2-demo.html");
    fixture
        .app
        .log(LogLevel::Warning, "The image logo.png could not be decoded");
    fixture.app.log(LogLevel::Debug, "hidden: verbose is off");
    fixture
        .app
        .log(LogLevel::Error, "The counter went below zero");
    fixture.tick();
    check_golden(&Fixture::png(fixture.tool()), "console");
}

/// Resources: one loaded, one missing, one pending.
#[test]
fn resources_by_status() {
    // Held unanswered: a dropped responder would be a missing resource.
    let held: Rc<RefCell<Vec<Responder>>> = Rc::default();
    let keep = held.clone();
    let mut app = page(DEMO);
    app.set_resource_provider(move |_, request, responder| match request.url.as_str() {
        "logo.png" => responder.respond("image/png", vec![0; 1200]),
        "missing.png" => responder.missing(),
        _ => keep.borrow_mut().push(responder),
    });
    let mut fixture = Fixture::with(app, options());
    fixture.press(Key::Function(12));
    fixture.tick();
    fixture.show("Resources");
    fixture.app.load_html(
        r#"<!DOCTYPE html><body><img src="logo.png"><img src="missing.png"><img src="later.png"></body>"#,
    );
    fixture.tick();
    fixture.tick();
    freeze_durations(&mut fixture);
    check_golden(&Fixture::png(fixture.tool()), "resources");
    assert_eq!(held.borrow().len(), 1);
}

/// Accessibility of the demo's "Artır" button: its properties and its
/// place in the tree.
#[test]
fn accessibility_of_a_button() {
    let mut fixture = Fixture::open(DEMO);
    let increment = node(&fixture.app, "#increment");
    fixture.pick(increment);
    fixture.show("Accessibility");
    check_golden(&Fixture::png(fixture.tool()), "accessibility");
}

/// Styles of a button with `:hover` forced from the bar: the page's rules
/// over the user agent's, a beaten declaration struck through, the state
/// lit.
#[test]
fn styles_with_a_forced_state() {
    let mut fixture = Fixture::open(DEMO);
    fixture.select("#decrement");
    fixture.show_panel("Styles");
    let hover = fixture.tool().query_all(None, ".state").unwrap()[1];
    fixture.click_tool(hover);
    check_golden(&Fixture::png(fixture.tool()), "styles-hover");
}

/// Computed of `#count`.
#[test]
fn computed_of_a_node() {
    let mut fixture = Fixture::open(DEMO);
    fixture.select("#count");
    fixture.show_panel("Computed");
    check_golden(&Fixture::png(fixture.tool()), "computed");
}

/// Layout of a button, its border and padding in the box model, and the
/// page with the button's zoned highlight.
#[test]
fn layout_of_a_node() {
    let mut fixture = Fixture::open(DEMO);
    fixture.select("#decrement");
    fixture.show_panel("Layout");
    check_golden(&Fixture::png(fixture.tool()), "layout");
    check_golden(&Fixture::png(&fixture.app), "layout-page");
}
