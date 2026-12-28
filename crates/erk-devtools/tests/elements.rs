//! Elements (M7.2): the page's tree with its attributes, opening and
//! closing, selection both ways (a row highlights its node on the page, a
//! node picked on the page opens the tree to its row and scrolls there),
//! a virtual tree, and a page that changes under it: a removed node is a
//! state, not an error.

mod common;

use common::{DEMO, Fixture, node, page, wheel};

const SMALL: &str = r#"<!DOCTYPE html><html lang="en"><head><title>T</title></head>
<body class="b"><!-- note --><div id="outer" class="box" data-x="1">
  <p id="one">One</p>
  <p id="long">A text longer than a line keeps to its own row: it goes on and on, well past the eighty characters.</p>
  <br>
  <span></span>
</div></body></html>"#;

#[test]
fn the_tree_starts_with_html_and_body_open() {
    let fixture = Fixture::open(SMALL);
    assert_eq!(
        fixture.lines(),
        [
            "<!DOCTYPE html>",
            r#"<html lang="en">"#,
            "<head>…</head>",
            r#"<body class="b">"#,
            "<!-- note -->",
            r#"<div id="outer" class="box" data-x="1">…</div>"#,
            "</body>",
            "</html>",
        ]
    );
}

#[test]
fn a_toggle_opens_and_closes_an_element_and_the_rest_of_the_row_does_not() {
    let mut fixture = Fixture::open(SMALL);
    let closed = r#"<div id="outer" class="box" data-x="1">…</div>"#;
    let open = r#"<div id="outer" class="box" data-x="1">"#;
    fixture.click_tool(fixture.toggle(closed));
    let lines = fixture.lines();
    let at = lines.iter().position(|line| line == open).expect("opened");
    assert_eq!(
        lines[at + 1..at + 7],
        [
            r#"<p id="one">One</p>"#,
            r#"<p id="long">…</p>"#,
            "<br>",
            "<span></span>",
            "</div>",
            "</body>",
        ]
    );

    // The rest of a row selects it and leaves it as it is.
    fixture.click_tool(fixture.row(open));
    assert!(fixture.lines().contains(&open.to_owned()));
    assert_eq!(fixture.selected_line().as_deref(), Some(open));

    fixture.click_tool(fixture.toggle(r#"<p id="long">…</p>"#));
    assert!(fixture.lines().contains(
        &"A text longer than a line keeps to its own row: it goes on and on, well past the eighty characters."
            .to_owned()
    ));

    fixture.click_tool(fixture.toggle(open));
    assert!(fixture.lines().contains(&closed.to_owned()));
    assert!(!fixture.lines().contains(&"</div>".to_owned()));
}

#[test]
fn a_row_selects_its_node_and_highlights_it_on_the_page() {
    let mut fixture = Fixture::open(DEMO);
    let sayfa = node(&fixture.app, ".sayfa");
    let mut reference = page(DEMO);
    let sayfa_ref = node(&reference, ".sayfa");
    reference.highlight(Some(sayfa_ref)).unwrap();
    reference.tick(1);

    fixture.click_tool(fixture.row(r#"<div class="sayfa">…</div>"#));
    assert_eq!(fixture.devtools.selected(), Some(sayfa));
    assert_eq!(
        fixture.selected_line().as_deref(),
        Some(r#"<div class="sayfa">…</div>"#)
    );
    assert!(
        Fixture::png(&fixture.app) == Fixture::png(&reference),
        "the page does not show the node highlighted"
    );
}

#[test]
fn a_node_picked_on_the_page_is_selected_and_its_row_revealed() {
    let mut fixture = Fixture::open(DEMO);
    let count = node(&fixture.app, "#count");
    let pick = fixture.pick_button();
    fixture.click_tool(pick);
    assert!(fixture.app.picking());
    assert!(
        fixture.tool().has_class(pick, "on").unwrap(),
        "the button is lit"
    );

    fixture.click_page(count);
    assert!(!fixture.app.picking());
    assert!(!fixture.tool().has_class(pick, "on").unwrap());
    assert_eq!(fixture.devtools.selected(), Some(count));
    assert_eq!(
        fixture.selected_line().as_deref(),
        Some(r#"<div id="count">0</div>"#),
        "the row is not on screen"
    );
    // Its ancestors opened down to it.
    let lines = fixture.lines();
    for open in [
        r#"<div class="sayfa">"#,
        r#"<div class="izgara">"#,
        r#"<div class="sayac">"#,
    ] {
        assert!(lines.contains(&open.to_owned()), "{open} is not open");
    }
}

#[test]
fn the_tree_holds_only_the_rows_on_screen_and_the_wheel_scrolls_it() {
    let paragraphs: String = (0..10_000).map(|n| format!("<p id=p{n}>{n}</p>")).collect();
    let mut fixture = Fixture::open(&format!("<body>{paragraphs}</body>"));
    let tool = fixture.tool();
    let slots = tool.query_all(None, ".row").unwrap().len();
    // 420 px less the toolbar's 27 is 21.8 rows of 18 px: 22, and one
    // more for a row cut at both ends.
    assert_eq!(slots, 22 + 1, "a row element per line on screen");
    assert_eq!(fixture.lines()[3], r#"<p id="p0">0</p>"#);

    // The wheel over the tree scrolls it by its pixels: half a row moves
    // the rows up by half a row.
    let tree = fixture.tool().query(None, ".tree").unwrap().unwrap();
    let area = fixture.tool().node_box(tree).unwrap();
    let (x, y) = (area.x + 50.0, area.y + 50.0);
    fixture.tool_input(wheel(9.0, x, y));
    fixture.tick();
    let first = fixture.rows()[0];
    assert_eq!(fixture.tool().node_box(first).unwrap().y, area.y - 9.0);
    fixture.tool_input(wheel(-9.0, x, y));
    fixture.tick();
    assert_eq!(fixture.tool().node_box(first).unwrap().y, area.y);
    fixture.tool_input(wheel(18.0 * 1000.0, x, y));
    fixture.tick();
    // Row 1000: the rows of html, head and body come before p0.
    assert_eq!(fixture.lines()[0], r#"<p id="p997">997</p>"#);
    assert_eq!(fixture.tool().query_all(None, ".row").unwrap().len(), slots);

    // To the end, and no further.
    fixture.tool_input(wheel(1.0e9, x, y));
    fixture.tick();
    let lines = fixture.lines();
    assert_eq!(lines[lines.len() - 2..], ["</body>", "</html>"]);

    // A pick far up the page scrolls back to it.
    let p5 = node(&fixture.app, "#p5");
    let pick = fixture.pick_button();
    fixture.click_tool(pick);
    fixture.click_page(p5);
    assert_eq!(
        fixture.selected_line().as_deref(),
        Some(r#"<p id="p5">5</p>"#)
    );
}

#[test]
fn the_wheel_elsewhere_is_not_the_trees() {
    let paragraphs: String = (0..100).map(|n| format!("<p>{n}</p>")).collect();
    let mut fixture = Fixture::open(&format!("<body>{paragraphs}</body>"));
    let before = fixture.lines();
    // Over the toolbar.
    fixture.tool_input(wheel(500.0, 300.0, 10.0));
    fixture.tick();
    assert_eq!(fixture.lines(), before);
}

#[test]
fn a_change_on_the_page_shows_in_the_tree_at_the_next_frame() {
    let mut fixture = Fixture::open(SMALL);
    fixture.click_tool(fixture.toggle(r#"<div id="outer" class="box" data-x="1">…</div>"#));
    let one = node(&fixture.app, "#one");
    fixture.app.set_text(one, "Two").unwrap();
    fixture.app.set_attr(one, "title", "t").unwrap();
    let added = fixture.app.create_element("hr").unwrap();
    let outer = node(&fixture.app, "#outer");
    fixture.app.append(outer, added).unwrap();
    fixture.tick();
    let lines = fixture.lines();
    assert!(
        lines.contains(&r#"<p id="one" title="t">Two</p>"#.to_owned()),
        "{lines:#?}"
    );
    assert!(lines.contains(&"<hr>".to_owned()), "{lines:#?}");
}

/// A change to the page, and the line it shows as.
type Change = (&'static str, Box<dyn Fn(&mut erk::App)>);

#[test]
fn each_kind_of_change_alone_shows_at_the_next_frame() {
    let mut fixture = Fixture::open(SMALL);
    fixture.click_tool(fixture.toggle(r#"<div id="outer" class="box" data-x="1">…</div>"#));
    let one = node(&fixture.app, "#one");
    let text = fixture.app.child_at(one, 0).unwrap().unwrap();
    let changes: [Change; 4] = [
        (
            r#"<p id="one" title="t">One</p>"#,
            Box::new(move |app| app.set_attr(one, "title", "t").unwrap()),
        ),
        (
            r#"<p id="one" title="t" class="c">One</p>"#,
            Box::new(move |app| app.set_attr(one, "class", "c").unwrap()),
        ),
        (
            r#"<p id="one" title="t" class="c" style="color: red;">One</p>"#,
            Box::new(move |app| app.set_style_property(one, "color", "red").unwrap()),
        ),
        (
            r#"<p id="one" title="t" class="c" style="color: red;">Two</p>"#,
            Box::new(move |app| app.set_text(text, "Two").unwrap()),
        ),
    ];
    for (line, change) in changes {
        change(&mut fixture.app);
        fixture.tick();
        let lines = fixture.lines();
        assert!(
            lines.contains(&line.to_owned()),
            "{line} is not in {lines:#?}"
        );
    }
}

#[test]
fn a_removed_node_leaves_the_tree_and_the_selection_with_its_highlight() {
    let mut fixture = Fixture::open(SMALL);
    let mut reference = page(SMALL);
    let outer_ref = node(&reference, "#outer");
    reference.remove(outer_ref).unwrap();
    reference.tick(1);

    let row = fixture.row(r#"<div id="outer" class="box" data-x="1">…</div>"#);
    fixture.click_toggle_then_select(row);
    let outer = node(&fixture.app, "#outer");
    assert_eq!(fixture.devtools.selected(), Some(outer));

    fixture.app.remove(outer).unwrap();
    fixture.tick();
    assert_eq!(fixture.devtools.selected(), None, "the selection stayed");
    assert_eq!(fixture.selected_line(), None);
    assert!(!fixture.lines().iter().any(|line| line.contains("outer")));
    assert!(
        Fixture::png(&fixture.app) == Fixture::png(&reference),
        "the highlight of a removed node stayed"
    );
}

#[test]
fn a_row_of_a_node_removed_since_the_last_frame_changes_nothing() {
    let mut fixture = Fixture::open(SMALL);
    let body = node(&fixture.app, "body");
    fixture.click_tool(fixture.row(r#"<body class="b">"#));
    let selected = Fixture::png(&fixture.app);
    let row = fixture.row(r#"<div id="outer" class="box" data-x="1">…</div>"#);
    let outer = node(&fixture.app, "#outer");
    fixture.app.remove(outer).unwrap();
    // The tree still shows it: the click comes before the page's turn.
    fixture.click_tool(row);
    assert_eq!(
        fixture.devtools.selected(),
        Some(body),
        "the selection changed"
    );
    assert!(!fixture.lines().iter().any(|line| line.contains("outer")));
    // The body is still highlighted, and only it.
    let mut reference = page(SMALL);
    let outer_ref = node(&reference, "#outer");
    reference.remove(outer_ref).unwrap();
    let body_ref = node(&reference, "body");
    reference.highlight(Some(body_ref)).unwrap();
    reference.tick(1);
    assert!(Fixture::png(&fixture.app) == Fixture::png(&reference));
    assert!(
        Fixture::png(&fixture.app) != selected,
        "the page did not change"
    );
}

#[test]
fn a_picked_node_removed_before_the_turn_is_not_gone_to() {
    let mut fixture = Fixture::open(SMALL);
    let pick = fixture.pick_button();
    fixture.click_tool(pick);
    let one = node(&fixture.app, "#one");
    let found = fixture.app.node_box(one).unwrap();
    fixture
        .app
        .click(found.x + found.width / 2.0, found.y + found.height / 2.0);
    fixture.app.remove(one).unwrap();
    fixture.tick();
    assert_eq!(fixture.devtools.selected(), None);
}

#[test]
fn a_new_document_starts_the_tree_anew() {
    let mut fixture = Fixture::open(SMALL);
    fixture.click_tool(fixture.row(r#"<body class="b">"#));
    assert!(fixture.devtools.selected().is_some());
    fixture.app.load_html("<body><main>New</main></body>");
    fixture.tick();
    assert_eq!(fixture.devtools.selected(), None);
    assert_eq!(
        fixture.lines(),
        [
            "<html>",
            "<head></head>",
            "<body>",
            "<main>New</main>",
            "</body>",
            "</html>"
        ]
    );
}

#[test]
fn a_page_nested_hundreds_deep_opens_to_its_deepest_node() {
    // The parser nests 512 deep at most (Blink's limit); this stays under
    // it, so the paragraph keeps its text and its box.
    let depth = 500;
    let html = format!(
        "<body>{}<p id=deep>deep</p>{}</body>",
        "<div>".repeat(depth),
        "</div>".repeat(depth)
    );
    let mut fixture = Fixture::open(&html);
    let deep = node(&fixture.app, "#deep");
    let pick = fixture.pick_button();
    fixture.click_tool(pick);
    fixture.click_page(deep);
    assert_eq!(fixture.devtools.selected(), Some(deep));
    assert_eq!(
        fixture.selected_line().as_deref(),
        Some(r#"<p id="deep">deep</p>"#)
    );
}

trait Toggle {
    fn click_toggle_then_select(&mut self, row: erk::Node);
}

impl Toggle for Fixture {
    /// Open the row's element, then select it.
    fn click_toggle_then_select(&mut self, row: erk::Node) {
        let toggle = self.tool().query(Some(row), ".toggle").unwrap().unwrap();
        self.click_tool(toggle);
        let open = r#"<div id="outer" class="box" data-x="1">"#;
        let row = self.row(open);
        self.click_tool(row);
    }
}
