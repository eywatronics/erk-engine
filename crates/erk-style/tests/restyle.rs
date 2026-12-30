//! Restyling frame after frame (M5.3): every frame's styles equal a full
//! style's, and a change restyles only what it reaches.

use erk_dom::{Document, NodeId, local_name};
use erk_invalidation::journal::{Journal, connected};
use erk_style::{
    ForcedState, Interaction, Invalidation, LinkedSheets, Restyler, StyleEngine, Styles,
    Transitions, same_style,
};

/// A document changed the way the engine's page changes it, recording each
/// change in a journal, and restyled once per frame.
struct Session {
    doc: Document,
    journal: Journal,
    restyler: Restyler,
    interaction: Interaction,
    /// The linked sheets the host has given.
    linked: LinkedSheets,
}

impl Session {
    fn new(html: &str) -> Self {
        let mut session = Self {
            doc: Document::parse_html(html),
            journal: Journal::new_document(),
            restyler: Restyler::new(StyleEngine::new(800.0, 600.0)),
            interaction: Interaction::default(),
            linked: LinkedSheets::default(),
        };
        session.frame();
        session
    }

    fn find(&self, id_attr: &str) -> NodeId {
        let mut stack = vec![self.doc.root()];
        while let Some(id) = stack.pop() {
            stack.extend(self.doc.children(id));
            let found = self
                .doc
                .node(id)
                .and_then(|node| node.as_element())
                .is_some_and(|element| element.attr(&local_name!("id")) == Some(id_attr));
            if found {
                return id;
            }
        }
        panic!("no #{id_attr}");
    }

    fn set_attr(&mut self, id: NodeId, name: &str, value: &str) {
        self.journal.touch(&self.doc, id);
        self.doc.set_attr(id, name, value).unwrap();
    }

    fn remove_attr(&mut self, id: NodeId, name: &str) {
        self.journal.touch(&self.doc, id);
        self.doc.remove_attr(id, name).unwrap();
    }

    /// Check or uncheck `id`, noting every control that changes with it,
    /// as the engine's page does.
    fn set_checked(&mut self, id: NodeId, checked: bool) {
        for with in self.doc.checked_with(id) {
            self.journal.touch(&self.doc, with);
        }
        self.doc.set_checked(id, checked).unwrap();
    }

    fn create(&mut self, tag: &str) -> NodeId {
        let made = self.doc.create_element(tag).unwrap();
        self.journal.created(made);
        made
    }

    fn insert(&mut self, parent: NodeId, child: NodeId, before: Option<NodeId>) {
        if let Some(old) = self.doc.node(child).and_then(|node| node.parent()) {
            self.journal.touch(&self.doc, old);
        }
        self.journal.touch(&self.doc, parent);
        let joins = !connected(&self.doc, child);
        self.doc.insert(parent, child, before).unwrap();
        if joins && connected(&self.doc, child) {
            self.journal.arrived(&self.doc, child);
        }
    }

    fn detach(&mut self, id: NodeId) {
        if let Some(parent) = self.doc.node(id).and_then(|node| node.parent()) {
            self.journal.touch(&self.doc, parent);
        }
        self.doc.detach(id);
    }

    fn remove(&mut self, id: NodeId) {
        if let Some(parent) = self.doc.node(id).and_then(|node| node.parent()) {
            self.journal.touch(&self.doc, parent);
        }
        self.doc.remove(id);
    }

    fn set_text(&mut self, id: NodeId, text: &str) {
        self.journal.touch(&self.doc, id);
        self.doc.set_text(id, text).unwrap();
        if self.doc.node(id).is_some_and(|n| n.as_element().is_some())
            && let Some(child) = self.doc.children(id).next()
        {
            self.journal.created(child);
        }
    }

