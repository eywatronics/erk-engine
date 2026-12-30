//! Styles, Computed and Layout (M7.3) over a windowless page: the rules by
//! precedence with their sources, what is beaten struck through, the
//! states forced from the bar, a declaration edited, disabled and added in
//! the source's text; the computed style and its way to the rule that
//! gives a value; the box model in the highlight's colours.

mod common;

use common::{Fixture, node};
use erk::{Cause, ForcedState, Key, Node};

const CASCADE: &str = "<!DOCTYPE html><style>
p { color: red; margin: 0 }
#t { color: green }
</style><body><p id=\"t\" style=\"padding: 2px\">x</p><p id=\"u\">y</p></body>";

/// The text of `<style>` `at` of the page.
fn sheet(fixture: &Fixture, at: usize) -> String {
    let sheets = fixture.app.query_all(None, "style").unwrap();
    fixture.app.text(sheets[at]).unwrap()
}

fn styles(html: &str, selector: &str) -> Fixture {
    let mut fixture = Fixture::open(html);
    fixture.select(selector);
    fixture.show_panel("Styles");
    fixture
}

/// Whether DevTools' field is laid over something to edit (it is kept off
/// screen otherwise).
fn editing(fixture: &Fixture) -> bool {
    let tool = fixture.tool();
    let field = tool.query(None, ".edit").unwrap().expect("the field");
    tool.node_box(field).unwrap().x >= 0.0
}

/// Computed's line `text`, the wheel turned until it is in the window.
fn bring(fixture: &mut Fixture, text: &str) -> Node {
    let row = fixture.list_row(".computed", text);
    let list = fixture.tool().query(None, ".computed").unwrap().unwrap();
    let (list, at) = (
        fixture.tool().node_box(list).unwrap(),
        fixture.tool().node_box(row).unwrap(),
    );
    let dy = at.y - list.y - 40.0;
    fixture.tool_input(common::wheel(dy, list.x + 20.0, list.y + 20.0));
    fixture.tick();
    row
}

fn struck(fixture: &Fixture, line: &str) -> bool {
    let row = fixture.list_row(".rules", line);
    let body = fixture.part(row, "body");
    fixture.tool().has_class(body, "struck").unwrap()
}

#[test]
fn the_rules_show_strongest_first_with_where_they_came_from() {
    let fixture = styles(CASCADE, "#t");
    let lines = fixture.list_lines(".rules");
    let ua = lines
        .iter()
        .position(|line| line.ends_with("{user agent stylesheet"))
        .expect("the user agent's rules");
    assert_eq!(
        lines[..ua],
        [
            "element.style {",
            "padding: 2px;",
            "}",
            "#t {<style>:3",
            "color: green;",
            "}",
            "p {<style>:2",
            "color: red;",
            "margin: 0;",
            "}",
        ]
    );
    assert!(!struck(&fixture, "color: green;"));
    assert!(struck(&fixture, "color: red;"), "beaten by #t");
    assert!(!struck(&fixture, "margin: 0;"));
    // The page's margin beats the user agent's logical one.
    assert!(struck(&fixture, "margin-block-start: 1em;"));
    assert!(lines.iter().skip(ua).any(|line| line == "display: block;"));
}

#[test]
fn several_sheets_are_told_apart() {
    let fixture = styles(
        "<style>p { color: red }</style><style>\n\np { width: 1px }</style><p>x</p>",
        "p",
    );
    let lines = fixture.list_lines(".rules");
    assert!(lines.contains(&"p {<style> 2:3".to_owned()), "{lines:#?}");
    assert!(lines.contains(&"p {<style> 1:1".to_owned()), "{lines:#?}");
}

