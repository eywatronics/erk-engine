//! The C ABI against p1-contract §11, called as C calls it.

use std::sync::atomic::{AtomicU32, Ordering};

use super::*;

fn s(text: &str) -> ErkStr {
    lent(text)
}

fn config(flags: u32) -> ErkConfig {
    ErkConfig {
        struct_size: size_of::<ErkConfig>() as u32,
        width: 200,
        height: 100,
        scale: 0.0,
        title: s(""),
        resource: None,
        resource_user_data: std::ptr::null_mut(),
        log: None,
        log_user_data: std::ptr::null_mut(),
        log_level: 0,
        flags,
    }
}

const HEADLESS: u32 = ERK_APP_HEADLESS | ERK_APP_EMBEDDED_FONTS;

fn app_with(html: &str) -> *mut ErkApp {
    let mut app = std::ptr::null_mut();
    assert_eq!(erk_app_create(&config(HEADLESS), &mut app), ERK_OK);
    assert_eq!(erk_load_html(app, s(html)), ERK_OK);
    assert_eq!(erk_app_tick(app, 0), ERK_OK);
    app
}

fn query(app: *mut ErkApp, selector: &str) -> ErkNodeId {
    let mut found = ERK_NODE_NONE;
    assert_eq!(
        erk_query(app, ERK_NODE_NONE, s(selector), &mut found),
        ERK_OK
    );
    assert_ne!(found, ERK_NODE_NONE, "{selector}");
    found
}

fn text_of(app: *mut ErkApp, node: ErkNodeId) -> Result<String, ErkStatus> {
    let mut buf = [0u8; 256];
    let mut len = 0;
    match erk_node_text(app, node, buf.as_mut_ptr().cast(), buf.len(), &mut len) {
        ERK_OK => Ok(String::from_utf8(buf[..len].to_vec()).unwrap()),
        status => Err(status),
    }
}

const PAGE: &str = r#"<body style="margin: 0"><button id="b" style="display: block; width: 100px; height: 40px">düğme</button><p id="p">metin</p>"#;

#[test]
fn the_abi_version_is_0_22() {
    assert_eq!(erk_abi_version(), 22);
}

#[test]
fn a_windowless_app_is_not_pumped_and_closing_it_does_nothing() {
    let app = app_with(PAGE);
    let mut running = 7;
    // As erk_app_run: no window to open.
    assert_eq!(erk_app_pump(app, 0, &mut running), ERK_ERR_PLATFORM);
    assert_eq!(running, 7, "left alone on failure");
    assert_eq!(
        erk_app_pump(app, 0, std::ptr::null_mut()),
        ERK_ERR_INVALID_ARGUMENT
    );
    assert_eq!(
        erk_app_pump(std::ptr::null_mut(), 0, &mut running),
        ERK_ERR_INVALID_ARGUMENT
    );
    assert_eq!(
        erk_app_close(std::ptr::null_mut()),
        ERK_ERR_INVALID_ARGUMENT
    );
    // Closing a windowless app leaves it working.
    assert_eq!(erk_app_close(app), ERK_OK);
    let p = query(app, "#p");
    assert_eq!(erk_node_set_text(app, p, s("açık")), ERK_OK);
    assert_eq!(erk_app_tick(app, 1), ERK_OK);
    assert_eq!(text_of(app, p).unwrap(), "açık");
    assert_eq!(erk_app_destroy(app), ERK_OK);
}

#[test]
fn transactions_nest_and_a_commit_needs_a_begin() {
    let app = app_with(PAGE);
    assert_eq!(erk_transaction_begin(app), ERK_OK);
    assert_eq!(erk_transaction_begin(app), ERK_OK);
    assert_eq!(erk_transaction_commit(app), ERK_OK);
    assert_eq!(erk_transaction_commit(app), ERK_OK);
    assert_eq!(erk_transaction_commit(app), ERK_ERR_INVALID_ARGUMENT);
    assert_eq!(
        erk_transaction_begin(std::ptr::null_mut()),
        ERK_ERR_INVALID_ARGUMENT
    );
    assert_eq!(erk_app_destroy(app), ERK_OK);
}

fn change(kind: u32, node: ErkNodeId, parent: ErkNodeId, name: &str, value: &str) -> ErkMutation {
    ErkMutation {
        struct_size: size_of::<ErkMutation>() as u32,
        kind,
        node,
        parent,
        before: ERK_NODE_NONE,
        name: s(name),
        value: s(value),
    }
}

#[test]
fn a_batch_is_applied_from_c_and_names_what_it_made() {
    let app = app_with(PAGE);
    let body = query(app, "body");
    let new = |at: u64| ERK_NEW_NODE + at;
    let mut batch = [
        change(ERK_MUTATION_CREATE_ELEMENT, 0, 0, "", "ul"),
        change(ERK_MUTATION_CREATE_ELEMENT, 0, 0, "", "li"),
        change(ERK_MUTATION_SET_TEXT, new(1), 0, "", "iki"),
        change(ERK_MUTATION_APPEND, new(1), new(0), "", ""),
        change(ERK_MUTATION_CREATE_ELEMENT, 0, 0, "", "li"),
        change(ERK_MUTATION_CREATE_TEXT, 0, 0, "", "bir"),
        change(ERK_MUTATION_APPEND, new(5), new(4), "", ""),
        change(ERK_MUTATION_INSERT_BEFORE, new(4), new(0), "", ""),
        change(ERK_MUTATION_SET_ATTR, new(0), 0, "id", "liste"),
        change(ERK_MUTATION_ADD_CLASS, new(4), 0, "", "ilk"),
        change(ERK_MUTATION_APPEND, new(0), body, "", ""),
    ];
    batch[7].before = new(1);
    let mut created = [7u64; 11];
    let mut failed_at = 99;
    assert_eq!(
        erk_apply(
            app,
            batch.as_ptr(),
            batch.len(),
            created.as_mut_ptr(),
            &mut failed_at
        ),
        ERK_OK
    );
    assert_eq!(failed_at, 99, "untouched on success");
    let list = query(app, "#liste");
    assert_eq!(created[0], list);
    assert_eq!(query(app, "li.ilk"), created[4]);
    assert_eq!(created[3], ERK_NODE_NONE);
    assert_eq!(text_of(app, list).unwrap(), "biriki");

    // query_all: all of them, or the count when they do not fit.
    let mut found = [ERK_NODE_NONE; 2];
    let mut len = 0;
    assert_eq!(
        erk_query_all(
            app,
            list,
            s("li"),
            found.as_mut_ptr(),
            found.len(),
            &mut len
        ),
        ERK_OK
    );
    assert_eq!((len, found), (2, [created[4], created[1]]));
    let mut one = [ERK_NODE_NONE; 1];
    assert_eq!(
        erk_query_all(app, ERK_NODE_NONE, s("li"), one.as_mut_ptr(), 1, &mut len),
        ERK_ERR_BUFFER_TOO_SMALL
    );
    assert_eq!((len, one), (2, [ERK_NODE_NONE]));
    assert_eq!(
        erk_query_all(
            app,
            ERK_NODE_NONE,
            s(".yok"),
            std::ptr::null_mut(),
            0,
            &mut len
        ),
        ERK_OK
    );
    assert_eq!(len, 0);

    // The first failure stops it and says where; the ones before stay.
    let failing = [
        change(ERK_MUTATION_CREATE_ELEMENT, 0, 0, "", "p"),
        change(ERK_MUTATION_APPEND, new(0), body, "", ""),
        // The body into its own paragraph.
        change(ERK_MUTATION_APPEND, body, new(0), "", ""),
        change(ERK_MUTATION_CREATE_ELEMENT, 0, 0, "", "hr"),
    ];
    assert_eq!(
        erk_apply(
            app,
            failing.as_ptr(),
            failing.len(),
            std::ptr::null_mut(),
            &mut failed_at
        ),
        ERK_ERR_INVALID_ARGUMENT
    );
    assert_eq!(failed_at, 2);
    assert_eq!(
        erk_query_all(
            app,
            ERK_NODE_NONE,
            s("hr"),
            std::ptr::null_mut(),
            0,
            &mut len
        ),
        ERK_OK
    );
    assert_eq!(len, 0, "nothing after the failure ran");
    // A kind it does not know is refused before anything runs.
    let unknown = [
        change(ERK_MUTATION_CREATE_ELEMENT, 0, 0, "", "hr"),
        change(99, 0, 0, "", ""),
    ];
    assert_eq!(
        erk_apply(
            app,
            unknown.as_ptr(),
            2,
            std::ptr::null_mut(),
            &mut failed_at
        ),
        ERK_ERR_INVALID_ARGUMENT
    );
    assert_eq!(failed_at, 1);
    assert_eq!(
        erk_query_all(
            app,
            ERK_NODE_NONE,
            s("hr"),
            std::ptr::null_mut(),
            0,
            &mut len
        ),
        ERK_OK
    );
    assert_eq!(len, 0);
    // A stale node is stale in a batch too.
    let stale = [change(ERK_MUTATION_REMOVE, list, 0, "", "")];
    assert_eq!(
        erk_apply(
            app,
            stale.as_ptr(),
            1,
            std::ptr::null_mut(),
            std::ptr::null_mut()
        ),
        ERK_OK
    );
    assert_eq!(
        erk_apply(app, stale.as_ptr(), 1, std::ptr::null_mut(), &mut failed_at),
        ERK_ERR_STALE_NODE
    );
    assert_eq!(failed_at, 0);
    assert_eq!(erk_app_destroy(app), ERK_OK);
}

/// The key and text of the last key event a subscription saw.
#[derive(Default)]
struct LastKey {
    key: AtomicU32,
    kind: AtomicU32,
    typed: std::sync::Mutex<String>,
}

#[allow(unsafe_code)] // SAFETY: a C callback; dereferences the test's LastKey and Erk's event.
unsafe extern "C" fn remember_key(user_data: *mut c_void, _: *mut ErkApp, event: *const ErkEvent) {
    // SAFETY: the test passes a live LastKey and Erk a live event whose
    // text it lends for the call.
    let (last, event) = unsafe { (&*user_data.cast::<LastKey>(), &*event) };
    // SAFETY: as above.
    let typed = unsafe { std::slice::from_raw_parts(event.text.ptr.cast::<u8>(), event.text.len) };
    last.key.store(event.key, Ordering::SeqCst);
    last.kind.store(event.kind, Ordering::SeqCst);
    *last.typed.lock().unwrap() = String::from_utf8(typed.to_vec()).unwrap();
}

fn style_property_of(app: *mut ErkApp, node: ErkNodeId, name: &str) -> Result<String, ErkStatus> {
    let mut buf = [0u8; 64];
    let mut len = 0;
    match erk_node_style_property(
        app,
        node,
        s(name),
        buf.as_mut_ptr().cast(),
        buf.len(),
        &mut len,
    ) {
        ERK_OK => Ok(String::from_utf8(buf[..len].to_vec()).unwrap()),
        status => Err(status),
    }
}