    /// Restyle, and check every element's style against a full style.
    fn frame(&mut self) -> Styles {
        let (changes, _) = self.journal.take(&self.doc);
        let styles = self
            .restyler
            .restyle(&self.doc, &self.interaction, &changes, &self.linked);
        let full = StyleEngine::new(800.0, 600.0).style_at(
            &self.doc,
            &self.interaction,
            &Transitions::default(),
            &self.linked,
        );
        assert_eq!(styles.linked_sheets(), full.linked_sheets());
        let mut stack = vec![self.doc.root()];
        while let Some(id) = stack.pop() {
            stack.extend(self.doc.children(id));
            match (styles.computed(id), full.computed(id)) {
                (Some(restyled), Some(full)) => assert!(
                    same_style(&restyled, &full),
                    "{id:?} is styled otherwise than a full style styles it"
                ),
                (None, None) => {}
                (restyled, full) => panic!(
                    "{id:?}: restyled {}, full style {}",
                    restyled.is_some(),
                    full.is_some()
                ),
            }
        }
        styles
    }
}

/// `count` items with ids `i0`, `i1`, ...
fn items(tag: &str, count: usize) -> String {
    (0..count)
        .map(|i| format!("<{tag} id=i{i}><span>{i}</span></{tag}>"))
        .collect()
}

fn damage_of(styles: &Styles, id: NodeId) -> Invalidation {
    styles
        .damage()
        .iter()
        .find(|(node, _)| *node == id)
        .map_or(Invalidation::NONE, |(_, bits)| *bits)
}

// A restyled element's children are styled again too: Stylo cascades them
// anew whenever their parent's style changed, however it changed. Their
// own children it leaves alone when the children's styles come out equal.

#[test]
fn a_class_restyles_only_the_element_it_is_on() {
    let html = format!(
        "<style>.on {{ background: red }}</style><div>{}</div>",
        items("p", 200)
    );
    let mut s = Session::new(&html);
    let p = s.find("i7");
    s.set_attr(p, "class", "on");
    let styles = s.frame();
    // The paragraph and its span.
    assert_eq!(styles.styled(), 2);
    assert_eq!(
        damage_of(&styles, p),
        Invalidation::PAINT_SELF | Invalidation::HIT_TEST | Invalidation::A11Y_SELF
    );
    // Nothing changed: nothing is styled.
    assert_eq!(s.frame().styled(), 0);
    s.remove_attr(p, "class");
    assert_eq!(s.frame().styled(), 2);
}

#[test]
fn the_styles_keep_what_each_restyled_element_had_before() {
    use erk_style::style::color::AbsoluteColor;
    let color =
        |style: &erk_style::style::properties::ComputedValues| style.get_inherited_text().color;
    let mut s = Session::new(
        "<style>.x { color: rgb(0, 0, 255) } .y { color: rgb(0, 128, 0) }\
         .on { color: rgb(255, 0, 0) }</style><p id=a class=x>a</p><p id=b class=y>b</p>",
    );
    let (a, b) = (s.find("a"), s.find("b"));
    s.set_attr(a, "class", "on");
    s.set_attr(b, "class", "on");
    let styles = s.frame();
    // In the order of the damage, each the style it had.
    let damaged: Vec<NodeId> = styles.damage().iter().map(|(id, _)| *id).collect();
    assert_eq!(damaged.len(), 2);
    assert!(damaged.contains(&a) && damaged.contains(&b));
    assert_eq!(styles.before().len(), 2);
    for (id, old) in damaged.iter().zip(styles.before()) {
        let was = if *id == a {
            AbsoluteColor::srgb_legacy(0, 0, 255, 1.0)
        } else {
            AbsoluteColor::srgb_legacy(0, 128, 0, 1.0)
        };
        assert_eq!(color(old.as_ref().unwrap()), was);
        assert_eq!(
            color(&styles.computed(*id).unwrap()),
            AbsoluteColor::srgb_legacy(255, 0, 0, 1.0)
        );
    }
    // Styles kept for a frame that changed nothing have nothing before.
    let kept = styles.unchanged();
    assert!(kept.damage().is_empty() && kept.before().is_empty());
}

#[test]
fn an_inherited_property_restyles_the_descendants_that_inherit_it() {
    let html = format!(
        "<style>.on {{ color: red }}</style><div>{}</div>",
        items("p", 50)
    );
    let mut s = Session::new(&html);
    let p = s.find("i3");
    s.set_attr(p, "class", "on");
    // The paragraph and its span.
    assert_eq!(s.frame().styled(), 2);
}

