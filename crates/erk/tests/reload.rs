//! Hot reload in the engine (M7.5, p1-contract §6): the host says a
//! resource changed, Erk asks for it again, a style sheet restyles only
//! what its rules can match while the page keeps its state, and an image is
//! decoded again.

use std::cell::{Cell, RefCell};
use std::collections::HashMap;
use std::rc::Rc;

use erk::{
    App, Config, EventKind, Input, Key, KeyInput, KeyState, LogLevel, Modifiers, Node, Responder,
};

/// The files a host serves, by URL: MIME type and bytes. Changing one is
/// what a host's file watcher sees.
type Files = Rc<RefCell<HashMap<String, (String, Vec<u8>)>>>;

/// What the provider was asked for, in order.
type Asked = Rc<RefCell<Vec<String>>>;

/// A windowless app whose provider serves `files`, and answers any other
/// URL as missing.
fn serving(files: &[(&str, &str, Vec<u8>)]) -> (App, Files, Asked) {
    let mut app = App::headless(Config {
        width: 100,
        height: 60,
        system_fonts: false,
        ..Config::default()
    })
    .unwrap();
    let served: Files = Rc::new(RefCell::new(
        files
            .iter()
            .map(|(url, mime, data)| ((*url).to_owned(), ((*mime).to_owned(), data.clone())))
            .collect(),
    ));
    let asked: Asked = Rc::new(RefCell::new(Vec::new()));
    let (files, seen) = (served.clone(), asked.clone());
    app.set_resource_provider(move |_, request, responder| {
        seen.borrow_mut().push(request.url.clone());
        match files.borrow().get(&request.url) {
            Some((mime, data)) => responder.respond(mime, data.clone()),
            None => responder.missing(),
        }
    });
    app.set_verifying(true);
    (app, served, asked)
}

fn css(text: &str) -> Vec<u8> {
    text.as_bytes().to_vec()
}

/// A host's file changing on disk.
fn change(files: &Files, url: &str, mime: &str, data: Vec<u8>) {
    files
        .borrow_mut()
        .insert(url.to_owned(), (mime.to_owned(), data));
}

fn node(app: &App, selector: &str) -> Node {
    app.query(None, selector).unwrap().unwrap()
}

/// `node`'s computed `color`.
fn color(app: &App, node: Node) -> String {
    let style = app.computed_style(node).unwrap();
    style
        .lines()
        .find_map(|line| line.strip_prefix("color: "))
        .unwrap()
        .trim_end_matches(';')
        .to_owned()
}

fn pixel(app: &App, x: usize, y: usize) -> [u8; 3] {
    let frame = app.frame().unwrap();
    let at = (y * usize::from(frame.width()) + x) * 4;
    let rgba = frame.rgba();
    [rgba[at], rgba[at + 1], rgba[at + 2]]
}

/// Press `key`, down then up, with `modifiers`.
fn press_with(app: &mut App, key: Key, modifiers: Modifiers) {
    for state in [KeyState::Down, KeyState::Up] {
        app.input(Input::Key(KeyInput {
            key: key.clone(),
            state,
            modifiers,
        }));
    }
}

fn press(app: &mut App, key: Key) {
    press_with(app, key, Modifiers::default());
}

fn type_text(app: &mut App, text: &str) {
    for letter in text.chars() {
        press(app, Key::Character(letter.to_string()));
    }
}

/// A `width` × `height` PNG of one colour.
fn png(width: u32, height: u32, rgb: [u8; 3]) -> Vec<u8> {
    let mut out = Vec::new();
    {
        let mut encoder = png::Encoder::new(&mut out, width, height);
        encoder.set_color(png::ColorType::Rgba);
        encoder.set_depth(png::BitDepth::Eight);
        let mut writer = encoder.write_header().unwrap();
        let pixel = [rgb[0], rgb[1], rgb[2], 255];
        writer
            .write_image_data(&pixel.repeat((width * height) as usize))
            .unwrap();
    }
    out
}