#[test]
fn one_inline_style_property_is_set_read_and_removed_from_c() {
    let app = app_with("<p id=p style='color: blue'>x</p>");
    let p = query(app, "#p");
    assert_eq!(
        erk_node_set_style_property(app, p, s("margin"), s("4px 8px")),
        ERK_OK
    );
    assert_eq!(style_property_of(app, p, "margin-left").unwrap(), "8px");
    assert_eq!(style_property_of(app, p, "color").unwrap(), "blue");
    // What the property does not take, or a name Erk does not know:
    // refused, and nothing changes.
    assert_eq!(
        erk_node_set_style_property(app, p, s("width"), s("red")),
        ERK_ERR_INVALID_ARGUMENT
    );
    assert_eq!(
        erk_node_set_style_property(app, p, s("colour"), s("red")),
        ERK_ERR_INVALID_ARGUMENT
    );
    assert_eq!(style_property_of(app, p, "width"), Err(ERK_ERR_NOT_FOUND));
    assert_eq!(erk_node_remove_style_property(app, p, s("margin")), ERK_OK);
    assert_eq!(
        style_property_of(app, p, "margin-left"),
        Err(ERK_ERR_NOT_FOUND)
    );
    // And in a batch.
    let mut batch = [
        change(ERK_MUTATION_SET_STYLE_PROPERTY, p, 0, "width", "10px"),
        change(ERK_MUTATION_REMOVE_STYLE_PROPERTY, p, 0, "color", ""),
    ];
    let mut failed_at = usize::MAX;
    assert_eq!(
        erk_apply(
            app,
            batch.as_mut_ptr(),
            batch.len(),
            std::ptr::null_mut(),
            &mut failed_at
        ),
        ERK_OK
    );
    assert_eq!(style_property_of(app, p, "width").unwrap(), "10px");
    assert_eq!(style_property_of(app, p, "color"), Err(ERK_ERR_NOT_FOUND));
    assert_eq!(erk_app_tick(app, 16_000_000), ERK_OK);
    assert_eq!(erk_app_destroy(app), ERK_OK);
}

#[test]
fn a_key_event_names_its_key_and_what_it_typed() {
    let app = app_with(PAGE);
    let last = LastKey::default();
    let mut subscription = 0;
    let user_data = std::ptr::from_ref(&last).cast_mut().cast();
    for kind in [ERK_EVENT_KEY_DOWN, ERK_EVENT_KEY_UP] {
        assert_eq!(
            erk_on(
                app,
                query(app, "body"),
                kind,
                Some(remember_key),
                user_data,
                None,
                &mut subscription
            ),
            ERK_OK
        );
    }
    let key = |kind, key, text| ErkInput {
        struct_size: size_of::<ErkInput>() as u32,
        kind,
        x: 0.0,
        y: 0.0,
        dx: 0.0,
        dy: 0.0,
        button: 0,
        key,
        text: s(text),
        modifiers: 0,
        caret: 0,
    };
    let seen = || {
        (
            last.kind.load(Ordering::SeqCst),
            last.key.load(Ordering::SeqCst),
            last.typed.lock().unwrap().clone(),
        )
    };
    assert_eq!(
        erk_app_input(app, &key(ERK_INPUT_KEY_DOWN, ERK_KEY_CHARACTER, "ğ")),
        ERK_OK
    );
    assert_eq!(
        seen(),
        (ERK_EVENT_KEY_DOWN, ERK_KEY_CHARACTER, "ğ".to_owned())
    );
    assert_eq!(
        erk_app_input(app, &key(ERK_INPUT_KEY_UP, ERK_KEY_ESCAPE, "")),
        ERK_OK
    );
    assert_eq!(seen(), (ERK_EVENT_KEY_UP, ERK_KEY_ESCAPE, String::new()));
    assert_eq!(
        erk_app_input(app, &key(ERK_INPUT_KEY_DOWN, ERK_KEY_BACKSPACE, "")),
        ERK_OK
    );
    assert_eq!(
        seen(),
        (ERK_EVENT_KEY_DOWN, ERK_KEY_BACKSPACE, String::new())
    );
    // The keys that edit text and move in it come back as they went in.
    for code in [
        ERK_KEY_DELETE,
        ERK_KEY_ARROW_LEFT,
        ERK_KEY_ARROW_RIGHT,
        ERK_KEY_ARROW_UP,
        ERK_KEY_ARROW_DOWN,
        ERK_KEY_HOME,
        ERK_KEY_END,
    ] {
        assert_eq!(
            erk_app_input(app, &key(ERK_INPUT_KEY_DOWN, code, "")),
            ERK_OK
        );
        assert_eq!(seen(), (ERK_EVENT_KEY_DOWN, code, String::new()), "{code}");
    }
    // The function keys too, with values of their own since ABI 22.
    for code in [ERK_KEY_F1, ERK_KEY_F2, ERK_KEY_F12, ERK_KEY_F24] {
        assert_eq!(
            erk_app_input(app, &key(ERK_INPUT_KEY_DOWN, code, "")),
            ERK_OK
        );
        assert_eq!(seen(), (ERK_EVENT_KEY_DOWN, code, String::new()), "{code}");
    }
    assert_eq!(ERK_KEY_F24, ERK_KEY_F1 + 23);
    assert_eq!(
        erk_app_input(app, &key(ERK_INPUT_KEY_DOWN, ERK_KEY_F24 + 1, "")),
        ERK_ERR_INVALID_ARGUMENT
    );
    assert_eq!(erk_app_destroy(app), ERK_OK);
}

#[test]
fn the_hosts_clipboard_is_used_from_c_and_let_go_once() {
    #[derive(Default)]
    struct Board {
        written: std::sync::Mutex<String>,
        destroyed: AtomicU32,
    }
    #[allow(unsafe_code)] // SAFETY: called by Erk with the Board it was given, alive for the test.
    unsafe extern "C" fn read(_: *mut c_void, text: *mut ErkStr) -> ErkStatus {
        static PASTED: &str = "yapıştır";
        // SAFETY: Erk gives a writable ErkStr for the call.
        unsafe { *text = lent(PASTED) };
        ERK_OK
    }
    #[allow(unsafe_code)] // SAFETY: called by Erk with the Board it was given, alive for the test.
    unsafe extern "C" fn write(user_data: *mut c_void, text: ErkStr) {
        // SAFETY: user_data is the test's Board.
        let board = unsafe { &*user_data.cast::<Board>() };
        *board.written.lock().unwrap() = super::text(text).unwrap();
    }
    #[allow(unsafe_code)] // SAFETY: called by Erk with the Board it was given, alive for the test.
    unsafe extern "C" fn destroy(user_data: *mut c_void) {
        // SAFETY: user_data is the test's Board.
        let board = unsafe { &*user_data.cast::<Board>() };
        board.destroyed.fetch_add(1, Ordering::SeqCst);
    }
    let board = Board::default();
    let user_data = std::ptr::from_ref(&board).cast_mut().cast();
    let app = app_with("<input id=t value=metin>");
    // Both functions are required; a refused clipboard leaves user_data.
    assert_eq!(
        erk_app_set_clipboard(app, Some(read), None, user_data, Some(destroy)),
        ERK_ERR_INVALID_ARGUMENT
    );
    assert_eq!(board.destroyed.load(Ordering::SeqCst), 0);
    assert_eq!(
        erk_app_set_clipboard(app, Some(read), Some(write), user_data, Some(destroy)),
        ERK_OK
    );
    let press = |key, text: &str, modifiers| ErkInput {
        struct_size: size_of::<ErkInput>() as u32,
        kind: ERK_INPUT_KEY_DOWN,
        x: 0.0,
        y: 0.0,
        dx: 0.0,
        dy: 0.0,
        button: 0,
        key,
        text: s(text),
        modifiers,
        caret: 0,
    };
    assert_eq!(erk_app_input(app, &press(ERK_KEY_TAB, "", 0)), ERK_OK);
    for letter in ["a", "c", "v"] {
        assert_eq!(
            erk_app_input(app, &press(ERK_KEY_CHARACTER, letter, ERK_MOD_CONTROL)),
            ERK_OK
        );
    }
    assert_eq!(*board.written.lock().unwrap(), "metin");
    let mut buf = [0u8; 32];
    let mut len = 0;
    assert_eq!(
        erk_node_value(
            app,
            query(app, "#t"),
            buf.as_mut_ptr().cast(),
            buf.len(),
            &mut len
        ),
        ERK_OK
    );
    assert_eq!(&buf[..len], "yapıştır".as_bytes());
    assert_eq!(erk_app_destroy(app), ERK_OK);
    assert_eq!(board.destroyed.load(Ordering::SeqCst), 1);
}

#[test]
fn the_next_tick_is_the_carets_blink() {
    let app = app_with("<input id=t value=a>");
    let mut next = 0;
    assert_eq!(erk_app_next_tick(app, &mut next), ERK_ERR_NOT_FOUND);
    assert_eq!(erk_app_tick(app, 7), ERK_OK);
    let tab = ErkInput {
        struct_size: size_of::<ErkInput>() as u32,
        kind: ERK_INPUT_KEY_DOWN,
        x: 0.0,
        y: 0.0,
        dx: 0.0,
        dy: 0.0,
        button: 0,
        key: ERK_KEY_TAB,
        text: s(""),
        modifiers: 0,
        caret: 0,
    };
    assert_eq!(erk_app_input(app, &tab), ERK_OK);
    assert_eq!(erk_app_next_tick(app, &mut next), ERK_OK);
    assert_eq!(next, 7 + 500_000_000);
    assert_eq!(
        erk_app_next_tick(app, std::ptr::null_mut()),
        ERK_ERR_INVALID_ARGUMENT
    );
    assert_eq!(erk_app_destroy(app), ERK_OK);
}

