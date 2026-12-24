//! An app attached to another (M7.0, p1-contract §1.2): the owner's turns
//! drive it, input reaches only the document it was given to, and its
//! callbacks may get the owner's context with their own. Windowless here;
//! the windows are `tests/window.rs`'s.

use std::cell::Cell;
use std::rc::Rc;

use erk::{
    App, Config, EventKind, Input, Modifiers, Node, PointerButton, PointerInput, PointerKind,
    Status,
};

/// A button filling the top of the page, the page's colour below it.
fn page(colour: &str) -> String {
    format!(
        r#"<body style="margin: 0; background: {colour}">
        <button id="b" style="display: block; width: 100px; height: 20px">b</button>
        <p id="said" style="margin: 0">-</p>"#
    )
}

fn headless(colour: &str) -> App {
    let mut app = App::headless(Config {
        width: 100,
        height: 60,
        system_fonts: false,
        ..Config::default()
    })
    .unwrap();
    app.load_html(&page(colour));
    app
}

fn windowed() -> App {
    App::new(Config {
        system_fonts: false,
        gpu: false,
        ..Config::default()
    })
    .unwrap()
}

fn node(app: &App, selector: &str) -> Node {
    app.query(None, selector).unwrap().unwrap()
}

fn pixel(app: &App, x: usize, y: usize) -> [u8; 3] {
    let frame = app.frame().expect("a frame was painted");
    let at = (y * usize::from(frame.width()) + x) * 4;
    let rgba = frame.rgba();
    [rgba[at], rgba[at + 1], rgba[at + 2]]
}

fn click(x: f32, y: f32) -> [Input; 2] {
    [PointerKind::Down, PointerKind::Up].map(|kind| {
        Input::Pointer(PointerInput {
            kind,
            x,
            y,
            button: PointerButton::Primary,
            modifiers: Modifiers::default(),
        })
    })
}

/// Count `app`'s clicks on its button.
fn count_clicks(app: &mut App) -> Rc<Cell<u32>> {
    let count = Rc::new(Cell::new(0));
    let counted = Rc::clone(&count);
    let button = node(app, "#b");
    app.on(button, EventKind::Click, move |_, _| {
        counted.set(counted.get() + 1)
    })
    .unwrap();
    count
}

#[test]
fn an_owners_tick_paints_the_app_attached_to_it() {
    let mut owner = headless("#123456");
    let id = owner.attach(headless("#abcdef")).unwrap();
    owner.tick(0);
    assert_eq!(pixel(&owner, 50, 50), [0x12, 0x34, 0x56]);
    let attached = owner.attached(id).expect("still attached");
    assert_eq!(pixel(attached, 50, 50), [0xab, 0xcd, 0xef]);

    // A change to the attached document shows at the owner's next tick.
    let attached = owner.attached_mut(id).unwrap();
    let body = node(attached, "body");
    attached
        .set_style_property(body, "background", "#fedcba")
        .unwrap();
    owner.tick(1);
    assert_eq!(
        pixel(owner.attached(id).unwrap(), 50, 50),
        [0xfe, 0xdc, 0xba]
    );
}

#[test]
fn input_reaches_only_the_document_it_was_given_to() {
    let mut owner = headless("#123456");
    let mut attached = headless("#abcdef");
    // The same button at the same place in both.
    let (mine, theirs) = (count_clicks(&mut owner), count_clicks(&mut attached));
    let id = owner.attach(attached).unwrap();
    owner.tick(0);

    for input in click(50.0, 10.0) {
        owner.input_attached(id, input).unwrap();
    }
    assert_eq!((mine.get(), theirs.get()), (0, 1));

    for input in click(50.0, 10.0) {
        owner.input(input);
    }
    assert_eq!((mine.get(), theirs.get()), (1, 1));
}

#[test]
fn an_attached_apps_callbacks_get_the_owners_context_with_their_own() {
    let mut owner = headless("#123456");
    let said = node(&owner, "#said");
    let mut attached = headless("#abcdef");
    let button = node(&attached, "#b");
    attached
        .on_with_owner(button, EventKind::Click, move |cx, owner, event| {
            // Its own document, and the owner's, in one callback.
            cx.set_text(event.target, "clicked").unwrap();
            owner.set_text(said, "from the attached app").unwrap();
        })
        .unwrap();
    let id = owner.attach(attached).unwrap();
    owner.tick(0);

    for input in click(50.0, 10.0) {
        owner.input_attached(id, input).unwrap();
    }
    assert_eq!(owner.text(said).unwrap(), "from the attached app");
    let attached = owner.attached(id).unwrap();
    assert_eq!(attached.text(node(attached, "#b")).unwrap(), "clicked");
}

