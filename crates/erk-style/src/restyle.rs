//! Styling one document frame after frame, restyling only what changed
//! (M5.3, p2-incremental §3.4).
//!
//! Erk writes no selector invalidation of its own. The element data Stylo
//! left in each slot stays there between frames, and each frame tells Stylo
//! what changed the way a browser does: an element snapshot (its attributes
//! as they were at the last frame, from the change journal, and its old
//! state) for every element whose attributes or state changed, from which
//! Stylo works out which elements, siblings and descendants the change
//! restyles. What snapshots cannot say, Erk says with restyle hints:
//!
//! - children added, removed or moved, and text changed: the selector flags
//!   matching left on the parent say whether its children's styles depend
//!   on their position (`:nth-child`, `:first-child`, sibling combinators)
//!   or the parent's on being empty;
//! - a node that moved to another parent restyles with all it holds.
//!
//! `:has()` needs nothing yet: Stylo 0.20 does not parse it in Servo mode,
//! so no rule depends on it (`has_is_not_parsed_yet` notices the day it
//! does). Its anchors will then restyle when something their selector can
//! see changes: in their subtree or their later siblings', so they are
//! found on the way up from a change, each ancestor and the siblings
//! before it.
//!
//! A `<style>` element whose text changed, or a linked sheet whose text
//! arrived or changed (p1-contract §6), has its sheet replaced, and
//! Stylo's stylesheet invalidation restyles what the rules it lost and
//! gained can match. Sheets added or removed, another viewport or a new
//! document style everything from nothing. The style each element ends up with must equal
//! a full style's; the engine checks the frames against one (decision 9).

use std::sync::Arc as StdArc;

use erk_dom::{Document, LocalName, NodeId, ns};
use erk_invalidation::Invalidation;
use erk_invalidation::journal::Changes;
use selectors::matching::ElementSelectorFlags;
use style::dom::OpaqueNode;
use style::invalidation::element::restyle_hints::RestyleHint;
use style::properties::ComputedValues;
use style::selector_parser::{RestyleDamage, Snapshot, SnapshotMap};
use style::servo::attr::{AttrIdentifier, AttrValue};
use style::servo_arc::Arc;
use style::stylesheets::DocumentStyleSheet;
use style::stylist::Stylist;
use style::values::GenericAtomIdent;
use style_dom::ElementState;

use crate::node::ErkNode;
use crate::rules::{self, MatchedRule};
use crate::side::Slot;
use crate::transition::Transitions;
use crate::{
    Interaction, LinkedSheets, StyleEngine, Styles, author_styles, in_style, is_link, links, marks,
    own_state, primary, reacts, states,
};

/// Styles one document frame after frame, keeping what Stylo computed and
/// restyling only what the frame's changes reach.
pub struct Restyler {
    engine: StyleEngine,
    stylist: Option<Stylist>,
    /// The author sheets the stylist holds, their text, and the `<style>`
    /// or `<link>` element each was read from with the URL a link names.
    sheets: Vec<DocumentStyleSheet>,
    author: Vec<StdArc<str>>,
    owners: Vec<(NodeId, Option<String>)>,
    /// The URLs among `owners`, shared with the frame's [`Styles`].
    links: StdArc<[String]>,
    /// The revision of the linked sheets the stylist holds.
    linked: u64,
    slots: Vec<Slot>,
    /// Each slot's style at the last frame, shared with the frame's
    /// [`Styles`]. Copying it for them took B20's keystroke 0.1 ms
    /// (M5.14): it changes in place once they are let go.
    computed: StdArc<Vec<Option<Arc<ComputedValues>>>>,
    /// The transitions running, and the host's clock (M5.12).
    transitions: Transitions,
    /// What the top layer and the user put on elements at the last frame
    /// ([`marks`]): an element no longer marked loses its state.
    marks: Vec<(NodeId, ElementState)>,
    /// The slots that had a snapshot at the last frame, whose flags the
    /// next frame clears.
    snapshotted: Vec<usize>,
}