#[test]
fn the_caret_rect_is_read_after_a_tick() {
    let app = app_with("<input id=t value=a><button>b</button>");
    let empty = || ErkRect {
        struct_size: size_of::<ErkRect>() as u32,
        x: 0.0,
        y: 0.0,
        width: 0.0,
        height: 0.0,
    };
    let mut rect = empty();
    assert_eq!(erk_app_caret_rect(app, &mut rect), ERK_ERR_NOT_FOUND);
    let tab = ErkInput {
        struct_size: size_of::<ErkInput>() as u32,
        kind: ERK_INPUT_KEY_DOWN,
        x: 0.0,
        y: 0.0,
        dx: 0.0,
        dy: 0.0,
        button: 0,
        key: ERK_KEY_TAB,
        text: s(""),
        modifiers: 0,
        caret: 0,
    };
    assert_eq!(erk_app_input(app, &tab), ERK_OK);
    assert_eq!(erk_app_tick(app, 1), ERK_OK);
    assert_eq!(erk_app_caret_rect(app, &mut rect), ERK_OK);
    // One pixel wide, a line tall, inside the field.
    let mut field = ErkBox {
        struct_size: size_of::<ErkBox>() as u32,
        x: 0.0,
        y: 0.0,
        width: 0.0,
        height: 0.0,
        margin: [0.0; 4],
        border: [0.0; 4],
        padding: [0.0; 4],
    };
    assert_eq!(erk_node_box(app, query(app, "#t"), &mut field), ERK_OK);
    assert_eq!(rect.width, 1.0);
    assert!(rect.height > 10.0);
    assert!(rect.x > field.x && rect.x < field.x + field.width);
    assert!(rect.y >= field.y && rect.y + rect.height <= field.y + field.height);
    // An older, smaller structure gets what it has room for.
    let mut short = empty();
    short.struct_size = (size_of::<u32>() + 2 * size_of::<f32>()) as u32;
    assert_eq!(erk_app_caret_rect(app, &mut short), ERK_OK);
    assert_eq!((short.x, short.y, short.width), (rect.x, rect.y, 0.0));
    assert_eq!(
        erk_app_caret_rect(app, std::ptr::null_mut()),
        ERK_ERR_INVALID_ARGUMENT
    );
    assert_eq!(erk_app_destroy(app), ERK_OK);
}

/// The status of the last `erk_event_prevent_default` a callback called.
static PREVENTED: std::sync::atomic::AtomicI32 = std::sync::atomic::AtomicI32::new(-1);

#[allow(unsafe_code)] // SAFETY: a C callback; reads nothing through its pointers.
unsafe extern "C" fn prevent(_: *mut c_void, app: *mut ErkApp, _: *const ErkEvent) {
    PREVENTED.store(erk_event_prevent_default(app), Ordering::SeqCst);
}

#[allow(unsafe_code)] // SAFETY: a C callback; dereferences the test's counter.
unsafe extern "C" fn count(user_data: *mut c_void, _: *mut ErkApp, _: *const ErkEvent) {
    // SAFETY: the test passes a live AtomicU32 that outlives the app.
    let clicks = unsafe { &*user_data.cast::<AtomicU32>() };
    clicks.fetch_add(1, Ordering::SeqCst);
}

#[test]
fn a_key_prevented_from_c_does_nothing_by_default() {
    let app = app_with(PAGE);
    let button = query(app, "#b");
    // Only inside a callback.
    assert_eq!(erk_event_prevent_default(app), ERK_ERR_INVALID_ARGUMENT);
    let clicks = AtomicU32::new(0);
    let mut subscription = 0;
    let clicks_data = std::ptr::from_ref(&clicks).cast_mut().cast();
    assert_eq!(
        erk_on(
            app,
            button,
            ERK_EVENT_CLICK,
            Some(count),
            clicks_data,
            None,
            &mut subscription
        ),
        ERK_OK
    );
    let key = |key| ErkInput {
        struct_size: size_of::<ErkInput>() as u32,
        kind: ERK_INPUT_KEY_DOWN,
        x: 0.0,
        y: 0.0,
        dx: 0.0,
        dy: 0.0,
        button: 0,
        key,
        text: s(""),
        modifiers: 0,
        caret: 0,
    };
    // Tab focuses the button; then Enter, prevented, clicks nothing.
    assert_eq!(erk_app_input(app, &key(ERK_KEY_TAB)), ERK_OK);
    let mut preventing = 0;
    assert_eq!(
        erk_on(
            app,
            button,
            ERK_EVENT_KEY_DOWN,
            Some(prevent),
            std::ptr::null_mut(),
            None,
            &mut preventing
        ),
        ERK_OK
    );
    assert_eq!(erk_app_input(app, &key(ERK_KEY_ENTER)), ERK_OK);
    assert_eq!(PREVENTED.load(Ordering::SeqCst), ERK_OK);
    assert_eq!(clicks.load(Ordering::SeqCst), 0);
    assert_eq!(erk_off(app, preventing), ERK_OK);
    assert_eq!(erk_app_input(app, &key(ERK_KEY_ENTER)), ERK_OK);
    assert_eq!(clicks.load(Ordering::SeqCst), 1);
    assert_eq!(erk_app_destroy(app), ERK_OK);
}

#[test]
fn a_document_is_built_from_c() {
    let app = app_with(PAGE);
    let body = query(app, "body");
    let (mut list, mut item, mut text) = (ERK_NODE_NONE, ERK_NODE_NONE, ERK_NODE_NONE);
    assert_eq!(erk_node_create(app, s("UL"), &mut list), ERK_OK);
    assert_eq!(erk_node_create(app, s("li"), &mut item), ERK_OK);
    assert_eq!(erk_text_create(app, s("bir"), &mut text), ERK_OK);
    assert_eq!(erk_node_append(app, item, text), ERK_OK);
    assert_eq!(
        erk_node_insert_before(app, list, item, ERK_NODE_NONE),
        ERK_OK
    );
    assert_eq!(erk_node_append(app, body, list), ERK_OK);
    assert_eq!(query(app, "body > ul > li"), item);
    assert_eq!(text_of(app, list).unwrap(), "bir");
    // Attributes and classes.
    assert_eq!(erk_node_set_attr(app, item, s("data-n"), s("1")), ERK_OK);
    assert_eq!(erk_node_add_class(app, item, s("yeni")), ERK_OK);
    let mut has = 0;
    assert_eq!(erk_node_has_class(app, item, s("yeni"), &mut has), ERK_OK);
    assert_eq!(has, 1);
    assert_eq!(erk_node_remove_class(app, item, s("yeni")), ERK_OK);
    assert_eq!(erk_node_has_class(app, item, s("yeni"), &mut has), ERK_OK);
    assert_eq!(has, 0);
    let mut buf = [0u8; 8];
    let mut len = 0;
    assert_eq!(
        erk_node_attr(
            app,
            item,
            s("data-n"),
            buf.as_mut_ptr().cast(),
            buf.len(),
            &mut len
        ),
        ERK_OK
    );
    assert_eq!(&buf[..len], b"1");
    assert_eq!(erk_node_remove_attr(app, item, s("data-n")), ERK_OK);
    assert_eq!(
        erk_node_remove_attr(app, item, s("data-n")),
        ERK_ERR_NOT_FOUND
    );
    assert_eq!(
        erk_node_attr(
            app,
            item,
            s("data-n"),
            buf.as_mut_ptr().cast(),
            buf.len(),
            &mut len
        ),
        ERK_ERR_NOT_FOUND
    );
    // What DOM refuses, and bad names.
    assert_eq!(erk_node_append(app, item, list), ERK_ERR_INVALID_ARGUMENT);
    let mut bad = ERK_NODE_NONE;
    assert_eq!(
        erk_node_create(app, s("a b"), &mut bad),
        ERK_ERR_INVALID_ARGUMENT
    );
    // Removed: stale everywhere.
    assert_eq!(erk_node_remove(app, list), ERK_OK);
    assert_eq!(erk_node_append(app, body, item), ERK_ERR_STALE_NODE);
    assert_eq!(text_of(app, text), Err(ERK_ERR_STALE_NODE));
    let mut root = ERK_NODE_NONE;
    assert_eq!(erk_document_root(app, &mut root), ERK_OK);
    assert_eq!(erk_node_remove(app, root), ERK_ERR_INVALID_ARGUMENT);
    assert_eq!(erk_app_destroy(app), ERK_OK);
}

#[test]
fn an_input_methods_composition_and_text_come_from_c() {
    let app = app_with("<input id=t value=ab><button>b</button>");
    let t = query(app, "#t");
    let value = || {
        let mut buf = [0u8; 32];
        let mut len = 0;
        assert_eq!(
            erk_node_value(app, t, buf.as_mut_ptr().cast(), buf.len(), &mut len),
            ERK_OK
        );
        String::from_utf8(buf[..len].to_vec()).unwrap()
    };
    let input = |kind, key, text: &'static str, caret| ErkInput {
        struct_size: size_of::<ErkInput>() as u32,
        kind,
        x: 0.0,
        y: 0.0,
        dx: 0.0,
        dy: 0.0,
        button: 0,
        key,
        text: s(text),
        modifiers: 0,
        caret,
    };
    assert_eq!(
        erk_app_input(app, &input(ERK_INPUT_KEY_DOWN, ERK_KEY_TAB, "", 0)),
        ERK_OK
    );
    // Composed: shown, not typed; past its end the caret is at its end.
    assert_eq!(
        erk_app_input(app, &input(ERK_INPUT_PREEDIT, 0, "か", u32::MAX)),
        ERK_OK
    );
    assert_eq!(erk_app_tick(app, 1), ERK_OK);
    assert_eq!(value(), "ab");
    // Committed: typed in.
    assert_eq!(
        erk_app_input(app, &input(ERK_INPUT_COMMIT, 0, "仮名", 0)),
        ERK_OK
    );
    assert_eq!(value(), "ab仮名");
    // Text that is not UTF-8 is refused.
    let mut bad = input(ERK_INPUT_COMMIT, 0, "", 0);
    bad.text = ErkStr {
        ptr: b"\xff".as_ptr().cast(),
        len: 1,
    };
    assert_eq!(erk_app_input(app, &bad), ERK_ERR_INVALID_ARGUMENT);
    assert_eq!(value(), "ab仮名");
    assert_eq!(erk_app_destroy(app), ERK_OK);
}

#[test]
fn values_and_checkedness_are_read_and_set_from_c() {
    let app = app_with(
        "<input id=t value=eski><select id=s><option>a<option value=b>B</select>\
         <input type=radio name=r id=r1 checked><input type=radio name=r id=r2>",
    );
    let value_of = |node| {
        let mut buf = [0u8; 16];
        let mut len = 0;
        match erk_node_value(app, node, buf.as_mut_ptr().cast(), buf.len(), &mut len) {
            ERK_OK => Ok(String::from_utf8(buf[..len].to_vec()).unwrap()),
            status => Err(status),
        }
    };
    let checked_of = |node| {
        let mut out = 7;
        match erk_node_checked(app, node, &mut out) {
            ERK_OK => Ok(out),
            status => Err(status),
        }
    };
    let (t, select, r1, r2) = (
        query(app, "#t"),
        query(app, "#s"),
        query(app, "#r1"),
        query(app, "#r2"),
    );
    assert_eq!(value_of(t).as_deref(), Ok("eski"));
    assert_eq!(erk_node_set_value(app, t, s("yeni")), ERK_OK);
    assert_eq!(value_of(t).as_deref(), Ok("yeni"));
    assert_eq!(value_of(select).as_deref(), Ok("a"));
    assert_eq!(erk_node_set_value(app, select, s("b")), ERK_OK);
    assert_eq!(value_of(select).as_deref(), Ok("b"));
    assert_eq!(checked_of(r1), Ok(1));
    assert_eq!(erk_node_set_checked(app, r2, 1), ERK_OK);
    assert_eq!((checked_of(r1), checked_of(r2)), (Ok(0), Ok(1)));
    assert_eq!(erk_node_set_checked(app, r2, 2), ERK_ERR_INVALID_ARGUMENT);
    assert_eq!(checked_of(r2), Ok(1));
    // An element without a value or checkedness.
    let body = query(app, "body");
    assert_eq!(value_of(body), Err(ERK_ERR_NOT_FOUND));
    assert_eq!(checked_of(t), Err(ERK_ERR_NOT_FOUND));
    assert_eq!(
        erk_node_set_value(app, body, s("x")),
        ERK_ERR_INVALID_ARGUMENT
    );
    assert_eq!(erk_node_set_checked(app, t, 1), ERK_ERR_INVALID_ARGUMENT);
    assert_eq!(
        erk_node_checked(app, r1, std::ptr::null_mut()),
        ERK_ERR_INVALID_ARGUMENT
    );
    assert_eq!(erk_app_destroy(app), ERK_OK);
}

