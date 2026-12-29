use erk_dom::{Document, LocalName, NodeId};
use erk_style::style::values::computed::Display;
use erk_style::style::values::generics::length::GenericMargin;
use erk_style::{ComputedValues, Interaction, InvalidSelector, StyleEngine, Styles, query};

fn style(html: &str) -> (Document, Styles) {
    let doc = Document::parse_html(html);
    let styles = StyleEngine::new(800.0, 600.0).style(&doc);
    (doc, styles)
}

/// The first element with the given tag, in tree order.
fn find(doc: &Document, tag: &str) -> NodeId {
    let tag = LocalName::from(tag);
    let mut stack = vec![doc.root()];
    while let Some(id) = stack.pop() {
        if doc
            .node(id)
            .and_then(|node| node.as_element())
            .is_some_and(|element| element.name.local == tag)
        {
            return id;
        }
        let mut children: Vec<_> = doc.children(id).collect();
        children.reverse();
        stack.extend(children);
    }
    panic!("no <{tag}> in the document");
}

fn computed(
    doc: &Document,
    styles: &Styles,
    tag: &str,
) -> erk_style::style::servo_arc::Arc<ComputedValues> {
    styles
        .computed(find(doc, tag))
        .unwrap_or_else(|| panic!("<{tag}> was not styled"))
}

fn rgb(style: &ComputedValues) -> [f32; 3] {
    let color = style.clone_color();
    [color.components.0, color.components.1, color.components.2]
}

#[test]
fn author_stylesheet_applies() {
    let (doc, styles) = style("<style>p { color: red }</style><p>x</p>");
    assert_eq!(rgb(&computed(&doc, &styles, "p")), [1.0, 0.0, 0.0]);
}

#[test]
fn user_agent_stylesheet_makes_headings_blocks_with_larger_text() {
    let (doc, styles) = style("<h1>Başlık</h1>");
    let h1 = computed(&doc, &styles, "h1");

    assert_eq!(h1.get_box().clone_display(), Display::Block);
    assert_eq!(h1.get_font().clone_font_size().computed_size().px(), 32.0);
}

