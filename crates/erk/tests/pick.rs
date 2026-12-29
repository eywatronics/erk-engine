//! DevTools' pick mode (M7.1, M7 plan decision 3): while it is on the
//! pointer does not reach the page; a move highlights what is under it, a
//! press picks it and tells the host, and the page gets its clicks again.

use std::cell::RefCell;
use std::rc::Rc;

use erk::{
    App, Config, EventKind, Input, Modifiers, PointerButton, PointerInput, PointerKind, Status,
};

const PAGE: &str = r#"<!DOCTYPE html><style>
body { margin: 0 }
#box { width: 100px; height: 40px; background: rgb(10, 20, 30) }
#box:hover { background: rgb(200, 100, 50) }
input { display: block; width: 100px; height: 20px }
</style><body><div id="box"></div><input id="field"></body>"#;

fn app() -> App {
    let mut app = App::headless(Config {
        width: 200,
        height: 120,
        system_fonts: false,
        ..Config::default()
    })
    .unwrap();
    app.load_html(PAGE);
    app.tick(0);
    app
}

fn node(app: &App, selector: &str) -> erk::Node {
    app.query(None, selector).unwrap().unwrap()
}

fn pointer(app: &mut App, kind: PointerKind, button: PointerButton, x: f32, y: f32) {
    app.input(Input::Pointer(PointerInput {
        kind,
        x,
        y,
        button,
        modifiers: Modifiers::default(),
    }));
}

/// The kinds of the events the page's callbacks got, with their target,
/// once for each element it reached.
type Seen = Rc<RefCell<Vec<(EventKind, erk::Node)>>>;

/// Listen for clicks and focus on every element.
fn listen(app: &mut App) -> Seen {
    let seen: Seen = Rc::default();
    for element in app.query_all(None, "*").unwrap() {
        for kind in [EventKind::Click, EventKind::Focus] {
            let seen = seen.clone();
            app.on(element, kind, move |_, event| {
                seen.borrow_mut().push((event.kind, event.target))
            })
            .unwrap();
        }
    }
    seen
}

/// Start picking; what is picked goes into the returned list.
fn pick(app: &mut App) -> Rc<RefCell<Vec<erk::Node>>> {
    let picked: Rc<RefCell<Vec<erk::Node>>> = Rc::default();
    let into = picked.clone();
    app.pick(move |_, node| into.borrow_mut().push(node));
    picked
}

#[test]
fn a_press_picks_what_is_under_the_pointer_and_never_reaches_the_page() {
    let mut app = app();
    let (field, seen) = (node(&app, "#field"), listen(&mut app));
    assert!(!app.picking());
    let picked = pick(&mut app);
    assert!(app.picking());
    app.click(10.0, 50.0);
    app.tick(1);
    assert_eq!(*picked.borrow(), [field]);
    assert!(seen.borrow().is_empty(), "the page got {:?}", seen.borrow());
    assert!(!app.picking(), "a pick ends the mode");
    // The press that picked did not move the focus either.
    app.input(Input::Commit("x".to_owned()));
    assert_ne!(app.value(field).unwrap().as_deref(), Some("x"));

    // The page gets its clicks again.
    app.click(10.0, 50.0);
    assert!(seen.borrow().contains(&(EventKind::Click, field)));
    assert!(seen.borrow().contains(&(EventKind::Focus, field)));
    assert_eq!(picked.borrow().len(), 1);
}

#[test]
fn a_move_highlights_and_does_not_hover() {
    let mut app = app();
    let target = node(&app, "#box");
    let plain_style = app.computed_style(target).unwrap();
    let plain = app.frame().unwrap().rgba().to_vec();
    let highlighted = {
        let mut other = self::app();
        let target = node(&other, "#box");
        other.highlight(Some(target)).unwrap();
        other.tick(1);
        other.frame().unwrap().rgba().to_vec()
    };
    let _picked = pick(&mut app);
    pointer(&mut app, PointerKind::Move, PointerButton::None, 10.0, 10.0);
    app.tick(1);
    assert_eq!(
        app.computed_style(target).unwrap(),
        plain_style,
        "no :hover"
    );
    assert!(app.frame().unwrap().rgba() == highlighted.as_slice());
    pointer(&mut app, PointerKind::Leave, PointerButton::None, 0.0, 0.0);
    app.tick(2);
    assert!(app.frame().unwrap().rgba() == plain.as_slice());
}