#[test]
fn removing_a_subscribed_node_runs_its_destroy_once() {
    let app = app_with(PAGE);
    let counts = Counts::default();
    let mut subscription = 0;
    let user_data = std::ptr::from_ref(&counts).cast_mut().cast();
    let button = query(app, "#b");
    assert_eq!(
        erk_on(
            app,
            button,
            ERK_EVENT_CLICK,
            Some(count_click),
            user_data,
            Some(count_destroy),
            &mut subscription
        ),
        ERK_OK
    );
    assert_eq!(erk_node_remove(app, button), ERK_OK);
    assert_eq!(counts.destroyed.load(Ordering::SeqCst), 1);
    assert_eq!(erk_off(app, subscription), ERK_ERR_NOT_FOUND);
    assert_eq!(erk_app_destroy(app), ERK_OK);
    assert_eq!(counts.destroyed.load(Ordering::SeqCst), 1);
}

/// An app pointer, carried to another thread for a call there.
struct Carried(*mut ErkApp);
// SAFETY: the test calls from the other thread only what must refuse it,
// or the thread-safe functions.
#[allow(unsafe_code)]
unsafe impl Send for Carried {}

#[test]
fn a_call_from_another_thread_does_nothing() {
    let app = app_with(PAGE);
    let p = query(app, "#p");
    let carried = Carried(app);
    let statuses = std::thread::spawn(move || {
        let app = carried;
        let mut out = ERK_NODE_NONE;
        let mut running = 0;
        [
            erk_load_html(app.0, s("<p>başka</p>")),
            erk_node_set_text(app.0, p, s("değişti")),
            erk_query(app.0, ERK_NODE_NONE, s("p"), &mut out),
            erk_app_tick(app.0, 1),
            erk_app_pump(app.0, 0, &mut running),
            erk_app_close(app.0),
            erk_app_destroy(app.0),
        ]
    })
    .join()
    .unwrap();
    assert_eq!(statuses, [ERK_ERR_WRONG_THREAD; 7]);
    assert_eq!(text_of(app, p).unwrap(), "metin");
    assert_eq!(erk_app_destroy(app), ERK_OK);
}

static POSTED_RAN: AtomicU32 = AtomicU32::new(0);
static POSTED_DESTROYED: AtomicU32 = AtomicU32::new(0);

#[allow(unsafe_code)] // SAFETY: a C callback; reads only what the test passed.
unsafe extern "C" fn posted(user_data: *mut c_void, app: *mut ErkApp) {
    let node = user_data as ErkNodeId;
    assert_eq!(erk_node_set_text(app, node, s("arka plandan")), ERK_OK);
    // The loop may not run inside a callback; closing the window may.
    assert_eq!(erk_app_tick(app, 9), ERK_ERR_REENTRANT);
    let mut running = 0;
    assert_eq!(erk_app_pump(app, 0, &mut running), ERK_ERR_REENTRANT);
    assert_eq!(erk_app_destroy(app), ERK_ERR_REENTRANT);
    assert_eq!(erk_app_close(app), ERK_OK);
    POSTED_RAN.fetch_add(1, Ordering::SeqCst);
}

#[allow(unsafe_code)] // SAFETY: a C callback; touches no pointer.
unsafe extern "C" fn posted_destroy(_: *mut c_void) {
    POSTED_DESTROYED.fetch_add(1, Ordering::SeqCst);
}

#[test]
fn work_posted_from_another_thread_runs_on_the_ui_thread_and_is_destroyed_once() {
    let app = app_with(PAGE);
    let p = query(app, "#p");
    let carried = Carried(app);
    let status = std::thread::spawn(move || {
        let app = carried;
        erk_app_post(app.0, Some(posted), p as *mut c_void, Some(posted_destroy))
    })
    .join()
    .unwrap();
    assert_eq!(status, ERK_OK);
    assert_eq!(POSTED_RAN.load(Ordering::SeqCst), 0, "not before the tick");
    assert_eq!(erk_app_tick(app, 1), ERK_OK);
    assert_eq!(POSTED_RAN.load(Ordering::SeqCst), 1);
    assert_eq!(POSTED_DESTROYED.load(Ordering::SeqCst), 1);
    assert_eq!(text_of(app, p).unwrap(), "arka plandan");
    assert_eq!(erk_app_destroy(app), ERK_OK);
    assert_eq!(POSTED_DESTROYED.load(Ordering::SeqCst), 1, "once");
}

#[test]
fn another_apps_ids_are_stale_and_zero_is_no_node() {
    let (one, two) = (app_with(PAGE), app_with(PAGE));
    let p = query(one, "#p");
    assert_eq!(text_of(two, p), Err(ERK_ERR_STALE_NODE));
    assert_eq!(text_of(one, ERK_NODE_NONE), Err(ERK_ERR_INVALID_ARGUMENT));
    assert_eq!(erk_app_destroy(one), ERK_OK);
    // A destroyed app's ids are stale in a new one.
    let three = app_with(PAGE);
    assert_eq!(text_of(three, p), Err(ERK_ERR_STALE_NODE));
    for app in [two, three] {
        assert_eq!(erk_app_destroy(app), ERK_OK);
    }
}

#[test]
fn a_panic_poisons_the_app_and_only_destroy_works() {
    let app = app_with(PAGE);
    // What any exported function does when the engine panics under it.
    assert_eq!(
        guard(app, Calls::Document, |_| panic!("injected")),
        ERK_ERR_PANIC
    );
    let mut out = ERK_NODE_NONE;
    assert_eq!(
        erk_query(app, ERK_NODE_NONE, s("p"), &mut out),
        ERK_ERR_POISONED
    );
    assert_eq!(erk_app_tick(app, 1), ERK_ERR_POISONED);
    assert_eq!(erk_app_destroy(app), ERK_OK);
}

#[test]
fn a_null_app_and_bad_text_are_invalid_arguments() {
    assert_eq!(
        erk_load_html(std::ptr::null_mut(), s("")),
        ERK_ERR_INVALID_ARGUMENT
    );
    let app = app_with(PAGE);
    let invalid = [0xff_u8, 0xfe];
    let bad = ErkStr {
        ptr: invalid.as_ptr().cast(),
        len: invalid.len(),
    };
    assert_eq!(erk_load_html(app, bad), ERK_ERR_INVALID_ARGUMENT);
    let dangling = ErkStr {
        ptr: std::ptr::null(),
        len: 3,
    };
    assert_eq!(erk_load_html(app, dangling), ERK_ERR_INVALID_ARGUMENT);
    // The document is the one before.
    assert_eq!(text_of(app, query(app, "#p")).unwrap(), "metin");
    assert_eq!(erk_app_destroy(app), ERK_OK);
}

#[test]
fn a_short_structure_is_read_and_written_as_far_as_it_goes() {
    // A config from an older header: only struct_size, width and height.
    let mut short = config(0);
    short.struct_size = offset_of!(ErkConfig, scale) as u32;
    // Fields past the size are not read: a headless flag there is ignored,
    // so this is a windowed app, never run.
    short.flags = HEADLESS;
    let mut app = std::ptr::null_mut();
    assert_eq!(erk_app_create(&short, &mut app), ERK_OK);
    assert_eq!(erk_app_tick(app, 0), ERK_OK);
    let mut frame = ErkFrame {
        struct_size: size_of::<ErkFrame>() as u32,
        width: 0,
        height: 0,
        rgba: std::ptr::null(),
        len: 0,
    };
    assert_eq!(
        erk_app_frame(app, &mut frame),
        ERK_ERR_NOT_FOUND,
        "no window, no frame"
    );
    assert_eq!(erk_app_destroy(app), ERK_OK);
    // Too short for the size itself.
    short.struct_size = 2;
    assert_eq!(erk_app_create(&short, &mut app), ERK_ERR_INVALID_ARGUMENT);

    // A box from an older header: up to the border box only.
    let app = app_with(PAGE);
    let mut found = ErkBox {
        struct_size: offset_of!(ErkBox, margin) as u32,
        x: -1.0,
        y: -1.0,
        width: -1.0,
        height: -1.0,
        margin: [-7.0; 4],
        border: [-7.0; 4],
        padding: [-7.0; 4],
    };
    assert_eq!(erk_node_box(app, query(app, "#b"), &mut found), ERK_OK);
    assert_eq!(
        (found.x, found.y, found.width, found.height),
        (0.0, 0.0, 100.0, 40.0)
    );
    assert_eq!(found.margin, [-7.0; 4], "past the size: not written");
    assert_eq!(found.struct_size, offset_of!(ErkBox, margin) as u32);
    assert_eq!(erk_app_destroy(app), ERK_OK);
}

#[test]
fn a_buffer_too_small_is_not_written() {
    let app = app_with(PAGE);
    let p = query(app, "#p");
    let mut buf = [b'-'; 3];
    let mut len = 0;
    assert_eq!(
        erk_node_text(app, p, buf.as_mut_ptr().cast(), buf.len(), &mut len),
        ERK_ERR_BUFFER_TOO_SMALL
    );
    assert_eq!((len, buf), ("metin".len(), [b'-'; 3]));
    assert_eq!(erk_app_destroy(app), ERK_OK);
}

/// Counts a subscription's clicks and its destroy.
#[derive(Default)]
struct Counts {
    clicks: AtomicU32,
    destroyed: AtomicU32,
}

#[allow(unsafe_code)] // SAFETY: a C callback; dereferences the test's Counts and Erk's event.
unsafe extern "C" fn count_click(user_data: *mut c_void, _: *mut ErkApp, event: *const ErkEvent) {
    // SAFETY: the test passes a live Counts and Erk a live event.
    let (counts, event) = unsafe { (&*user_data.cast::<Counts>(), &*event) };
    assert_eq!(event.kind, ERK_EVENT_CLICK);
    counts.clicks.fetch_add(1, Ordering::SeqCst);
}