/// The selector flags that make a parent's children depend on where they
/// are among their siblings.
const POSITIONAL: ElementSelectorFlags = ElementSelectorFlags::HAS_SLOW_SELECTOR
    .union(ElementSelectorFlags::HAS_SLOW_SELECTOR_LATER_SIBLINGS)
    .union(ElementSelectorFlags::HAS_SLOW_SELECTOR_NTH)
    .union(ElementSelectorFlags::HAS_SLOW_SELECTOR_NTH_OF)
    .union(ElementSelectorFlags::HAS_EDGE_CHILD_SELECTOR);

impl Restyler {
    /// A restyler styling with `engine`, whose viewport it keeps: a new
    /// viewport needs a new restyler.
    pub fn new(engine: StyleEngine) -> Self {
        Self {
            engine,
            stylist: None,
            sheets: Vec::new(),
            author: Vec::new(),
            owners: Vec::new(),
            links: StdArc::default(),
            linked: 0,
            slots: Vec::new(),
            computed: StdArc::default(),
            transitions: Transitions::default(),
            marks: Vec::new(),
            snapshotted: Vec::new(),
        }
    }

    /// A restyler styling with `engine` that takes over `from`'s running
    /// transitions: a new viewport does not cut them short.
    pub fn taking_over(engine: StyleEngine, from: Restyler) -> Self {
        Self {
            transitions: from.transitions,
            ..Self::new(engine)
        }
    }

    /// The host's clock is at `now_ns` (p1-contract §7): the next frame
    /// takes the transitions' values at this time, and a style change in
    /// it starts its transitions then.
    pub fn set_time(&mut self, now_ns: u64) {
        self.transitions.set_time(now_ns);
    }

    /// The rules of element `id`'s cascade in the last frame, the strongest
    /// first (M7.1); `None` for a node the frame did not style. Selectors
    /// are matched against `doc` as it is now, with the pseudo-classes
    /// `interaction` gives, for their specificity.
    pub fn matched_rules(
        &self,
        doc: &Document,
        id: NodeId,
        interaction: &Interaction,
    ) -> Option<Vec<MatchedRule>> {
        let style = self.computed.get(id.index() as usize)?.as_ref()?;
        let frame = rules::Frame {
            guard: &self.engine.guard,
            url: &self.engine.url,
            user_agent: &self.engine.user_agent,
            sheets: &self.sheets,
            owners: &self.owners,
            slots: &self.slots,
            style,
        };
        Some(rules::matched_rules(&frame, doc, id, interaction))
    }

    /// A copy of the transitions running, at the clock's time: what
    /// [`StyleEngine::style_at`] needs to style the last frame from
    /// nothing.
    pub fn transitions(&self) -> Transitions {
        self.transitions.clone()
    }