#[test]
fn a_sibling_combinator_restyles_the_sibling() {
    let html = format!(
        "<style>.a + p {{ color: red }} .a ~ p.far {{ color: blue }}</style><div>{}<p class=far id=far></p></div>",
        items("p", 20)
    );
    let mut s = Session::new(&html);
    let p = s.find("i4");
    s.set_attr(p, "class", "a");
    let styles = s.frame();
    // The next paragraph and its span; the far one.
    assert!(styles.styled() <= 4, "{}", styles.styled());
    assert!(styles.styled() >= 3);
}

#[test]
fn a_descendant_selector_restyles_the_descendants() {
    let mut s = Session::new(
        "<style>.open span { color: red }</style><div id=box><p><span>a</span></p><p><span>b</span></p></div><div><span>c</span></div>",
    );
    let open = s.find("box");
    s.set_attr(open, "class", "open");
    assert_eq!(s.frame().styled(), 2);
}

#[test]
fn has_is_not_parsed_yet() {
    // Stylo 0.20 does not parse `:has()` in Servo mode, so a rule using it
    // is dropped and nothing depends on it. The day it parses, restyling
    // must restyle its anchors (see `restyle.rs`); this test says when.
    let color = |rule: &str| {
        let s = Session::new(&format!(
            "<style>{rule} {{ color: red }}</style><div class=card id=card><p class=picked>x</p></div>"
        ));
        let styles = StyleEngine::new(800.0, 600.0).style(&s.doc);
        format!(
            "{:?}",
            styles.computed(s.find("card")).unwrap().clone_color()
        )
    };
    // The same rule without `:has()` applies, so the test would see one.
    assert_ne!(color(".card"), color(".none"));
    assert_eq!(
        color(".card:has(.picked)"),
        color(".none"),
        "`:has()` matches now: restyling must restyle its anchors"
    );
}

#[test]
fn hovering_restyles_the_hovered_chain_only() {
    let html = format!(
        "<style>li:hover {{ background: yellow }}</style><ul>{}</ul>",
        items("li", 100)
    );
    let mut s = Session::new(&html);
    let li = s.find("i40");
    s.interaction.hover = Some(li);
    // The item and its span.
    assert_eq!(s.frame().styled(), 2);
    s.interaction.hover = Some(s.find("i41"));
    // The one it left and the one it entered.
    assert_eq!(s.frame().styled(), 4);
}

fn is_red(styles: &Styles, id: NodeId) -> bool {
    styles.computed(id).unwrap().get_inherited_text().color
        == erk_style::style::color::AbsoluteColor::srgb_legacy(255, 0, 0, 1.0)
}

#[test]
fn disabling_a_fieldset_restyles_the_controls_in_it() {
    // The fieldset's attribute changes; the controls' do not.
    let mut s = Session::new(
        "<style>:disabled { color: rgb(255, 0, 0) }</style>\
         <fieldset id=f><legend><input id=l></legend><div><input id=i></div></fieldset>",
    );
    let (f, i, l) = (s.find("f"), s.find("i"), s.find("l"));
    s.set_attr(f, "disabled", "");
    let styles = s.frame();
    // Not the first legend's: a disabled fieldset leaves it alone.
    assert!(is_red(&styles, i) && !is_red(&styles, l));
    s.remove_attr(f, "disabled");
    assert!(!is_red(&s.frame(), i));
}

#[test]
fn checking_a_radio_restyles_the_one_it_unchecks() {
    let mut s = Session::new(
        "<style>:checked { color: rgb(255, 0, 0) }</style>\
         <input type=radio name=r id=a checked><input type=radio name=r id=b>",
    );
    let (a, b) = (s.find("a"), s.find("b"));
    s.set_checked(b, true);
    let styles = s.frame();
    assert!(is_red(&styles, b) && !is_red(&styles, a));
}

#[test]
fn a_link_given_an_href_restyles_as_a_link() {
    let mut s = Session::new("<style>:link { color: rgb(255, 0, 0) }</style><a id=a>x</a>");
    let a = s.find("a");
    assert!(!is_red(&s.frame(), a));
    s.set_attr(a, "href", "#x");
    assert!(is_red(&s.frame(), a));
}