#[allow(unsafe_code)] // SAFETY: a C callback; dereferences the test's Counts.
unsafe extern "C" fn count_destroy(user_data: *mut c_void) {
    // SAFETY: the test passes a live Counts.
    let counts = unsafe { &*user_data.cast::<Counts>() };
    counts.destroyed.fetch_add(1, Ordering::SeqCst);
}

fn subscribe_counts(app: *mut ErkApp, node: ErkNodeId, counts: &Counts) -> ErkStatus {
    let mut subscription = 0;
    let user_data = std::ptr::from_ref(counts).cast_mut().cast();
    let status = erk_on(
        app,
        node,
        ERK_EVENT_CLICK,
        Some(count_click),
        user_data,
        Some(count_destroy),
        &mut subscription,
    );
    if status == ERK_OK {
        assert_eq!(erk_off(app, subscription), ERK_OK);
        assert_eq!(erk_off(app, subscription), ERK_ERR_NOT_FOUND);
    }
    status
}

#[test]
fn destroy_runs_once_however_a_subscription_ends() {
    // By erk_off (in subscribe_counts).
    let app = app_with(PAGE);
    let by_off = Counts::default();
    assert_eq!(subscribe_counts(app, query(app, "#b"), &by_off), ERK_OK);
    assert_eq!(by_off.destroyed.load(Ordering::SeqCst), 1);

    // By the node leaving the document, and by the app's end.
    let (removed, ended) = (Counts::default(), Counts::default());
    let mut subscription = 0;
    for (node, counts) in [(query(app, "#p"), &removed), (query(app, "#b"), &ended)] {
        let user_data = std::ptr::from_ref(counts).cast_mut().cast();
        assert_eq!(
            erk_on(
                app,
                node,
                ERK_EVENT_CLICK,
                Some(count_click),
                user_data,
                Some(count_destroy),
                &mut subscription
            ),
            ERK_OK
        );
    }
    let body = query(app, "body");
    // Clicking still counts once per click on the button.
    let click = |kind| ErkInput {
        struct_size: size_of::<ErkInput>() as u32,
        kind,
        x: 50.0,
        y: 20.0,
        dx: 0.0,
        dy: 0.0,
        button: ERK_BUTTON_PRIMARY,
        key: 0,
        text: s(""),
        modifiers: 0,
        caret: 0,
    };
    assert_eq!(erk_app_input(app, &click(ERK_INPUT_POINTER_DOWN)), ERK_OK);
    assert_eq!(erk_app_input(app, &click(ERK_INPUT_POINTER_UP)), ERK_OK);
    assert_eq!(ended.clicks.load(Ordering::SeqCst), 1);
    // The body's text replaces its children: the paragraph leaves.
    assert_eq!(erk_node_set_text(app, body, s("boş")), ERK_OK);
    assert_eq!(removed.destroyed.load(Ordering::SeqCst), 1);
    assert_eq!(
        ended.destroyed.load(Ordering::SeqCst),
        1,
        "the button left with it"
    );

    // A subscription that is not made takes nothing.
    let refused = Counts::default();
    assert_eq!(subscribe_counts(app, query(app, "body"), &refused), ERK_OK);
    let stale = Counts::default();
    let gone = query(app, "body");
    assert_eq!(erk_load_html(app, s(PAGE)), ERK_OK);
    assert_eq!(subscribe_counts(app, gone, &stale), ERK_ERR_STALE_NODE);
    assert_eq!(stale.destroyed.load(Ordering::SeqCst), 0);
    let unknown = Counts::default();
    let mut out = 0;
    let user_data = std::ptr::from_ref(&unknown).cast_mut().cast();
    assert_eq!(
        erk_on(
            app,
            query(app, "#b"),
            99,
            Some(count_click),
            user_data,
            Some(count_destroy),
            &mut out
        ),
        ERK_ERR_INVALID_ARGUMENT
    );
    assert_eq!(unknown.destroyed.load(Ordering::SeqCst), 0);
    // The kinds forms raise are taken.
    for kind in [ERK_EVENT_INPUT, ERK_EVENT_CHANGE, ERK_EVENT_SUBMIT] {
        let mut made = 0;
        assert_eq!(
            erk_on(
                app,
                query(app, "#b"),
                kind,
                Some(count_click),
                std::ptr::null_mut(),
                None,
                &mut made
            ),
            ERK_OK,
            "{kind}"
        );
        assert_eq!(erk_off(app, made), ERK_OK);
    }

    // With the app.
    let with_app = Counts::default();
    let user_data = std::ptr::from_ref(&with_app).cast_mut().cast();
    assert_eq!(
        erk_on(
            app,
            query(app, "#b"),
            ERK_EVENT_CLICK,
            Some(count_click),
            user_data,
            Some(count_destroy),
            &mut out
        ),
        ERK_OK
    );
    assert_eq!(erk_app_destroy(app), ERK_OK);
    assert_eq!(with_app.destroyed.load(Ordering::SeqCst), 1);
}

static RESOURCE_ASKED: AtomicU32 = AtomicU32::new(0);

#[allow(unsafe_code)] // SAFETY: a C callback; reads the URL Erk lends it.
unsafe extern "C" fn ask(_: *mut c_void, app: *mut ErkApp, request: u64, kind: u32, url: ErkStr) {
    assert_eq!(kind, ERK_RESOURCE_IMAGE);
    assert_eq!(text(url).unwrap(), "a.png");
    // The document may be read inside the callback.
    let mut root = ERK_NODE_NONE;
    assert_eq!(erk_document_root(app, &mut root), ERK_OK);
    RESOURCE_ASKED.store(u32::try_from(request).unwrap(), Ordering::SeqCst);
}

/// A 1 × 1 opaque red PNG.
const RED: &[u8] = &[
    0x89, 0x50, 0x4e, 0x47, 0x0d, 0x0a, 0x1a, 0x0a, 0x00, 0x00, 0x00, 0x0d, 0x49, 0x48, 0x44, 0x52,
    0x00, 0x00, 0x00, 0x01, 0x00, 0x00, 0x00, 0x01, 0x08, 0x02, 0x00, 0x00, 0x00, 0x90, 0x77, 0x53,
    0xde, 0x00, 0x00, 0x00, 0x0c, 0x49, 0x44, 0x41, 0x54, 0x08, 0xd7, 0x63, 0xf8, 0xcf, 0xc0, 0x00,
    0x00, 0x03, 0x01, 0x01, 0x00, 0x18, 0xdd, 0x8d, 0xb0, 0x00, 0x00, 0x00, 0x00, 0x49, 0x45, 0x4e,
    0x44, 0xae, 0x42, 0x60, 0x82,
];

#[test]
fn a_resource_is_answered_from_another_thread() {
    let mut with_provider = config(HEADLESS);
    with_provider.resource = Some(ask);
    let mut app = std::ptr::null_mut();
    assert_eq!(erk_app_create(&with_provider, &mut app), ERK_OK);
    let page = r#"<body style="margin: 0; background: #123456"><img src="a.png" style="display: block; width: 20px; height: 20px">"#;
    assert_eq!(erk_load_html(app, s(page)), ERK_OK);
    assert_eq!(erk_app_tick(app, 0), ERK_OK);
    let request = u64::from(RESOURCE_ASKED.load(Ordering::SeqCst));
    assert_ne!(request, 0);
    let carried = Carried(app);
    let status = std::thread::spawn(move || {
        let app = carried;
        erk_resource_complete(
            app.0,
            request,
            ERK_OK,
            s("image/png"),
            RED.as_ptr(),
            RED.len(),
        )
    })
    .join()
    .unwrap();
    assert_eq!(status, ERK_OK);
    // Answered once: a second answer finds no request.
    assert_eq!(
        erk_resource_complete(app, request, ERK_OK, s(""), RED.as_ptr(), RED.len()),
        ERK_ERR_NOT_FOUND
    );
    assert_eq!(erk_app_tick(app, 1), ERK_OK);
    let mut frame = ErkFrame {
        struct_size: size_of::<ErkFrame>() as u32,
        width: 0,
        height: 0,
        rgba: std::ptr::null(),
        len: 0,
    };
    assert_eq!(erk_app_frame(app, &mut frame), ERK_OK);
    #[allow(unsafe_code)] // SAFETY: the frame's pixels are valid until the next tick.
    let pixels = unsafe { std::slice::from_raw_parts(frame.rgba, frame.len) };
    let at = (10 * frame.width as usize + 10) * 4;
    assert_eq!(&pixels[at..at + 3], &[255, 0, 0]);
    assert_eq!(erk_app_destroy(app), ERK_OK);
}

#[test]
fn a_toggle_reaches_c_when_a_summary_is_pressed() {
    let app = app_with(
        "<body style='margin: 0'><details id=d><summary style='height: 20px'>a</summary>b</details>",
    );
    let last = LastKey::default();
    let mut subscription = 0;
    assert_eq!(
        erk_on(
            app,
            query(app, "#d"),
            ERK_EVENT_TOGGLE,
            Some(remember_key),
            std::ptr::from_ref(&last).cast_mut().cast(),
            None,
            &mut subscription
        ),
        ERK_OK
    );
    for kind in [ERK_INPUT_POINTER_DOWN, ERK_INPUT_POINTER_UP] {
        let press = ErkInput {
            struct_size: size_of::<ErkInput>() as u32,
            kind,
            x: 10.0,
            y: 10.0,
            dx: 0.0,
            dy: 0.0,
            button: ERK_BUTTON_PRIMARY,
            key: 0,
            text: s(""),
            modifiers: 0,
            caret: 0,
        };
        assert_eq!(erk_app_input(app, &press), ERK_OK);
    }
    assert_eq!(last.kind.load(Ordering::SeqCst), ERK_EVENT_TOGGLE);
    assert_eq!(erk_app_destroy(app), ERK_OK);
}

#[allow(unsafe_code)] // SAFETY: a C callback; reads nothing through its pointers.
unsafe extern "C" fn cancel(_: *mut c_void, app: *mut ErkApp, _: *const ErkEvent) {
    let _ = erk_event_prevent_default(app);
}

