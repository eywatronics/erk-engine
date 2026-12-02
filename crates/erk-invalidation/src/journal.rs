//! What changed in the document since the last frame, coalesced (M5.1,
//! p2-incremental §3.2).
//!
//! The host's changes reach the DOM at once, so that what it reads back is
//! what it wrote (M4's API reads its own writes; TodoMVC does). What waits
//! for the frame is the costly part, invalidation, and the journal is what
//! it starts from: for each node touched this frame, its state before the
//! first touch. At the frame boundary [`Journal::take`] compares that with
//! the node now, so the last value wins, a class added and removed again
//! cancels out, and a node made and removed in the same frame leaves no
//! trace. The state before the first touch is also what Stylo's element
//! snapshots ask for (M5.3).
//!
//! Every path that changes the document records before it changes it. One
//! that forgets would leave a change invisible to invalidation; while
//! verifying, the engine compares the journal with the document's actual
//! difference from the last frame ([`snapshot`], [`difference`]).

use std::collections::HashMap;

use erk_dom::{Composition, Document, NodeData, NodeId};

/// A node's state as the journal compares it.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct State {
    /// A text or comment node's data.
    text: Option<String>,
    /// An element's attributes, by name.
    attrs: Vec<(String, String)>,
    children: Vec<NodeId>,
    /// A form control's value, if one was set (M5.8: drawn in the field).
    value: Option<String>,
    /// What an input method is composing in a text field, also drawn in
    /// it.
    composition: Option<Composition>,
    /// Whether a checkbox or radio button is checked, or an option
    /// selected: `:checked`, and drawn in the control (M5.10).
    checked: Option<bool>,
    /// Where the element is in the top layer, counted from the bottom, and
    /// whether as a modal dialog: an open popover or dialog is drawn
    /// above the page and laid out against the viewport (M5.9).
    layer: Option<(usize, bool)>,
}

impl State {
    fn of(doc: &Document, id: NodeId) -> Self {
        let Some(node) = doc.node(id) else {
            return Self::default();
        };
        let (text, mut attrs) = match &node.data {
            NodeData::Text(text) | NodeData::Comment(text) => (Some(text.clone()), Vec::new()),
            NodeData::Element(element) => (
                None,
                element
                    .attrs()
                    .iter()
                    .map(|attr| (attr.name.local.to_string(), attr.value.clone()))
                    .collect(),
            ),
            _ => (None, Vec::new()),
        };
        attrs.sort();
        Self {
            text,
            attrs,
            children: doc.children(id).collect(),
            value: doc.value_set(id).map(str::to_owned),
            composition: doc.composition(id).cloned(),
            checked: doc.checked(id).ok().flatten(),
            layer: doc
                .top_layer()
                .iter()
                .position(|entry| *entry == id)
                .map(|at| (at, doc.is_modal(id))),
        }
    }
}

/// An element whose attributes changed this frame.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct AttrChange {
    pub node: NodeId,
    /// The names of the attributes that changed: added, removed or given
    /// another value.
    pub names: Vec<String>,
    /// All its attributes as they were at the last frame, by name: what
    /// Stylo's element snapshot matches the old selectors against (M5.3).
    pub before: Vec<(String, String)>,
}

/// A frame's changes, coalesced: only what differs from the last frame, in
/// nodes that are in the document now and were then.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Changes {
    /// The whole document was replaced: everything is new.
    pub everything: bool,
    /// Text and comment nodes whose data changed.
    pub text: Vec<NodeId>,
    /// Elements whose attributes changed.
    pub attrs: Vec<AttrChange>,
    /// Nodes whose children changed: added, removed or moved.
    pub children: Vec<NodeId>,
    /// Form controls whose value was set to another, or text fields whose
    /// composition changed: what the field shows.
    pub values: Vec<NodeId>,
    /// Checkboxes and radio buttons checked or unchecked, and options
    /// selected or not, by the user or the host (M5.10).
    pub checked: Vec<NodeId>,
    /// Elements that joined or left the top layer, or moved in it.
    pub layers: Vec<NodeId>,
}