#[test]
fn a_popover_shows_while_it_is_in_the_top_layer() {
    use erk_style::style::computed_values::display::T as Display;
    use erk_style::style::computed_values::position::T as Position;
    let mut s = Session::new(
        "<style>:popover-open { color: rgb(0, 128, 0) }</style>         <div id=p popover>menu</div><div id=plain>text</div>",
    );
    let (p, plain) = (s.find("p"), s.find("plain"));
    let display = |s: &mut Session| s.frame().computed(p).unwrap().clone_display();
    assert_eq!(display(&mut s), Display::None);
    s.journal.touch(&s.doc, p);
    s.doc.add_to_top_layer(p, false).unwrap();
    let open = s.frame().computed(p).unwrap();
    assert_eq!(open.clone_display(), Display::Block);
    assert_eq!(open.clone_position(), Position::Fixed);
    assert_eq!(
        open.get_inherited_text().color,
        erk_style::style::color::AbsoluteColor::srgb_legacy(0, 128, 0, 1.0)
    );
    // Only a popover matches: another element in the top layer does not.
    s.journal.touch(&s.doc, plain);
    s.doc.add_to_top_layer(plain, false).unwrap();
    let styles = s.frame();
    assert_ne!(
        styles.computed(plain).unwrap().get_inherited_text().color,
        open.get_inherited_text().color
    );
    s.journal.touch(&s.doc, p);
    s.doc.remove_from_top_layer(p);
    assert_eq!(display(&mut s), Display::None);
}

#[test]
fn a_modal_dialog_matches_modal_and_has_a_backdrop() {
    use erk_style::style::computed_values::display::T as Display;
    use erk_style::style::computed_values::position::T as Position;
    let mut s = Session::new(
        "<style>dialog::backdrop { background-color: rgb(0, 0, 255) }          :modal { color: rgb(0, 128, 0) }</style><dialog id=d>d</dialog>",
    );
    let d = s.find("d");
    let full = |s: &Session| StyleEngine::new(800.0, 600.0).style_with(&s.doc, &s.interaction);
    assert_eq!(
        s.frame().computed(d).unwrap().clone_display(),
        Display::None
    );
    // Open, not modal: in the flow's place, no backdrop.
    s.set_attr(d, "open", "");
    let styles = s.frame();
    let open = styles.computed(d).unwrap();
    assert_eq!(open.clone_position(), Position::Absolute);
    assert!(styles.backdrop(d).is_none());
    // Modal: fixed, `:modal`, and a backdrop, as a full style has it.
    s.journal.touch(&s.doc, d);
    s.doc.add_to_top_layer(d, true).unwrap();
    let styles = s.frame();
    let modal = styles.computed(d).unwrap();
    assert_eq!(modal.clone_position(), Position::Fixed);
    assert_eq!(
        modal.get_inherited_text().color,
        erk_style::style::color::AbsoluteColor::srgb_legacy(0, 128, 0, 1.0)
    );
    let backdrop = styles.backdrop(d).expect("a backdrop");
    assert!(same_style(&backdrop, &full(&s).backdrop(d).unwrap()));
    assert_eq!(
        format!("{:?}", backdrop.get_background().background_color),
        format!(
            "{:?}",
            full(&s)
                .backdrop(d)
                .unwrap()
                .get_background()
                .background_color
        )
    );
    assert!(format!("{:?}", backdrop.get_background().background_color).contains("0.0, 0.0, 1.0"));
    // Out of the top layer: no backdrop.
    s.journal.touch(&s.doc, d);
    s.doc.remove_from_top_layer(d);
    assert!(s.frame().backdrop(d).is_none());
}

#[test]
fn appending_to_a_list_styles_only_the_new_item() {
    let html = format!(
        "<style>li {{ color: green }}</style><ul id=list>{}</ul>",
        items("li", 100)
    );
    let mut s = Session::new(&html);
    let list = s.find("list");
    let li = s.create("li");
    s.insert(list, li, None);
    assert_eq!(s.frame().styled(), 1);
}

#[test]
fn positional_selectors_restyle_the_siblings() {
    let html = format!(
        "<style>li:nth-child(odd) {{ color: red }} li:first-child {{ font-weight: bold }} li + li {{ margin: 1px }}</style><ul id=list>{}</ul>",
        items("li", 10)
    );
    let mut s = Session::new(&html);
    let list = s.find("list");
    let first = s.find("i0");
    let li = s.create("li");
    s.insert(list, li, Some(first));
    s.frame();
    s.remove(li);
    s.frame();
    let last = s.find("i9");
    s.remove(last);
    s.frame();
}