#[test]
fn a_beforetoggle_reaches_c_and_cancelled_keeps_a_popover_closed() {
    let app = app_with(
        "<body style='margin: 0'><button popovertarget=p \
         style='display: inline-block; height: 20px'>b</button><div id=p popover>p</div>",
    );
    let p = query(app, "#p");
    let (asked, told) = (LastKey::default(), LastKey::default());
    let mut subscription = 0;
    for (kind, last) in [(ERK_EVENT_BEFORETOGGLE, &asked), (ERK_EVENT_TOGGLE, &told)] {
        assert_eq!(
            erk_on(
                app,
                p,
                kind,
                Some(remember_key),
                std::ptr::from_ref(last).cast_mut().cast(),
                None,
                &mut subscription
            ),
            ERK_OK
        );
    }
    let mut cancelling = 0;
    assert_eq!(
        erk_on(
            app,
            p,
            ERK_EVENT_BEFORETOGGLE,
            Some(cancel),
            std::ptr::null_mut(),
            None,
            &mut cancelling
        ),
        ERK_OK
    );
    let press = |app| {
        for kind in [ERK_INPUT_POINTER_DOWN, ERK_INPUT_POINTER_UP] {
            let input = ErkInput {
                struct_size: size_of::<ErkInput>() as u32,
                kind,
                x: 5.0,
                y: 5.0,
                dx: 0.0,
                dy: 0.0,
                button: ERK_BUTTON_PRIMARY,
                key: 0,
                text: s(""),
                modifiers: 0,
                caret: 0,
            };
            assert_eq!(erk_app_input(app, &input), ERK_OK);
        }
    };
    let open = |app| {
        let mut found = ERK_NODE_NONE;
        assert_eq!(
            erk_query(app, ERK_NODE_NONE, s(":popover-open"), &mut found),
            ERK_OK
        );
        found
    };
    press(app);
    assert_eq!(asked.kind.load(Ordering::SeqCst), ERK_EVENT_BEFORETOGGLE);
    assert_eq!(told.kind.load(Ordering::SeqCst), 0);
    assert_eq!(open(app), ERK_NODE_NONE);
    assert_eq!(erk_off(app, cancelling), ERK_OK);
    press(app);
    assert_eq!(told.kind.load(Ordering::SeqCst), ERK_EVENT_TOGGLE);
    assert_eq!(open(app), p);
    assert_eq!(erk_app_destroy(app), ERK_OK);
}

#[test]
fn c_opens_and_closes_dialogs_and_popovers_and_hears_cancel_and_close() {
    let app = app_with(
        "<body style='margin: 0'><dialog id=d>d</dialog><div id=p popover>p</div><p id=x>x</p>",
    );
    let (d, p, x) = (query(app, "#d"), query(app, "#p"), query(app, "#x"));
    let (cancelled, closed) = (LastKey::default(), LastKey::default());
    let mut subscription = 0;
    for (kind, last) in [(ERK_EVENT_CANCEL, &cancelled), (ERK_EVENT_CLOSE, &closed)] {
        assert_eq!(
            erk_on(
                app,
                d,
                kind,
                Some(remember_key),
                std::ptr::from_ref(last).cast_mut().cast(),
                None,
                &mut subscription
            ),
            ERK_OK
        );
    }
    let first = |app, selector: &str| {
        let mut found = ERK_NODE_NONE;
        assert_eq!(
            erk_query(app, ERK_NODE_NONE, s(selector), &mut found),
            ERK_OK
        );
        found
    };
    assert_eq!(erk_dialog_show_modal(app, d), ERK_OK);
    assert_eq!(first(app, ":modal"), d);
    assert_eq!(erk_dialog_show(app, d), ERK_ERR_INVALID_ARGUMENT);
    assert_eq!(erk_dialog_show(app, x), ERK_ERR_INVALID_ARGUMENT);
    for state in [ERK_INPUT_KEY_DOWN, ERK_INPUT_KEY_UP] {
        let escape = ErkInput {
            struct_size: size_of::<ErkInput>() as u32,
            kind: state,
            x: 0.0,
            y: 0.0,
            dx: 0.0,
            dy: 0.0,
            button: 0,
            key: ERK_KEY_ESCAPE,
            text: s(""),
            modifiers: 0,
            caret: 0,
        };
        assert_eq!(erk_app_input(app, &escape), ERK_OK);
    }
    assert_eq!(cancelled.kind.load(Ordering::SeqCst), ERK_EVENT_CANCEL);
    assert_eq!(closed.kind.load(Ordering::SeqCst), ERK_EVENT_CLOSE);
    assert_eq!(first(app, ":modal"), ERK_NODE_NONE);
    // A return value set, then kept by a close without one.
    let value = || {
        let mut buf = [0u8; 16];
        let mut len = 0;
        assert_eq!(
            erk_dialog_return_value(app, d, buf.as_mut_ptr().cast(), buf.len(), &mut len),
            ERK_OK
        );
        String::from_utf8(buf[..len].to_vec()).unwrap()
    };
    assert_eq!(value(), "");
    assert_eq!(erk_dialog_show(app, d), ERK_OK);
    assert_eq!(erk_dialog_close(app, d, s("evet")), ERK_OK);
    assert_eq!(value(), "evet");
    assert_eq!(erk_dialog_show(app, d), ERK_OK);
    let none = ErkStr {
        ptr: std::ptr::null(),
        len: 0,
    };
    assert_eq!(erk_dialog_close(app, d, none), ERK_OK);
    assert_eq!(value(), "evet");
    assert_eq!(erk_dialog_close(app, x, none), ERK_ERR_INVALID_ARGUMENT);
    // Popovers.
    assert_eq!(erk_popover_show(app, p), ERK_OK);
    assert_eq!(first(app, ":popover-open"), p);
    assert_eq!(erk_popover_hide(app, p), ERK_OK);
    assert_eq!(first(app, ":popover-open"), ERK_NODE_NONE);
    assert_eq!(erk_popover_show(app, x), ERK_ERR_INVALID_ARGUMENT);
    assert_eq!(erk_app_destroy(app), ERK_OK);
}

/// The last `ERK_EVENT_COMMAND` a subscription heard.
#[derive(Default)]
struct LastCommand {
    command: std::sync::Mutex<String>,
    source: std::sync::atomic::AtomicU64,
}

#[allow(unsafe_code)] // SAFETY: a C callback; dereferences the test's LastCommand and Erk's event.
unsafe extern "C" fn remember_command(
    user_data: *mut c_void,
    _: *mut ErkApp,
    event: *const ErkEvent,
) {
    // SAFETY: the test passes a live LastCommand and Erk a live event whose
    // command it lends for the call.
    let (last, event) = unsafe { (&*user_data.cast::<LastCommand>(), &*event) };
    // SAFETY: as above.
    let command =
        unsafe { std::slice::from_raw_parts(event.command.ptr.cast::<u8>(), event.command.len) };
    assert_eq!(event.kind, ERK_EVENT_COMMAND);
    *last.command.lock().unwrap() = String::from_utf8(command.to_vec()).unwrap();
    last.source.store(event.source, Ordering::SeqCst);
}

#[test]
fn c_hears_a_buttons_command_with_its_name_and_source() {
    let app = app_with(
        "<body style='margin: 0'><button id=b commandfor=p command=--kaydet \
         style='display: block; width: 40px; height: 20px; padding: 0'>b</button>\
         <div id=p popover>p</div>",
    );
    let (b, p) = (query(app, "#b"), query(app, "#p"));
    let last = LastCommand::default();
    let mut subscription = 0;
    assert_eq!(
        erk_on(
            app,
            p,
            ERK_EVENT_COMMAND,
            Some(remember_command),
            std::ptr::from_ref(&last).cast_mut().cast(),
            None,
            &mut subscription
        ),
        ERK_OK
    );
    for kind in [ERK_INPUT_POINTER_DOWN, ERK_INPUT_POINTER_UP] {
        let press = ErkInput {
            struct_size: size_of::<ErkInput>() as u32,
            kind,
            x: 5.0,
            y: 5.0,
            dx: 0.0,
            dy: 0.0,
            button: ERK_BUTTON_PRIMARY,
            key: 0,
            text: s(""),
            modifiers: 0,
            caret: 0,
        };
        assert_eq!(erk_app_input(app, &press), ERK_OK);
    }
    assert_eq!(*last.command.lock().unwrap(), "--kaydet");
    assert_eq!(last.source.load(Ordering::SeqCst), b);
    assert_eq!(erk_app_destroy(app), ERK_OK);
}

fn access_node(app: *mut ErkApp, index: usize) -> Result<ErkAccessNode, ErkStatus> {
    let mut out = ErkAccessNode {
        struct_size: size_of::<ErkAccessNode>() as u32,
        role: 0,
        node: 0,
        flags: 0,
        level: 0,
        name: s(""),
        value: s(""),
        x: 0.0,
        y: 0.0,
        width: 0.0,
        height: 0.0,
        child_count: 0,
    };
    match erk_access_node(app, index, &mut out) {
        ERK_OK => Ok(out),
        status => Err(status),
    }
}

#[allow(unsafe_code)] // SAFETY: reads a string Erk lent, before the next erk_access_tree.
fn lent_text(text: ErkStr) -> String {
    if text.len == 0 {
        return String::new();
    }
    // SAFETY: Erk lends `len` bytes at `ptr` until the next tree.
    let bytes = unsafe { std::slice::from_raw_parts(text.ptr.cast::<u8>(), text.len) };
    String::from_utf8(bytes.to_vec()).unwrap()
}

