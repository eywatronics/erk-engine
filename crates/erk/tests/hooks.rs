//! The host's hooks in the loop (M7.2, p1-contract §7): input seen before
//! the page ([`App::intercept_input`]) and a hook after each turn
//! ([`App::on_turn`]), both with the whole app; with them the function
//! keys, `children` and `has_window` DevTools needs.

use std::cell::{Cell, RefCell};
use std::panic::{AssertUnwindSafe, catch_unwind};
use std::rc::Rc;

use erk::{
    App, Capacities, Cause, Config, EventKind, Input, Key, KeyInput, KeyState, Modifiers, Node,
    NodeKind, PointerButton, PointerInput, PointerKind, Status,
};

const PAGE: &str = r#"<body style="margin: 0">
<div id="box" style="width: 100px; height: 40px; background: rgb(10, 20, 30)"></div>
<p id="text" style="margin: 0">one</p>"#;

fn app() -> App {
    let mut app = App::headless(Config {
        width: 120,
        height: 80,
        system_fonts: false,
        ..Config::default()
    })
    .unwrap();
    app.load_html(PAGE);
    app.tick(0);
    app
}

fn node(app: &App, selector: &str) -> Node {
    app.query(None, selector).unwrap().unwrap()
}

fn key(key: Key, state: KeyState) -> Input {
    Input::Key(KeyInput {
        key,
        state,
        modifiers: Modifiers::default(),
    })
}

fn press(x: f32, y: f32) -> Input {
    Input::Pointer(PointerInput {
        kind: PointerKind::Down,
        x,
        y,
        button: PointerButton::Primary,
        modifiers: Modifiers::default(),
    })
}

/// The keys the page's body heard.
fn keys_heard(app: &mut App) -> Rc<RefCell<Vec<Key>>> {
    let heard: Rc<RefCell<Vec<Key>>> = Rc::default();
    let body = node(app, "body");
    let seen = heard.clone();
    app.on(body, EventKind::KeyDown, move |_, event| {
        seen.borrow_mut().extend(event.key.clone());
    })
    .unwrap();
    heard
}

fn png(app: &App) -> Vec<u8> {
    app.frame().expect("a frame").to_png().expect("pixels")
}

#[test]
fn a_hook_that_takes_input_keeps_it_from_the_page_and_later_hooks() {
    let mut app = app();
    let heard = keys_heard(&mut app);
    let asked: Rc<RefCell<Vec<&str>>> = Rc::default();
    let first = asked.clone();
    app.intercept_input(move |_, input| {
        first.borrow_mut().push("first");
        matches!(
            input,
            Input::Key(KeyInput {
                key: Key::Function(12),
                ..
            })
        )
    });
    let second = asked.clone();
    app.intercept_input(move |_, _| {
        second.borrow_mut().push("second");
        false
    });

    app.input(key(Key::Function(12), KeyState::Down));
    assert_eq!(*asked.borrow(), ["first"], "the first hook took it");
    assert!(
        heard.borrow().is_empty(),
        "the page heard a key a hook took"
    );

    asked.borrow_mut().clear();
    app.input(key(Key::Function(5), KeyState::Down));
    assert_eq!(*asked.borrow(), ["first", "second"], "in the order added");
    assert_eq!(*heard.borrow(), [Key::Function(5)], "a key no hook took");
}

#[test]
fn hooks_see_the_pointer_and_the_wheel_before_the_pick_mode() {
    let mut app = app();
    let box_ = node(&app, "#box");
    let wheels = Rc::new(Cell::new(0));
    let counted = wheels.clone();
    app.intercept_input(move |_, input| match input {
        Input::Wheel { dy, .. } => {
            counted.set(counted.get() + 1);
            *dy > 0.0
        }
        Input::Pointer(PointerInput { x, .. }) => *x < 10.0,
        _ => false,
    });
    let picked = Rc::new(Cell::new(None));
    let got = picked.clone();
    app.pick(move |_, node| got.set(Some(node)));

    app.input(Input::Wheel {
        dx: 0.0,
        dy: 5.0,
        x: 50.0,
        y: 20.0,
    });
    assert_eq!(wheels.get(), 1);
    // A press a hook takes never reaches the pick mode.
    app.input(press(5.0, 20.0));
    assert!(app.picking(), "the pick mode got a press a hook took");
    assert_eq!(picked.get(), None);
    // One it lets through picks.
    app.input(press(50.0, 20.0));
    assert_eq!(picked.get(), Some(box_));
}