#[test]
fn style_attribute_applies() {
    let (doc, styles) = style(r#"<p style="margin-top: 7px">x</p>"#);
    let margin = computed(&doc, &styles, "p").clone_margin_top();

    let GenericMargin::LengthPercentage(length) = margin else {
        panic!("margin-top should be a length, got {margin:?}");
    };
    assert_eq!(length.to_length().map(|l| l.px()), Some(7.0));
}

#[test]
fn inherited_properties_flow_down() {
    let (doc, styles) = style("<style>body { color: blue }</style><p>x</p>");
    assert_eq!(rgb(&computed(&doc, &styles, "p")), [0.0, 0.0, 1.0]);
}

#[test]
fn class_and_id_selectors_match() {
    let (doc, styles) = style(
        r#"<style>
            .uyari { color: red }
            #ana { color: lime }
        </style>
        <p class="a uyari">x</p><div id="ana">y</div>"#,
    );
    assert_eq!(rgb(&computed(&doc, &styles, "p")), [1.0, 0.0, 0.0]);
    assert_eq!(rgb(&computed(&doc, &styles, "div")), [0.0, 1.0, 0.0]);
}

#[test]
fn bgcolor_sets_the_background_colour() {
    let (doc, styles) = style(r##"<table bgcolor="#336699"><tr><td>x</td></tr></table>"##);
    let table = computed(&doc, &styles, "table");
    let colour = table.resolve_color(&table.get_background().background_color);
    let [r, g, b] = [
        colour.components.0,
        colour.components.1,
        colour.components.2,
    ];
    assert_eq!(
        [r, g, b].map(|c| (c * 255.0).round() as u8),
        [0x33, 0x66, 0x99]
    );
}

#[test]
fn align_sets_text_align() {
    use erk_style::style::values::computed::TextAlign;
    let (doc, styles) = style(r#"<p align="center">x</p><div align="right">y</div>"#);
    let align = |tag| {
        computed(&doc, &styles, tag)
            .get_inherited_text()
            .clone_text_align()
    };
    // Styled only: text-align is not laid out until inline layout (M1).
    assert_eq!(align("p"), TextAlign::MozCenter);
    assert_eq!(align("div"), TextAlign::MozRight);
}

#[test]
fn elements_inside_display_none_are_not_styled() {
    let (doc, styles) = style("<div style=\"display: none\"><p>x</p></div>");
    assert!(styles.computed(find(&doc, "div")).is_some());
    assert!(styles.computed(find(&doc, "p")).is_none());
}

#[test]
fn css_custom_properties_resolve() {
    // Utility-first CSS such as Tailwind leans on custom properties.
    let (doc, styles) = style(
        "<style>:root { --vurgu: rgb(0, 51, 255) } p { color: var(--vurgu) }</style><p>x</p>",
    );
    let [r, g, b] = rgb(&computed(&doc, &styles, "p"));
    assert_eq!([r, g, b].map(|c| (c * 255.0).round() as u8), [0, 51, 255]);
}

#[test]
fn resolution_media_queries_see_the_device_scale() {
    let html = "<style>p { color: blue } @media (min-resolution: 2dppx) { p { color: red } }</style><p>x</p>";
    let doc = Document::parse_html(html);
    let at = |scale: f32| {
        let styles = StyleEngine::new(400.0, 300.0)
            .with_device_scale(scale)
            .style(&doc);
        rgb(&computed(&doc, &styles, "p"))
    };
    assert_eq!(at(1.0), [0.0, 0.0, 1.0]);
    assert_eq!(at(2.0), [1.0, 0.0, 0.0]);
}

#[test]
fn the_viewport_stays_in_css_pixels_at_any_scale() {
    // 400 CSS pixels wide, whatever the device pixels.
    let html =
        "<style>p { color: blue } @media (max-width: 400px) { p { color: red } }</style><p>x</p>";
    let doc = Document::parse_html(html);
    let styles = StyleEngine::new(400.0, 300.0)
        .with_device_scale(2.0)
        .style(&doc);
    assert_eq!(rgb(&computed(&doc, &styles, "p")), [1.0, 0.0, 0.0]);
}

const STATES: &str = "<style>
    section:hover, section:active, section:focus-within { color: rgb(0, 0, 255) }
    p:hover { color: rgb(255, 0, 0) }
    p:active { color: rgb(0, 255, 0) }
    p:focus { color: rgb(255, 255, 0) }
    </style><section><article><p>x</p></article><aside>y</aside></section>";

fn style_with(interaction: impl Fn(&Document) -> Interaction) -> (Document, Styles) {
    let doc = Document::parse_html(STATES);
    let styles = StyleEngine::new(800.0, 600.0).style_with(&doc, &interaction(&doc));
    (doc, styles)
}

#[test]
fn hover_active_and_focus_match_the_element_the_user_points_at() {
    let black = [0.0, 0.0, 0.0];
    let (doc, styles) = style_with(|_| Interaction::default());
    assert_eq!(rgb(&computed(&doc, &styles, "p")), black);
    assert_eq!(rgb(&computed(&doc, &styles, "section")), black);

    for (state, colour) in [
        ("hover", [1.0, 0.0, 0.0]),
        ("active", [0.0, 1.0, 0.0]),
        ("focus", [1.0, 1.0, 0.0]),
    ] {
        let (doc, styles) = style_with(|doc| {
            let p = Some(find(doc, "p"));
            match state {
                "hover" => Interaction {
                    hover: p,
                    ..Default::default()
                },
                "active" => Interaction {
                    active: p,
                    ..Default::default()
                },
                _ => Interaction {
                    focus: p,
                    ..Default::default()
                },
            }
        });
        assert_eq!(rgb(&computed(&doc, &styles, "p")), colour, "{state}");
        // The state reaches the ancestors (`:focus-within` for the focus)...
        assert_eq!(
            rgb(&computed(&doc, &styles, "section")),
            [0.0, 0.0, 1.0],
            "{state}"
        );
        // ...and not a sibling.
        assert_eq!(
            rgb(&computed(&doc, &styles, "aside")),
            [0.0, 0.0, 1.0],
            "{state}: inherits from section"
        );
    }

    // The sibling under the pointer: its parent hovers, the paragraph does not.
    let (doc, styles) = style_with(|doc| Interaction {
        hover: Some(find(doc, "aside")),
        ..Default::default()
    });
    assert_eq!(rgb(&computed(&doc, &styles, "section")), [0.0, 0.0, 1.0]);
    assert_eq!(
        rgb(&computed(&doc, &styles, "p")),
        [0.0, 0.0, 1.0],
        "inherits; not :hover"
    );
}

#[test]
fn a_node_that_is_not_in_the_document_puts_no_element_in_a_state() {
    // The paragraph's slot one generation on: a node removed and replaced.
    let stale = |doc: &Document| NodeId::from_bits(find(doc, "p").to_bits() + (1 << 32));
    let (doc, styles) = style_with(|doc| Interaction {
        hover: stale(doc),
        active: stale(doc),
        focus: stale(doc),
        focus_visible: true,
        forced: Vec::new(),
    });
    for tag in ["section", "article", "p", "aside"] {
        assert_eq!(rgb(&computed(&doc, &styles, tag)), [0.0, 0.0, 0.0], "{tag}");
    }
}

#[test]
fn styles_say_which_states_their_selectors_depend_on() {
    let doc = Document::parse_html(STATES);
    let p = Some(find(&doc, "p"));
    let none = Interaction::default();
    let styles = StyleEngine::new(800.0, 600.0).style(&doc);
    for changed in [
        Interaction {
            hover: p,
            ..none.clone()
        },
        Interaction {
            active: p,
            ..none.clone()
        },
        Interaction {
            focus: p,
            ..none.clone()
        },
    ] {
        assert!(styles.react_to(&none, &changed), "{changed:?}");
        assert!(!styles.react_to(&changed, &changed), "{changed:?}");
    }

    let doc = Document::parse_html("<style>p:hover { color: red }</style><p>x</p>");
    let p = Some(find(&doc, "p"));
    let styles = StyleEngine::new(800.0, 600.0).style(&doc);
    assert!(styles.react_to(
        &none,
        &Interaction {
            hover: p,
            ..none.clone()
        }
    ));
    assert!(!styles.react_to(
        &none,
        &Interaction {
            active: p,
            ..none.clone()
        }
    ));
    assert!(!styles.react_to(
        &none,
        &Interaction {
            focus: p,
            ..none.clone()
        }
    ));

    let doc = Document::parse_html("<p>x</p>");
    let p = Some(find(&doc, "p"));
    let styles = StyleEngine::new(800.0, 600.0).style(&doc);
    let all = Interaction {
        hover: p,
        active: p,
        focus: p,
        focus_visible: true,
        forced: Vec::new(),
    };
    assert!(
        !styles.react_to(&none, &all),
        "the UA stylesheet has no state rules"
    );
}

const QUERIED: &str = r#"<main id="m"><ul class="liste">
    <li id="a" class="oge">bir</li>
    <li id="b" class="oge secili" data-x="1">iki</li>
    <li id="c">üç <span id="s" class="oge">içte</span></li>
  </ul><button id="d" disabled>tamam</button></main><p id="e">son</p>"#;

fn ids(doc: &Document, nodes: &[NodeId]) -> Vec<String> {
    nodes
        .iter()
        .map(|node| {
            doc.node(*node)
                .and_then(|node| node.as_element())
                .and_then(|element| element.attr(&erk_dom::local_name!("id")))
                .unwrap_or("?")
                .to_owned()
        })
        .collect()
}

#[test]
fn queries_find_what_css_selectors_match_in_document_order() {
    let doc = Document::parse_html(QUERIED);
    let none = Interaction::default();
    let find = |selector: &str| ids(&doc, &query(&doc, doc.root(), selector, &none).unwrap());
    assert_eq!(find("#b"), ["b"]);
    assert_eq!(find(".oge"), ["a", "b", "s"]);
    assert_eq!(find("li.oge.secili"), ["b"]);
    assert_eq!(find("ul > .oge"), ["a", "b"]);
    assert_eq!(find("li span"), ["s"]);
    assert_eq!(find("[data-x='1']"), ["b"]);
    assert_eq!(find("li:first-child, p"), ["a", "e"]);
    assert_eq!(find("li:not(.oge)"), ["c"]);
    assert_eq!(find("button[disabled], li:nth-child(2)"), ["b", "d"]);
    assert_eq!(find("li + li"), ["b", "c"]);
    assert!(find("#yok").is_empty());

    // Inside a scope only, and `:scope` is the scope.
    let ul = query(&doc, doc.root(), "ul", &none).unwrap()[0];
    let inside = |selector: &str| ids(&doc, &query(&doc, ul, selector, &none).unwrap());
    assert_eq!(inside(".oge"), ["a", "b", "s"]);
    assert!(inside("p").is_empty());
    assert!(inside("ul").is_empty(), "not the scope itself");
    assert_eq!(inside(":scope > li"), ["a", "b", "c"]);

    // State pseudo-classes follow the interaction.
    let s = Some(query(&doc, doc.root(), "#s", &none).unwrap()[0]);
    let hovering = Interaction {
        hover: s,
        ..none.clone()
    };
    assert_eq!(
        ids(
            &doc,
            &query(&doc, doc.root(), "li:hover", &hovering).unwrap()
        ),
        ["c"]
    );
    assert!(
        query(&doc, doc.root(), "li:hover", &none)
            .unwrap()
            .is_empty()
    );

    for bad in ["", "#", "li >", "!!", "::"] {
        assert_eq!(
            query(&doc, doc.root(), bad, &none),
            Err(InvalidSelector),
            "{bad:?}"
        );
    }
}
