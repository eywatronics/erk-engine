//! Linked style sheets (p1-contract §6, the M7 plan's step before M7.5):
//! a `<link rel=stylesheet>` is asked of the host's resource provider,
//! joins the cascade in document order among the `<style>` elements, and
//! a sheet that does not load is logged while the rest of the page
//! renders.

use std::cell::RefCell;
use std::rc::Rc;

use erk::{App, Config, LogLevel, Node, ResourceKind, Responder, RuleOrigin};

/// What the provider was asked for, in order.
type Asked = Rc<RefCell<Vec<(String, ResourceKind)>>>;

/// A windowless app whose provider serves `sheets` (URL, MIME, text) and
/// answers any other URL as missing.
fn app_with(sheets: &[(&str, &str, &str)]) -> (App, Asked) {
    let mut app = App::headless(Config {
        width: 100,
        height: 60,
        system_fonts: false,
        ..Config::default()
    })
    .unwrap();
    let asked = Rc::new(RefCell::new(Vec::new()));
    let seen = asked.clone();
    let sheets: Vec<(String, String, Vec<u8>)> = sheets
        .iter()
        .map(|(url, mime, css)| {
            (
                (*url).to_owned(),
                (*mime).to_owned(),
                css.as_bytes().to_vec(),
            )
        })
        .collect();
    app.set_resource_provider(move |_, request, responder| {
        seen.borrow_mut().push((request.url.clone(), request.kind));
        match sheets.iter().find(|(url, _, _)| *url == request.url) {
            Some((_, mime, data)) => responder.respond(mime, data.clone()),
            None => responder.missing(),
        }
    });
    (app, asked)
}

fn node(app: &App, selector: &str) -> Node {
    app.query(None, selector).unwrap().unwrap()
}

