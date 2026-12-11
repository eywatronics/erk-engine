//! Per-node style state, kept beside the DOM rather than inside it.
//!
//! erk-dom is a leaf crate and does not know Stylo exists, so the data Stylo
//! wants attached to each element lives here, one [`Slot`] per arena slot.
//! This is a deliberate departure from Blitz, which stores it on the node
//! itself.
//!
//! A slot outlives a frame (M5.3): Stylo's element data, the selector flags
//! matching left behind and the parsed `style` attribute are what the next
//! frame restyles from. A slot belongs to one node, by id with its
//! generation; when the arena gives the slot to another node it starts over.
//!
//! Stylo requires its element handle to be exactly one pointer wide (the
//! style sharing cache erases the element type and asserts on its size), so
//! the handle is a reference to a per-frame [`StyledNode`], which carries
//! its id, its slot and a reference back to the tree. The tree and its nodes
//! point at each other; the nodes are installed through a `OnceLock` after
//! the tree exists, which keeps the cycle in safe code.

use std::ops::Deref;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::{Mutex, OnceLock};

use erk_dom::{Document, ElementData, Node, NodeData, NodeId, local_name};
use selectors::matching::ElementSelectorFlags;
use style::Atom;
use style::context::QuirksMode;
use style::data::{ElementDataMut, ElementDataRef, ElementDataWrapper};
use style::properties::{PropertyDeclarationBlock, parse_style_attribute};
use style::servo_arc::Arc;
use style::shared_lock::{Locked, SharedRwLock};
use style::stylesheets::{CssRuleType, UrlExtraData};
use style_dom::ElementState;

/// What styling keeps of one arena slot, from frame to frame.
#[derive(Default)]
pub(crate) struct Slot {
    /// The node this slot belongs to; `None` while it belongs to none.
    pub(crate) owner: Option<NodeId>,
    /// Its parent at the last frame: a node that moved is styled again.
    pub(crate) parent: Option<NodeId>,
    /// Whether the node was outside the root element at the last frame,
    /// where styling does not reach.
    pub(crate) outside: bool,
    /// What only an element keeps, and the document and fragments, whose
    /// children mark them: text and comments, two of every three slots on
    /// a page of cards, have none.
    element: Option<Box<ElementSlot>>,
}

/// What styling keeps of an element: Stylo's data, the flags matching
/// left, and what its attributes and state give.
struct ElementSlot {
    data: ElementDataWrapper,
    has_data: AtomicBool,
    dirty_descendants: AtomicBool,
    /// Whether the element has a snapshot this frame (set before the
    /// traversal), and whether the traversal used it.
    has_snapshot: bool,
    handled_snapshot: AtomicBool,
    selector_flags: AtomicUsize,
    state: ElementState,
    id_attr: Option<Atom>,
    style_attribute: Option<Arc<Locked<PropertyDeclarationBlock>>>,
}

impl Default for ElementSlot {
    fn default() -> Self {
        Self {
            data: ElementDataWrapper::default(),
            has_data: AtomicBool::new(false),
            dirty_descendants: AtomicBool::new(false),
            has_snapshot: false,
            handled_snapshot: AtomicBool::new(false),
            selector_flags: AtomicUsize::new(0),
            state: ElementState::empty(),
            id_attr: None,
            style_attribute: None,
        }
    }
}

impl Slot {
    /// A slot for `node`, with nothing styled yet.
    pub(crate) fn new(id: NodeId, node: &Node) -> Self {
        let parent = matches!(
            node.data,
            NodeData::Element(_) | NodeData::Document | NodeData::DocumentFragment
        );
        Self {
            owner: Some(id),
            element: parent.then(Box::default),
            ..Self::default()
        }
    }

    /// Whether the slot keeps an element's state.
    #[cfg(test)]
    pub(crate) fn keeps_element(&self) -> bool {
        self.element.is_some()
    }

    /// Read what styling takes from `element`'s attributes: its `id` and
    /// its `style`.
    pub(crate) fn read_attributes(
        &mut self,
        element: &ElementData,
        url: &UrlExtraData,
        guard: &SharedRwLock,
    ) {
        let Some(slot) = self.element.as_deref_mut() else {
            return;
        };
        slot.id_attr = element.attr(&local_name!("id")).map(Atom::from);
        slot.style_attribute = element.attr(&local_name!("style")).map(|css| {
            Arc::new(guard.wrap(parse_style_attribute(
                css,
                url,
                None,
                QuirksMode::NoQuirks,
                CssRuleType::Style,
            )))
        });
    }