/// A rule of a linked sheet names the sheet's file and line, as Chrome
/// does; its text is the host's and not in the page, so it is shown but
/// not edited.
#[test]
fn a_linked_sheet_names_its_file_and_is_not_edited() {
    let mut page = common::page("");
    page.set_resource_provider(|_, request, responder| {
        if request.url == "css/site.css?v=2#top" {
            responder.respond("text/css", b"a {}\n\np { color: green }".to_vec());
        } else {
            responder.missing();
        }
    });
    page.load_html(
        "<link rel=\"stylesheet\" href=\"css/site.css?v=2#top\">\
         <style>p { margin: 0 }</style><p>x</p>",
    );
    page.tick(0);
    let mut fixture = Fixture::with(page, common::options());
    fixture.press(Key::Function(12));
    fixture.tick();
    fixture.select("p");
    fixture.show_panel("Styles");
    let lines = fixture.list_lines(".rules");
    let linked = lines
        .iter()
        .position(|line| line == "p {site.css?v=2:3")
        .unwrap_or_else(|| panic!("{lines:#?}"));
    assert_eq!(lines[linked + 1..linked + 3], ["color: green;", "}"]);
    assert!(lines.contains(&"p {<style>:1".to_owned()), "{lines:#?}");

    let row = fixture.list_row(".rules", "color: green;");
    let value = fixture.part(row, "value");
    fixture.click_tool(value);
    assert!(!editing(&fixture));
    let close = fixture.list_rows(".rules")[linked + 2];
    fixture.click_tool(close);
    assert!(!editing(&fixture));
}

#[test]
fn a_written_declaration_is_struck_through_by_what_the_engine_kept_of_it() {
    let fixture = styles(
        "<style>#t { color: red; color: blue; width: bogus; colr: x; margin: 0; \
         margin-top: 2px; top: 1px !important; top: 2px }</style><p id=\"t\">x</p>",
        "#t",
    );
    // A later declaration of a longhand takes it from an earlier one.
    assert!(struck(&fixture, "color: red;"));
    assert!(!struck(&fixture, "color: blue;"));
    // What Erk refuses is struck through and marked.
    for refused in ["width: bogus;", "colr: x;"] {
        let row = fixture.list_row(".rules", refused);
        let body = fixture.part(row, "body");
        assert!(
            fixture.tool().has_class(body, "invalid").unwrap(),
            "{refused}"
        );
    }
    // A shorthand that still gives some of its longhands stands.
    assert!(!struck(&fixture, "margin: 0;"));
    assert!(!struck(&fixture, "margin-top: 2px;"));
    // An important declaration keeps its longhand from a later one.
    assert!(!struck(&fixture, "top: 1px !important;"));
    assert!(struck(&fixture, "top: 2px;"));
}

/// A style attribute Erk takes nothing of: `element.style` shows what it
/// says, refused.
#[test]
fn a_style_attribute_erk_refuses_is_shown_struck_through() {
    let fixture = styles("<p id=\"t\" style=\"colr: x; width: bogus\">x</p>", "#t");
    let lines = fixture.list_lines(".rules");
    assert_eq!(
        lines[..4],
        ["element.style {", "colr: x;", "width: bogus;", "}"]
    );
    for refused in ["colr: x;", "width: bogus;"] {
        let row = fixture.list_row(".rules", refused);
        let body = fixture.part(row, "body");
        assert!(
            fixture.tool().has_class(body, "invalid").unwrap(),
            "{refused}"
        );
    }
}

/// The plan's test: a value changed in Styles changes the page's frame,
/// and only the elements its rule reaches are styled again, as the
/// page's invalidation records say.
#[test]
fn a_value_edited_in_styles_changes_the_page_and_restyles_only_what_it_reaches() {
    let filler: String = (0..200).map(|at| format!("<p>{at}</p>")).collect();
    let html = format!(
        "<style>\n.hot {{ width: 10px; height: 10px; background: red }}\n</style>\
         <style>p {{ margin: 0 }}</style><body><div class=\"hot\" id=\"hot\"></div>{filler}</body>"
    );
    let mut fixture = styles(&html, "#hot");
    let hot = node(&fixture.app, "#hot");
    // The page's colour, not the highlight's over it.
    fixture.app.highlight(None).unwrap();
    fixture.tick();
    let place = fixture.app.node_box(hot).unwrap();
    let pixel = |fixture: &Fixture| {
        let frame = fixture.app.frame().unwrap();
        let at = ((place.y as usize + 5) * 800 + place.x as usize + 5) * 4;
        frame.rgba()[at..at + 4].to_vec()
    };
    assert_eq!(pixel(&fixture), [255, 0, 0, 255]);

    let row = fixture.list_row(".rules", "background: red;");
    let value = fixture.part(row, "value");
    fixture.click_tool(value);
    let field = fixture
        .tool()
        .query(None, ".edit")
        .unwrap()
        .expect("a field");
    assert!(editing(&fixture));
    assert_eq!(fixture.tool().value(field).unwrap().as_deref(), Some("red"));
    let causes = &fixture.app.records().unwrap().causes;
    let before = causes.dropped() + causes.len() as u64;
    fixture.type_over("blue", Key::Enter);

    assert_eq!(
        sheet(&fixture, 0),
        "\n.hot { width: 10px; height: 10px; background: blue }\n"
    );
    assert_eq!(pixel(&fixture), [0, 0, 255, 255]);
    let causes = &fixture.app.records().unwrap().causes;
    let new = (causes.dropped() + causes.len() as u64 - before) as usize;
    let restyled: Vec<_> = causes
        .iter()
        .rev()
        .take(new)
        .filter(|record| record.cause == Cause::Style)
        .map(|record| record.node)
        .collect();
    assert_eq!(restyled, [hot], "only the element the rule matches");
    assert!(
        fixture.app.frame_stats().styled < 10,
        "{} elements styled",
        fixture.app.frame_stats().styled
    );
    // The field is put away, and Styles shows the new value.
    assert!(!editing(&fixture));
    fixture.list_row(".rules", "background: blue;");
}