#[test]
fn only_the_primary_button_picks_and_no_button_reaches_the_page() {
    let mut app = app();
    let (target, seen) = (node(&app, "#box"), listen(&mut app));
    let picked = pick(&mut app);
    for button in [PointerButton::Secondary, PointerButton::Middle] {
        pointer(&mut app, PointerKind::Down, button, 10.0, 10.0);
        pointer(&mut app, PointerKind::Up, button, 10.0, 10.0);
    }
    assert!(picked.borrow().is_empty());
    assert!(app.picking());
    // Outside the viewport there is nothing to pick.
    app.click(-5.0, 10.0);
    assert!(picked.borrow().is_empty());
    assert!(app.picking());
    app.click(10.0, 10.0);
    assert_eq!(*picked.borrow(), [target]);
    assert!(seen.borrow().is_empty(), "the page got {:?}", seen.borrow());
}

#[test]
fn the_release_after_a_pick_does_not_reach_the_page() {
    // A press picks; its release comes after the mode ended and must not
    // reach the page as half a click.
    let mut app = app();
    let (target, seen) = (node(&app, "#box"), listen(&mut app));
    pointer(
        &mut app,
        PointerKind::Down,
        PointerButton::Primary,
        10.0,
        10.0,
    );
    // A press on the page, then picking starts: its release is the page's.
    let picked = pick(&mut app);
    pointer(
        &mut app,
        PointerKind::Up,
        PointerButton::Primary,
        10.0,
        10.0,
    );
    assert!(app.picking());
    assert!(picked.borrow().is_empty());
    pointer(
        &mut app,
        PointerKind::Down,
        PointerButton::Primary,
        10.0,
        10.0,
    );
    assert_eq!(*picked.borrow(), [target]);
    pointer(
        &mut app,
        PointerKind::Up,
        PointerButton::Primary,
        10.0,
        10.0,
    );
    assert!(seen.borrow().is_empty(), "the page got {:?}", seen.borrow());
}

#[test]
fn cancelling_ends_the_mode_without_a_pick() {
    let mut app = app();
    let (target, seen) = (node(&app, "#box"), listen(&mut app));
    let plain = app.frame().unwrap().rgba().to_vec();
    let picked = pick(&mut app);
    pointer(&mut app, PointerKind::Move, PointerButton::None, 10.0, 10.0);
    app.tick(1);
    assert!(app.frame().unwrap().rgba() != plain.as_slice());
    app.cancel_pick();
    assert!(!app.picking());
    app.tick(2);
    assert!(
        app.frame().unwrap().rgba() == plain.as_slice(),
        "no highlight"
    );
    app.click(10.0, 10.0);
    assert!(picked.borrow().is_empty());
    assert!(seen.borrow().contains(&(EventKind::Click, target)));
}

#[test]
fn picking_again_replaces_the_callback() {
    let mut app = app();
    let target = node(&app, "#box");
    let first = pick(&mut app);
    let second = pick(&mut app);
    app.click(10.0, 10.0);
    assert!(first.borrow().is_empty());
    assert_eq!(*second.borrow(), [target]);
}

#[test]
fn the_callback_may_pick_again() {
    let mut app = app();
    let (target, field) = (node(&app, "#box"), node(&app, "#field"));
    let picked: Rc<RefCell<Vec<erk::Node>>> = Rc::default();
    let into = picked.clone();
    app.pick(move |cx, node| {
        into.borrow_mut().push(node);
        let into = into.clone();
        cx.pick(move |_, node| into.borrow_mut().push(node));
    });
    app.click(10.0, 10.0);
    assert!(app.picking());
    app.click(10.0, 50.0);
    assert!(!app.picking());
    assert_eq!(*picked.borrow(), [target, field]);
}

#[test]
fn the_picked_node_is_highlighted_and_a_new_document_ends_the_mode() {
    let mut app = app();
    let target = node(&app, "#box");
    let highlighted = {
        let mut other = self::app();
        let target = node(&other, "#box");
        other.highlight(Some(target)).unwrap();
        other.tick(1);
        other.frame().unwrap().rgba().to_vec()
    };
    let _picked = pick(&mut app);
    app.click(10.0, 10.0);
    app.tick(1);
    assert!(app.frame().unwrap().rgba() == highlighted.as_slice());
    let _ = app.highlight(Some(target));

    let picked = pick(&mut app);
    app.load_html(PAGE);
    assert!(!app.picking());
    app.tick(2);
    app.click(10.0, 10.0);
    assert!(picked.borrow().is_empty());
    assert_eq!(app.highlight(Some(target)), Err(Status::StaleNode));
}