    /// Style `doc` as it is now, `changes` being what changed in it since
    /// the last call, `interaction` what the user is doing and `linked`
    /// the linked sheets' text. The last call's [`Styles`] should be let
    /// go first: while they are held, the styles they share are copied to
    /// change.
    pub fn restyle(
        &mut self,
        doc: &Document,
        interaction: &Interaction,
        changes: &Changes,
        linked: &LinkedSheets,
    ) -> Styles {
        // The author sheets are the text of the `<style>` elements and of
        // the linked sheets, read from the whole tree: only a node added,
        // removed or moved, a style's text, a link's attributes or a
        // linked sheet's text changes them. B20's keystroke, which changes
        // a field's value, read every node for them (M5.14).
        let sheets_may_change = self.stylist.is_none()
            || changes.everything
            || !changes.children.is_empty()
            || changes.text.iter().any(|text| in_style(doc, *text))
            || changes.attrs.iter().any(|change| is_link(doc, change.node))
            || linked.revision() != self.linked;
        let made_again = sheets_may_change && self.read_sheets(doc, changes, linked);
        let size = doc.capacity_hint();
        if self.slots.len() < size {
            self.slots.resize_with(size, Slot::default);
            StdArc::make_mut(&mut self.computed).resize(size, None);
        }

        let mut frame = Frame::default();
        // No node joined the document, left it or moved: only the states
        // can have changed. The walk down the tree read every node for
        // what came and went, which B20's keystroke never has (M5.14).
        let walked = made_again || changes.everything || !changes.children.is_empty();
        let marks = marks(doc, interaction);
        if walked {
            let gone = self.walk(doc, interaction, &mut frame);
            // A slot's next node must not take over its transitions: the
            // key Stylo files them under is the arena slot.
            self.transitions
                .forget(|at| gone.get(at).copied().unwrap_or(true));
        } else {
            self.restate(doc, &marks, changes, &mut frame);
        }
        self.marks = marks;
        // Each element with a transition is styled again, at the clock's
        // time.
        for at in self.transitions.tick() {
            if let Some(id) = self.slots.get(at).and_then(|slot| slot.owner) {
                frame.hints.push((id, RestyleHint::RESTYLE_SELF));
            }
        }
        self.attributes(doc, changes, &mut frame);
        // A snapshot of the state alone has the attributes as they are:
        // they did not change. Stylo's stylesheet invalidation reads them
        // from every snapshot.
        for (opaque, snapshot) in frame.snapshots.iter_mut() {
            if snapshot.attrs.is_none() {
                let element = self.slots[opaque.0]
                    .owner
                    .and_then(|id| doc.node(id)?.as_element());
                snapshot.attrs = Some(
                    element
                        .map(|element| {
                            element
                                .attrs()
                                .iter()
                                .map(|attr| attribute(&attr.name.local, &attr.value))
                                .collect()
                        })
                        .unwrap_or_default(),
                );
            }
        }
        let mut parents: Vec<NodeId> = changes.children.clone();
        parents.extend(
            changes
                .text
                .iter()
                .filter_map(|text| doc.node(*text)?.parent()),
        );
        self.positions(doc, &parents, &mut frame);

        for (id, hint) in frame.hints {
            let slot = &self.slots[id.index() as usize];
            if let Some(mut data) = slot.mutate_data() {
                data.hint.insert(hint);
                frame.reach.push(id);
            } else if frame.moved.contains(&id) {
                // Never styled: it was inside `display: none`. It has no
                // data to hold the hint, so styling reaches it as it
                // reaches a new element.
                frame.reach.push(id);
            }
        }
        self.snapshotted = frame.snapshots.keys().map(|opaque| opaque.0).collect();
        for at in &self.snapshotted {
            self.slots[*at].set_has_snapshot();
        }
        for id in frame.reach {
            mark_ancestors(doc, &self.slots, id);
        }

        let stylist = self.stylist.as_mut().expect("made above");
        let (backdrops, touched) = self.engine.traverse(
            stylist,
            doc,
            &self.slots,
            &frame.snapshots,
            &self.transitions,
        );
        // An element that is not styled any more (inside `display: none`,
        // or removed) has its transitions cancelled, as a browser does.
        let slots = &self.slots;
        self.transitions
            .forget(|at| slots.get(at).is_none_or(|slot| !slot.has_data()));
        // Rule nodes no style uses any more wait in the rule tree until it
        // collects them; a stylist that lives for the document's whole life
        // has to, every frame, or it grows with every change.
        stylist.rule_tree().gc();

        // The walk made slots again and emptied those of the nodes that
        // left: any slot's style may have changed. Otherwise only those of
        // the elements the traversal reached can have, and only they are
        // read; reading every slot took B20's keystroke as long as the
        // traversal (M5.14). One reached twice finds its style read
        // already, and nothing reads the damage in order.
        let read: Vec<usize> = if walked {
            (0..self.slots.len()).collect()
        } else {
            touched.iter().map(|id| id.index() as usize).collect()
        };
        let mut styled = 0;
        let mut damage = Vec::new();
        let mut before = Vec::new();
        let read_count = read.len();
        let computed = StdArc::make_mut(&mut self.computed);
        for at in read {
            let slot = &self.slots[at];
            let new = primary(slot);
            let old = std::mem::replace(&mut computed[at], new.clone());
            let same = match (&old, &new) {
                (Some(old), Some(new)) => Arc::ptr_eq(old, new),
                (None, None) => true,
                _ => false,
            };
            if same {
                continue;
            }
            styled += usize::from(new.is_some());
            let bits = invalidation(old.as_deref(), new.as_deref());
            if let Some(id) = slot.owner
                && !bits.is_empty()
            {
                damage.push((id, bits));
                before.push(old);
            }
        }
        Styles {
            backdrops,
            computed: StdArc::clone(&self.computed),
            before,
            reacts: reacts(stylist),
            styled,
            read: read_count,
            damage,
            moved: frame.moved,
            animating: self.transitions.running(),
            links: StdArc::clone(&self.links),
        }
    }