#[test]
fn being_empty_restyles_the_element_and_its_siblings() {
    let mut s = Session::new(
        "<style>p:empty { display: none } p:empty + span { color: red }</style><div><p id=p></p><span>x</span></div>",
    );
    let p = s.find("p");
    s.set_text(p, "now with text");
    s.frame();
    let text = s.doc.children(p).next().unwrap();
    s.journal.touch(&s.doc, text);
    s.doc.set_text(text, "").unwrap();
    s.frame();
    s.set_text(p, "");
    s.frame();
}

#[test]
fn a_moved_element_is_styled_where_it_went() {
    let mut s = Session::new(
        "<style>.y b { color: red } .x b { color: blue }</style><div class=x id=x><b id=b>b</b></div><div class=y id=y></div>",
    );
    let (b, y, x) = (s.find("b"), s.find("y"), s.find("x"));
    s.insert(y, b, None);
    // Layout learns which moved: its new place may not show in its style.
    assert_eq!(s.frame().moved(), [b]);
    assert!(s.frame().moved().is_empty());
    // Out of the document for a frame, then back.
    s.detach(b);
    s.frame();
    s.insert(x, b, None);
    s.frame();
}

#[test]
fn a_node_back_from_outside_the_document_is_styled_anew() {
    let mut s =
        Session::new("<style>.on { color: red }</style><div id=x><b id=b>b</b><i>i</i></div>");
    let (b, x) = (s.find("b"), s.find("x"));
    s.detach(b);
    s.frame();
    // Changed while outside: no frame saw the change.
    s.set_attr(b, "class", "on");
    s.frame();
    // Back where it was.
    s.insert(x, b, None);
    s.frame();
}

#[test]
fn a_new_node_in_a_removed_ones_slot_makes_everything_dirty() {
    let mut s = Session::new("<style>p { color: red }</style><div id=x><p id=p></p></div>");
    let (p, x) = (s.find("p"), s.find("x"));
    s.remove(p);
    let made = s.create("p");
    s.insert(x, made, None);
    // The arena gave the new node the removed one's slot.
    assert_eq!(made.index(), p.index());
    let styles = s.frame();
    assert_eq!(
        damage_of(&styles, made),
        Invalidation::ALL - Invalidation::STYLE_SELF - Invalidation::STYLE_SUBTREE
    );
}

#[test]
fn an_element_outside_the_root_element_has_no_style() {
    // Styling starts at the document's first element; a full style never
    // reaches an element beside it, so one that moved there loses its own.
    let mut s = Session::new("<div id=x><b id=b>b</b></div>");
    let (b, x) = (s.find("b"), s.find("x"));
    let root = s.doc.root();
    s.insert(root, b, None);
    s.frame();
    s.insert(x, b, None);
    s.frame();
}

#[test]
fn the_style_attribute_restyles_the_element() {
    let html = format!("<div>{}</div>", items("p", 50));
    let mut s = Session::new(&html);
    let p = s.find("i9");
    s.set_attr(p, "style", "width: 100px");
    let styles = s.frame();
    assert_eq!(styles.styled(), 2);
    let bits = damage_of(&styles, p);
    assert!(bits.contains(Invalidation::LAYOUT_SELF));
    assert!(!bits.contains(Invalidation::TEXT_SHAPE), "{bits:?}");
    s.set_attr(p, "style", "width: 100px; font-size: 30px");
    let bits = damage_of(&s.frame(), p);
    assert!(bits.contains(Invalidation::TEXT_SHAPE), "{bits:?}");
    s.set_attr(p, "style", "width: 100px; font-size: 30px; color: red");
    let styles = s.frame();
    let bits = damage_of(&styles, p);
    assert!(!bits.contains(Invalidation::LAYOUT_SELF), "{bits:?}");
    assert!(bits.contains(Invalidation::PAINT_SELF));
}