#[test]
fn a_hook_may_attach_an_app_and_hooks_added_meanwhile_come_next() {
    let mut app = app();
    let attached = Rc::new(Cell::new(None));
    let got = attached.clone();
    let later = Rc::new(Cell::new(0));
    let ran = later.clone();
    app.intercept_input(move |app, input| {
        if !matches!(
            input,
            Input::Key(KeyInput {
                key: Key::Function(12),
                state: KeyState::Down,
                ..
            })
        ) {
            return false;
        }
        let mut tool = App::headless(Config {
            width: 40,
            height: 40,
            system_fonts: false,
            ..Config::default()
        })
        .unwrap();
        tool.load_html("<body style='background: rgb(0, 200, 0)'>");
        got.set(Some(app.attach(tool).unwrap()));
        let ran = ran.clone();
        app.intercept_input(move |_, _| {
            ran.set(ran.get() + 1);
            false
        });
        true
    });

    app.input(key(Key::Function(12), KeyState::Down));
    assert_eq!(
        later.get(),
        0,
        "a hook added during input waits for the next"
    );
    let id = attached.get().expect("the hook attached an app");
    app.tick(1);
    let tool = app.attached(id).expect("still attached");
    assert_eq!(&tool.frame().expect("painted").rgba()[..3], [0, 200, 0]);

    app.input(key(Key::Function(1), KeyState::Down));
    assert_eq!(later.get(), 1, "the hook added stays");
}

#[test]
fn input_given_to_an_attached_app_goes_through_its_hooks_not_its_owners() {
    let mut owner = app();
    let owner_saw = Rc::new(Cell::new(0));
    let counted = owner_saw.clone();
    owner.intercept_input(move |_, _| {
        counted.set(counted.get() + 1);
        false
    });
    let mut tool = app();
    let heard = keys_heard(&mut tool);
    let tool_saw = Rc::new(Cell::new(0));
    let counted = tool_saw.clone();
    tool.intercept_input(move |_, _| {
        counted.set(counted.get() + 1);
        true
    });
    let id = owner.attach(tool).unwrap();

    owner
        .input_attached(id, key(Key::Function(12), KeyState::Down))
        .unwrap();
    assert_eq!((owner_saw.get(), tool_saw.get()), (0, 1));
    assert!(heard.borrow().is_empty(), "the tool's hook took it");
}

#[test]
fn a_hooks_panic_comes_out_where_the_input_went_in_and_the_hooks_stay() {
    let mut app = app();
    let calls = Rc::new(Cell::new(0));
    let counted = calls.clone();
    app.intercept_input(move |_, _| {
        counted.set(counted.get() + 1);
        assert!(counted.get() > 1, "the first input panics");
        false
    });
    let panicked = catch_unwind(AssertUnwindSafe(|| {
        app.input(key(Key::Escape, KeyState::Down))
    }));
    assert!(panicked.is_err());
    app.input(key(Key::Escape, KeyState::Down));
    assert_eq!(calls.get(), 2, "the hook was lost to its panic");
}

#[test]
fn a_turn_hooks_panic_comes_out_of_the_turn_and_the_hooks_stay() {
    let mut app = app();
    let calls = Rc::new(Cell::new(0));
    let counted = calls.clone();
    app.on_turn(move |_| {
        counted.set(counted.get() + 1);
        assert!(counted.get() > 1, "the first turn panics");
    });
    let panicked = catch_unwind(AssertUnwindSafe(|| app.tick(1)));
    assert!(panicked.is_err());
    app.tick(2);
    // The hook stayed: the next turn runs it.
    assert_eq!(calls.get(), 2, "the hook was lost to its panic");
}