#[test]
fn typed_text_focus_and_selection_survive_a_sheet_change() {
    struct Recorder(Rc<RefCell<Vec<String>>>);
    impl erk::Clipboard for Recorder {
        fn read(&mut self) -> Option<String> {
            None
        }
        fn write(&mut self, text: &str) {
            self.0.borrow_mut().push(text.to_owned());
        }
    }

    let (mut app, files, asked) = serving(&[(
        "app.css",
        "text/css",
        css("input { color: rgb(0, 0, 255) } p { color: rgb(0, 0, 255) }"),
    )]);
    let copied = Rc::new(RefCell::new(Vec::new()));
    app.set_clipboard(Recorder(copied.clone()));
    app.load_html("<link rel=stylesheet href=app.css><input id=t><p id=p>x</p>");
    app.tick(0);
    let (t, p) = (node(&app, "#t"), node(&app, "#p"));
    let (focused, blurred) = (Rc::new(Cell::new(0)), Rc::new(Cell::new(0)));
    for (kind, count) in [(EventKind::Focus, &focused), (EventKind::Blur, &blurred)] {
        let count = count.clone();
        app.on(t, kind, move |_, _| count.set(count.get() + 1))
            .unwrap();
    }
    press(&mut app, Key::Tab);
    type_text(&mut app, "merhaba");
    let shift = Modifiers {
        shift: true,
        ..Modifiers::default()
    };
    for _ in 0..3 {
        press_with(&mut app, Key::ArrowLeft, shift);
    }
    app.tick(1);
    assert_eq!(color(&app, t), "rgb(0, 0, 255)");

    change(
        &files,
        "app.css",
        "text/css",
        css("input { color: rgb(255, 0, 0) } p { color: rgb(0, 0, 255) }"),
    );
    // A watcher sees one save as several changes: asked for once.
    assert!(app.resource_changed("app.css"));
    assert!(app.resource_changed("app.css"));
    app.tick(2);
    // The changed sheet's rules apply.
    assert_eq!(color(&app, t), "rgb(255, 0, 0)");
    assert_eq!(color(&app, p), "rgb(0, 0, 255)");
    assert_eq!(*asked.borrow(), ["app.css", "app.css"]);
    app.verify_frame().unwrap();
    // What was typed, the focus and the selection are where they were.
    assert_eq!(app.value(t), Ok(Some("merhaba".to_owned())));
    press_with(
        &mut app,
        Key::Character("c".to_owned()),
        Modifiers {
            control: true,
            ..Modifiers::default()
        },
    );
    assert_eq!(*copied.borrow(), ["aba"]);
    type_text(&mut app, "!");
    assert_eq!(app.value(t), Ok(Some("merh!".to_owned())));
    assert_eq!((focused.get(), blurred.get()), (1, 0));
}

#[test]
fn only_what_the_changed_sheets_rules_can_match_is_restyled() {
    let items: String = (0..100)
        .map(|i| match i {
            3 | 50 | 97 => format!("<p class=a>{i}</p>"),
            10 | 60 => format!("<p class=b>{i}</p>"),
            _ => format!("<p>{i}</p>"),
        })
        .collect();
    let (mut app, files, _) = serving(&[
        ("a.css", "text/css", css(".a { color: rgb(255, 0, 0) }")),
        ("b.css", "text/css", css(".b { color: rgb(0, 0, 255) }")),
    ]);
    app.load_html(&format!(
        "<link rel=stylesheet href=a.css><link rel=stylesheet href=b.css><div>{items}</div>"
    ));
    app.tick(0);
    let (a, b) = (node(&app, ".a"), node(&app, ".b"));
    change(
        &files,
        "a.css",
        "text/css",
        css(".a { color: rgb(0, 128, 0) }"),
    );
    assert!(app.resource_changed("a.css"));
    app.tick(1);
    assert_eq!(color(&app, a), "rgb(0, 128, 0)");
    assert_eq!(color(&app, b), "rgb(0, 0, 255)");
    // The three paragraphs the sheet's rules match; not the two only the
    // other sheet's can, nor the rest.
    assert_eq!(app.frame_stats().styled, 3);
    app.verify_frame().unwrap();
    // The same text again restyles nothing.
    assert!(app.resource_changed("a.css"));
    app.tick(2);
    assert_eq!(app.frame_stats().styled, 0);
}