#[test]
fn a_style_attribute_is_edited_where_it_is_written() {
    let mut fixture = styles(
        "<p id=\"t\" style=\"color: red; /* keep */ padding : 2px\">x</p>",
        "#t",
    );
    let row = fixture.list_row(".rules", "padding: 2px;");
    let value = fixture.part(row, "value");
    fixture.click_tool(value);
    fixture.type_over("3px !important", Key::Enter);
    let t = node(&fixture.app, "#t");
    assert_eq!(
        fixture.app.attr(t, "style").unwrap().as_deref(),
        Some("color: red; /* keep */ padding : 3px !important")
    );
    // The field holds what the value says, its importance too.
    let row = fixture.list_row(".rules", "padding: 3px !important;");
    let value = fixture.part(row, "value");
    fixture.click_tool(value);
    let field = fixture.tool().query(None, ".edit").unwrap().unwrap();
    assert_eq!(
        fixture.tool().value(field).unwrap().as_deref(),
        Some("3px !important")
    );
}

/// The field over an edited value is laid where the value is, and laid
/// again only when that moves: a turn between two keys paints nothing.
#[test]
fn an_open_field_waits_without_painting() {
    let mut fixture = styles(CASCADE, "#t");
    let row = fixture.list_row(".rules", "color: green;");
    let value = fixture.part(row, "value");
    fixture.click_tool(value);
    fixture.tick();
    assert!(editing(&fixture));
    let tool = fixture.tool();
    let field = tool.query(None, ".edit").unwrap().unwrap();
    let (over, under) = (tool.node_box(field).unwrap(), tool.node_box(value).unwrap());
    assert_eq!((over.x, over.y), (under.x, under.y));
    let painted = |fixture: &Fixture| fixture.tool().last_frame_timings().unwrap().frame;
    let before = painted(&fixture);
    for _ in 0..3 {
        fixture.tick();
    }
    assert_eq!(painted(&fixture), before);
}

#[test]
fn an_empty_value_removes_the_declaration() {
    let mut fixture = styles(CASCADE, "#t");
    let row = fixture.list_row(".rules", "color: green;");
    let value = fixture.part(row, "value");
    fixture.click_tool(value);
    fixture.type_over("", Key::Enter);
    assert_eq!(
        sheet(&fixture, 0),
        "\np { color: red; margin: 0 }\n#t {  }\n"
    );
}

#[test]
fn escape_leaves_the_field_and_writes_nothing() {
    let mut fixture = styles(CASCADE, "#t");
    let row = fixture.list_row(".rules", "color: green;");
    let value = fixture.part(row, "value");
    fixture.click_tool(value);
    fixture.type_over("blue", Key::Escape);
    assert!(!editing(&fixture));
    assert!(sheet(&fixture, 0).contains("#t { color: green }"));
    fixture.list_row(".rules", "color: green;");
}