    pub(crate) fn state(&self) -> ElementState {
        self.element
            .as_ref()
            .map_or(ElementState::empty(), |slot| slot.state)
    }

    pub(crate) fn set_state(&mut self, state: ElementState) {
        if let Some(slot) = self.element.as_deref_mut() {
            slot.state = state;
        }
    }

    pub(crate) fn id_attr(&self) -> Option<&Atom> {
        self.element.as_ref()?.id_attr.as_ref()
    }

    pub(crate) fn style_attribute(&self) -> Option<&Arc<Locked<PropertyDeclarationBlock>>> {
        self.element.as_ref()?.style_attribute.as_ref()
    }

    /// Stylo styles elements only, and every element's slot keeps their
    /// state: this one is an element's.
    fn styled(&self) -> &ElementSlot {
        self.element
            .as_deref()
            .expect("Stylo styles elements, and an element's slot keeps its state")
    }

    pub(crate) fn ensure_data(&self) -> ElementDataMut<'_> {
        let slot = self.styled();
        slot.has_data.store(true, Ordering::Relaxed);
        slot.data.borrow_mut()
    }

    pub(crate) fn clear_data(&self) {
        if let Some(slot) = &self.element {
            *slot.data.borrow_mut() = Default::default();
            slot.has_data.store(false, Ordering::Relaxed);
        }
    }

    pub(crate) fn has_data(&self) -> bool {
        self.element
            .as_ref()
            .is_some_and(|slot| slot.has_data.load(Ordering::Relaxed))
    }

    pub(crate) fn borrow_data(&self) -> Option<ElementDataRef<'_>> {
        self.has_data().then(|| self.styled().data.borrow())
    }

    pub(crate) fn mutate_data(&self) -> Option<ElementDataMut<'_>> {
        self.has_data().then(|| self.styled().data.borrow_mut())
    }

    pub(crate) fn dirty_descendants(&self) -> bool {
        self.element
            .as_ref()
            .is_some_and(|slot| slot.dirty_descendants.load(Ordering::Relaxed))
    }

    pub(crate) fn set_dirty_descendants(&self, dirty: bool) {
        if let Some(slot) = &self.element {
            slot.dirty_descendants.store(dirty, Ordering::Relaxed);
        }
    }

    pub(crate) fn has_snapshot(&self) -> bool {
        self.element.as_ref().is_some_and(|slot| slot.has_snapshot)
    }

    pub(crate) fn set_has_snapshot(&mut self) {
        if let Some(slot) = self.element.as_deref_mut() {
            slot.has_snapshot = true;
        }
    }

    pub(crate) fn handled_snapshot(&self) -> bool {
        self.element
            .as_ref()
            .is_some_and(|slot| slot.handled_snapshot.load(Ordering::Relaxed))
    }

    pub(crate) fn set_handled_snapshot(&self) {
        if let Some(slot) = &self.element {
            slot.handled_snapshot.store(true, Ordering::Relaxed);
        }
    }

    /// Ready for a new frame: no snapshot yet, none handled.
    pub(crate) fn start_frame(&mut self) {
        if let Some(slot) = self.element.as_deref_mut() {
            slot.has_snapshot = false;
            *slot.handled_snapshot.get_mut() = false;
        }
    }

    pub(crate) fn selector_flags(&self) -> ElementSelectorFlags {
        self.element
            .as_ref()
            .map_or(ElementSelectorFlags::empty(), |slot| {
                ElementSelectorFlags::from_bits_retain(slot.selector_flags.load(Ordering::Relaxed))
            })
    }

    pub(crate) fn insert_selector_flags(&self, flags: ElementSelectorFlags) {
        if let Some(slot) = &self.element {
            slot.selector_flags
                .fetch_or(flags.bits(), Ordering::Relaxed);
        }
    }
}