#[test]
fn a_host_reads_the_access_tree_node_by_node() {
    let app = app_with(
        r#"<body><h2 id="h">Ayarlar</h2><label for="ad">Ad</label><input id="ad" value="Ece"><input type="checkbox" id="c" checked aria-label="Hatırla"><button id="b" disabled>Kaydet</button>"#,
    );
    let mut count = 0;
    assert_eq!(erk_access_tree(app, &mut count), ERK_OK);
    assert!(count > 5, "{count}");
    // The document's node first, under the id the host knows it by.
    let mut root = 0;
    assert_eq!(erk_document_root(app, &mut root), ERK_OK);
    let first = access_node(app, 0).unwrap();
    assert_eq!((first.node, first.role), (root, ERK_ROLE_DOCUMENT));
    // Walking the children from the root reaches every node once.
    let mut seen = vec![0; count];
    let mut todo = vec![0];
    while let Some(index) = todo.pop() {
        seen[index] += 1;
        let node = access_node(app, index).unwrap();
        for at in 0..node.child_count {
            let mut child = usize::MAX;
            assert_eq!(erk_access_child(app, index, at, &mut child), ERK_OK);
            todo.push(child);
        }
        let mut past = 0;
        assert_eq!(
            erk_access_child(app, index, node.child_count, &mut past),
            ERK_ERR_NOT_FOUND
        );
    }
    assert!(seen.iter().all(|n| *n == 1), "{seen:?}");
    let of = |selector: &str, count: usize| {
        let id = query(app, selector);
        (0..count)
            .map(|index| access_node(app, index).unwrap())
            .find(|node| node.node == id)
            .unwrap_or_else(|| panic!("{selector} in the tree"))
    };
    let heading = of("#h", count);
    assert_eq!((heading.role, heading.level), (ERK_ROLE_HEADING, 2));
    assert_eq!(lent_text(heading.name), "Ayarlar");
    let field = of("#ad", count);
    assert_eq!(field.role, ERK_ROLE_TEXT_INPUT);
    let both = ERK_ACCESS_HAS_NAME | ERK_ACCESS_HAS_VALUE | ERK_ACCESS_HAS_BOUNDS;
    assert_eq!(field.flags & both, both);
    assert_eq!(field.flags & ERK_ACCESS_DISABLED, 0);
    assert_eq!(
        (lent_text(field.name), lent_text(field.value)),
        ("Ad".to_owned(), "Ece".to_owned())
    );
    assert!(field.width > 0.0 && field.height > 0.0);
    let check = of("#c", count);
    assert_eq!(check.role, ERK_ROLE_CHECK_BOX);
    let checked = ERK_ACCESS_CHECKABLE | ERK_ACCESS_CHECKED;
    assert_eq!(check.flags & checked, checked);
    assert_eq!(lent_text(check.name), "Hatırla");
    let button = of("#b", count);
    assert_eq!(button.role, ERK_ROLE_BUTTON);
    assert_ne!(button.flags & ERK_ACCESS_DISABLED, 0);
    assert_eq!(button.flags & ERK_ACCESS_HAS_VALUE, 0);
    // Past the last node, and with nowhere to write.
    assert_eq!(access_node(app, count).err(), Some(ERK_ERR_NOT_FOUND));
    let mut child = 0;
    assert_eq!(
        erk_access_child(app, count, 0, &mut child),
        ERK_ERR_NOT_FOUND
    );
    assert_eq!(
        erk_access_tree(app, std::ptr::null_mut()),
        ERK_ERR_INVALID_ARGUMENT
    );
    // An older, smaller structure gets what it has room for.
    let mut short = access_node(app, 0).unwrap();
    short.struct_size = offset_of!(ErkAccessNode, flags) as u32;
    short.flags = 77;
    assert_eq!(erk_access_node(app, 0, &mut short), ERK_OK);
    assert_eq!((short.node, short.flags), (root, 77));
    // What can take the focus says so, and a screen reader's request moves
    // it there; text and a disabled control cannot take it.
    assert_ne!(field.flags & ERK_ACCESS_FOCUSABLE, 0);
    assert_ne!(check.flags & ERK_ACCESS_FOCUSABLE, 0);
    assert_eq!(heading.flags & ERK_ACCESS_FOCUSABLE, 0);
    assert_eq!(button.flags & ERK_ACCESS_FOCUSABLE, 0);
    assert_eq!(check.flags & ERK_ACCESS_FOCUSED, 0);
    assert_eq!(erk_node_focus(app, query(app, "#c")), ERK_OK);
    assert_eq!(erk_node_focus(app, query(app, "#h")), ERK_OK);
    assert_eq!(erk_node_focus(app, 0), ERK_ERR_INVALID_ARGUMENT);
    assert_eq!(erk_app_tick(app, 1), ERK_OK);
    assert_eq!(erk_access_tree(app, &mut count), ERK_OK);
    assert_ne!(of("#c", count).flags & ERK_ACCESS_FOCUSED, 0);
    assert_eq!(of("#h", count).flags & ERK_ACCESS_FOCUSED, 0);
    // A node the host unchecks is unchecked in the next frame's tree.
    let mut node = query(app, "#c");
    assert_eq!(erk_node_set_checked(app, node, 0), ERK_OK);
    assert_eq!(erk_app_tick(app, 1), ERK_OK);
    assert_eq!(erk_access_tree(app, &mut count), ERK_OK);
    let check = of("#c", count);
    assert_eq!(check.flags & checked, ERK_ACCESS_CHECKABLE);
    node = query(app, "#b");
    assert_eq!(erk_node_remove(app, node), ERK_OK);
    assert_eq!(erk_app_tick(app, 2), ERK_OK);
    assert_eq!(erk_access_tree(app, &mut count), ERK_OK);
    assert!((0..count).all(|index| access_node(app, index).unwrap().node != node));
    assert_eq!(erk_app_destroy(app), ERK_OK);
}

// ---- DevTools and hot reload (ABI 22) -----------------------------------------

/// The keys the page got, down and up.
#[derive(Default)]
struct Keys(std::sync::Mutex<Vec<(u32, u32)>>);

#[allow(unsafe_code)] // SAFETY: a C callback; dereferences the test's Keys and Erk's event.
unsafe extern "C" fn note_key(user_data: *mut c_void, _: *mut ErkApp, event: *const ErkEvent) {
    // SAFETY: the test passes a live Keys and Erk a live event.
    let (keys, event) = unsafe { (&*user_data.cast::<Keys>(), &*event) };
    keys.0.lock().unwrap().push((event.kind, event.key));
}

fn hear_keys(app: *mut ErkApp, keys: &Keys) {
    let user_data = std::ptr::from_ref(keys).cast_mut().cast();
    for kind in [ERK_EVENT_KEY_DOWN, ERK_EVENT_KEY_UP] {
        let mut subscription = 0;
        assert_eq!(
            erk_on(
                app,
                query(app, "body"),
                kind,
                Some(note_key),
                user_data,
                None,
                &mut subscription
            ),
            ERK_OK
        );
    }
}

/// `code` pressed and released.
fn press(app: *mut ErkApp, code: u32) {
    for kind in [ERK_INPUT_KEY_DOWN, ERK_INPUT_KEY_UP] {
        let input = ErkInput {
            struct_size: size_of::<ErkInput>() as u32,
            kind,
            x: 0.0,
            y: 0.0,
            dx: 0.0,
            dy: 0.0,
            button: 0,
            key: code,
            text: s(""),
            modifiers: 0,
            caret: 0,
        };
        assert_eq!(erk_app_input(app, &input), ERK_OK);
    }
}

/// Whether the DevTools `erk_devtools_enable` bound is open: the library's
/// own state, which C has no call for.
fn devtools_open(app: *mut ErkApp) -> bool {
    #[allow(unsafe_code)] // SAFETY: a live app, read on its UI thread outside any callback.
    let shared = unsafe { &*app };
    shared
        .devtools
        .borrow()
        .as_ref()
        .is_some_and(|bound| bound.devtools.is_open(shared.app()))
}

#[test]
fn devtools_opens_on_its_key_and_the_page_never_gets_it() {
    let app = app_with(PAGE);
    let keys = Keys::default();
    hear_keys(app, &keys);
    // Not bound yet: F12 is the page's, and nothing toggles.
    press(app, ERK_KEY_F12);
    assert_eq!(erk_devtools_toggle(app), ERK_ERR_NOT_FOUND);
    for refused in [ERK_KEY_CHARACTER, ERK_KEY_F24 + 1] {
        assert_eq!(erk_devtools_enable(app, refused), ERK_ERR_INVALID_ARGUMENT);
    }
    assert_eq!(
        erk_devtools_enable(std::ptr::null_mut(), ERK_KEY_F12),
        ERK_ERR_INVALID_ARGUMENT
    );
    assert_eq!(erk_devtools_enable(app, ERK_KEY_F12), ERK_OK);
    assert!(!devtools_open(app), "bound, not open");
    // Once per app.
    assert_eq!(
        erk_devtools_enable(app, ERK_KEY_F12),
        ERK_ERR_INVALID_ARGUMENT
    );
    press(app, ERK_KEY_F12);
    assert!(devtools_open(app));
    assert_eq!(erk_app_tick(app, 1), ERK_OK);
    press(app, ERK_KEY_F11);
    press(app, ERK_KEY_F12);
    assert!(!devtools_open(app));
    assert_eq!(
        *keys.0.lock().unwrap(),
        [
            (ERK_EVENT_KEY_DOWN, ERK_KEY_F12),
            (ERK_EVENT_KEY_UP, ERK_KEY_F12),
            (ERK_EVENT_KEY_DOWN, ERK_KEY_F11),
            (ERK_EVENT_KEY_UP, ERK_KEY_F11),
        ]
    );
    // The host opens and closes it too.
    assert_eq!(erk_devtools_toggle(app), ERK_OK);
    assert!(devtools_open(app));
    assert_eq!(erk_devtools_toggle(app), ERK_OK);
    assert!(!devtools_open(app));
    assert_eq!(erk_app_destroy(app), ERK_OK);
}

#[test]
fn devtools_without_a_key_leaves_every_key_to_the_page() {
    let app = app_with(PAGE);
    let keys = Keys::default();
    hear_keys(app, &keys);
    assert_eq!(erk_devtools_enable(app, ERK_KEY_OTHER), ERK_OK);
    press(app, ERK_KEY_F12);
    // ERK_KEY_OTHER binds no key: not the keys Erk has no name for either.
    press(app, ERK_KEY_OTHER);
    assert!(!devtools_open(app));
    assert_eq!(keys.0.lock().unwrap().len(), 4);
    assert_eq!(erk_devtools_toggle(app), ERK_OK);
    assert!(devtools_open(app));
    assert_eq!(erk_app_destroy(app), ERK_OK);
}

/// How many times a click toggled DevTools, and the last status.
#[derive(Default)]
struct Toggles {
    per_click: AtomicU32,
    status: std::sync::Mutex<Vec<ErkStatus>>,
}

#[allow(unsafe_code)] // SAFETY: a C callback; dereferences the test's Toggles.
unsafe extern "C" fn toggle_on_click(user_data: *mut c_void, app: *mut ErkApp, _: *const ErkEvent) {
    // SAFETY: the test passes a live Toggles.
    let toggles = unsafe { &*user_data.cast::<Toggles>() };
    for _ in 0..toggles.per_click.load(Ordering::SeqCst) {
        let status = erk_devtools_toggle(app);
        toggles.status.lock().unwrap().push(status);
    }
    // Enabling hooks the loop: not from here.
    assert_eq!(erk_devtools_enable(app, ERK_KEY_F1), ERK_ERR_REENTRANT);
}

fn click_button(app: *mut ErkApp) {
    for kind in [ERK_INPUT_POINTER_DOWN, ERK_INPUT_POINTER_UP] {
        let input = ErkInput {
            struct_size: size_of::<ErkInput>() as u32,
            kind,
            x: 50.0,
            y: 20.0,
            dx: 0.0,
            dy: 0.0,
            button: ERK_BUTTON_PRIMARY,
            key: 0,
            text: s(""),
            modifiers: 0,
            caret: 0,
        };
        assert_eq!(erk_app_input(app, &input), ERK_OK);
    }
}

