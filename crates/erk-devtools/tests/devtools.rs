//! DevTools as a host (M7.2, M7 plan decisions 1, 6 and 7): its key opens
//! and closes it before the page gets the key, its app is attached to the
//! page's and of the same kind, and closing takes back what it left on the
//! page.

mod common;

use std::cell::RefCell;
use std::rc::Rc;

use common::{Fixture, key_input, node, options, page};
use erk::{App, Capacities, Config, EventKind, Key, KeyState};
use erk_devtools::Options;

/// The keys the page's body heard.
fn keys_heard(app: &mut App) -> Rc<RefCell<Vec<Key>>> {
    let heard: Rc<RefCell<Vec<Key>>> = Rc::default();
    let body = node(app, "body");
    let seen = heard.clone();
    for kind in [EventKind::KeyDown, EventKind::KeyUp] {
        let seen = seen.clone();
        app.on(body, kind, move |_, event| {
            seen.borrow_mut().extend(event.key.clone())
        })
        .unwrap();
    }
    heard
}

#[test]
fn the_key_opens_and_closes_devtools_and_never_reaches_the_page() {
    let mut fixture = Fixture::new("<p>Hello</p>");
    let heard = keys_heard(&mut fixture.app);
    assert!(!fixture.devtools.is_open(&fixture.app));
    assert!(fixture.app.records().is_none(), "nothing until it opens");

    fixture.press(Key::Function(12));
    assert!(fixture.devtools.is_open(&fixture.app));
    fixture.tick();
    assert!(
        fixture.tool().frame().is_some(),
        "the owner's turn paints it"
    );

    fixture.press(Key::Function(12));
    assert!(!fixture.devtools.is_open(&fixture.app));
    assert!(fixture.devtools.attachment().is_none());
    assert!(
        heard.borrow().is_empty(),
        "the page heard {:?}",
        heard.borrow()
    );

    // Another key is the page's.
    fixture.press(Key::Function(5));
    assert_eq!(*heard.borrow(), [Key::Function(5), Key::Function(5)]);
}

#[test]
fn the_key_in_devtools_own_window_closes_it() {
    let mut fixture = Fixture::open("<p>Hello</p>");
    let attachment = fixture.attachment();
    for state in [KeyState::Down, KeyState::Up] {
        fixture.tool_input(key_input(Key::Function(12), state));
    }
    fixture.tick();
    assert!(!fixture.devtools.is_open(&fixture.app));
    assert!(
        fixture.app.attached(attachment).is_none(),
        "its app is gone"
    );
    // And F12 on the page opens it again.
    fixture.press(Key::Function(12));
    assert!(fixture.devtools.is_open(&fixture.app));
}

#[test]
fn without_a_key_the_host_opens_it_and_f12_is_the_pages() {
    let mut app = page("<p>Hello</p>");
    let heard = keys_heard(&mut app);
    let mut fixture = Fixture::with(
        app,
        Options {
            key: None,
            ..options()
        },
    );
    fixture.press(Key::Function(12));
    assert!(!fixture.devtools.is_open(&fixture.app));
    assert_eq!(*heard.borrow(), [Key::Function(12), Key::Function(12)]);

    fixture.devtools.toggle(&mut fixture.app).unwrap();
    assert!(fixture.devtools.is_open(&fixture.app));
    fixture.devtools.toggle(&mut fixture.app).unwrap();
    assert!(!fixture.devtools.is_open(&fixture.app));
}

#[test]
fn devtools_is_an_app_of_its_pages_kind() {
    let fixture = Fixture::open("<p>Hello</p>");
    assert!(!fixture.tool().has_window());

    // A window's DevTools is a window, opened by the page's loop.
    let mut windowed = App::new(Config {
        system_fonts: false,
        gpu: false,
        ..Config::default()
    })
    .unwrap();
    windowed.load_html("<p>Hello</p>");
    let devtools = erk_devtools::enable(&mut windowed, options());
    devtools.open(&mut windowed).unwrap();
    let attachment = devtools.attachment().unwrap();
    assert!(windowed.attached(attachment).unwrap().has_window());
}