#[test]
fn a_declaration_is_disabled_and_enabled_in_its_text() {
    let mut fixture = styles(CASCADE, "#t");
    let t = node(&fixture.app, "#t");
    let color = |fixture: &Fixture| {
        let style = fixture.app.computed_style(t).unwrap();
        style
            .lines()
            .find(|line| line.starts_with("color:"))
            .unwrap()
            .to_owned()
    };
    assert_eq!(color(&fixture), "color: rgb(0, 128, 0);");
    let row = fixture.list_row(".rules", "color: green;");
    let check = fixture.part(row, "check");
    assert!(fixture.tool().has_class(check, "on").unwrap());
    fixture.click_tool(check);
    assert!(sheet(&fixture, 0).contains("#t { /* color: green; */ }"));
    assert_eq!(color(&fixture), "color: rgb(255, 0, 0);");
    let row = fixture.list_row(".rules", "color: green;");
    let body = fixture.part(row, "body");
    assert!(fixture.tool().has_class(body, "disabled").unwrap());
    let check = fixture.part(row, "check");
    assert!(!fixture.tool().has_class(check, "on").unwrap());
    // The red rule is no longer beaten.
    assert!(!struck(&fixture, "color: red;"));

    fixture.click_tool(check);
    assert!(sheet(&fixture, 0).contains("#t { color: green; }"));
    assert_eq!(color(&fixture), "color: rgb(0, 128, 0);");
}

#[test]
fn a_declaration_is_added_at_the_end_of_its_rule() {
    let mut fixture = styles(CASCADE, "#t");
    let close = fixture.list_rows(".rules")[5];
    assert_eq!(fixture.tool().text(close).unwrap(), "}");
    fixture.click_tool(close);
    let field = fixture
        .tool()
        .query(None, ".edit")
        .unwrap()
        .expect("a field");
    assert!(editing(&fixture));
    assert_eq!(fixture.tool().value(field).unwrap().as_deref(), Some(""));
    // Where the declarations start (their name, the first of the body),
    // on the closing line.
    let row = fixture.list_row(".rules", "color: green;");
    let name = fixture.part(row, "body");
    let tool = fixture.tool();
    let (name, closing, at) = (
        tool.node_box(name).unwrap(),
        tool.node_box(close).unwrap(),
        tool.node_box(field).unwrap(),
    );
    assert_eq!((at.x, at.y), (name.x, closing.y));
    // What is not a declaration is not written.
    fixture.type_over("bold", Key::Enter);
    assert!(sheet(&fixture, 0).contains("#t { color: green }"));
    assert!(!editing(&fixture));
    fixture.click_tool(close);
    fixture.type_over("font-weight: bold", Key::Enter);
    assert!(sheet(&fixture, 0).contains("#t { color: green; font-weight: bold; }"));
    fixture.list_row(".rules", "font-weight: bold;");
}

#[test]
fn element_style_takes_a_declaration_where_there_is_no_attribute() {
    let mut fixture = styles(CASCADE, "#u");
    let lines = fixture.list_lines(".rules");
    assert_eq!(lines[..2], ["element.style {", "}"]);
    let close = fixture.list_rows(".rules")[1];
    fixture.click_tool(close);
    fixture.type_over("color: blue", Key::Enter);
    let u = node(&fixture.app, "#u");
    assert_eq!(
        fixture.app.attr(u, "style").unwrap().as_deref(),
        Some("color: blue;")
    );
    assert_eq!(
        fixture.list_lines(".rules")[..3],
        ["element.style {", "color: blue;", "}"]
    );
}

#[test]
fn the_user_agents_rules_are_not_edited() {
    let mut fixture = styles(CASCADE, "#t");
    let row = fixture.list_row(".rules", "display: block;");
    let tool = fixture.tool();
    assert!(tool.query(Some(row), ".check").unwrap().is_none());
    let value = fixture.part(row, "value");
    fixture.click_tool(value);
    assert!(!editing(&fixture));
    // Nor is the user agent's rule closed for a declaration.
    let lines = fixture.list_lines(".rules");
    let last = fixture.list_rows(".rules")[lines.len() - 1];
    fixture.click_tool(last);
    assert!(!editing(&fixture));
}