#[test]
fn a_changed_image_is_decoded_again_and_laid_out_at_its_new_size() {
    let (mut app, files, asked) = serving(&[("resim.png", "image/png", png(10, 10, [255, 0, 0]))]);
    app.load_html(
        r#"<body style="margin: 0; background: rgb(1, 2, 3)"><img src="resim.png" style="display: block">"#,
    );
    app.tick(0);
    let img = node(&app, "img");
    assert_eq!(pixel(&app, 5, 5), [255, 0, 0]);
    assert_eq!(pixel(&app, 15, 15), [1, 2, 3]);
    change(&files, "resim.png", "image/png", png(20, 20, [0, 0, 255]));
    assert!(app.resource_changed("resim.png"));
    app.tick(1);
    assert_eq!(pixel(&app, 5, 5), [0, 0, 255]);
    assert_eq!(pixel(&app, 15, 15), [0, 0, 255]);
    let size = app.node_box(img).unwrap();
    assert_eq!((size.width, size.height), (20.0, 20.0));
    assert_eq!(*asked.borrow(), ["resim.png", "resim.png"]);
    app.verify_frame().unwrap();
}

#[test]
fn until_the_new_text_arrives_the_old_sheet_stays() {
    let mut app = App::headless(Config {
        width: 100,
        height: 60,
        system_fonts: false,
        ..Config::default()
    })
    .unwrap();
    let waiting: Rc<RefCell<Vec<Responder>>> = Rc::new(RefCell::new(Vec::new()));
    let first = Rc::new(Cell::new(true));
    let queue = waiting.clone();
    app.set_resource_provider(move |_, _, responder| {
        if first.replace(false) {
            responder.respond("text/css", css("p { color: rgb(255, 0, 0) }"));
        } else {
            queue.borrow_mut().push(responder);
        }
    });
    app.load_html("<link rel=stylesheet href=a.css><p>x</p>");
    app.tick(0);
    let p = node(&app, "p");
    assert!(app.resource_changed("a.css"));
    app.tick(1);
    assert_eq!(color(&app, p), "rgb(255, 0, 0)");
    assert!(app.frame().unwrap().resources_pending());
    // Changed again before the first new text came: the later answer
    // wins, whichever order the two come in.
    assert!(app.resource_changed("a.css"));
    app.tick(2);
    let (older, newer) = {
        let mut waiting = waiting.borrow_mut();
        assert_eq!(waiting.len(), 2);
        let newer = waiting.pop().unwrap();
        (waiting.pop().unwrap(), newer)
    };
    newer.respond("text/css", css("p { color: rgb(0, 0, 255) }"));
    app.tick(3);
    assert_eq!(color(&app, p), "rgb(0, 0, 255)");
    assert!(!app.frame().unwrap().resources_pending());
    older.respond("text/css", css("p { color: rgb(0, 128, 0) }"));
    app.tick(4);
    assert_eq!(color(&app, p), "rgb(0, 0, 255)");
}

#[test]
fn a_changed_sheet_that_no_longer_loads_is_dropped_and_logged() {
    let (mut app, files, _) = serving(&[("a.css", "text/css", css("p { color: rgb(255, 0, 0) }"))]);
    let logged = Rc::new(RefCell::new(Vec::new()));
    let log = logged.clone();
    app.set_log(move |level, message| log.borrow_mut().push((level, message.to_owned())));
    app.load_html("<link rel=stylesheet href=a.css><p>x</p>");
    app.tick(0);
    let p = node(&app, "p");
    assert!(logged.borrow().is_empty());
    files.borrow_mut().remove("a.css");
    assert!(app.resource_changed("a.css"));
    app.tick(1);
    assert_eq!(color(&app, p), "rgb(0, 0, 0)");
    let logged = logged.borrow();
    assert_eq!(logged.len(), 1, "{logged:?}");
    assert_eq!(logged[0].0, LogLevel::Warning);
    assert!(logged[0].1.contains("a.css"), "{}", logged[0].1);
    app.verify_frame().unwrap();
}

#[test]
fn a_url_the_page_has_not_asked_for_is_not_asked_for() {
    let (mut app, _, asked) = serving(&[("a.css", "text/css", css("p { color: red }"))]);
    app.load_html("<link rel=stylesheet href=a.css><p>x</p>");
    app.tick(0);
    assert!(!app.resource_changed("b.css"));
    assert!(!app.resource_changed("font:Noto Sans?weight=400&style=normal"));
    app.tick(1);
    // A new document forgets the old one's resources, and a change told
    // of before it came.
    assert!(app.resource_changed("a.css"));
    app.load_html("<p>y</p>");
    app.tick(2);
    assert!(!app.resource_changed("a.css"));
    app.tick(3);
    assert_eq!(*asked.borrow(), ["a.css"]);
}