#[test]
fn a_turn_hook_runs_after_the_frame_and_sees_what_this_turn_changed() {
    let mut app = app();
    let box_ = node(&app, "#box");
    app.observe(Capacities::default());
    let seen: Rc<RefCell<Vec<Vec<Cause>>>> = Rc::default();
    let causes = seen.clone();
    app.on_turn(move |app| {
        let of_box = app
            .records()
            .unwrap()
            .causes
            .iter()
            .filter(|record| record.node == box_)
            .map(|record| record.cause)
            .collect();
        causes.borrow_mut().push(of_box);
    });

    app.set_attr(box_, "title", "changed").unwrap();
    app.tick(1);
    assert_eq!(seen.borrow().len(), 1, "one hook call a turn");
    assert!(
        seen.borrow()[0].contains(&Cause::Attribute),
        "the hook ran before this turn's frame: {:?}",
        seen.borrow()
    );
}

#[test]
fn what_a_turn_hook_changes_shows_in_the_same_turn() {
    let mut reference = app();
    let box_ = node(&reference, "#box");
    reference.highlight(Some(box_)).unwrap();
    reference.tick(1);

    let mut app = app();
    let box_ = node(&app, "#box");
    let calls = Rc::new(Cell::new(0));
    let counted = calls.clone();
    app.on_turn(move |app| {
        counted.set(counted.get() + 1);
        if counted.get() == 1 {
            app.highlight(Some(box_)).unwrap();
        }
    });
    app.tick(1);
    assert_eq!(calls.get(), 1);
    assert!(png(&app) == png(&reference), "the highlight waited a turn");
}

#[test]
fn a_turn_hook_runs_before_the_attached_apps_turns() {
    let mut reference = app();
    let text = node(&reference, "#text");
    reference.set_text(text, "two").unwrap();
    reference.tick(1);

    let mut owner = app();
    let id = owner.attach(app()).unwrap();
    owner.tick(1);
    owner.on_turn(move |owner| {
        let tool = owner.attached_mut(id).unwrap();
        let text = tool.query(None, "#text").unwrap().unwrap();
        tool.set_text(text, "two").unwrap();
    });
    owner.tick(2);
    let tool = owner.attached(id).unwrap();
    assert!(
        png(tool) == png(&reference),
        "the attached app was painted before the hook"
    );
}

#[test]
fn a_function_key_reaches_the_page_as_itself() {
    let mut app = app();
    let heard = keys_heard(&mut app);
    app.input(key(Key::Function(12), KeyState::Down));
    assert_eq!(*heard.borrow(), [Key::Function(12)]);
}

#[test]
fn children_are_child_at_in_one_call() {
    let mut app = app();
    let body = node(&app, "body");
    let walked: Vec<Node> = (0..app.child_count(body).unwrap())
        .map(|at| app.child_at(body, at).unwrap().unwrap())
        .collect();
    let children = app.children(body).unwrap();
    assert_eq!(children, walked);
    assert!(children.len() > 2, "text between the elements counts");
    assert_eq!(app.kind(children[1]).unwrap(), NodeKind::Element);
    assert!(app.children(children[0]).unwrap().is_empty());

    let text = node(&app, "#text");
    app.remove(text).unwrap();
    assert_eq!(app.children(text), Err(Status::StaleNode));
    assert!(!app.children(body).unwrap().contains(&text));
}

#[test]
fn an_app_says_whether_it_has_a_window() {
    assert!(!app().has_window());
    let windowed = App::new(Config {
        system_fonts: false,
        gpu: false,
        ..Config::default()
    })
    .unwrap();
    assert!(windowed.has_window());
}