#[test]
fn a_state_forced_from_the_bar_shows_its_rules_until_devtools_closes() {
    let mut fixture = styles(
        "<style>a:hover { color: red } a:focus { color: blue }</style>\
         <a id=\"l\" href=\"#\" style=\"display: inline-block\">x</a>",
        "#l",
    );
    let l = node(&fixture.app, "#l");
    assert!(
        !fixture
            .list_lines(".rules")
            .contains(&"a:hover {<style>:1".to_owned())
    );
    let states = fixture.tool().query_all(None, ".state").unwrap();
    let labels: Vec<String> = states
        .iter()
        .map(|state| fixture.tool().text(*state).unwrap())
        .collect();
    assert_eq!(
        labels,
        [
            ":active",
            ":hover",
            ":focus",
            ":focus-visible",
            ":focus-within"
        ]
    );
    fixture.click_tool(states[1]);
    assert_eq!(fixture.app.forced_states(l).unwrap(), [ForcedState::Hover]);
    assert!(fixture.tool().has_class(states[1], "on").unwrap());
    assert!(!fixture.tool().has_class(states[2], "on").unwrap());
    let lines = fixture.list_lines(".rules");
    assert!(
        lines.contains(&"a:hover {<style>:1".to_owned()),
        "{lines:#?}"
    );
    assert!(!lines.contains(&"a:focus {<style>:1".to_owned()));

    fixture.click_tool(states[2]);
    assert_eq!(
        fixture.app.forced_states(l).unwrap(),
        [ForcedState::Hover, ForcedState::Focus]
    );
    fixture.click_tool(states[1]);
    assert_eq!(fixture.app.forced_states(l).unwrap(), [ForcedState::Focus]);
    assert!(!fixture.tool().has_class(states[1], "on").unwrap());

    fixture.press(Key::Function(12));
    fixture.tick();
    assert!(fixture.app.forced_states(l).unwrap().is_empty());
}

/// What the host changes on the page shows in each panel at the next turn,
/// a restyle Elements does not show too.
#[test]
fn the_panels_follow_what_the_host_changes() {
    let mut fixture = styles(
        "<style>a:hover { color: red }</style><a id=\"l\" href=\"#\" \
         style=\"display: block; padding: 1px\">x</a>",
        "#l",
    );
    let l = node(&fixture.app, "#l");
    fixture
        .app
        .force_state(l, ForcedState::Hover, true)
        .unwrap();
    fixture.tick();
    assert!(
        fixture
            .list_lines(".rules")
            .contains(&"a:hover {<style>:1".to_owned())
    );
    let hover = fixture.tool().query_all(None, ".state").unwrap()[1];
    assert!(fixture.tool().has_class(hover, "on").unwrap());

    fixture.show_panel("Computed");
    fixture.app.set_style_property(l, "color", "blue").unwrap();
    fixture.tick();
    fixture.list_row(".computed", "color: rgb(0, 0, 255)");

    fixture.show_panel("Layout");
    fixture.app.set_style_property(l, "padding", "4px").unwrap();
    fixture.tick();
    let tool = fixture.tool();
    let padding = tool.query(None, ".zone.padding .edge").unwrap().unwrap();
    assert_eq!(tool.text(padding).unwrap(), "4");
}

/// Another element selected: Styles shows its rules from the top, with no
/// field open and nothing marked.
#[test]
fn a_new_selection_starts_styles_afresh() {
    let many: String = (0..40).map(|at| format!("--v{at}: {at}; ")).collect();
    let html = format!(
        "<style>p {{ color: red }}</style><p id=\"t\" style=\"{many}\">x</p>\
         <p id=\"u\" style=\"{many}\">y</p>"
    );
    let mut fixture = Fixture::open(&html);
    fixture.select("#t");
    fixture.show_panel("Computed");
    let row = bring(&mut fixture, "color: rgb(255, 0, 0)");
    fixture.click_tool(row);
    let target = fixture.list_row(".rules", "color: red;");
    let value = fixture.part(target, "value");
    fixture.click_tool(value);
    assert!(editing(&fixture));
    let first = fixture.list_rows(".rules")[0];
    let top = |fixture: &Fixture| fixture.tool().node_box(first).unwrap().y;
    let scrolled = top(&fixture);

    // From Elements' row, while Styles is hidden.
    fixture.show_panel("Elements");
    let row = fixture
        .rows()
        .into_iter()
        .find(|row| {
            fixture
                .tool()
                .text(*row)
                .unwrap()
                .starts_with("<p id=\"u\"")
        })
        .expect("#u's row");
    fixture.click_tool(row);
    assert_eq!(fixture.devtools.selected(), Some(node(&fixture.app, "#u")));
    fixture.show_panel("Styles");
    assert!(!editing(&fixture));
    let target = fixture.list_row(".rules", "color: red;");
    assert!(!fixture.tool().has_class(target, "target").unwrap());
    assert!(top(&fixture) > scrolled, "back at the top");
    fixture.show_panel("Computed");
    let first = fixture.list_rows(".computed")[0];
    let tool = fixture.tool();
    let list = tool.query(None, ".computed").unwrap().unwrap();
    assert_eq!(
        tool.node_box(first).unwrap().y,
        tool.node_box(list).unwrap().y,
        "Computed from the top"
    );
}