#[test]
fn a_config_devtools_cannot_have_is_an_error_and_leaves_the_page_alone() {
    let mut app = page("<p>Hello</p>");
    let mut bad = options();
    bad.config.width = 0;
    let devtools = erk_devtools::enable(&mut app, bad);
    assert!(devtools.open(&mut app).is_err());
    assert!(!devtools.is_open(&app));
    assert!(app.records().is_none(), "observing a page it never showed");
}

#[test]
fn devtools_observes_the_page_while_open_unless_the_host_does() {
    let mut fixture = Fixture::open("<p>Hello</p>");
    assert!(fixture.app.records().is_some());
    fixture.press(Key::Function(12));
    assert!(fixture.app.records().is_none(), "the observation stopped");

    let mut app = page("<p>Hello</p>");
    app.observe(Capacities::default());
    app.log(erk::LogLevel::Info, "the host's own record");
    let mut fixture = Fixture::with(app, options());
    fixture.press(Key::Function(12));
    fixture.tick();
    fixture.press(Key::Function(12));
    let records = fixture.app.records().expect("still the host's");
    assert_eq!(records.log.len(), 1, "the host's rings were kept");
}

#[test]
fn closing_takes_back_the_highlight_and_the_pick_mode() {
    let mut fixture = Fixture::open(common::DEMO);
    let mut reference = page(common::DEMO);
    reference.tick(1);

    // A selection's highlight alone: cancelling the pick mode takes its
    // highlight too, so the two are closed apart.
    fixture.click_tool(fixture.row("<body>"));
    assert!(fixture.devtools.selected().is_some());
    fixture.press(Key::Function(12));
    fixture.tick();
    assert!(!fixture.devtools.is_open(&fixture.app));
    assert!(
        Fixture::png(&fixture.app) == Fixture::png(&reference),
        "the selection's highlight stayed"
    );

    fixture.press(Key::Function(12));
    fixture.tick();
    let pick = fixture.pick_button();
    fixture.click_tool(pick);
    assert!(fixture.app.picking());
    fixture.press(Key::Function(12));
    fixture.tick();
    assert!(!fixture.app.picking(), "the pick mode stayed on");
    assert!(
        Fixture::png(&fixture.app) == Fixture::png(&reference),
        "the highlight stayed"
    );

    // A node picked: the pick mode ends with it highlighted, and closing
    // takes that highlight back too.
    fixture.press(Key::Function(12));
    fixture.tick();
    let pick = fixture.pick_button();
    fixture.click_tool(pick);
    let count = common::node(&fixture.app, "#count");
    fixture.click_page(count);
    assert!(!fixture.app.picking());
    assert!(Fixture::png(&fixture.app) != Fixture::png(&reference));
    fixture.press(Key::Function(12));
    fixture.tick();
    assert!(
        Fixture::png(&fixture.app) == Fixture::png(&reference),
        "the picked node's highlight stayed"
    );
}

#[test]
fn the_pick_button_pressed_again_ends_the_pick_mode() {
    let mut fixture = Fixture::open(common::DEMO);
    let mut reference = page(common::DEMO);
    reference.tick(1);
    let pick = fixture.pick_button();
    fixture.click_tool(pick);
    assert!(fixture.app.picking());
    fixture.click_tool(pick);
    assert!(!fixture.app.picking(), "the pick mode went on");
    assert!(!fixture.tool().has_class(pick, "on").unwrap());
    assert!(Fixture::png(&fixture.app) == Fixture::png(&reference));
}