#[test]
fn a_changed_rule_restyles_only_what_it_can_match() {
    let html = format!(
        "<style id=sheet>.a {{ color: red }}</style><style>p {{ margin: 0 }}</style><div>{}</div>",
        items("p", 100)
    );
    let mut s = Session::new(&html);
    for i in [3, 50, 97] {
        let p = s.find(&format!("i{i}"));
        s.set_attr(p, "class", "a");
    }
    s.frame();
    let sheet = s.find("sheet");
    s.set_text(sheet, ".a { color: blue }");
    // The three paragraphs the rule matches, and their spans.
    assert_eq!(s.frame().styled(), 6);
    // The sheet is replaced whole, so what any of its rules can match
    // restyles: the three paragraphs again, but not their spans, since
    // the paragraphs' styles come out the same. The new rule matches
    // nothing.
    s.set_text(sheet, ".a { color: blue } .none { color: green }");
    assert_eq!(s.frame().styled(), 3);
    // A rule the type selector narrows to the paragraphs.
    s.set_text(sheet, ".a { color: blue } p { padding: 1px }");
    assert_eq!(s.frame().styled(), 200);
}

#[test]
fn a_replaced_sheet_keeps_its_place_in_the_cascade() {
    let mut s = Session::new(
        "<style id=first>p { color: red }</style><style>p { color: blue }</style><p>x</p>",
    );
    let first = s.find("first");
    // The later sheet still wins.
    s.set_text(first, "p { color: green }");
    s.frame();
}

#[test]
fn a_sheets_text_changed_in_place_replaces_the_sheet() {
    // The sheets are read again only for a change that can reach them.
    // Here the style's own text node changes, no child added or removed;
    // then the text outside it, which leaves them as they are.
    let mut s = Session::new("<style id=sheet>p { color: red }</style><p id=p>x</p>");
    let (sheet, p) = (s.find("sheet"), s.find("p"));
    let css = s.doc.children(sheet).next().unwrap();
    s.set_text(css, "p { color: blue }");
    assert_eq!(s.frame().styled(), 1);
    let words = s.doc.children(p).next().unwrap();
    s.set_text(words, "y");
    assert_eq!(s.frame().styled(), 0);
    s.set_text(css, "p { color: green }");
    assert_eq!(s.frame().styled(), 1);
}

#[test]
fn a_changed_linked_sheet_restyles_only_what_its_rules_can_match() {
    // Hot reload (M7.5): a linked sheet's new text replaces the sheet as a
    // `<style>`'s does, and only what its old and new rules can match is
    // styled again; what only the other sheet's rules match is not.
    let html = format!(
        "<link rel=stylesheet href=a.css><link rel=stylesheet href=b.css><div>{}</div>",
        items("p", 100)
    );
    let mut s = Session::new(&html);
    s.linked.set("a.css", ".a { color: red }");
    s.linked.set("b.css", ".b { color: blue }");
    for i in [3, 50, 97] {
        let p = s.find(&format!("i{i}"));
        s.set_attr(p, "class", "a");
    }
    for i in [10, 60] {
        let p = s.find(&format!("i{i}"));
        s.set_attr(p, "class", "b");
    }
    s.frame();
    s.linked.set("a.css", ".a { color: green }");
    let styles = s.frame();
    assert_eq!(
        (styles.styled(), styles.read()),
        (6, 11),
        "the three paragraphs and their spans styled; read, they and the \
         div, body and html the traversal passed on its way down, \
         some twice"
    );
    for i in [10, 60] {
        let p = s.find(&format!("i{i}"));
        assert_eq!(damage_of(&styles, p), Invalidation::NONE);
    }
    // The same text again replaces nothing.
    s.linked.set("a.css", ".a { color: green }");
    assert_eq!(s.frame().styled(), 0);
    // The sheet gone: what it matched goes back to the rest's style.
    s.linked.remove("a.css");
    assert_eq!(s.frame().styled(), 6);
}