#[test]
fn computed_lists_the_style_and_goes_to_the_rule_that_gives_a_value() {
    // Enough declarations before the one that gives the colour that the
    // jump has to scroll.
    let many: String = (0..40).map(|at| format!("--v{at}: {at}; ")).collect();
    let html = format!(
        "<!DOCTYPE html><style>p {{ color: red }} #t {{ color: green; width: 10px }}</style>\
         <p id=\"t\" style=\"{many}\">x</p>"
    );
    let mut fixture = Fixture::open(&html);
    let t = fixture.select("#t");
    fixture.show_panel("Computed");
    let computed: Vec<String> = fixture
        .app
        .computed_style(t)
        .unwrap()
        .lines()
        .map(|line| line.trim_end_matches(';').to_owned())
        .collect();
    assert_eq!(fixture.list_lines(".computed"), computed);

    let row = bring(&mut fixture, "color: rgb(0, 128, 0)");
    fixture.click_tool(row);
    let styles = fixture.tab("Styles");
    assert!(fixture.tool().has_class(styles, "active").unwrap());
    let target = fixture.list_row(".rules", "color: green;");
    assert!(fixture.tool().has_class(target, "target").unwrap());
    let shown = |fixture: &Fixture, row| {
        let tool = fixture.tool();
        let list = tool.query(None, ".rules").unwrap().unwrap();
        let (list, row) = (tool.node_box(list).unwrap(), tool.node_box(row).unwrap());
        row.y >= list.y && row.y + row.height <= list.y + list.height
    };
    assert!(shown(&fixture, target), "scrolled to it");
    let tool = fixture.tool();
    let list = tool.query(None, ".rules").unwrap().unwrap();
    let (list, at) = (tool.node_box(list).unwrap(), tool.node_box(target).unwrap());
    let off = (at.y + at.height / 2.0) - (list.y + list.height / 2.0);
    assert!(off.abs() <= at.height / 2.0, "in the middle: {off}");
    // A declaration in view already is marked where it is.
    let first = fixture.list_rows(".rules")[0];
    let top = fixture.tool().node_box(first).unwrap().y;
    fixture.show_panel("Computed");
    let row = bring(&mut fixture, "width: 10px");
    fixture.click_tool(row);
    let width = fixture.list_row(".rules", "width: 10px;");
    assert!(fixture.tool().has_class(width, "target").unwrap());
    assert_eq!(
        fixture.tool().node_box(first).unwrap().y,
        top,
        "not scrolled"
    );

    // A logical declaration gives its physical longhand: the user agent's.
    fixture.show_panel("Computed");
    let row = bring(&mut fixture, "margin-top: 16px");
    fixture.click_tool(row);
    let target = fixture.list_row(".rules", "margin-block-start: 1em;");
    assert!(fixture.tool().has_class(target, "target").unwrap());
    assert!(shown(&fixture, target));
}