    /// Read the author sheets again: a sheet whose text changed is
    /// replaced in the stylist; sheets added or removed, or a new
    /// document, make everything again. Returns whether it did.
    fn read_sheets(&mut self, doc: &Document, changes: &Changes, linked: &LinkedSheets) -> bool {
        let (owners, author): (Vec<_>, Vec<_>) = author_styles(doc, linked)
            .into_iter()
            .map(|source| ((source.owner, source.href), source.css))
            .unzip();
        self.links = links(owners.iter().map(|(_, href)| href.as_ref()));
        self.owners = owners;
        self.linked = linked.revision();
        match &mut self.stylist {
            Some(stylist) if !changes.everything && author.len() == self.author.len() => {
                // A sheet whose text changed is replaced in the stylist,
                // and the stylist's next flush restyles the elements the
                // rules it lost and gained can match (Stylo's stylesheet
                // invalidation; a selector it cannot narrow restyles
                // everything).
                let read = self.engine.guard.read();
                for (at, css) in author.iter().enumerate() {
                    if *css == self.author[at] {
                        continue;
                    }
                    let sheet = self.engine.sheet(css);
                    match self.sheets.get(at + 1) {
                        Some(next) => {
                            stylist.insert_stylesheet_before(sheet.clone(), next.clone(), &read)
                        }
                        None => stylist.append_stylesheet(sheet.clone(), &read),
                    }
                    stylist
                        .remove_stylesheet(std::mem::replace(&mut self.sheets[at], sheet), &read);
                }
                self.author = author;
                false
            }
            _ => {
                // The first frame, a new document, or sheets added or
                // removed: nothing kept is worth anything.
                self.sheets = author.iter().map(|css| self.engine.sheet(css)).collect();
                self.stylist = Some(self.engine.stylist(&self.sheets));
                self.author = author;
                self.slots.clear();
                self.computed = StdArc::default();
                if changes.everything {
                    // Another document: its nodes are not the ones the
                    // transitions belonged to.
                    self.transitions.clear();
                }
                true
            }
        }
    }

    /// Take the document's nodes in: a slot for each new one, the old
    /// state of each element whose state changed, and the elements that
    /// moved. Slots of nodes that left the document are emptied, and so
    /// are those of elements beside the root element, which styling never
    /// reaches (a full style gives them none). Which arena slots the arena
    /// gave to another node: what they held was the old node's.
    fn walk(&mut self, doc: &Document, interaction: &Interaction, frame: &mut Frame) -> Vec<bool> {
        let states = states(doc, interaction);
        let root = doc.children(doc.root()).find(|child| {
            doc.node(*child)
                .is_some_and(|node| node.as_element().is_some())
        });
        let mut present = vec![false; self.slots.len()];
        let mut gone = vec![false; self.slots.len()];
        let mut stack = vec![(doc.root(), None, false)];
        while let Some((id, parent, inside)) = stack.pop() {
            stack.extend(
                doc.children(id)
                    .map(|child| (child, Some(id), inside || Some(child) == root)),
            );
            let at = id.index() as usize;
            present[at] = true;
            let slot = &mut self.slots[at];
            slot.start_frame();
            let Some(node) = doc.node(id) else {
                continue;
            };
            let element = node.as_element();
            let fresh = slot.owner != Some(id);
            if fresh && slot.owner.is_some() {
                gone[at] = true;
            }
            if fresh || !inside || slot.outside {
                if fresh {
                    // What it holds is another node's.
                    StdArc::make_mut(&mut self.computed)[at] = None;
                }
                *slot = Slot::new(id, node);
                slot.parent = parent;
                slot.outside = !inside;
                if let Some(element) = element {
                    slot.read_attributes(element, &self.engine.url, &self.engine.guard);
                    slot.set_state(states[at]);
                    if inside {
                        frame.reach.push(id);
                    }
                }
                continue;
            }
            if element.is_none() {
                slot.parent = parent;
                continue;
            }
            if slot.parent != parent {
                // Its new ancestors and siblings may style it otherwise.
                slot.parent = parent;
                frame.hints.push((id, RestyleHint::restyle_subtree()));
                frame.moved.push(id);
            }
            if slot.state() != states[at] {
                frame.snapshot(id).state = Some(slot.state());
                slot.set_state(states[at]);
            }
        }
        for (at, slot) in self.slots.iter_mut().enumerate() {
            // Its style goes from `computed` when the frame collects them.
            if !present[at] && slot.owner.is_some() {
                *slot = Slot::default();
            }
        }
        gone
    }

