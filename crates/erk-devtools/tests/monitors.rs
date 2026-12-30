//! Events, Performance, Console, Resources and Accessibility (M7.4): the
//! panels that read the page's records and its accessibility tree, driven
//! through DevTools' own input as its window would give it.

mod common;

use std::cell::RefCell;
use std::rc::Rc;

use common::{Fixture, node, options, page};
use erk::{Capacities, Config, EventKind, LogLevel, Responder};
use erk_devtools::Options;

const PAGE: &str = r#"<!DOCTYPE html><style>body { margin: 0 } p { margin: 0; height: 20px }</style>
<body><div id="list"><p id="a">a</p><p id="b" class="x">b</p></div>
<button id="go">Go</button><button id="stop">Stop</button>
<label><input type="checkbox" id="box"> Box</label>
<input id="field" value="hello"><h2 id="title">Title</h2>
<div hidden id="unseen">unseen</div></body>"#;

/// The page with DevTools open on panel `title`.
fn open_on(html: &str, title: &str) -> Fixture {
    let mut fixture = Fixture::open(html);
    fixture.show(title);
    fixture
}

/// DevTools' tab titled `title`.
fn tab_of(fixture: &Fixture, title: &str) -> erk::Node {
    let tool = fixture.tool();
    tool.query_all(None, ".tab")
        .unwrap()
        .into_iter()
        .find(|tab| tool.text(*tab).unwrap() == title)
        .unwrap()
}

#[test]
fn each_panel_has_a_tab_and_shows_alone() {
    let mut fixture = Fixture::open(PAGE);
    for title in [
        "Events",
        "Performance",
        "Console",
        "Resources",
        "Accessibility",
    ] {
        fixture.show(title);
        assert_eq!(fixture.class(tab_of(&fixture, title)), "tab active");
        let panels = fixture.tool().query_all(None, ".panel.active").unwrap();
        assert_eq!(panels.len(), 1, "{title}");
    }
    assert!(!fixture.devtools.show_panel(&mut fixture.app, "Network"));
    fixture.press(erk::Key::Function(12));
    assert!(
        !fixture.devtools.show_panel(&mut fixture.app, "Console"),
        "closed"
    );
}

/// The accessibility tree of a large page takes far longer to read than a
/// frame of its scrolling (B22): a panel off screen reads nothing, and
/// catches up when it shows.
#[test]
fn a_panel_off_screen_reads_nothing_until_it_shows() {
    let mut fixture = Fixture::open(PAGE);
    let titles = ["Events", "Performance", "Console", "Accessibility"];
    // The lines each panel holds, whether or not it is the one on screen.
    let lines = |fixture: &Fixture| {
        let tool = fixture.tool();
        let tabs = tool.query_all(None, ".tab").unwrap();
        let panels = tool.query_all(None, ".panel").unwrap();
        titles.map(|title| {
            let at = tabs
                .iter()
                .position(|tab| tool.text(*tab).unwrap() == title)
                .unwrap();
            tool.query_all(Some(panels[at]), ".entry")
                .unwrap()
                .into_iter()
                .filter(|entry| !tool.has_class(*entry, "gone").unwrap())
                .count()
        })
    };
    let go = node(&fixture.app, "#go");
    fixture.click_page(go);
    fixture.app.log(LogLevel::Error, "broken");
    fixture.pick(go);
    fixture.tick();
    assert_eq!(lines(&fixture), [0; 4], "Elements is on screen");
    for (at, title) in titles.into_iter().enumerate() {
        fixture.show(title);
        // A list knows its height, so how many lines it shows, after its
        // first frame.
        fixture.tick();
        assert!(lines(&fixture)[at] > 0, "{title} shows what it missed");
    }
}

#[test]
fn events_lists_what_the_host_heard_with_the_turns_time() {
    let mut fixture = open_on(PAGE, "Events");
    let (go, stop) = (node(&fixture.app, "#go"), node(&fixture.app, "#stop"));
    fixture
        .app
        .on(stop, EventKind::Click, |cx, _| cx.prevent_default())
        .unwrap();
    assert_eq!(fixture.cells(), Vec::<Vec<String>>::new());
    fixture.click_page(go);
    fixture.click_page(stop);
    // Each with the time of the turn that handled it: the fixture's clock
    // moves a millisecond a tick.
    assert_eq!(
        fixture.cells(),
        [
            vec!["0.003 s", "focus", "button#go"],
            vec!["0.003 s", "click", "button#go"],
            vec!["0.004 s", "blur", "button#go"],
            vec!["0.004 s", "focus", "button#stop"],
            vec!["0.004 s", "click", "button#stop", "default prevented"],
        ]
    );
    let prevented = fixture.entries()[4];
    assert_eq!(fixture.class(prevented), "entry prevented");
}