/// A document plus the style state of each of its nodes, for one frame.
pub(crate) struct StyledTree<'a> {
    pub(crate) doc: &'a Document,
    pub(crate) guard: &'a SharedRwLock,
    slots: &'a [Slot],
    nodes: OnceLock<Vec<StyledNode<'a>>>,
    /// The elements whose style data the traversal reached: only theirs
    /// can have changed.
    touched: Mutex<Vec<NodeId>>,
}

impl<'a> StyledTree<'a> {
    /// `slots` must hold one slot per arena slot of `doc`, each node's own,
    /// and the nodes in the document must own theirs (`Slot::owner`), no
    /// other node any.
    pub(crate) fn new(doc: &'a Document, guard: &'a SharedRwLock, slots: &'a [Slot]) -> Self {
        Self {
            doc,
            guard,
            slots,
            nodes: OnceLock::new(),
            touched: Mutex::new(Vec::new()),
        }
    }

    /// Create the handles: one per arena slot, whose owner is the node in
    /// the document there. Walking the document for the ids read every
    /// node each frame, a keystroke's too; copying them from the slots
    /// still read every slot, where the traversal reaches a few (M5.14).
    pub(crate) fn link(&'a self) {
        let nodes: Vec<_> = self
            .slots
            .iter()
            .map(|slot| StyledNode { tree: self, slot })
            .collect();
        debug_assert!(
            {
                let mut owned = vec![None; nodes.len()];
                let mut stack = vec![self.doc.root()];
                while let Some(id) = stack.pop() {
                    stack.extend(self.doc.children(id));
                    owned[id.index() as usize] = Some(id);
                }
                nodes.iter().map(StyledNode::id).eq(owned)
            },
            "a slot's owner is not the node in the document at its index"
        );
        if self.nodes.set(nodes).is_err() {
            panic!("StyledTree::link called twice");
        }
    }

    /// The elements whose style data the traversal reached since the last
    /// call, in no order and some more than once.
    pub(crate) fn take_touched(&self) -> Vec<NodeId> {
        std::mem::take(&mut *self.touched.lock().expect("never poisoned"))
    }

    pub(crate) fn node(&'a self, id: NodeId) -> &'a StyledNode<'a> {
        &self.nodes.get().expect("StyledTree used before link")[id.index() as usize]
    }
}

/// One node's handle for a frame: its slot and its tree.
pub(crate) struct StyledNode<'a> {
    pub(crate) tree: &'a StyledTree<'a>,
    slot: &'a Slot,
}

impl<'a> StyledNode<'a> {
    /// The node: its slot's owner, `None` for arena slots that are not
    /// part of the document.
    pub(crate) fn id(&self) -> Option<NodeId> {
        self.slot.owner
    }

    /// [`Slot::ensure_data`], noting the element: its style may change.
    /// The traversal writes an element's style only in the data this
    /// gives; [`Slot::mutate_data`] sets restyle hints.
    pub(crate) fn ensure_data(&self) -> ElementDataMut<'a> {
        self.touch();
        self.slot.ensure_data()
    }

    /// [`Slot::clear_data`], noting the element: its style goes.
    pub(crate) fn clear_data(&self) {
        self.touch();
        self.slot.clear_data();
    }

    fn touch(&self) {
        if let Some(id) = self.id() {
            self.tree.touched.lock().expect("never poisoned").push(id);
        }
    }
}

impl Deref for StyledNode<'_> {
    type Target = Slot;

    fn deref(&self) -> &Slot {
        self.slot
    }
}

/// One slot per arena slot of `doc`, each read fresh from its node: what a
/// full style starts from. `interaction` gives the user's states.
pub(crate) fn fresh_slots(
    doc: &Document,
    url: &UrlExtraData,
    guard: &SharedRwLock,
    states: &[ElementState],
) -> Vec<Slot> {
    let mut slots: Vec<Slot> = (0..doc.capacity_hint()).map(|_| Slot::default()).collect();
    let mut stack = vec![doc.root()];
    while let Some(id) = stack.pop() {
        stack.extend(doc.children(id));
        let Some(node) = doc.node(id) else {
            continue;
        };
        let slot = &mut slots[id.index() as usize];
        *slot = Slot::new(id, node);
        if let Some(element) = node.as_element() {
            slot.read_attributes(element, url, guard);
            slot.set_state(states[id.index() as usize]);
        }
    }
    slots
}