impl Changes {
    /// How many changes there are.
    pub fn count(&self) -> usize {
        self.text.len()
            + self.attrs.len()
            + self.children.len()
            + self.values.len()
            + self.checked.len()
            + self.layers.len()
    }

    /// The changes between `before` and `after`, for one node.
    fn add(&mut self, id: NodeId, before: &State, after: &State) {
        if before.text != after.text {
            self.text.push(id);
        }
        if before.attrs != after.attrs {
            let mut names: Vec<String> = before
                .attrs
                .iter()
                .chain(&after.attrs)
                .filter(|pair| !before.attrs.contains(pair) || !after.attrs.contains(pair))
                .map(|(name, _)| name.clone())
                .collect();
            names.sort();
            names.dedup();
            self.attrs.push(AttrChange {
                node: id,
                names,
                before: before.attrs.clone(),
            });
        }
        if before.children != after.children {
            self.children.push(id);
        }
        if before.value != after.value || before.composition != after.composition {
            self.values.push(id);
        }
        if before.checked != after.checked {
            self.checked.push(id);
        }
        if before.layer != after.layer {
            self.layers.push(id);
        }
    }

    fn sort(&mut self) {
        self.text.sort_by_key(|id| id.index());
        self.attrs.sort_by_key(|change| change.node.index());
        self.children.sort_by_key(|id| id.index());
        self.values.sort_by_key(|id| id.index());
        self.checked.sort_by_key(|id| id.index());
        self.layers.sort_by_key(|id| id.index());
    }
}

/// A node touched this frame.
struct Slot {
    id: NodeId,
    /// Made this frame: all of it is new, nothing to compare.
    created: bool,
    /// In the document at the first touch, so at the last frame too: a
    /// node that joins the document this frame is new there, and one
    /// outside it is touched only when it is.
    in_document: bool,
    /// Its state before the first touch.
    before: State,
}

#[derive(Default)]
pub struct Journal {
    /// The touched nodes, by `NodeId::index()` (a side table: p2-incremental
    /// §3.12), and which entries are in use.
    slots: Vec<Option<Slot>>,
    touched: Vec<usize>,
    /// How many changes were recorded this frame, before coalescing.
    recorded: usize,
    everything: bool,
}

impl Journal {
    /// A journal for a document that is all new.
    pub fn new_document() -> Self {
        Self {
            everything: true,
            ..Self::default()
        }
    }

    /// `id` is about to change: its text, its attributes, its children,
    /// its value or its place in the top layer.
    /// The first touch this frame keeps its state before.
    pub fn touch(&mut self, doc: &Document, id: NodeId) {
        self.recorded += 1;
        let at = id.index() as usize;
        if self.slots.len() <= at {
            self.slots.resize_with(at + 1, || None);
        }
        match &self.slots[at] {
            // Touched before this frame: the first state stands.
            Some(slot) if slot.id == id => {}
            // A slot of a node removed this frame, reused by a new one.
            _ => {
                if self.slots[at].is_none() {
                    self.touched.push(at);
                }
                self.slots[at] = Some(Slot {
                    id,
                    created: false,
                    in_document: connected(doc, id),
                    before: State::of(doc, id),
                });
            }
        }
    }

    /// `id` was made this frame.
    pub fn created(&mut self, id: NodeId) {
        self.recorded += 1;
        let at = id.index() as usize;
        if self.slots.len() <= at {
            self.slots.resize_with(at + 1, || None);
        }
        if self.slots[at].is_none() {
            self.touched.push(at);
        }
        self.slots[at] = Some(Slot {
            id,
            created: true,
            in_document: false,
            before: State::default(),
        });
    }

    /// `id` and everything in it are about to leave the document, to wait
    /// outside it: what they are now is what the last frame had, if they
    /// come back this frame.
    pub fn leaving(&mut self, doc: &Document, id: NodeId) {
        let mut stack = vec![id];
        while let Some(node) = stack.pop() {
            stack.extend(doc.children(node));
            self.touch(doc, node);
        }
    }