    /// [`Self::walk`] for a frame in which no node joined the document,
    /// left it or moved: each slot holds the node it held, and only the
    /// elements whose state can have changed are read. Each whose state
    /// did gets a snapshot of the old one. The walk makes the slots beside
    /// the root element again each frame; styling never reaches them, so
    /// they hold no style to lose, and their attributes are read again
    /// when they change, as any element's. No slot went to another node.
    ///
    /// An element's state is what `marks` put on it and what it has of
    /// itself. The marks change only on the elements marked at the last
    /// frame or at this one. Its own state follows its attributes and its
    /// checkedness, which the frame's changes name, and the `disabled`
    /// attribute of a `fieldset` or `optgroup` around it, which they do
    /// not: such a change reads every element. Reading every slot took
    /// B20's keystroke 0.8 ms of its style stage, for the one field it
    /// changed (M5.14).
    fn restate(
        &mut self,
        doc: &Document,
        marks: &[(NodeId, ElementState)],
        changes: &Changes,
        frame: &mut Frame,
    ) {
        for at in self.snapshotted.drain(..) {
            self.slots[at].start_frame();
        }
        let mut marked = vec![ElementState::empty(); self.slots.len()];
        for (id, state) in marks {
            marked[id.index() as usize] |= *state;
        }
        let disabled = changes
            .attrs
            .iter()
            .any(|change| change.names.iter().any(|name| name == "disabled"));
        let read: Vec<NodeId> = if disabled {
            self.slots.iter().filter_map(|slot| slot.owner).collect()
        } else {
            self.marks
                .iter()
                .chain(marks)
                .map(|(id, _)| *id)
                .chain(changes.attrs.iter().map(|change| change.node))
                .chain(changes.checked.iter().copied())
                .collect()
        };
        // One read twice finds its state set already.
        for id in read {
            let at = id.index() as usize;
            let slot = &mut self.slots[at];
            if slot.owner != Some(id) {
                continue;
            }
            let Some(element) = doc.node(id).and_then(|node| node.as_element()) else {
                continue;
            };
            let state = own_state(doc, id, element) | marked[at];
            if slot.state() != state {
                frame.snapshot(id).state = Some(slot.state());
                slot.set_state(state);
            }
        }
        // The tests and the fuzz targets check what was not read.
        debug_assert!(
            self.slots.iter().enumerate().all(|(at, slot)| {
                !slot.has_snapshot()
                    && !slot.handled_snapshot()
                    && slot.owner.is_none_or(|id| {
                        doc.node(id)
                            .and_then(|node| node.as_element())
                            .is_none_or(|element| {
                                slot.state() == own_state(doc, id, element) | marked[at]
                            })
                    })
            }),
            "an element's state changed where restate did not read"
        );
    }