#[test]
fn the_wheel_scrolls_the_list_it_is_over() {
    let many: String = (0..40).map(|at| format!("--v{at}: {at}; ")).collect();
    let mut fixture = Fixture::open(&format!("<p id=\"t\" style=\"{many}\">x</p>"));
    fixture.select("#t");
    for (title, list) in [("Computed", ".computed"), ("Styles", ".rules")] {
        fixture.show_panel(title);
        let first = fixture.list_rows(list)[0];
        let top = |fixture: &Fixture| fixture.tool().node_box(first).unwrap().y;
        let before = top(&fixture);
        let tabs = fixture.tab(title);
        let bar = fixture.tool().node_box(tabs).unwrap();
        fixture.tool_input(common::wheel(36.0, bar.x + 2.0, bar.y + 2.0));
        fixture.tick();
        assert_eq!(top(&fixture), before, "{title}: not over the list");
        let view = fixture.tool().query(None, list).unwrap().unwrap();
        let view = fixture.tool().node_box(view).unwrap();
        fixture.tool_input(common::wheel(36.0, view.x + 20.0, view.y + 20.0));
        fixture.tick();
        assert_eq!(top(&fixture), before - 36.0, "{title}");
        fixture.tool_input(common::wheel(-10000.0, view.x + 20.0, view.y + 20.0));
        fixture.tick();
        assert_eq!(top(&fixture), before, "{title}: stops at the top");
        fixture.tool_input(common::wheel(100000.0, view.x + 20.0, view.y + 20.0));
        fixture.tick();
        let last = *fixture.list_rows(list).last().unwrap();
        let last = fixture.tool().node_box(last).unwrap();
        assert_eq!(
            last.y + last.height,
            view.y + view.height,
            "{title}: stops at the end"
        );
    }
}

const BOX: &str = "<body style=\"margin: 0; background: white\">\
    <div id=\"box\" style=\"margin: 10px; border: 6px solid white; padding: 8px 0 8px 3px; \
    width: 20px; height: 20px\"></div></body>";

#[test]
fn layout_shows_the_box_model_of_the_last_frame() {
    let mut fixture = Fixture::open(BOX);
    fixture.show_panel("Layout");
    let tool = fixture.tool();
    let message = tool.query(None, ".layout .message").unwrap().unwrap();
    assert_eq!(
        tool.text(message).unwrap(),
        "Select an element to see its box model."
    );
    fixture.select("#box");
    fixture.show_panel("Layout");
    let tool = fixture.tool();
    let sides = |zone: &str| -> Vec<String> {
        let zone = tool.query(None, &format!(".zone.{zone}")).unwrap().unwrap();
        let middle = tool.query(Some(zone), ".middle").unwrap().unwrap();
        let edges = tool.children(zone).unwrap();
        let sides = tool.children(middle).unwrap();
        // Top, right, bottom, left.
        [edges[1], sides[2], edges[3], sides[0]]
            .iter()
            .map(|node| tool.text(*node).unwrap())
            .collect()
    };
    assert_eq!(sides("margin"), ["10", "10", "10", "10"]);
    assert_eq!(sides("border"), ["6", "6", "6", "6"]);
    assert_eq!(sides("padding"), ["8", "-", "8", "3"]);
    let content = tool.query(None, ".zone.content").unwrap().unwrap();
    assert_eq!(tool.text(content).unwrap(), "20 × 20");
    assert!(tool.has_class(message, "gone").unwrap());
}

/// Each zone of the diagram is the colour its zone of the page's highlight
/// has over white (p1-contract §8.1).
#[test]
fn layout_has_the_colours_of_the_pages_highlight() {
    let mut fixture = Fixture::open(BOX);
    fixture.select("#box");
    fixture.show_panel("Layout");
    let page = fixture.app.frame().unwrap();
    let tool_frame = fixture.tool().frame().unwrap();
    let tool = fixture.tool();
    let pixel = |frame: &erk::Frame, width: usize, x: f32, y: f32| {
        let at = (y as usize * width + x as usize) * 4;
        frame.rgba()[at..at + 4].to_vec()
    };
    // On the page: a point in each zone, left of the content.
    let zones = [
        ("margin", 5.0),
        ("border", 13.0),
        ("padding", 17.0),
        ("content", 25.0),
    ];
    let (mut on_page, mut in_tool) = (Vec::new(), Vec::new());
    for (zone, x) in zones {
        on_page.push((zone, pixel(page, 800, x, 34.0)));
        let node = tool.query(None, &format!(".zone.{zone}")).unwrap().unwrap();
        let shown = tool.node_box(node).unwrap();
        // Inside its border, left of anything it holds.
        let at = pixel(tool_frame, 640, shown.x + 3.0, shown.y + shown.height - 3.0);
        in_tool.push((zone, at));
    }
    assert_eq!(in_tool, on_page);
}