    /// `id` and everything in it are joining the document: new to it,
    /// whenever they were made. A node made in an earlier frame and kept
    /// outside the document was never in a frame to compare with; one
    /// that left it this frame ([`Journal::leaving`]) was, and is compared
    /// with what it was then.
    pub fn arrived(&mut self, doc: &Document, id: NodeId) {
        let mut stack = vec![id];
        while let Some(node) = stack.pop() {
            stack.extend(doc.children(node));
            let at = node.index() as usize;
            if self.slots.len() <= at {
                self.slots.resize_with(at + 1, || None);
            }
            if self.slots[at]
                .as_ref()
                .is_some_and(|slot| slot.id == node && !slot.created && slot.in_document)
            {
                continue;
            }
            if self.slots[at].is_none() {
                self.touched.push(at);
            }
            self.slots[at] = Some(Slot {
                id: node,
                created: true,
                in_document: false,
                before: State::default(),
            });
        }
    }

    /// The frame's changes, coalesced, and how many were recorded; the
    /// journal starts the next frame empty.
    pub fn take(&mut self, doc: &Document) -> (Changes, usize) {
        let mut changes = Changes {
            everything: std::mem::take(&mut self.everything),
            ..Changes::default()
        };
        for at in self.touched.drain(..) {
            let Some(slot) = self.slots[at].take() else {
                continue;
            };
            // Made this frame, or no longer in the document: nothing there
            // to compare with the last frame.
            if slot.created || !connected(doc, slot.id) {
                continue;
            }
            changes.add(slot.id, &slot.before, &State::of(doc, slot.id));
        }
        changes.sort();
        (changes, std::mem::take(&mut self.recorded))
    }
}

/// Whether `id` is alive and in the document.
pub fn connected(doc: &Document, mut id: NodeId) -> bool {
    loop {
        if id == doc.root() {
            return true;
        }
        match doc.node(id).and_then(|node| node.parent()) {
            Some(parent) => id = parent,
            None => return false,
        }
    }
}

/// The state of every node in the document, for checking the journal.
pub type Snapshot = HashMap<NodeId, State>;

pub fn snapshot(doc: &Document) -> Snapshot {
    let mut states = HashMap::new();
    let mut stack = vec![doc.root()];
    while let Some(id) = stack.pop() {
        let state = State::of(doc, id);
        stack.extend(state.children.iter().copied());
        states.insert(id, state);
    }
    states
}

/// What really changed between `before` and the document now, in the
/// nodes in both: what the journal must have found.
pub fn difference(before: &Snapshot, doc: &Document) -> Changes {
    let mut changes = Changes::default();
    for (id, after) in snapshot(doc) {
        if let Some(before) = before.get(&id) {
            changes.add(id, before, &after);
        }
    }
    changes.sort();
    changes
}

#[cfg(test)]
mod tests {
    use super::*;

    fn doc(html: &str) -> Document {
        Document::parse_html(html)
    }

    fn find(doc: &Document, id_attr: &str) -> NodeId {
        snapshot(doc)
            .into_keys()
            .find(|id| {
                doc.node(*id)
                    .and_then(|node| node.as_element())
                    .is_some_and(|element| {
                        element.attr(&erk_dom::local_name!("id")) == Some(id_attr)
                    })
            })
            .unwrap()
    }

    #[test]
    fn the_last_value_wins_and_a_return_to_the_first_is_no_change() {
        let mut doc = doc("<p id=p>bir</p>");
        let p = find(&doc, "p");
        let mut journal = Journal::default();
        for value in ["a", "b", "c"] {
            journal.touch(&doc, p);
            doc.set_attr(p, "title", value).unwrap();
        }
        let (changes, recorded) = journal.take(&doc);
        assert_eq!(recorded, 3);
        assert_eq!(changes.attrs.len(), 1);
        assert_eq!(changes.attrs[0].node, p);
        assert_eq!(changes.attrs[0].names, ["title"]);
        // The attributes as they were at the last frame, not after the
        // first change.
        assert_eq!(changes.attrs[0].before, [("id".to_owned(), "p".to_owned())]);
        // Added and removed again in one frame: nothing.
        journal.touch(&doc, p);
        doc.set_attr(p, "class", "on").unwrap();
        journal.touch(&doc, p);
        doc.remove_attr(p, "class").unwrap();
        assert_eq!(journal.take(&doc).0, Changes::default());
    }