    /// Read the attributes that changed again, and give each styled
    /// element whose attributes changed a snapshot of the old ones.
    fn attributes(&mut self, doc: &Document, changes: &Changes, frame: &mut Frame) {
        for change in &changes.attrs {
            let id = change.node;
            let Some(element) = doc.node(id).and_then(|node| node.as_element()) else {
                continue;
            };
            let slot = &mut self.slots[id.index() as usize];
            if slot.owner != Some(id) {
                continue;
            }
            // Read even without a style (inside `display: none`): the
            // element is styled with them once it shows.
            slot.read_attributes(element, &self.engine.url, &self.engine.guard);
            if !slot.has_data() {
                continue;
            }
            let snapshot = frame.snapshot(id);
            snapshot.attrs = Some(
                change
                    .before
                    .iter()
                    .map(|(name, value)| attribute(name, value))
                    .collect(),
            );
            for name in &change.names {
                match name.as_str() {
                    "class" => snapshot.class_changed = true,
                    "id" => snapshot.id_changed = true,
                    _ => snapshot.other_attributes_changed = true,
                }
                snapshot
                    .changed_attrs
                    .push(GenericAtomIdent(LocalName::from(name.as_str())));
            }
            if change.names.iter().any(|name| name == "style") {
                frame.hints.push((id, RestyleHint::RESTYLE_STYLE_ATTRIBUTE));
            }
            // An attribute that gives a presentational hint (`rows`,
            // `bgcolor`) restyles its element, though no selector reads it.
            if change
                .names
                .iter()
                .any(|name| crate::node::is_presentational(element, name))
            {
                frame.hints.push((id, RestyleHint::RESTYLE_SELF));
            }
        }
    }

    /// Restyle what depends on where `parents`' children are: all their
    /// children when a positional selector looked at them, and when one
    /// asked whether a parent is empty, the parent and its siblings.
    fn positions(&self, doc: &Document, parents: &[NodeId], frame: &mut Frame) {
        for &parent in parents {
            let flags = self.slots[parent.index() as usize].selector_flags();
            let element = self.element_or_root(doc, parent);
            if flags.intersects(POSITIONAL) {
                frame.hints.push((element, RestyleHint::restyle_subtree()));
            }
            if flags.contains(ElementSelectorFlags::HAS_EMPTY_SELECTOR) {
                let around = doc
                    .node(parent)
                    .and_then(|node| node.parent())
                    .map_or(element, |grand| self.element_or_root(doc, grand));
                frame.hints.push((around, RestyleHint::restyle_subtree()));
            }
        }
    }

    /// `id` if it is an element, otherwise the root element: the document
    /// node takes no hints, and restyling from the root covers it.
    fn element_or_root(&self, doc: &Document, id: NodeId) -> NodeId {
        let is_element = |id: NodeId| doc.node(id).is_some_and(|node| node.as_element().is_some());
        if is_element(id) {
            return id;
        }
        doc.children(doc.root())
            .find(|child| is_element(*child))
            .unwrap_or(id)
    }
}

/// What one frame tells Stylo.
struct Frame {
    snapshots: SnapshotMap,
    hints: Vec<(NodeId, RestyleHint)>,
    /// The elements styling must reach: new ones, and those with a
    /// snapshot or a hint.
    reach: Vec<NodeId>,
    /// The elements that moved to another parent.
    moved: Vec<NodeId>,
}

impl Default for Frame {
    // `SnapshotMap` has `new` but no `Default`.
    fn default() -> Self {
        Self {
            snapshots: SnapshotMap::new(),
            hints: Vec::new(),
            reach: Vec::new(),
            moved: Vec::new(),
        }
    }
}

impl Frame {
    /// `id`'s snapshot, made empty the first time.
    fn snapshot(&mut self, id: NodeId) -> &mut Snapshot {
        self.reach.push(id);
        self.snapshots
            .entry(OpaqueNode(id.index() as usize))
            .or_default()
    }
}

/// An attribute as a snapshot holds it.
fn attribute(name: &str, value: &str) -> (AttrIdentifier, AttrValue) {
    let local = GenericAtomIdent(LocalName::from(name));
    let value = match name {
        "class" => AttrValue::from_serialized_tokenlist(value.to_owned()),
        "id" => AttrValue::from_atomic(value.to_owned()),
        _ => AttrValue::String(value.to_owned()),
    };
    (
        AttrIdentifier {
            local_name: local.clone(),
            name: local,
            namespace: GenericAtomIdent(ns!()),
            prefix: None,
        },
        value,
    )
}