#[test]
fn a_click_on_an_events_target_selects_it_in_elements() {
    let mut fixture = open_on(PAGE, "Events");
    let (a, go) = (node(&fixture.app, "#a"), node(&fixture.app, "#go"));
    fixture.click_page(go);
    fixture.click_page(a);
    let before = Fixture::png(&fixture.app);
    // The paragraph's click: its `div` is closed in the tree.
    let click = fixture.entry("0.004 sclickp#a");
    let target = fixture.run(click, "p#a");
    fixture.click_tool(target);
    assert_eq!(fixture.devtools.selected(), Some(a));
    assert_eq!(fixture.class(tab_of(&fixture, "Elements")), "tab active");
    assert_eq!(
        fixture.selected_line().as_deref(),
        Some(r#"<p id="a">a</p>"#),
        "Elements opens the tree down to it"
    );
    assert!(
        Fixture::png(&fixture.app) != before,
        "it is highlighted on the page"
    );
    // The time and the kind select nothing; the row neither.
    fixture.show("Events");
    let time = fixture.run(fixture.entries()[0], "0.003 s");
    fixture.click_tool(time);
    assert_eq!(fixture.class(tab_of(&fixture, "Events")), "tab active");
    assert_eq!(fixture.devtools.selected(), Some(a));
}

#[test]
fn an_events_removed_target_is_gone_and_selects_nothing() {
    let mut fixture = open_on(PAGE, "Events");
    let (go, a) = (node(&fixture.app, "#go"), node(&fixture.app, "#a"));
    fixture.click_page(go);
    fixture.pick(a);
    fixture.show("Events");
    fixture.app.remove(go).unwrap();
    fixture.tick();
    let click = fixture.entries()[1];
    assert_eq!(fixture.cells()[1], ["0.003 s", "click", "(removed)"]);
    fixture.click_tool(fixture.run(click, "(removed)"));
    assert_eq!(fixture.devtools.selected(), Some(a));
    assert_eq!(fixture.class(tab_of(&fixture, "Events")), "tab active");
}

#[test]
fn a_list_holds_only_its_lines_on_screen_and_follows_its_end() {
    let mut fixture = open_on(PAGE, "Console");
    for at in 0..100 {
        fixture.app.log(LogLevel::Info, &format!("line {at}"));
    }
    fixture.tick();
    // The list learns its height from DevTools' frame, a turn after it
    // first shows. 640 × 420: 420 less the toolbar (27) and the filters
    // (23), 370 px of 18 px lines: 21 on screen, 22 elements.
    fixture.tick();
    let elements = fixture
        .tool()
        .query_all(Some(fixture.active_panel()), ".entry")
        .unwrap();
    assert_eq!(elements.len(), 22);
    let last = |fixture: &Fixture| fixture.cells().last().unwrap()[1].clone();
    assert_eq!(last(&fixture), "line 99", "it follows the end");
    // 100 lines of 18 px less 370 px: 1430 px scrolled, 79 lines and 8 px.
    let holder = fixture
        .tool()
        .query(Some(fixture.active_panel()), ".entries")
        .unwrap()
        .unwrap();
    let top = fixture.tool().style_property(holder, "top").unwrap();
    assert_eq!(top.as_deref(), Some("-8px"));
    assert_eq!(fixture.cells()[0][1], "line 79");

    // The wheel over the filters is not the list's.
    let filters = fixture
        .tool()
        .query(Some(fixture.active_panel()), ".filters")
        .unwrap()
        .unwrap();
    fixture.wheel_over(filters, -180.0);
    assert_eq!(last(&fixture), "line 99");

    let list = fixture
        .tool()
        .query(Some(fixture.active_panel()), ".list")
        .unwrap()
        .unwrap();
    fixture.wheel_over(list, -180.0);
    // Ten lines up: the last on screen, half clipped, is line 90.
    assert_eq!(last(&fixture), "line 90", "{:?}", fixture.cells());
    fixture.app.log(LogLevel::Info, "line 100");
    fixture.tick();
    assert_eq!(last(&fixture), "line 90", "scrolled up, it stays");
    fixture.wheel_over(list, 1000.0);
    assert_eq!(last(&fixture), "line 100");
    fixture.app.log(LogLevel::Info, "line 101");
    fixture.tick();
    assert_eq!(last(&fixture), "line 101", "at the end again, it follows");
    fixture.wheel_over(list, -100_000.0);
    assert_eq!(fixture.cells()[0][1], "line 0");
}

#[test]
fn console_shows_the_hosts_lines_and_erks_warnings_by_level() {
    let mut app = page(PAGE);
    app.set_resource_provider(|_, _, responder| responder.respond("image/png", b"no png".to_vec()));
    let mut fixture = Fixture::with(app, options());
    fixture.press(erk::Key::Function(12));
    fixture.tick();
    fixture.show("Console");
    fixture.app.log(LogLevel::Error, "it broke");
    fixture.app.log(LogLevel::Debug, "below the host's level");
    fixture.app.log(LogLevel::Info, "fyi");
    fixture
        .app
        .load_html(r#"<!DOCTYPE html><body><img src="bad.png"></body>"#);
    fixture.tick();
    fixture.tick();
    let cells = fixture.cells();
    assert_eq!(cells[0], ["error", "it broke"]);
    assert_eq!(cells[1], ["info", "fyi"]);
    assert_eq!(cells[2][0], "warning");
    assert!(cells[2][1].contains("bad.png"), "{cells:?}");
    assert_eq!(cells.len(), 3, "verbose is hidden: {cells:?}");
    let classes: Vec<String> = fixture
        .entries()
        .iter()
        .map(|entry| fixture.class(*entry))
        .collect();
    assert_eq!(classes, ["entry error", "entry info", "entry warning"]);

    let buttons = fixture
        .tool()
        .query_all(Some(fixture.active_panel()), ".filter")
        .unwrap();
    let lit: Vec<String> = buttons.iter().map(|b| fixture.class(*b)).collect();
    assert_eq!(lit, ["filter on", "filter on", "filter on", "filter"]);
    fixture.click_tool(buttons[3]);
    assert_eq!(fixture.class(buttons[3]), "filter on");
    assert_eq!(fixture.cells()[1], ["verbose", "below the host's level"]);
    fixture.click_tool(buttons[0]);
    fixture.click_tool(buttons[1]);
    assert_eq!(fixture.class(buttons[0]), "filter");
    let levels: Vec<String> = fixture.cells().into_iter().map(|c| c[0].clone()).collect();
    assert_eq!(levels, ["verbose", "info"]);
}

#[test]
fn resources_lists_each_request_and_its_answer_by_kind() {
    let held: Rc<RefCell<Vec<Responder>>> = Rc::default();
    let keep = held.clone();
    let mut app = page(PAGE);
    app.set_resource_provider(move |_, request, responder| match request.url.as_str() {
        "missing.png" => responder.missing(),
        "late.png" => keep.borrow_mut().push(responder),
        _ => responder.respond("image/png", vec![0; 1200]),
    });
    let mut fixture = Fixture::with(app, options());
    fixture.press(erk::Key::Function(12));
    fixture.tick();
    fixture.show("Resources");
    fixture.app.load_html(
        r#"<!DOCTYPE html><body><img src="one.png"><img src="missing.png"><img src="late.png"></body>"#,
    );
    fixture.tick();
    fixture.tick();
    let without_time = |fixture: &Fixture| -> Vec<Vec<String>> {
        fixture
            .cells()
            .into_iter()
            .map(|mut cells| {
                let time = cells.pop().unwrap();
                assert!(time == "—" || time.ends_with(" ms"), "{time}");
                cells
            })
            .collect()
    };
    // The host's bytes, whether or not they decode.
    assert_eq!(
        without_time(&fixture),
        [
            vec!["one.png", "image", "loaded", "1.2 kB"],
            vec!["missing.png", "image", "missing", "—"],
            vec!["late.png", "image", "pending", "—"],
        ]
    );
    assert_eq!(fixture.cells()[2][4], "—", "no time while pending");
    let classes: Vec<String> = fixture
        .entries()
        .iter()
        .map(|entry| fixture.class(*entry))
        .collect();
    assert_eq!(classes, ["entry", "entry missing", "entry pending"]);

    // The answer changes the request's row in place.
    held.borrow_mut()
        .pop()
        .unwrap()
        .respond("image/png", vec![0; 10]);
    fixture.tick();
    fixture.tick();
    let rows = without_time(&fixture);
    assert_eq!(rows.len(), 3);
    assert_eq!(rows[2], ["late.png", "image", "loaded", "10 B"]);
    assert!(fixture.cells()[2][4].ends_with(" ms"));
}

#[test]
fn performance_shows_the_chosen_frames_stages_and_causes() {
    let mut fixture = open_on(PAGE, "Performance");
    let b = node(&fixture.app, "#b");
    fixture.app.set_attr(b, "class", "y").unwrap();
    fixture.tick();
    let texts = fixture.texts();
    let frame = fixture.app.last_frame_timings().unwrap().frame;
    assert_eq!(texts[0], format!("Frame {frame} at 0.003 s"));
    let stages: Vec<String> = fixture.cells()[1..6]
        .iter()
        .map(|cells| cells[1].clone())
        .collect();
    assert_eq!(
        stages,
        ["Style", "Layout", "Display list", "Raster", "Total"]
    );
    assert!(
        fixture.cells()[1..6]
            .iter()
            .all(|cells| cells[2].ends_with(" ms"))
    );
    assert!(texts[6].ends_with(" changes"), "{texts:?}");
    assert!(
        texts.contains(&"p#b.yclass changed".to_owned()),
        "{texts:#?}"
    );
    // A bar a frame painted while DevTools watched, the newest chosen.
    let bars = fixture
        .tool()
        .query_all(Some(fixture.active_panel()), ".bar")
        .unwrap();
    let painted = fixture.app.records().unwrap().frames.len();
    assert_eq!(bars.len(), painted);
    let classes: Vec<String> = bars.iter().map(|bar| fixture.class(*bar)).collect();
    assert_eq!(classes.last().unwrap(), "bar selected");
    assert!(
        classes[..classes.len() - 1]
            .iter()
            .all(|class| class == "bar")
    );
}

#[test]
fn performance_explains_why_the_selected_node_laid_out_again() {
    let mut fixture = Fixture::open(PAGE);
    let (a, list) = (node(&fixture.app, "#a"), node(&fixture.app, "#list"));
    let text = fixture.app.child_at(a, 0).unwrap().unwrap();
    // A selected node the frame did not change has no "why".
    let stop = node(&fixture.app, "#stop");
    fixture.pick(stop);
    fixture.show("Performance");
    fixture.app.set_text(text, "first").unwrap();
    fixture.tick();
    let texts = fixture.texts();
    assert!(
        texts.iter().any(|line| line.ends_with(" changes")),
        "{texts:#?}"
    );
    assert!(
        !texts.iter().any(|line| line.starts_with("Why")),
        "{texts:#?}"
    );

    fixture.show("Elements");
    fixture.click_tool(fixture.row(r#"<div id="list">…</div>"#));
    assert_eq!(fixture.devtools.selected(), Some(list));
    fixture.show("Performance");
    fixture.app.set_text(text, "changed").unwrap();
    fixture.tick();
    let texts = fixture.texts();
    let why = texts
        .iter()
        .position(|line| line == "Why div#list changed")
        .unwrap_or_else(|| panic!("{texts:#?}"));
    assert_eq!(
        texts[why + 1..why + 4],
        [
            "div#listlaid out again because ofp#a",
            "p#alaid out again because of\"changed\"",
            "\"changed\"text changed",
        ]
    );
    // A step deeper each, the selected node's lines marked.
    let entries = fixture.entries();
    let indents: Vec<String> = entries[why + 1..why + 4]
        .iter()
        .map(|entry| {
            fixture
                .tool()
                .style_property(*entry, "padding-left")
                .unwrap()
                .unwrap()
        })
        .collect();
    assert_eq!(indents, ["20px", "34px", "48px"]);
    assert_eq!(fixture.class(entries[why + 1]), "entry selected");
    assert_eq!(fixture.class(entries[why + 2]), "entry");

    // A node in the chain selects it, and Performance stays on the frame
    // it explains, though the node's highlight paints another.
    let frame = fixture.texts()[0].clone();
    let child = fixture.run(entries[why + 1], "p#a");
    fixture.click_tool(child);
    assert_eq!(fixture.devtools.selected(), Some(a));
    assert_eq!(fixture.class(tab_of(&fixture, "Performance")), "tab active");
    assert_eq!(fixture.texts()[0], frame);
    assert!(fixture.texts().contains(&"Why p#a changed".to_owned()));
    // The row selects its own node.
    let texts = fixture.texts();
    let at = texts
        .iter()
        .position(|line| line == "\"changed\"text changed")
        .unwrap();
    let row = fixture.entries()[at];
    fixture.click_tool(fixture.run(row, "text changed"));
    assert_eq!(fixture.devtools.selected(), Some(text));
}

#[test]
fn a_bar_chooses_its_frame_and_the_newest_follows_the_newest_again() {
    let mut fixture = open_on(PAGE, "Performance");
    let (a, b) = (node(&fixture.app, "#a"), node(&fixture.app, "#b"));
    fixture.app.set_attr(a, "class", "one").unwrap();
    fixture.tick();
    let first = fixture.app.last_frame_timings().unwrap().frame;
    fixture.app.set_attr(b, "class", "two").unwrap();
    fixture.tick();
    let bars = |fixture: &Fixture| {
        fixture
            .tool()
            .query_all(Some(fixture.active_panel()), ".bar")
            .unwrap()
    };
    let before = bars(&fixture);
    fixture.click_tool(before[before.len() - 2]);
    assert!(fixture.texts()[0].starts_with(&format!("Frame {first} ")));
    assert!(fixture.texts().contains(&"p#a.oneclass changed".to_owned()));
    assert_eq!(fixture.class(before[before.len() - 2]), "bar selected");
    // Another frame comes: the chosen one stays.
    fixture.app.set_attr(a, "class", "three").unwrap();
    fixture.tick();
    assert!(fixture.texts()[0].starts_with(&format!("Frame {first} ")));
    let newest = *bars(&fixture).last().unwrap();
    fixture.click_tool(newest);
    fixture.app.set_attr(b, "class", "four").unwrap();
    fixture.tick();
    let last = fixture.app.last_frame_timings().unwrap().frame;
    assert!(fixture.texts()[0].starts_with(&format!("Frame {last} ")));
}

#[test]
fn a_chosen_frame_the_ring_dropped_gives_way_to_the_newest() {
    let mut app = page(PAGE);
    app.observe(Capacities {
        frames: 3,
        ..Capacities::default()
    });
    let mut fixture = Fixture::with(app, options());
    fixture.press(erk::Key::Function(12));
    fixture.tick();
    fixture.show("Performance");
    let a = node(&fixture.app, "#a");
    for class in ["one", "two", "three"] {
        fixture.app.set_attr(a, "class", class).unwrap();
        fixture.tick();
    }
    let bars = fixture
        .tool()
        .query_all(Some(fixture.active_panel()), ".bar")
        .unwrap();
    assert_eq!(bars.len(), 3, "the host's ring keeps three");
    fixture.click_tool(bars[0]);
    let chosen = fixture.texts()[0].clone();
    for class in ["four", "five", "six"] {
        fixture.app.set_attr(a, "class", class).unwrap();
        fixture.tick();
    }
    let last = fixture.app.last_frame_timings().unwrap().frame;
    assert_ne!(fixture.texts()[0], chosen);
    assert!(fixture.texts()[0].starts_with(&format!("Frame {last} ")));
}

#[test]
fn the_timeline_holds_the_newest_bars_that_fit() {
    let mut fixture = Fixture::with(
        page(PAGE),
        Options {
            config: Config {
                width: 140,
                ..options().config
            },
            ..options()
        },
    );
    fixture.press(erk::Key::Function(12));
    fixture.tick();
    fixture.show("Performance");
    let a = node(&fixture.app, "#a");
    for at in 0..30 {
        fixture.app.set_attr(a, "class", &format!("c{at}")).unwrap();
        fixture.tick();
    }
    let bars = fixture
        .tool()
        .query_all(Some(fixture.active_panel()), ".bar")
        .unwrap();
    // 140 px of 7 px bars.
    assert_eq!(bars.len(), 20);
    let last = fixture.app.last_frame_timings().unwrap().frame;
    fixture.click_tool(bars[0]);
    assert!(
        fixture.texts()[0].starts_with(&format!("Frame {} ", last - 19)),
        "{:?}",
        fixture.texts()[0]
    );
    // Narrower, it fits fewer: DevTools' next frame lays it out, the turn
    // after reads the width, and the one after that fits the bars to it.
    let attachment = fixture.attachment();
    fixture
        .app
        .attached_mut(attachment)
        .unwrap()
        .resize(70, 420)
        .unwrap();
    for _ in 0..3 {
        fixture.tick();
    }
    let bars = fixture
        .tool()
        .query_all(Some(fixture.active_panel()), ".bar")
        .unwrap();
    assert_eq!(bars.len(), 10);
}

#[test]
fn accessibility_shows_the_selected_nodes_properties_and_place() {
    let mut fixture = open_on(PAGE, "Accessibility");
    assert_eq!(fixture.texts(), ["Select a node in Elements"]);
    let go = node(&fixture.app, "#go");
    fixture.pick(go);
    let texts = fixture.texts();
    let tree = texts
        .iter()
        .position(|line| line == "Accessibility Tree")
        .unwrap();
    assert_eq!(texts[0], "Computed Properties");
    assert_eq!(
        fixture.cells()[1..tree],
        [
            vec!["Name", "Go"],
            vec!["Role", "button"],
            vec!["Disabled", "false"],
            vec!["Focusable", "true"],
            vec!["Focused", "false"],
        ]
    );
    // The nodes above it (the document, `html`, `body`), it, and what it
    // holds: a button's text is its name, not a child.
    assert_eq!(
        texts[tree + 1..],
        ["RootWebArea", "generic", "generic", "button \"Go\""]
    );
    let classes: Vec<String> = fixture.entries()[tree + 1..]
        .iter()
        .map(|entry| fixture.class(*entry))
        .collect();
    assert_eq!(classes, ["entry", "entry", "entry", "entry selected"]);

    // A node of the tree selects it; the document holds `html`.
    let root = fixture.entries()[tree + 1];
    fixture.click_tool(root);
    assert_eq!(fixture.devtools.selected(), Some(fixture.app.root()));
    assert_eq!(fixture.cells()[2], ["Role", "RootWebArea"]);
    let texts = fixture.texts();
    assert_eq!(texts[texts.len() - 2..], ["RootWebArea", "generic"]);
}

#[test]
fn accessibility_follows_the_page_and_says_what_the_tree_leaves_out() {
    let mut fixture = open_on(PAGE, "Accessibility");
    let checkbox = node(&fixture.app, "#box");
    fixture.pick(checkbox);
    let checked = |fixture: &Fixture| {
        fixture
            .cells()
            .into_iter()
            .find(|cells| cells[0] == "Checked")
            .map(|cells| cells[1].clone())
    };
    assert_eq!(checked(&fixture).as_deref(), Some("false"));
    fixture.app.set_checked(checkbox, true).unwrap();
    fixture.tick();
    assert_eq!(checked(&fixture).as_deref(), Some("true"));

    let property = |fixture: &Fixture, name: &str| {
        fixture
            .cells()
            .into_iter()
            .find(|cells| cells[0] == name)
            .map(|cells| cells[1].clone())
    };
    let field = node(&fixture.app, "#field");
    fixture.pick(field);
    assert_eq!(property(&fixture, "Value").as_deref(), Some("hello"));
    assert_eq!(property(&fixture, "Role").as_deref(), Some("textbox"));
    let title = node(&fixture.app, "#title");
    fixture.pick(title);
    assert_eq!(property(&fixture, "Level").as_deref(), Some("2"));
    assert_eq!(property(&fixture, "Name").as_deref(), Some("Title"));

    let unseen = node(&fixture.app, "#unseen");
    fixture.show("Elements");
    fixture.click_tool(fixture.row(r#"<div hidden="" id="unseen">unseen</div>"#));
    assert_eq!(fixture.devtools.selected(), Some(unseen));
    fixture.show("Accessibility");
    assert_eq!(
        fixture.texts()[0],
        "div#unseen is not in the accessibility tree; the nearest node above it is:"
    );
    assert!(fixture.texts().contains(&"Computed Properties".to_owned()));
}