#[test]
fn the_styles_name_the_linked_sheets_in_tree_order() {
    // What the host is asked for: read with the sheets, and kept by the
    // frames that do not read them.
    let mut s = Session::new(
        "<link rel=stylesheet href=a.css><style></style>\
         <div id=d><link id=l rel=stylesheet href=b.css><p id=p>x</p></div>\
         <link rel=stylesheet href=a.css><link rel=icon href=i.png>",
    );
    let (d, l, p) = (s.find("d"), s.find("l"), s.find("p"));
    s.set_attr(p, "class", "x");
    assert_eq!(s.frame().linked_sheets(), ["a.css", "b.css", "a.css"]);
    s.set_attr(l, "href", "c.css");
    assert_eq!(s.frame().linked_sheets(), ["a.css", "c.css", "a.css"]);
    s.set_attr(l, "rel", "icon");
    assert_eq!(s.frame().linked_sheets(), ["a.css", "a.css"]);
    let made = s.create("link");
    s.set_attr(made, "rel", "stylesheet");
    s.set_attr(made, "href", "d.css");
    assert_eq!(s.frame().linked_sheets(), ["a.css", "a.css"]);
    s.insert(d, made, None);
    assert_eq!(s.frame().linked_sheets(), ["a.css", "d.css", "a.css"]);
    s.remove(d);
    assert_eq!(s.frame().linked_sheets(), ["a.css", "a.css"]);
}

#[test]
fn a_sheet_added_or_removed_styles_everything_again() {
    let html = format!(
        "<style>p {{ color: red }}</style><div id=d>{}</div>",
        items("p", 20)
    );
    let mut s = Session::new(&html);
    let d = s.find("d");
    let style = s.create("style");
    s.insert(d, style, None);
    s.set_text(style, "p { color: blue }");
    let styles = s.frame();
    // Every element with a style: html, head, body, the div, 20 paragraphs
    // and their spans, and the new `<style>`, which is in the body. The
    // first `<style>` is in `<head>`, which is not displayed.
    assert_eq!(styles.styled(), 45);
}

#[test]
fn display_none_keeps_attributes_for_when_it_shows() {
    let mut s = Session::new(
        "<style>.hidden { display: none } #t.on { color: red }</style><div id=box class=hidden><p id=t>x</p></div>",
    );
    let (b, t) = (s.find("box"), s.find("t"));
    s.set_attr(t, "class", "on");
    s.set_attr(t, "style", "margin: 3px");
    s.frame();
    s.remove_attr(b, "class");
    s.frame();
}

/// xorshift64*: deterministic inputs.
struct Rng(u64);

impl Rng {
    fn next(&mut self) -> u64 {
        self.0 ^= self.0 >> 12;
        self.0 ^= self.0 << 25;
        self.0 ^= self.0 >> 27;
        self.0.wrapping_mul(0x2545_f491_4f6c_dd1d)
    }

    fn below(&mut self, n: usize) -> usize {
        (self.next() % n as u64) as usize
    }
}

#[test]
fn random_changes_restyle_as_a_full_style_styles() {
    const SHEET: &str = "\
        .a { color: red } .b > .a { color: blue } .a + .b { margin: 1px }\
        .b ~ .c { padding: 2px } .c .a { font-size: 20px } :empty { min-height: 1px }\
        li:nth-child(2n) { background: gray } li:first-child, li:last-child { border: 1px solid }\
        div:hover > .a { color: green }\
        .a:not(.b) .c { display: none } [data-x=\"1\"] { opacity: 0.5 } #k1 .b { line-height: 3 }";
    let classes = ["", "a", "b", "c", "a b", "b c"];
    for seed in 1..=40u64 {
        let mut rng = Rng(seed.wrapping_mul(0x9e37_79b9_7f4a_7c15));
        let mut s = Session::new(&format!(
            "<style>{SHEET}</style><style id=extra></style><div id=root><div><ul><li>1</li><li class=a>2</li></ul></div><p class=b>t</p></div>"
        ));
        let root = s.find("root");
        let extra = s.find("extra");
        let mut nodes = vec![root];
        for _ in 0..60 {
            let pick = nodes[rng.below(nodes.len())];
            match rng.below(10) {
                0 | 1 => {
                    let tag = ["div", "p", "li", "ul", "span"][rng.below(5)];
                    let made = s.create(tag);
                    if rng.below(2) == 0 {
                        s.set_attr(made, "class", classes[rng.below(classes.len())]);
                    }
                    let before = s.doc.children(pick).nth(rng.below(3));
                    s.insert(pick, made, before);
                    nodes.push(made);
                }
                2 | 3 if pick != root => {
                    s.set_attr(pick, "class", classes[rng.below(classes.len())])
                }
                4 if pick != root => {
                    s.set_attr(pick, "data-x", ["0", "1"][rng.below(2)]);
                    s.set_attr(pick, "id", ["k1", "k2"][rng.below(2)]);
                }
                5 if pick != root => {
                    // Move it somewhere else, unless that is inside itself.
                    let to = nodes[rng.below(nodes.len())];
                    let mut inside = Some(to);
                    while let Some(id) = inside {
                        if id == pick {
                            break;
                        }
                        inside = s.doc.node(id).and_then(|node| node.parent());
                    }
                    if inside.is_none() {
                        s.insert(to, pick, None);
                    }
                }
                6 if pick != root => {
                    s.remove(pick);
                    nodes.retain(|id| s.doc.node(*id).is_some() && connected(&s.doc, *id));
                }
                7 => s.interaction.hover = Some(pick),
                8 => s.set_text(pick, ["", "x"][rng.below(2)]),
                // A rule changes: the sheet is replaced.
                _ => s.set_text(
                    extra,
                    [
                        "",
                        ".a { color: purple }",
                        "li { margin: 3px } .b + .c { display: none }",
                        ".c .a, :empty { padding: 4px }",
                    ][rng.below(4)],
                ),
            }
            nodes.retain(|id| s.doc.node(*id).is_some() && connected(&s.doc, *id));
            if !nodes.contains(&root) {
                break;
            }
            if rng.below(3) == 0 {
                s.frame();
            }
        }
        s.frame();
    }
}