    #[test]
    fn a_node_made_and_removed_in_one_frame_leaves_no_trace() {
        let mut doc = doc("<ul id=list></ul>");
        let list = find(&doc, "list");
        let mut journal = Journal::default();
        let item = doc.create_element("li").unwrap();
        journal.created(item);
        journal.touch(&doc, item);
        doc.set_attr(item, "class", "yeni").unwrap();
        journal.touch(&doc, list);
        doc.insert(list, item, None).unwrap();
        journal.touch(&doc, list);
        doc.remove(item);
        assert_eq!(journal.take(&doc).0, Changes::default());
        // Made and kept: its parent's children changed, the node itself
        // is all new.
        let item = doc.create_element("li").unwrap();
        journal.created(item);
        journal.touch(&doc, item);
        doc.set_attr(item, "class", "yeni").unwrap();
        journal.touch(&doc, list);
        doc.insert(list, item, None).unwrap();
        let (changes, _) = journal.take(&doc);
        assert_eq!(changes.children, [list]);
        assert!(changes.attrs.is_empty());
    }

    #[test]
    fn the_journal_finds_what_the_document_really_changed() {
        let mut doc = doc("<p id=p class=a>bir</p><p id=q>iki</p>");
        let (p, q) = (find(&doc, "p"), find(&doc, "q"));
        let before = snapshot(&doc);
        let mut journal = Journal::default();
        journal.touch(&doc, p);
        doc.set_attr(p, "class", "b").unwrap();
        journal.touch(&doc, q);
        doc.set_text(q, "üç").unwrap();
        // The text node `set_text` made is new, as the page records it.
        let text = doc.children(q).next().unwrap();
        journal.created(text);
        journal.touch(&doc, text);
        doc.set_text(text, "dört").unwrap();
        let (changes, _) = journal.take(&doc);
        assert_eq!(changes, difference(&before, &doc));
        assert_eq!(changes.attrs.len(), 1);
        assert_eq!(changes.attrs[0].names, ["class"]);
        assert_eq!(
            changes.attrs[0].before,
            [
                ("class".to_owned(), "a".to_owned()),
                ("id".to_owned(), "p".to_owned())
            ]
        );
        assert_eq!(changes.children, [q]);
    }

    #[test]
    fn a_value_set_is_a_change_and_set_back_is_none() {
        let mut doc = doc("<input id=t value=a>");
        let t = find(&doc, "t");
        let before = snapshot(&doc);
        let mut journal = Journal::default();
        journal.touch(&doc, t);
        doc.set_value(t, "b").unwrap();
        let (changes, _) = journal.take(&doc);
        assert_eq!(changes.values, [t]);
        assert_eq!(changes.count(), 1);
        assert_eq!(changes, difference(&before, &doc));
        // The same value again: nothing.
        journal.touch(&doc, t);
        doc.set_value(t, "c").unwrap();
        journal.touch(&doc, t);
        doc.set_value(t, "b").unwrap();
        assert_eq!(journal.take(&doc).0, Changes::default());
    }

    #[test]
    fn a_control_checked_is_a_change_and_so_is_the_radio_it_unchecks() {
        let mut doc = doc("<input type=radio name=r id=a checked><input type=radio name=r id=b>");
        let (a, b) = (find(&doc, "a"), find(&doc, "b"));
        let before = snapshot(&doc);
        let mut journal = Journal::default();
        journal.touch(&doc, a);
        journal.touch(&doc, b);
        doc.set_checked(b, true).unwrap();
        let (changes, _) = journal.take(&doc);
        assert_eq!(changes.checked, [a, b]);
        assert_eq!(changes.count(), 2);
        assert_eq!(changes, difference(&before, &doc));
        // Checked and back in one frame: nothing.
        journal.touch(&doc, a);
        journal.touch(&doc, b);
        doc.set_checked(a, true).unwrap();
        doc.set_checked(b, true).unwrap();
        assert_eq!(journal.take(&doc).0, Changes::default());
    }