#[test]
fn a_devtools_closed_by_its_window_takes_back_what_it_left_at_the_next_turn() {
    let mut fixture = Fixture::open(common::DEMO);
    let mut reference = page(common::DEMO);
    reference.tick(1);
    fixture.click_tool(fixture.row("<body>"));
    let pick = fixture.pick_button();
    fixture.click_tool(pick);

    // What the user's closing its window does: the attachment ends.
    let attachment = fixture.attachment();
    drop(fixture.app.detach(attachment));
    fixture.tick();
    assert!(!fixture.devtools.is_open(&fixture.app));
    assert!(!fixture.app.picking());
    assert!(fixture.app.records().is_none());
    assert!(
        Fixture::png(&fixture.app) == Fixture::png(&reference),
        "the highlight stayed"
    );
}

#[test]
fn devtools_frame_has_the_pick_button_and_a_tab_for_each_panel() {
    let fixture = Fixture::open("<p>Hello</p>");
    let tool = fixture.tool();
    let tabs = tool.query_all(None, ".tab").unwrap();
    let titles: Vec<String> = tabs.iter().map(|tab| tool.text(*tab).unwrap()).collect();
    assert_eq!(
        titles,
        [
            "Elements",
            "Styles",
            "Computed",
            "Layout",
            "Events",
            "Performance",
            "Console",
            "Resources",
            "Accessibility"
        ]
    );
    assert!(tool.has_class(tabs[0], "active").unwrap());
    assert!(tool.node_box(fixture.pick_button()).is_ok());
}

/// Every tab is within DevTools' default window: with the Monitors'
/// tabs beside Elements' there are nine, and one past the edge cannot
/// be clicked. A window narrower than that cuts the last ones, as
/// Chrome's does before its overflow menu.
#[test]
fn every_tab_fits_in_the_default_window() {
    let width = Options::default().config.width;
    let mut options = options();
    options.config.width = width;
    let mut fixture = Fixture::with(page("<p>Hello</p>"), options);
    fixture.press(Key::Function(12));
    fixture.tick();
    let tool = fixture.tool();
    let tabs = tool.query_all(None, ".tab").unwrap();
    let last = tool.node_box(*tabs.last().unwrap()).unwrap();
    assert!(
        last.x + last.width <= width as f32,
        "the last tab ends at {} in a {width} px window",
        last.x + last.width
    );
}

/// A turn in which nothing changed paints nothing in DevTools' window,
/// whichever panel is on screen: an open DevTools does no work on its
/// own, and adds none to the page's frames (B22).
#[test]
fn a_turn_without_a_change_paints_nothing_in_devtools() {
    let mut fixture = Fixture::open("<p id=a>Hello</p>");
    fixture.select("#a");
    let painted = |fixture: &Fixture| fixture.tool().last_frame_timings().unwrap().frame;
    let tabs = fixture.tool().query_all(None, ".tab").unwrap();
    for tab in tabs {
        let title = fixture.tool().text(tab).unwrap();
        fixture.click_tool(tab);
        // What a panel reads off its first frame shows in the next.
        fixture.tick();
        fixture.tick();
        let before = painted(&fixture);
        for _ in 0..3 {
            fixture.tick();
        }
        assert_eq!(painted(&fixture), before, "{title}");
    }
}

/// A tab's click shows its panel and only it (M7.3).
#[test]
fn a_tab_clicked_shows_its_panel() {
    let mut fixture = Fixture::open("<p>Hello</p>");
    let tree = fixture.tool().query(None, ".tree").unwrap().unwrap();
    for (title, list) in [
        ("Styles", ".rules"),
        ("Computed", ".computed"),
        ("Layout", ".layout"),
    ] {
        let tab = fixture.tab(title);
        fixture.click_tool(tab);
        let tool = fixture.tool();
        assert!(tool.has_class(tab, "active").unwrap(), "{title}");
        let shown = tool.query(None, list).unwrap().unwrap();
        assert!(tool.node_box(shown).is_ok(), "{title} shows");
        assert!(tool.node_box(tree).is_err(), "Elements hides for {title}");
    }
    let tab = fixture.tab("Elements");
    fixture.click_tool(tab);
    assert!(fixture.tool().node_box(tree).is_ok());
}
