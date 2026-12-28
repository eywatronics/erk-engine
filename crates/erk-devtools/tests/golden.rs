//! Golden images of Elements over `examples/m2-demo.html` (M7.2): Erk's
//! own output, compared byte for byte on every platform like the engine's
//! goldens. `ERK_BLESS=1` writes them; a mismatch leaves the frame under
//! `target/golden-diff/`.

mod common;

use std::path::PathBuf;

use common::{DEMO, Fixture, node};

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