#[test]
fn a_hosts_button_toggles_devtools_at_the_end_of_the_turn() {
    let app = app_with(PAGE);
    assert_eq!(erk_devtools_enable(app, ERK_KEY_F12), ERK_OK);
    let toggles = Toggles {
        per_click: AtomicU32::new(1),
        ..Toggles::default()
    };
    let mut subscription = 0;
    let user_data = std::ptr::from_ref(&toggles).cast_mut().cast();
    assert_eq!(
        erk_on(
            app,
            query(app, "#b"),
            ERK_EVENT_CLICK,
            Some(toggle_on_click),
            user_data,
            None,
            &mut subscription
        ),
        ERK_OK
    );
    click_button(app);
    assert_eq!(*toggles.status.lock().unwrap(), [ERK_OK]);
    assert!(!devtools_open(app), "the callback's app is busy: later");
    assert_eq!(erk_app_tick(app, 1), ERK_OK);
    assert!(devtools_open(app));
    // Done once: the next turn leaves it open.
    assert_eq!(erk_app_tick(app, 2), ERK_OK);
    assert!(devtools_open(app));
    click_button(app);
    assert_eq!(erk_app_tick(app, 3), ERK_OK);
    assert!(!devtools_open(app));
    // Two in one turn undo each other.
    toggles.per_click.store(2, Ordering::SeqCst);
    click_button(app);
    assert_eq!(erk_app_tick(app, 4), ERK_OK);
    assert!(!devtools_open(app));
    assert_eq!(toggles.status.lock().unwrap().len(), 4);
    assert_eq!(erk_app_destroy(app), ERK_OK);
}

#[test]
fn devtools_follows_the_pages_drawing_path_fonts_and_scale() {
    let page = Config {
        title: "Sayfa".to_owned(),
        scale: 2.0,
        log_level: LogLevel::Debug,
        system_fonts: false,
        gpu: false,
        gl: true,
        ..Config::default()
    };
    let defaults = erk_devtools::Options::default();
    assert_eq!(
        devtools_options(&page, Some(Key::Function(12))),
        erk_devtools::Options {
            key: Some(Key::Function(12)),
            config: Config {
                title: "DevTools — Sayfa".to_owned(),
                scale: 2.0,
                log_level: LogLevel::Debug,
                system_fonts: false,
                gpu: false,
                gl: true,
                ..defaults.config
            },
        }
    );
    let other = Config {
        system_fonts: true,
        gpu: true,
        gl: false,
        ..page
    };
    let options = devtools_options(&other, None);
    assert_eq!(options.key, None);
    assert!(options.config.system_fonts && options.config.gpu && !options.config.gl);

    // What the page's app was made with is what DevTools follows.
    let mut made = config(HEADLESS | ERK_APP_GL);
    made.title = s("Sayfa");
    made.scale = 2.0;
    let mut app = std::ptr::null_mut();
    assert_eq!(erk_app_create(&made, &mut app), ERK_OK);
    #[allow(unsafe_code)] // SAFETY: a live app, read on its UI thread outside any callback.
    let kept = unsafe { &*app }.config.clone();
    assert_eq!(
        (kept.title.as_str(), kept.scale, kept.system_fonts, kept.gl),
        ("Sayfa", 2.0, false, true)
    );
    assert_eq!(erk_app_destroy(app), ERK_OK);
}

/// The messages a log function got.
#[derive(Default)]
struct Logged(std::sync::Mutex<Vec<(u32, String)>>);

#[allow(unsafe_code)] // SAFETY: a C callback; dereferences the test's Logged and reads the message Erk lends.
unsafe extern "C" fn note_log(user_data: *mut c_void, level: u32, message: ErkStr) {
    // SAFETY: the test passes a live Logged; Erk lends the message for the
    // call.
    let (logged, message) = unsafe {
        (
            &*user_data.cast::<Logged>(),
            std::slice::from_raw_parts(message.ptr.cast::<u8>(), message.len),
        )
    };
    logged
        .0
        .lock()
        .unwrap()
        .push((level, String::from_utf8(message.to_vec()).unwrap()));
}

#[test]
fn a_devtools_that_cannot_open_at_the_end_of_a_turn_says_so_in_the_log() {
    let logged = Logged::default();
    let mut with_log = config(HEADLESS);
    with_log.log = Some(note_log);
    with_log.log_user_data = std::ptr::from_ref(&logged).cast_mut().cast();
    with_log.log_level = ERK_LOG_ERROR;
    let mut app = std::ptr::null_mut();
    assert_eq!(erk_app_create(&with_log, &mut app), ERK_OK);
    #[allow(unsafe_code)] // SAFETY: a live app, used on its UI thread outside any callback.
    let page = unsafe { &*app }.app();
    let mut cannot = erk_devtools::Options::default();
    cannot.config.width = 0;
    let devtools = erk_devtools::enable(page, cannot);
    toggle_or_log(page, &devtools);
    assert!(!devtools.is_open(page));
    let logged = logged.0.lock().unwrap().clone();
    assert_eq!(logged.len(), 1, "{logged:?}");
    assert_eq!(logged[0].0, ERK_LOG_ERROR);
    assert!(
        logged[0].1.starts_with("DevTools could not open: "),
        "{logged:?}"
    );
    assert_eq!(erk_app_destroy(app), ERK_OK);
}

/// The resource requests a provider got: id, kind and URL.
#[derive(Default)]
struct Requests(std::sync::Mutex<Vec<(u64, u32, String)>>);

#[allow(unsafe_code)] // SAFETY: a C callback; dereferences the test's Requests and reads the URL Erk lends.
unsafe extern "C" fn note_request(
    user_data: *mut c_void,
    _: *mut ErkApp,
    request: u64,
    kind: u32,
    url: ErkStr,
) {
    // SAFETY: the test passes a live Requests; Erk lends the URL for the
    // call.
    let (requests, url) = unsafe {
        (
            &*user_data.cast::<Requests>(),
            std::slice::from_raw_parts(url.ptr.cast::<u8>(), url.len),
        )
    };
    requests
        .0
        .lock()
        .unwrap()
        .push((request, kind, String::from_utf8(url.to_vec()).unwrap()));
}

/// `node`'s computed `color`.
fn color_of(app: *mut ErkApp, node: ErkNodeId) -> String {
    let mut style = ErkString {
        ptr: std::ptr::null_mut(),
        len: 0,
    };
    assert_eq!(erk_node_computed_style(app, node, &mut style), ERK_OK);
    #[allow(unsafe_code)] // SAFETY: Erk gave the string; it is freed below.
    let text = String::from_utf8(
        unsafe { std::slice::from_raw_parts(style.ptr.cast::<u8>(), style.len) }.to_vec(),
    )
    .unwrap();
    erk_string_free(style);
    text.lines()
        .find_map(|line| line.strip_prefix("color: "))
        .unwrap()
        .trim_end_matches(';')
        .to_owned()
}

/// What a posted function asked: the URL it reports changed, and the
/// status and answer it got.
struct Report {
    url: &'static str,
    got: std::sync::Mutex<Option<(ErkStatus, u32)>>,
}

#[allow(unsafe_code)] // SAFETY: a C callback; dereferences the test's Report.
unsafe extern "C" fn report_change(user_data: *mut c_void, app: *mut ErkApp) {
    // SAFETY: the test passes a live Report.
    let report = unsafe { &*user_data.cast::<Report>() };
    let mut asked = 7;
    let status = erk_resource_changed(app, s(report.url), &mut asked);
    *report.got.lock().unwrap() = Some((status, asked));
}

#[test]
fn a_changed_style_sheet_is_asked_for_again_and_applied_in_place() {
    let requests = Requests::default();
    let mut with_provider = config(HEADLESS);
    with_provider.resource = Some(note_request);
    with_provider.resource_user_data = std::ptr::from_ref(&requests).cast_mut().cast();
    let mut app = std::ptr::null_mut();
    assert_eq!(erk_app_create(&with_provider, &mut app), ERK_OK);
    let page = r#"<link rel="stylesheet" href="sayfa.css"><p id="p">metin</p>"#;
    assert_eq!(erk_load_html(app, s(page)), ERK_OK);
    assert_eq!(erk_app_tick(app, 0), ERK_OK);
    let answer = |request: u64, css: &str| {
        assert_eq!(
            erk_resource_complete(app, request, ERK_OK, s("text/css"), css.as_ptr(), css.len()),
            ERK_OK
        );
    };
    let first = requests.0.lock().unwrap()[0].clone();
    assert_eq!(
        (first.1, first.2.as_str()),
        (ERK_RESOURCE_STYLESHEET, "sayfa.css")
    );
    answer(first.0, "p { color: rgb(255, 0, 0) }");
    assert_eq!(erk_app_tick(app, 1), ERK_OK);
    let p = query(app, "#p");
    assert_eq!(color_of(app, p), "rgb(255, 0, 0)");

    let mut asked = 7;
    assert_eq!(
        erk_resource_changed(app, s("sayfa.css"), &mut asked),
        ERK_OK
    );
    assert_eq!(asked, 1);
    // A file the page never named is no error.
    assert_eq!(
        erk_resource_changed(app, s("başka.css"), &mut asked),
        ERK_OK
    );
    assert_eq!(asked, 0);
    assert_eq!(
        erk_resource_changed(app, s("sayfa.css"), std::ptr::null_mut()),
        ERK_ERR_INVALID_ARGUMENT
    );
    assert_eq!(erk_app_tick(app, 2), ERK_OK);
    let second = requests.0.lock().unwrap()[1].clone();
    assert_eq!(
        (second.1, second.2.as_str()),
        (ERK_RESOURCE_STYLESHEET, "sayfa.css")
    );
    assert_ne!(second.0, first.0, "a new request");
    // Until the answer the old sheet stays.
    assert_eq!(color_of(app, p), "rgb(255, 0, 0)");
    answer(second.0, "p { color: rgb(0, 0, 255) }");
    assert_eq!(erk_app_tick(app, 3), ERK_OK);
    assert_eq!(color_of(app, p), "rgb(0, 0, 255)");

    // From inside a callback too: a watcher's change posted to the UI
    // thread.
    let report = Report {
        url: "sayfa.css",
        got: std::sync::Mutex::new(None),
    };
    assert_eq!(
        erk_app_post(
            app,
            Some(report_change),
            std::ptr::from_ref(&report).cast_mut().cast(),
            None
        ),
        ERK_OK
    );
    assert_eq!(erk_app_tick(app, 4), ERK_OK);
    assert_eq!(*report.got.lock().unwrap(), Some((ERK_OK, 1)));
    assert_eq!(erk_app_tick(app, 5), ERK_OK);
    assert_eq!(requests.0.lock().unwrap().len(), 3);
    // Refused for want of an answer's place, it asks for nothing.
    assert_eq!(
        erk_resource_changed(app, s("sayfa.css"), std::ptr::null_mut()),
        ERK_ERR_INVALID_ARGUMENT
    );
    assert_eq!(erk_app_tick(app, 6), ERK_OK);
    assert_eq!(requests.0.lock().unwrap().len(), 3);
    assert_eq!(erk_app_destroy(app), ERK_OK);
}
