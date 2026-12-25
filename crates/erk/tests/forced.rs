//! States DevTools forces on an element (M7.1): `:hover`, `:active`,
//! `:focus`, `:focus-within` and `:focus-visible` as if the user put them
//! there, without touching the document, restyling only the elements whose
//! selectors ask for the state.

use erk::{
    App, Config, ForcedState, Input, Modifiers, PointerButton, PointerInput, PointerKind, Status,
};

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

fn pointer(app: &mut App, kind: PointerKind, x: f32, y: f32) {
    app.input(Input::Pointer(PointerInput {
        kind,
        x,
        y,
        button: PointerButton::None,
        modifiers: Modifiers::default(),
    }));
}

/// One property of `node`'s computed style.
fn property(app: &App, node: erk::Node, name: &str) -> String {
    let style = app.computed_style(node).unwrap();
    let prefix = format!("{name}: ");
    style
        .lines()
        .find_map(|line| line.strip_prefix(&prefix))
        .unwrap_or_else(|| panic!("no {name} in {style}"))
        .trim_end_matches(';')
        .to_owned()
}

/// Every attribute and child count of every node: what a change to the
/// document would show.
/// A node's tag, attributes and child count.
type Seen = (Option<String>, Vec<(String, String)>, usize);

fn document(app: &App) -> Vec<Seen> {
    app.query_all(None, "*")
        .unwrap()
        .into_iter()
        .map(|node| {
            (
                app.tag(node).unwrap(),
                app.attributes(node).unwrap(),
                app.child_count(node).unwrap(),
            )
        })
        .collect()
}

const HOVER: &str = "<!DOCTYPE html><style>
body { margin: 0 }
p { margin: 0; height: 20px; color: black }
p:hover { color: rgb(1, 2, 3); padding-left: 4px }
</style><body><p id=\"a\">a</p><p id=\"b\">b</p></body>";

#[test]
fn a_forced_hover_styles_the_element_as_the_pointer_does() {
    let mut app = app(HOVER);
    let a = node(&app, "#a");
    let unhovered = app.computed_style(a).unwrap();
    pointer(&mut app, PointerKind::Move, 10.0, 10.0);
    app.tick(1);
    let hovered = app.computed_style(a).unwrap();
    assert_ne!(hovered, unhovered);
    pointer(&mut app, PointerKind::Leave, 0.0, 0.0);
    app.tick(2);
    assert_eq!(app.computed_style(a).unwrap(), unhovered);

    let before = document(&app);
    app.force_state(a, ForcedState::Hover, true).unwrap();
    app.tick(3);
    assert_eq!(app.computed_style(a).unwrap(), hovered);
    assert_eq!(document(&app), before);
    assert_eq!(app.forced_states(a).unwrap(), [ForcedState::Hover]);

    app.force_state(a, ForcedState::Hover, false).unwrap();
    app.tick(4);
    assert_eq!(app.computed_style(a).unwrap(), unhovered);
    assert!(app.forced_states(a).unwrap().is_empty());
}

#[test]
fn only_the_elements_whose_selectors_ask_for_the_state_are_styled_again() {
    let mut app = app("<!DOCTYPE html><style>.h:hover { color: red }</style>\
         <body><div><p class=\"h\">a</p><p>b</p><p>c</p><p>d</p></div></body>");
    let (h, plain) = (node(&app, ".h"), node(&app, "p:not(.h)"));
    app.force_state(h, ForcedState::Hover, true).unwrap();
    app.tick(1);
    assert_eq!(property(&app, h, "color"), "rgb(255, 0, 0)");
    assert_eq!(app.frame_stats().styled, 1);

    app.force_state(plain, ForcedState::Hover, true).unwrap();
    app.tick(2);
    assert_eq!(app.frame_stats().styled, 0);

    // Forcing what is already forced is no change.
    app.force_state(h, ForcedState::Hover, true).unwrap();
    app.tick(3);
    assert_eq!(app.frame_stats().styled, 0);
}