    #[test]
    fn a_composition_shown_or_taken_away_is_a_change_of_its_field() {
        let mut doc = doc("<input id=t value=a>");
        let t = find(&doc, "t");
        let composition = |text: &str| {
            Some(erk_dom::Composition {
                at: 1,
                text: text.to_owned(),
                caret: text.len(),
            })
        };
        let mut journal = Journal::default();
        for shown in [composition("k"), composition("か"), None] {
            let before = snapshot(&doc);
            journal.touch(&doc, t);
            doc.set_composition(t, shown).unwrap();
            let (changes, _) = journal.take(&doc);
            assert_eq!(changes.values, [t]);
            assert_eq!(changes, difference(&before, &doc));
        }
    }

    #[test]
    fn a_node_that_leaves_and_comes_back_in_one_frame_is_compared_with_the_last() {
        // Found by the mutations fuzzer: the node came back as new, and
        // what changed in it while it was out went unseen.
        let mut doc = doc("<div id=a><p id=p>bir</p></div><div id=out></div>");
        let (a, p) = (find(&doc, "a"), find(&doc, "p"));
        let out = doc.create_element("div").unwrap();
        let before = snapshot(&doc);
        let mut journal = Journal::default();
        // Out, into an element that is not in the document.
        journal.touch(&doc, a);
        journal.leaving(&doc, p);
        doc.insert(out, p, None).unwrap();
        // Changed while out: its text replaced.
        journal.touch(&doc, p);
        doc.set_text(p, "iki").unwrap();
        let text = doc.children(p).next().unwrap();
        journal.created(text);
        // Back.
        journal.touch(&doc, a);
        doc.insert(a, p, None).unwrap();
        journal.arrived(&doc, p);
        let (changes, _) = journal.take(&doc);
        assert_eq!(changes.children, [p]);
        assert_eq!(changes, difference(&before, &doc));
        // One outside the document at the last frame, touched while out,
        // then joining it, is new: nothing to compare.
        let before = snapshot(&doc);
        journal.touch(&doc, out);
        let child = doc.create_element("i").unwrap();
        journal.created(child);
        doc.insert(out, child, None).unwrap();
        journal.touch(&doc, a);
        doc.insert(a, out, None).unwrap();
        journal.arrived(&doc, out);
        let (changes, _) = journal.take(&doc);
        assert_eq!(changes.children, [a]);
        assert_eq!(changes, difference(&before, &doc));
    }

    #[test]
    fn joining_leaving_or_moving_in_the_top_layer_is_a_change_of_the_element() {
        let mut doc = doc("<div id=a></div><div id=b></div>");
        let (a, b) = (find(&doc, "a"), find(&doc, "b"));
        let mut journal = Journal::default();
        let before = snapshot(&doc);
        journal.touch(&doc, a);
        doc.add_to_top_layer(a, false).unwrap();
        journal.touch(&doc, b);
        doc.add_to_top_layer(b, false).unwrap();
        let (changes, _) = journal.take(&doc);
        assert_eq!(changes.layers, [a, b]);
        assert_eq!(changes.count(), 2);
        assert_eq!(changes, difference(&before, &doc));
        // A goes, then comes back on top: B moved down, A up.
        let before = snapshot(&doc);
        journal.touch(&doc, a);
        journal.touch(&doc, b);
        doc.remove_from_top_layer(a);
        doc.add_to_top_layer(a, false).unwrap();
        let (changes, _) = journal.take(&doc);
        assert_eq!(changes.layers, [a, b]);
        assert_eq!(changes, difference(&before, &doc));
        // Out and back in where it was: nothing.
        journal.touch(&doc, b);
        journal.touch(&doc, a);
        doc.remove_from_top_layer(a);
        doc.add_to_top_layer(a, false).unwrap();
        assert_eq!(journal.take(&doc).0, Changes::default());
        // Back in where it was, but modal: a change.
        let before = snapshot(&doc);
        journal.touch(&doc, b);
        journal.touch(&doc, a);
        doc.remove_from_top_layer(a);
        doc.add_to_top_layer(a, true).unwrap();
        let (changes, _) = journal.take(&doc);
        assert_eq!(changes.layers, [a]);
        assert_eq!(changes, difference(&before, &doc));
    }
}