#[test]
fn a_callback_that_wants_an_owner_is_not_called_without_one() {
    let mut app = headless("#abcdef");
    let button = node(&app, "#b");
    let called = Rc::new(Cell::new(0));
    let seen = Rc::clone(&called);
    app.on_with_owner(button, EventKind::Click, move |_, _, _| {
        seen.set(seen.get() + 1)
    })
    .unwrap();
    // A plain subscription at the same node still runs.
    let plain = count_clicks(&mut app);
    app.tick(0);

    // Not attached: no owner to give it.
    app.click(50.0, 10.0);
    assert_eq!((called.get(), plain.get()), (0, 1));

    // Attached, but given input directly rather than through its owner.
    let mut owner = headless("#123456");
    let id = owner.attach(app).unwrap();
    owner.attached_mut(id).unwrap().click(50.0, 10.0);
    assert_eq!((called.get(), plain.get()), (0, 2));

    // Through its owner: called.
    for input in click(50.0, 10.0) {
        owner.input_attached(id, input).unwrap();
    }
    assert_eq!((called.get(), plain.get()), (1, 3));
}

#[test]
fn an_owners_ids_name_no_node_in_the_attached_app() {
    let mut owner = headless("#123456");
    let said = node(&owner, "#said");
    let id = owner.attach(headless("#abcdef")).unwrap();
    let attached = owner.attached_mut(id).unwrap();
    assert_eq!(attached.text(said), Err(Status::StaleNode));
}

#[test]
fn only_apps_of_one_kind_attach_and_only_one_level_deep() {
    // A window to a windowless app, a windowless app to a window.
    let mut owner = headless("#123456");
    assert_eq!(
        owner.attach(windowed()).err(),
        Some(Status::InvalidArgument)
    );
    let mut window = windowed();
    assert_eq!(
        window.attach(headless("#abcdef")).err(),
        Some(Status::InvalidArgument)
    );
    // Two windows: their owner's loop drives them both.
    assert!(window.attach(windowed()).is_ok());

    // An attached app has no apps of its own.
    let id = owner.attach(headless("#abcdef")).unwrap();
    let attached = owner.attached_mut(id).unwrap();
    assert_eq!(
        attached.attach(headless("#fedcba")).err(),
        Some(Status::InvalidArgument)
    );
    // Nor does an owner become attached.
    let mut other = headless("#000000");
    assert_eq!(other.attach(owner).err(), Some(Status::InvalidArgument));
}

#[test]
fn a_detached_app_is_the_hosts_again() {
    let mut owner = headless("#123456");
    let mut attached = headless("#abcdef");
    let theirs = count_clicks(&mut attached);
    let id = owner.attach(attached).unwrap();

    let mut app = owner.detach(id).expect("it was attached");
    assert!(owner.attached(id).is_none());
    assert_eq!(
        owner.input_attached(id, click(1.0, 1.0)[0].clone()),
        Err(Status::NotFound)
    );
    assert!(owner.detach(id).is_none());

    // It ticks and takes input as any app does, has apps of its own, and
    // attaches again.
    app.tick(0);
    app.click(50.0, 10.0);
    assert_eq!(theirs.get(), 1);
    let its_own = app.attach(headless("#000000")).unwrap();
    assert!(app.detach(its_own).is_some());
    let again = owner.attach(app).unwrap();
    assert_ne!(again, id);
}

#[test]
fn an_attached_window_is_run_only_by_its_owner() {
    let mut owner = windowed();
    let id = owner.attach(windowed()).unwrap();
    let attached = owner.attached_mut(id).unwrap();
    // Refused before any event loop is made: the process has one, the
    // owner's.
    let error = attached.run().unwrap_err();
    assert!(error.0.contains("owner"), "{error}");
    let error = attached.pump(None).unwrap_err();
    assert!(error.0.contains("owner"), "{error}");
}

#[test]
fn an_owners_next_turn_is_its_attached_apps_too() {
    let mut owner = headless("#123456");
    let mut attached = headless("#abcdef");
    attached.load_html(r#"<input id="field">"#);
    attached.tick(0);
    let field = node(&attached, "#field");
    attached.focus(field).unwrap();
    attached.tick(1);
    // The caret blinks in the attached app; nothing moves in the owner.
    let blink = attached.next_tick().expect("the caret blinks");
    assert_eq!(owner.next_tick(), None);
    let id = owner.attach(attached).unwrap();
    assert_eq!(owner.next_tick(), Some(blink));
    // The owner's tick at that time is the attached app's turn too.
    owner.tick(blink);
    assert!(owner.attached(id).unwrap().next_tick() > Some(blink));
}