#[test]
fn each_state_is_forced_on_its_own() {
    let mut app = app("<!DOCTYPE html><style>
p { margin: 0 }
p:hover { margin-left: 1px }
p:active { margin-top: 2px }
p:focus { margin-right: 3px }
p:focus-within { margin-bottom: 4px }
p:focus-visible { padding-left: 5px }
</style><body><p>a</p></body>");
    let p = node(&app, "p");
    let cases = [
        (ForcedState::Hover, "margin-left", "1px"),
        (ForcedState::Active, "margin-top", "2px"),
        (ForcedState::Focus, "margin-right", "3px"),
        (ForcedState::FocusWithin, "margin-bottom", "4px"),
        (ForcedState::FocusVisible, "padding-left", "5px"),
    ];
    let all = [
        "margin-left",
        "margin-top",
        "margin-right",
        "margin-bottom",
        "padding-left",
    ];
    for (state, name, value) in cases {
        app.force_state(p, state, true).unwrap();
        app.tick(1);
        for other in all {
            let expected = if other == name { value } else { "0px" };
            assert_eq!(property(&app, p, other), expected, "{state:?}: {other}");
        }
        app.force_state(p, state, false).unwrap();
        app.tick(2);
    }
}

#[test]
fn several_states_and_elements_are_forced_at_once() {
    let mut app = app(
        "<!DOCTYPE html><style>p { margin: 0 } p:hover { margin-left: 1px } p:active { margin-top: 2px }</style>\
         <body><p id=\"a\">a</p><p id=\"b\">b</p></body>",
    );
    let (a, b) = (node(&app, "#a"), node(&app, "#b"));
    app.force_state(a, ForcedState::Active, true).unwrap();
    app.force_state(a, ForcedState::Hover, true).unwrap();
    app.force_state(b, ForcedState::Hover, true).unwrap();
    app.tick(1);
    assert_eq!(
        app.forced_states(a).unwrap(),
        [ForcedState::Hover, ForcedState::Active]
    );
    assert_eq!(property(&app, a, "margin-left"), "1px");
    assert_eq!(property(&app, a, "margin-top"), "2px");
    assert_eq!(property(&app, b, "margin-left"), "1px");
    assert_eq!(property(&app, b, "margin-top"), "0px");
}

#[test]
fn a_forced_state_stays_on_its_element() {
    // As in Chrome's DevTools: the user's hover reaches the ancestors of
    // the element under the pointer, a forced one does not.
    let mut app = app(
        "<!DOCTYPE html><style>div:hover { color: red } div:hover > p { margin-left: 1px }</style>\
         <body><div><p>a</p></div></body>",
    );
    let (div, p) = (node(&app, "div"), node(&app, "p"));
    app.force_state(p, ForcedState::Hover, true).unwrap();
    app.tick(1);
    assert_eq!(property(&app, div, "color"), "rgb(0, 0, 0)");
    assert_eq!(property(&app, p, "margin-left"), "0px");
    app.force_state(div, ForcedState::Hover, true).unwrap();
    app.tick(2);
    assert_eq!(property(&app, div, "color"), "rgb(255, 0, 0)");
    assert_eq!(property(&app, p, "margin-left"), "1px");
}

#[test]
fn a_forced_state_and_the_users_state_add_up() {
    let mut app = app(HOVER);
    let a = node(&app, "#a");
    app.force_state(a, ForcedState::Hover, true).unwrap();
    pointer(&mut app, PointerKind::Move, 10.0, 10.0);
    app.tick(1);
    pointer(&mut app, PointerKind::Leave, 0.0, 0.0);
    app.tick(2);
    // The pointer left; the forced hover holds.
    assert_eq!(property(&app, a, "color"), "rgb(1, 2, 3)");
}

#[test]
fn a_state_is_forced_only_on_an_element_of_the_document() {
    let mut app = app(HOVER);
    let a = node(&app, "#a");
    let text = app.child_at(a, 0).unwrap().unwrap();
    assert_eq!(
        app.force_state(text, ForcedState::Hover, true),
        Err(Status::InvalidArgument)
    );
    assert_eq!(app.forced_states(text), Err(Status::InvalidArgument));
    app.force_state(a, ForcedState::Hover, true).unwrap();
    app.load_html(HOVER);
    assert_eq!(
        app.force_state(a, ForcedState::Hover, true),
        Err(Status::StaleNode)
    );
    assert_eq!(app.forced_states(a), Err(Status::StaleNode));
    // The new document's elements start with nothing forced.
    app.tick(1);
    let a = node(&app, "#a");
    assert!(app.forced_states(a).unwrap().is_empty());
    assert_eq!(property(&app, a, "color"), "rgb(0, 0, 0)");
}

#[test]
fn a_removed_element_takes_its_forced_states_with_it() {
    let mut app = app(HOVER);
    let a = node(&app, "#a");
    app.force_state(a, ForcedState::Hover, true).unwrap();
    app.tick(1);
    app.remove(a).unwrap();
    app.tick(2);
    let b = node(&app, "#b");
    assert_eq!(property(&app, b, "color"), "rgb(0, 0, 0)");
    assert_eq!(app.forced_states(a), Err(Status::StaleNode));
}