#[test]
fn a_forced_state_restyles_as_the_users_does_and_reads_only_what_it_restyles() {
    // DevTools' forced states (M7.1) take the user's road: the state's
    // snapshot, not a walk of the tree. Each frame is checked against a
    // full style by the session.
    let html = format!(
        "<style>.on:hover {{ background: red }} .on:focus-visible {{ color: blue }}</style>\
         <div id=list><p class=on id=on>x</p>{}</div>",
        items("p", 200)
    );
    let mut s = Session::new(&html);
    let on = s.find("on");
    s.interaction.forced = vec![(on, ForcedState::Hover)];
    let styles = s.frame();
    assert_eq!(
        (styles.styled(), styles.read()),
        (1, 4),
        "the paragraph styled; read, it and the div, body and html"
    );
    s.interaction.forced.push((on, ForcedState::FocusVisible));
    assert_eq!(s.frame().styled(), 1);
    // Forced on an element no selector asks about: nothing to style.
    let plain = s.find("i7");
    s.interaction.forced.push((plain, ForcedState::Hover));
    assert_eq!(s.frame().styled(), 0);
    s.interaction.forced.clear();
    assert_eq!(s.frame().styled(), 1);
}

/// How many nodes `doc` holds, the document node among them.
fn nodes(doc: &Document) -> usize {
    let mut stack = vec![doc.root()];
    let mut count = 0;
    while let Some(id) = stack.pop() {
        count += 1;
        stack.extend(doc.children(id));
    }
    count
}

#[test]
fn a_frame_that_keeps_the_trees_shape_reads_only_the_slots_it_restyles() {
    // Reading every slot for the styles that changed took B20's keystroke
    // as long as Stylo's traversal (M5.14). A frame that adds, removes or
    // moves no node reads only the slots the traversal reached; one that
    // does walks the tree and reads them all.
    let html = format!(
        "<style>.on {{ background: red }}</style><div id=list>{}</div>",
        items("p", 200)
    );
    let mut s = Session::new(&html);
    let p = s.find("i7");
    s.set_attr(p, "class", "on");
    let styles = s.frame();
    assert_eq!(
        (styles.styled(), styles.read()),
        (2, 5),
        "the paragraph and its span styled; read, they and the div, body \
         and html the traversal passed on its way down"
    );
    assert_eq!(styles.unchanged().read(), 0, "a frame that styles nothing");
    let list = s.find("list");
    let added = s.create("p");
    s.insert(list, added, None);
    let styles = s.frame();
    assert!(
        styles.read() >= nodes(&s.doc),
        "a node added reads every slot: {} of {}",
        styles.read(),
        nodes(&s.doc)
    );
}