fn pixel(app: &App, x: usize, y: usize) -> [u8; 3] {
    let frame = app.frame().unwrap();
    let at = (y * usize::from(frame.width()) + x) * 4;
    let rgba = frame.rgba();
    [rgba[at], rgba[at + 1], rgba[at + 2]]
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

fn stylesheet(url: &str) -> (String, ResourceKind) {
    (url.to_owned(), ResourceKind::Stylesheet)
}

#[test]
fn a_linked_sheet_answered_at_once_styles_the_first_frame() {
    let (mut app, asked) = app_with(&[(
        "ana.css",
        "text/css",
        "body { margin: 0; background: rgb(0, 0, 255) }",
    )]);
    app.set_verifying(true);
    app.load_html(r#"<link rel="stylesheet" href="ana.css"><p>x</p>"#);
    app.tick(0);
    assert_eq!(*asked.borrow(), [stylesheet("ana.css")]);
    assert_eq!(pixel(&app, 50, 50), [0, 0, 255]);
    assert!(!app.frame().unwrap().resources_pending());
    // The frame is what styling the document from nothing gives, sheet
    // and all.
    app.verify_frame().unwrap();
}

#[test]
fn only_a_link_to_a_style_sheet_is_asked_for_once_wherever_it_is() {
    let (mut app, asked) = app_with(&[]);
    app.load_html(
        r#"<link rel="stylesheet" href="a.css">
        <link rel="STYLESHEET icon" href="  b.css  ">
        <link rel="alternate stylesheet" href="alternatif.css">
        <link rel="icon" href="simge.png">
        <link rel="stylesheet" href="  ">
        <link rel="stylesheet">
        <link rel="stylesheet" href="a.css">
        <body><div style="display: none"><link rel=stylesheet href=gizli.css></div>"#,
    );
    app.tick(0);
    assert_eq!(
        *asked.borrow(),
        [
            stylesheet("a.css"),
            stylesheet("b.css"),
            stylesheet("gizli.css")
        ]
    );
}

#[test]
fn a_sheet_that_does_not_load_is_logged_and_the_rest_of_the_page_renders() {
    let (mut app, _) = app_with(&[
        (
            "var.css",
            "text/css; charset=utf-8",
            "body { margin: 0; background: rgb(0, 128, 0) }",
        ),
        (
            "duz.txt",
            "text/plain",
            "body { background: rgb(255, 0, 0) }",
        ),
    ]);
    let logged = Rc::new(RefCell::new(Vec::new()));
    let log = logged.clone();
    app.set_log(move |level, message| log.borrow_mut().push((level, message.to_owned())));
    app.load_html(
        r#"<link rel=stylesheet href=yok.css><link rel=stylesheet href=var.css>
        <link rel=stylesheet href=duz.txt><p>x</p>"#,
    );
    app.tick(0);
    assert_eq!(pixel(&app, 50, 50), [0, 128, 0]);
    let logged = logged.borrow();
    assert_eq!(logged.len(), 2, "{logged:?}");
    for (level, _) in logged.iter() {
        assert_eq!(*level, LogLevel::Warning);
    }
    assert!(
        logged.iter().any(|(_, m)| m.contains("yok.css")),
        "{logged:?}"
    );
    assert!(
        logged.iter().any(|(_, m)| m.contains("duz.txt")),
        "{logged:?}"
    );
    assert!(!app.frame().unwrap().resources_pending());
}

#[test]
fn a_sheet_answered_later_restyles_the_page() {
    let mut app = App::headless(Config {
        width: 100,
        height: 60,
        system_fonts: false,
        ..Config::default()
    })
    .unwrap();
    let waiting: Rc<RefCell<Vec<Responder>>> = Rc::new(RefCell::new(Vec::new()));
    let queue = waiting.clone();
    app.set_resource_provider(move |_, _, responder| queue.borrow_mut().push(responder));
    app.set_verifying(true);
    app.load_html(
        r#"<body style="margin: 0; background: rgb(1, 2, 3)"><link rel=stylesheet href=sonra.css>"#,
    );
    app.tick(0);
    assert_eq!(pixel(&app, 50, 50), [1, 2, 3]);
    assert!(app.frame().unwrap().resources_pending());
    let responder = waiting.borrow_mut().pop().unwrap();
    std::thread::spawn(move || {
        responder.respond(
            "",
            b"body { background: rgb(200, 100, 50) !important }".to_vec(),
        );
    })
    .join()
    .unwrap();
    app.tick(1);
    assert_eq!(pixel(&app, 50, 50), [200, 100, 50]);
    assert!(!app.frame().unwrap().resources_pending());
    app.verify_frame().unwrap();
}

#[test]
fn a_byte_order_mark_is_not_part_of_the_sheet() {
    let (mut app, _) = app_with(&[("bom.css", "text/css", "\u{feff}p { color: rgb(0, 0, 255) }")]);
    app.load_html("<link rel=stylesheet href=bom.css><p>x</p>");
    app.tick(0);
    let p = node(&app, "p");
    assert_eq!(color(&app, p), "rgb(0, 0, 255)");
}

#[test]
fn the_matched_rules_name_the_link_and_where_the_rule_starts_in_its_sheet() {
    let (mut app, _) = app_with(&[
        (
            "a.css",
            "text/css",
            "/* bir */\n  p.x { color: rgb(1, 1, 1) }\n\n p { margin: 0 }",
        ),
        ("b.css", "text/css", "p.x { color: rgb(3, 3, 3) }"),
    ]);
    app.load_html(
        "<link rel=stylesheet href=a.css><style>p.x { color: rgb(2, 2, 2) }</style>\
         <link rel=stylesheet href=' b.css'><p class=x>x</p>",
    );
    app.tick(0);
    let p = node(&app, "p");
    let links = app.query_all(None, "link").unwrap();
    let style = node(&app, "style");
    let rules = app.matched_rules(p).unwrap();
    let author: Vec<&RuleOrigin> = rules
        .iter()
        .map(|rule| &rule.origin)
        .filter(|origin| !matches!(origin, RuleOrigin::UserAgent { .. }))
        .collect();
    // The strongest first: equally specific, the later sheet wins.
    assert_eq!(
        author,
        [
            &RuleOrigin::Linked {
                element: links[1],
                href: "b.css".to_owned(),
                line: 1,
                column: 1,
            },
            &RuleOrigin::Style {
                element: style,
                line: 1,
                column: 1,
            },
            &RuleOrigin::Linked {
                element: links[0],
                href: "a.css".to_owned(),
                line: 2,
                column: 3,
            },
            &RuleOrigin::Linked {
                element: links[0],
                href: "a.css".to_owned(),
                line: 4,
                column: 2,
            },
        ]
    );
    assert_eq!(color(&app, p), "rgb(3, 3, 3)");
}

#[test]
fn a_link_the_host_adds_or_points_elsewhere_is_asked_for() {
    let (mut app, asked) = app_with(&[
        ("kirmizi.css", "text/css", "p { color: rgb(255, 0, 0) }"),
        ("mavi.css", "text/css", "p { color: rgb(0, 0, 255) }"),
    ]);
    app.load_html("<p>x</p>");
    app.tick(0);
    assert!(asked.borrow().is_empty());
    let p = node(&app, "p");
    let head = node(&app, "head");
    let link = app.create_element("link").unwrap();
    app.set_attr(link, "rel", "stylesheet").unwrap();
    app.set_attr(link, "href", "kirmizi.css").unwrap();
    app.append(head, link).unwrap();
    app.tick(1);
    assert_eq!(color(&app, p), "rgb(255, 0, 0)");
    app.set_attr(link, "href", "mavi.css").unwrap();
    app.tick(2);
    assert_eq!(color(&app, p), "rgb(0, 0, 255)");
    // Back to a sheet already here: nothing is asked again.
    app.set_attr(link, "href", "kirmizi.css").unwrap();
    app.tick(3);
    assert_eq!(color(&app, p), "rgb(255, 0, 0)");
    // Not a style sheet any more.
    app.set_attr(link, "rel", "icon").unwrap();
    app.tick(4);
    assert_eq!(color(&app, p), "rgb(0, 0, 0)");
    assert_eq!(
        *asked.borrow(),
        [stylesheet("kirmizi.css"), stylesheet("mavi.css")]
    );
    // A new document asks for its sheets anew.
    app.load_html("<link rel=stylesheet href=mavi.css><p>y</p>");
    app.tick(5);
    let p = node(&app, "p");
    assert_eq!(color(&app, p), "rgb(0, 0, 255)");
    assert_eq!(asked.borrow().len(), 3);
}