/// Set `id`'s ancestors' dirty-descendants bits, so that the traversal,
/// which goes down only where they are set, reaches it.
fn mark_ancestors(doc: &Document, slots: &[Slot], id: NodeId) {
    let mut current = doc.node(id).and_then(|node| node.parent());
    while let Some(parent) = current {
        let slot = &slots[parent.index() as usize];
        if slot.dirty_descendants() {
            break;
        }
        slot.set_dirty_descendants(true);
        current = doc.node(parent).and_then(|node| node.parent());
    }
}

/// What an element's style changing from `old` to `new` makes dirty (M5
/// plan, decision 10): a style that comes or goes rebuilds everything; a
/// change Stylo says only repaints is painting and hit testing; anything
/// else is layout, and shaping too when a font or text property changed.
fn invalidation(old: Option<&ComputedValues>, new: Option<&ComputedValues>) -> Invalidation {
    let everything = Invalidation::ALL - Invalidation::STYLE_SELF - Invalidation::STYLE_SUBTREE;
    let (Some(old), Some(new)) = (old, new) else {
        return everything;
    };
    let damage = RestyleDamage::compute_style_difference::<ErkNode<'_>>(old, new).damage;
    if damage.is_empty() {
        return Invalidation::NONE;
    }
    let paint = Invalidation::PAINT_SELF | Invalidation::HIT_TEST | Invalidation::A11Y_SELF;
    if damage == RestyleDamage::REPAINT {
        return paint;
    }
    if !damage.contains(RestyleDamage::RECALCULATE_OVERFLOW) {
        // Stacking contexts: this element and what it paints over.
        return paint | Invalidation::PAINT_SUBTREE;
    }
    let mut bits = paint | Invalidation::PAINT_SUBTREE | Invalidation::LAYOUT_SELF;
    if old.get_font() != new.get_font() || old.get_inherited_text() != new.get_inherited_text() {
        bits |= Invalidation::TEXT_SHAPE;
    }
    bits
}

#[cfg(test)]
mod tests {
    use erk_dom::{Document, NodeData, local_name};
    use erk_invalidation::journal::Changes;

    use super::Restyler;
    use crate::side::{Slot, fresh_slots};
    use crate::{Interaction, StyleEngine, states};

    /// Text and comments, two of every three nodes on a page of cards, keep
    /// no element state; elements, and the document their flags reach, do.
    /// A full style's slots and a restyler's are made alike.
    #[test]
    fn only_elements_and_the_document_keep_element_state() {
        let doc = Document::parse_html(
            "<p id=a style='color: red'>bir <b>iki</b> üç</p><!-- yok --><p>dört</p>",
        );
        let interaction = Interaction::default();
        let mut restyler = Restyler::new(StyleEngine::new(800.0, 600.0));
        let changes = Changes {
            everything: true,
            ..Changes::default()
        };
        let styles = restyler.restyle(&doc, &interaction, &changes, &Default::default());
        let engine = &restyler.engine;
        let fresh = fresh_slots(
            &doc,
            &engine.url,
            &engine.guard,
            &states(&doc, &interaction),
        );
        let (mut text, mut others) = (0, 0);
        let mut stack = vec![doc.root()];
        while let Some(id) = stack.pop() {
            stack.extend(doc.children(id));
            let node = doc.node(id).expect("in the document");
            let keeps = matches!(node.data, NodeData::Element(_) | NodeData::Document);
            match node.data {
                NodeData::Text(_) | NodeData::Comment(_) => text += 1,
                _ => others += 1,
            }
            for slots in [&restyler.slots, &fresh] {
                let slot = &slots[id.index() as usize];
                assert_eq!(slot.keeps_element(), keeps, "{id:?}");
                assert_eq!(slot.owner, Some(id));
            }
            if node
                .as_element()
                .is_some_and(|element| element.attr(&local_name!("id")) == Some("a"))
            {
                let slot = &restyler.slots[id.index() as usize];
                assert_eq!(slot.id_attr().map(|atom| &**atom), Some("a"));
                assert!(slot.style_attribute().is_some());
                assert!(styles.computed(id).is_some());
            }
        }
        assert_eq!((text, others), (5, 7));
        assert!(size_of::<Slot>() <= 32, "{}", size_of::<Slot>());
    }
}
