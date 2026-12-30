//! What a callback may do: everything an app does but run its loop or end
//! (p1-contract §5). An [`crate::App`] dereferences to its context, so the
//! host and its callbacks use one API; a callback gets `&mut Context` and
//! so cannot tick, run or drop the app it is called from.

use std::collections::VecDeque;
use std::panic::{AssertUnwindSafe, catch_unwind, resume_unwind};
use std::sync::mpsc::Receiver;

use erk_renderer::{
    AccessRole, BoxModel, Engine, ForcedState, FrameStats, MatchedDeclaration, NodeKind,
    PointerButton, PointerInput, PointerKind,
};

use crate::Status;
use crate::events::{self, Event, EventKind, Listener, Listeners, Phase, Subscription};
use crate::handle::{AppHandle, Inbox, Message, Responder, Waker};
use crate::ids::{self, Node};
use crate::records::{self, Capacities, EventRecord, Records, ResourceStatus};

/// A node a mutation names: one the host has, or one an earlier mutation of
/// the same batch created (its position in the batch).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Ref {
    Node(Node),
    New(usize),
}

/// One change of a batch ([`Context::apply`]); each does what the method of
/// the same name does.
#[derive(Clone, Debug, PartialEq)]
pub enum Mutation {
    CreateElement(String),
    CreateText(String),
    Append {
        parent: Ref,
        child: Ref,
    },
    InsertBefore {
        parent: Ref,
        child: Ref,
        before: Option<Ref>,
    },
    Remove(Ref),
    SetText(Ref, String),
    SetAttr(Ref, String, String),
    RemoveAttr(Ref, String),
    AddClass(Ref, String),
    RemoveClass(Ref, String),
    /// Property, value.
    SetStyleProperty(Ref, String, String),
    RemoveStyleProperty(Ref, String),
}

/// Why a batch stopped: the mutation at `index` failed with `status`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct BatchError {
    pub index: usize,
    pub status: Status,
}

impl std::fmt::Display for BatchError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "mutation {} failed: {}", self.index, self.status)
    }
}

impl std::error::Error for BatchError {}

/// A rule of an element's cascade in the last frame, as DevTools' Styles
/// panel shows it (M7.1, p1-contract §8.1).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct MatchedRule {
    pub origin: RuleOrigin,
    /// The rule's selector list as Erk serializes it; `None` for the
    /// style attribute and an animation, which have none.
    pub selector: Option<String>,
    /// The specificity (ids, classes, types) of the most specific selector
    /// of the list that matches the element; `None` without a selector, or
    /// when none matches the document as it is now.
    pub specificity: Option<[u32; 3]>,
    /// Its declarations in the order they are written, a shorthand as the
    /// longhands it sets.
    pub declarations: Vec<MatchedDeclaration>,
}

/// Where a matched rule came from. Lines count from 1, columns from 1 in
/// UTF-16 code units, both in the sheet's own text.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum RuleOrigin {
    /// Erk's user agent sheet.
    UserAgent { line: u32, column: u32 },
    /// The sheet of `<style>` element `element`.
    Style {
        element: Node,
        line: u32,
        column: u32,
    },
    /// The linked sheet of `<link rel=stylesheet>` element `element`,
    /// asked for as `href` (p1-contract §6).
    Linked {
        element: Node,
        href: String,
        line: u32,
        column: u32,
    },
    /// The element's `style` attribute.
    StyleAttribute,
    /// What the element's attributes say about its presentation.
    Presentational,
    /// A running transition.
    Animation,
}

/// A node of the accessibility tree (M5.11, p1-contract §6.1): what a
/// screen reader is told about an element or a run of text, from its
/// meaning in HTML, its `role` and `aria-*` attributes and the last frame.
/// A host that drives its own window hands it to the platform; Erk's own
/// window does that itself.
#[derive(Clone, Debug, PartialEq)]
pub struct AccessNode {
    /// The node; the document's for the tree's root.
    pub node: Node,
    pub role: AccessRole,
    /// What it is called: its label, its alternative text, the text it
    /// holds, as the role takes it.
    pub name: Option<String>,
    /// A text field's value, a select's selected option.
    pub value: Option<String>,
    /// A checkbox's or radio button's checkedness.
    pub checked: Option<bool>,
    /// An option's selectedness.
    pub selected: Option<bool>,
    /// Whether a `details` (and its summary) or a select's list is open.
    pub expanded: Option<bool>,
    /// A heading's level, 1 to 6.
    pub level: Option<u8>,
    pub disabled: bool,
    /// Whether it can take the focus: a screen reader that asks moves it
    /// there with [`App::focus`](crate::App::focus).
    pub focusable: bool,
    pub focused: bool,
    /// Its border box in CSS pixels on the viewport, as the last frame
    /// laid it out (x, y, width, height); `None` for text and for what has
    /// no box.
    pub bounds: Option<(f32, f32, f32, f32)>,
    /// Its children, in order, each a node of the same tree.
    pub children: Vec<Node>,
}

pub struct Context {
    pub(crate) engine: Engine,
    /// The key this app's node ids are mixed with (p1-contract §2).
    key: u64,
    listeners: Listeners,
    /// Set by [`Context::stop_propagation`] during a dispatch.
    stopped: bool,
    /// Set by [`Context::prevent_default`] during a dispatch.
    prevented: bool,
    /// The way in for other threads, which handles copy, and what they sent.
    entry: Inbox,
    inbox: Receiver<Message>,
    /// Messages taken off the inbox, not handled yet.
    queued: VecDeque<Message>,
    /// Set by [`Context::close`]: the window closes at the end of the turn.
    closing: bool,
    /// What a pick calls, while DevTools' pick mode is on (M7.1).
    pick: Option<PickCallback>,
    /// Whether the press that picked is still down: its release is the
    /// pick's, not the page's.
    picked_press: bool,
    /// What DevTools reads back, while it observes (M7.1).
    pub(crate) records: Option<Records>,
}

/// What [`Context::pick`] calls with the node picked.
type PickCallback = Box<dyn FnOnce(&mut Context, Node)>;

impl Context {
    pub(crate) fn new(engine: Engine, key: u64) -> Self {
        let (to, inbox) = std::sync::mpsc::channel();
        Self {
            engine,
            key,
            listeners: Listeners::default(),
            stopped: false,
            prevented: false,
            pick: None,
            picked_press: false,
            records: None,
            entry: Inbox {
                to,
                waker: Waker::default(),
            },
            inbox,
            queued: VecDeque::new(),
            closing: false,
        }
    }

    /// Show `html` instead of the document. Every node id of the document
    /// before goes stale (p1-contract §2), and every subscription to its
    /// nodes ends.
    pub fn load_html(&mut self, html: &str) {
        self.engine.load_html(html);
        self.forget_gone_nodes();
        // A pick was for the document gone.
        self.pick = None;
        self.picked_press = false;
        // The new document's page records from nothing.
        self.engine.record_causes(self.records.is_some());
    }

    /// The document node.
    pub fn root(&self) -> Node {
        self.outward(self.engine.root())
            .expect("the document node has an id")
    }

    /// The first element inside `scope` (the whole document for `None`)
    /// matching the CSS selector list `selector`, in document order.
    pub fn query(&self, scope: Option<Node>, selector: &str) -> Result<Option<Node>, Status> {
        let scope = scope.map(|node| self.inward(node));
        let found = self.engine.query(scope, selector)?;
        Ok(found.and_then(|id| self.outward(id)))
    }

    /// Every element inside `scope` (the whole document for `None`)
    /// matching the CSS selector list `selector`, in document order.
    pub fn query_all(&self, scope: Option<Node>, selector: &str) -> Result<Vec<Node>, Status> {
        let scope = scope.map(|node| self.inward(node));
        let found = self.engine.query_all(scope, selector)?;
        Ok(found
            .into_iter()
            .filter_map(|id| self.outward(id))
            .collect())
    }

    /// Apply `mutations` in order (M4 plan, decision 1): one call for many
    /// changes, as the bindings want. A mutation may name the node an
    /// earlier one in the batch created ([`Ref::New`]). Returns the nodes
    /// the batch created, by position (`None` for the mutations that create
    /// nothing). The first that fails stops the batch, and the error says
    /// which it was; the ones before it stay applied: transactions come
    /// with M5's journal.
    pub fn apply(&mut self, mutations: &[Mutation]) -> Result<Vec<Option<Node>>, BatchError> {
        let mut created: Vec<Option<Node>> = Vec::with_capacity(mutations.len());
        for (index, mutation) in mutations.iter().enumerate() {
            let fail = |status| BatchError { index, status };
            let made = self.apply_one(mutation, &created).map_err(fail)?;
            created.push(made);
        }
        Ok(created)
    }

    fn apply_one(
        &mut self,
        mutation: &Mutation,
        created: &[Option<Node>],
    ) -> Result<Option<Node>, Status> {
        let node = |reference: &Ref| match *reference {
            Ref::Node(node) => Ok(node),
            Ref::New(at) => created
                .get(at)
                .copied()
                .flatten()
                .ok_or(Status::InvalidArgument),
        };
        match mutation {
            Mutation::CreateElement(tag) => return self.create_element(tag).map(Some),
            Mutation::CreateText(text) => return Ok(Some(self.create_text(text))),
            Mutation::Append { parent, child } => self.append(node(parent)?, node(child)?)?,
            Mutation::InsertBefore {
                parent,
                child,
                before,
            } => {
                let before = before.as_ref().map(node).transpose()?;
                self.insert_before(node(parent)?, node(child)?, before)?;
            }
            Mutation::Remove(target) => self.remove(node(target)?)?,
            Mutation::SetText(target, text) => self.set_text(node(target)?, text)?,
            Mutation::SetAttr(target, name, value) => self.set_attr(node(target)?, name, value)?,
            // Removing an attribute that is not there is no error, as in DOM.
            Mutation::RemoveAttr(target, name) => {
                self.remove_attr(node(target)?, name)?;
            }
            Mutation::AddClass(target, class) => self.add_class(node(target)?, class)?,
            Mutation::RemoveClass(target, class) => self.remove_class(node(target)?, class)?,
            Mutation::SetStyleProperty(target, name, value) => {
                self.set_style_property(node(target)?, name, value)?;
            }
            Mutation::RemoveStyleProperty(target, name) => {
                self.remove_style_property(node(target)?, name)?;
            }
        }
        Ok(None)
    }

    /// Set `node`'s text as the DOM's `textContent` does: an element's
    /// children are replaced by one text node, and subscriptions to them
    /// end. The next frame shows it.
    pub fn set_text(&mut self, node: Node, text: &str) -> Result<(), Status> {
        let id = self.inward(node);
        self.engine.set_text(id, text)?;
        self.forget_gone_nodes();
        Ok(())
    }

    /// A new element named `tag`, not in the document yet: insert it with
    /// [`Context::append`] or [`Context::insert_before`], or let it go with
    /// [`Context::remove`]. HTML lowercases the name; `InvalidArgument` for
    /// one that is not a name.
    pub fn create_element(&mut self, tag: &str) -> Result<Node, Status> {
        let id = self.engine.create_element(tag)?;
        Ok(self.outward(id).expect("a new node has an id"))
    }

    /// A new text node, not in the document yet.
    pub fn create_text(&mut self, text: &str) -> Node {
        let id = self.engine.create_text(text);
        self.outward(id).expect("a new node has an id")
    }

    /// Make `child` the last child of `parent`, moving it from wherever it
    /// was. `InvalidArgument` where DOM refuses it: a node into itself or
    /// its descendant, the document node, text into the document.
    pub fn append(&mut self, parent: Node, child: Node) -> Result<(), Status> {
        let (parent, child) = (self.inward(parent), self.inward(child));
        Ok(self.engine.insert(parent, child, None)?)
    }

    /// Insert `child` into `parent` before `before`, a child of `parent`,
    /// or last for `None` (DOM's `insertBefore`).
    pub fn insert_before(
        &mut self,
        parent: Node,
        child: Node,
        before: Option<Node>,
    ) -> Result<(), Status> {
        let (parent, child) = (self.inward(parent), self.inward(child));
        let before = before.map(|node| self.inward(node));
        Ok(self.engine.insert(parent, child, before)?)
    }

    /// Remove `node` and everything in it: their ids go stale, and their
    /// subscriptions end. `InvalidArgument` for the document node.
    pub fn remove(&mut self, node: Node) -> Result<(), Status> {
        self.engine.remove(self.inward(node))?;
        self.forget_gone_nodes();
        Ok(())
    }

    /// Set attribute `name` of element `node` to `value`; HTML lowercases
    /// the name. The next frame restyles with it (`class`, `id`, `style`,
    /// attribute selectors).
    pub fn set_attr(&mut self, node: Node, name: &str, value: &str) -> Result<(), Status> {
        Ok(self.engine.set_attr(self.inward(node), name, value)?)
    }

    /// Show dialog `node` as DOM's `show()` does (M5.9): it gets `open`
    /// and the focus goes into it. Nothing for one already shown so;
    /// `InvalidArgument` for an element that is not a dialog, or a modal
    /// one. No event follows: the host knows what it did.
    pub fn show_dialog(&mut self, node: Node) -> Result<(), Status> {
        Ok(self.engine.show_dialog(self.inward(node))?)
    }

    /// Show dialog `node` as DOM's `showModal()` does (M5.9): in the top
    /// layer, a backdrop behind it, the page behind it inert, the focus
    /// inside it. Escape then asks it to close: a `Cancel` event, whose
    /// default closes it, then `Close`. Nothing for a modal one;
    /// `InvalidArgument` for an element that is not a dialog, one shown
    /// otherwise, an open popover, or one outside the document. No event.
    pub fn show_modal_dialog(&mut self, node: Node) -> Result<(), Status> {
        Ok(self.engine.show_modal_dialog(self.inward(node))?)
    }

    /// Close dialog `node` as DOM's `close()` does, its return value
    /// becoming `value` if given (M5.9); the focus goes back where it
    /// was. Nothing for a closed one; `InvalidArgument` for an element that
    /// is not a dialog. No event.
    pub fn close_dialog(&mut self, node: Node, value: Option<&str>) -> Result<(), Status> {
        Ok(self.engine.close_dialog(self.inward(node), value)?)
    }

    /// Dialog `node`'s return value, DOM's `returnValue`: what it was last
    /// closed with, empty until then (M5.9). `InvalidArgument` for an
    /// element that is not a dialog.
    pub fn dialog_return_value(&self, node: Node) -> Result<String, Status> {
        Ok(self.engine.dialog_return_value(self.inward(node))?)
    }

    /// Show popover `node` as DOM's `showPopover()` does, with no event
    /// (M5.9): an `auto` one closes the `auto` popovers that are not its
    /// ancestors. Nothing for an open one; `InvalidArgument` for an element
    /// without `popover`, or one that cannot open.
    pub fn show_popover(&mut self, node: Node) -> Result<(), Status> {
        Ok(self.engine.show_popover(self.inward(node))?)
    }

    /// Hide popover `node` as DOM's `hidePopover()` does, with no event
    /// (M5.9). Nothing for a closed one; `InvalidArgument` for an element
    /// without `popover`.
    pub fn hide_popover(&mut self, node: Node) -> Result<(), Status> {
        Ok(self.engine.hide_popover(self.inward(node))?)
    }

    /// Element `node`'s value as DOM's `value` reads it: what was set, or
    /// else what the markup says (an `input`'s `value` attribute, a
    /// `textarea`'s text, a `select`'s selected option). `None` for an
    /// element that has no value.
    pub fn value(&self, node: Node) -> Result<Option<String>, Status> {
        Ok(self.engine.value(self.inward(node))?)
    }

    /// Set element `node`'s value as DOM's `value` does: a `select`
    /// selects its first option with that value. No `Input` event follows:
    /// those are the user's. `InvalidArgument` for an element that has no
    /// value.
    pub fn set_value(&mut self, node: Node, value: &str) -> Result<(), Status> {
        Ok(self.engine.set_value(self.inward(node), value)?)
    }

    /// Whether element `node`, a checkbox or radio button, is checked, or
    /// an `option` selected (DOM's `selected`); `None` for any other
    /// element.
    pub fn checked(&self, node: Node) -> Result<Option<bool>, Status> {
        Ok(self.engine.checked(self.inward(node))?)
    }

    /// Check or uncheck element `node`, a checkbox or radio button, or
    /// select or unselect an `option`; a radio button checked unchecks the
    /// others of its group (same `name`, same form), an option selected in
    /// a single-choice list the other options. `InvalidArgument` for any
    /// other element.
    pub fn set_checked(&mut self, node: Node, checked: bool) -> Result<(), Status> {
        Ok(self.engine.set_checked(self.inward(node), checked)?)
    }

    /// Remove attribute `name` of element `node`; whether it had one.
    pub fn remove_attr(&mut self, node: Node, name: &str) -> Result<bool, Status> {
        Ok(self.engine.remove_attr(self.inward(node), name)?)
    }

    /// Attribute `name` of `node`; `None` without one, or for a node that is
    /// not an element.
    pub fn attr(&self, node: Node, name: &str) -> Result<Option<String>, Status> {
        Ok(self.engine.attr(self.inward(node), name)?)
    }

    /// Set property `name` of element `node`'s inline style to `value`, as
    /// CSSOM's `element.style.setProperty` does: shorthands set their
    /// longhands, custom properties (`--name`) are properties, an empty
    /// value removes the property. The `style` attribute is rewritten with
    /// it, and the next frame restyles the element. `InvalidArgument` for
    /// a name Erk does not know or a value the property does not take, and
    /// nothing changes.
    pub fn set_style_property(
        &mut self,
        node: Node,
        name: &str,
        value: &str,
    ) -> Result<(), Status> {
        Ok(self
            .engine
            .set_style_property(self.inward(node), name, value)?)
    }

    /// Remove property `name` (a shorthand with its longhands) from element
    /// `node`'s inline style.
    pub fn remove_style_property(&mut self, node: Node, name: &str) -> Result<(), Status> {
        Ok(self.engine.remove_style_property(self.inward(node), name)?)
    }

    /// Property `name` of element `node`'s inline style, serialized as
    /// CSSOM's `getPropertyValue` does; `None` when it is not set.
    pub fn style_property(&self, node: Node, name: &str) -> Result<Option<String>, Status> {
        Ok(self.engine.style_property(self.inward(node), name)?)
    }

    /// The longhands property `name` sets, in the engine's order
    /// (p1-contract §8.1, M7.3): a shorthand's longhands, a longhand or a
    /// custom property (`--name`) itself, an alias (`word-wrap`) as the
    /// property it stands for. A matched rule lists a shorthand as these
    /// ([`Context::matched_rules`]); a tool that shows the declaration as
    /// it was written maps one to the other with it. It reads no document.
    /// `InvalidArgument` for a name Erk does not know.
    pub fn longhands(&self, name: &str) -> Result<Vec<String>, Status> {
        Ok(Engine::longhands(name)?)
    }

    /// Whether element `node`'s `class` holds `class`, as DOM's `classList`
    /// reads it: classes are separated by ASCII white space.
    pub fn has_class(&self, node: Node, class: &str) -> Result<bool, Status> {
        let classes = self.attr(node, "class")?.unwrap_or_default();
        Ok(classes.split_ascii_whitespace().any(|c| c == class))
    }

    /// Add `class` to element `node`'s classes, once. `InvalidArgument` for
    /// an empty class or one with white space in it.
    pub fn add_class(&mut self, node: Node, class: &str) -> Result<(), Status> {
        let mut classes = self.classes(node, class)?;
        if !classes.iter().any(|c| c == class) {
            classes.push(class.to_owned());
            self.set_attr(node, "class", &classes.join(" "))?;
        }
        Ok(())
    }

    /// Remove `class` from element `node`'s classes.
    pub fn remove_class(&mut self, node: Node, class: &str) -> Result<(), Status> {
        let mut classes = self.classes(node, class)?;
        let before = classes.len();
        classes.retain(|c| c != class);
        if classes.len() != before {
            self.set_attr(node, "class", &classes.join(" "))?;
        }
        Ok(())
    }

    /// `node`'s classes, after checking `class` is one class.
    fn classes(&self, node: Node, class: &str) -> Result<Vec<String>, Status> {
        if class.is_empty() || class.contains(|c: char| c.is_ascii_whitespace()) {
            return Err(Status::InvalidArgument);
        }
        Ok(self
            .attr(node, "class")?
            .unwrap_or_default()
            .split_ascii_whitespace()
            .map(str::to_owned)
            .collect())
    }

    /// `node`'s text as the DOM's `textContent` reads it.
    pub fn text(&self, node: Node) -> Result<String, Status> {
        Ok(self.engine.text(self.inward(node))?)
    }

    /// `node`'s parent; `None` for the document node.
    pub fn parent(&self, node: Node) -> Result<Option<Node>, Status> {
        let parent = self.engine.parent(self.inward(node))?;
        Ok(parent.and_then(|id| self.outward(id)))
    }

    /// `node`'s child at `index`, in document order; `None` past the last.
    pub fn child_at(&self, node: Node, index: usize) -> Result<Option<Node>, Status> {
        let child = self.engine.child_at(self.inward(node), index)?;
        Ok(child.and_then(|id| self.outward(id)))
    }

    /// `node`'s children, in document order (M7.2): one call, where
    /// walking them with [`Context::child_at`] counts from the first child
    /// each time.
    pub fn children(&self, node: Node) -> Result<Vec<Node>, Status> {
        let children = self.engine.children(self.inward(node))?;
        Ok(children
            .into_iter()
            .filter_map(|id| self.outward(id))
            .collect())
    }

    /// How many children `node` has.
    pub fn child_count(&self, node: Node) -> Result<usize, Status> {
        Ok(self.engine.child_count(self.inward(node))?)
    }

    /// What `node` is: the document, an element, text, a comment.
    pub fn kind(&self, node: Node) -> Result<NodeKind, Status> {
        Ok(self.engine.kind(self.inward(node))?)
    }

    /// An element's tag name, lowercase as HTML parses it; `None` for a node
    /// that is not an element.
    pub fn tag(&self, node: Node) -> Result<Option<String>, Status> {
        Ok(self.engine.tag(self.inward(node))?)
    }

    /// An element's attributes, as written, in order.
    pub fn attributes(&self, node: Node) -> Result<Vec<(String, String)>, Status> {
        Ok(self.engine.attributes(self.inward(node))?)
    }

    /// `node`'s box in the last frame (p1-contract §8.1): the border box in
    /// CSS pixels relative to the viewport, and its margin, border and
    /// padding. `NotFound` for a node without one: text, an inline
    /// element, one not displayed, or any node before the first frame.
    pub fn node_box(&self, node: Node) -> Result<BoxModel, Status> {
        self.engine
            .node_box(self.inward(node))?
            .ok_or(Status::NotFound)
    }

    /// `node`'s computed style in the last frame, as `name: value;` lines,
    /// one per property Erk uses, in the order of their names. `NotFound`
    /// for a node without a style.
    pub fn computed_style(&self, node: Node) -> Result<String, Status> {
        self.engine
            .computed_style(self.inward(node))?
            .ok_or(Status::NotFound)
    }

    /// The rules of `node`'s cascade in the last frame, the one that wins
    /// first (M7.1): the style attribute, then the page's rules by
    /// specificity and order, then the user agent's, each with where it
    /// came from, its selector and which of its declarations lost to a
    /// stronger one. `NotFound` for a node without a style, as
    /// [`Context::computed_style`].
    ///
    /// It takes the context mutably: the cascade is kept where frames are
    /// prepared, and the document goes there to read it.
    pub fn matched_rules(&mut self, node: Node) -> Result<Vec<MatchedRule>, Status> {
        use erk_renderer::RuleOrigin as From;
        let rules = self
            .engine
            .matched_rules(self.inward(node))?
            .ok_or(Status::NotFound)?;
        Ok(rules
            .into_iter()
            .map(|rule| MatchedRule {
                origin: match rule.origin {
                    From::UserAgent { line, column } => RuleOrigin::UserAgent { line, column },
                    From::Style {
                        element,
                        line,
                        column,
                    } => RuleOrigin::Style {
                        element: self.outward(element).expect("a sheet's element has an id"),
                        line,
                        column,
                    },
                    From::Linked {
                        element,
                        href,
                        line,
                        column,
                    } => RuleOrigin::Linked {
                        element: self.outward(element).expect("a sheet's element has an id"),
                        href,
                        line,
                        column,
                    },
                    From::StyleAttribute => RuleOrigin::StyleAttribute,
                    From::Presentational => RuleOrigin::Presentational,
                    From::Animation => RuleOrigin::Animation,
                },
                selector: rule.selector,
                specificity: rule.specificity,
                declarations: rule.declarations,
            })
            .collect())
    }

    /// The content of resource `url` changed: the host's file watcher saw
    /// it (p1-contract §6, M7.5, hot reload). Erk asks the provider for
    /// it again on the next turn and keeps what it has until the answer;
    /// a style sheet then restyles only what its old and new rules can
    /// match, and the document, the focus, the selection and the fields'
    /// values stay; an image is decoded again. Whether the document had
    /// asked for `url`: any other URL, and a font face, is ignored.
    pub fn resource_changed(&mut self, url: &str) -> bool {
        self.engine.resource_changed(url)
    }

    /// The topmost node at `x`, `y` (CSS pixels) in the last frame, as a
    /// click there would find it (p1-contract §8.1, `erk_inspect_at`).
    pub fn inspect_at(&self, x: f32, y: f32) -> Option<Node> {
        self.engine.inspect_at(x, y).and_then(|id| self.outward(id))
    }

    /// The accessibility tree of the last frame, the document's node first
    /// and each node before what it holds. Only the document's node before
    /// the first frame. Built anew on each call: a host that keeps it
    /// compares it with what it sent.
    pub fn access_tree(&self) -> Vec<AccessNode> {
        let node = |id: u64| self.outward(id).expect("every node of the tree has an id");
        self.engine
            .access_tree()
            .into_iter()
            .map(|from| AccessNode {
                node: node(from.node),
                role: from.role,
                name: from.name,
                value: from.value,
                checked: from.checked,
                selected: from.selected,
                expanded: from.expanded,
                level: from.level,
                disabled: from.disabled,
                focusable: from.focusable,
                focused: from.focused,
                bounds: from.bounds,
                children: from.children.into_iter().map(node).collect(),
            })
            .collect()
    }

    /// What the last frame did, counted: elements styled, boxes laid out,
    /// paragraphs shaped, display list items (M5.0).
    pub fn frame_stats(&self) -> FrameStats {
        self.engine.stats()
    }

    /// Keep each frame to check it against the oracle with
    /// [`Context::verify_frame`]. For tests and fuzzing: it costs a copy of
    /// every frame.
    #[doc(hidden)]
    pub fn set_verifying(&mut self, verifying: bool) {
        self.engine.set_verifying(verifying);
    }

    /// Check the last frame against the document recomputed from nothing
    /// (M5 plan, decision 9); the error says where they part.
    #[doc(hidden)]
    pub fn verify_frame(&mut self) -> Result<(), String> {
        self.engine.verify()
    }

    /// Open a transaction: until the outermost one is committed no frame is
    /// prepared, so none shows the document halfway through a group of
    /// changes. Transactions nest. A host that awaits between changes (an
    /// async binding) needs them; one that changes the document inside a
    /// callback or a posted task is between frames anyway.
    pub fn begin_transaction(&mut self) {
        self.engine.begin();
    }

    /// Close the innermost transaction; `InvalidArgument` if none is open.
    pub fn commit_transaction(&mut self) -> Result<(), Status> {
        self.engine.commit()?;
        Ok(())
    }

    /// Run `changes` in a transaction, committed when they return.
    pub fn transaction<T>(&mut self, changes: impl FnOnce(&mut Self) -> T) -> T {
        self.begin_transaction();
        let result = changes(self);
        // The one just opened: committing it cannot fail.
        let _ = self.commit_transaction();
        result
    }

    /// Force `state` on element `node` from the next frame on, as if the
    /// user had put it there, or stop forcing it: what DevTools' `:hov`
    /// toggles do. The document does not change; only the elements whose
    /// selectors ask for the state are styled again. The state stays on
    /// `node`: a forced `:hover` does not reach its ancestors. A new
    /// document starts with nothing forced.
    ///
    /// [`Status::InvalidArgument`] for a node that is not an element,
    /// [`Status::StaleNode`] for one no longer in the document.
    pub fn force_state(
        &mut self,
        node: Node,
        state: ForcedState,
        forced: bool,
    ) -> Result<(), Status> {
        let id = self.inward(node);
        Ok(self.engine.force_state(id, state, forced)?)
    }

    /// The states forced on element `node`, in the order of
    /// [`ForcedState`]'s variants.
    pub fn forced_states(&self, node: Node) -> Result<Vec<ForcedState>, Status> {
        Ok(self.engine.forced_states(self.inward(node))?)
    }

    /// Keep what DevTools' panels read back from now on (M7 plan,
    /// decision 3): rings of the painted frames' timings, the log, the
    /// events sent to subscriptions, the resource requests and why nodes
    /// became dirty, each keeping its last `capacities` entries. Observing
    /// again starts from empty rings. Until then, nothing is recorded and
    /// nothing allocated for it.
    pub fn observe(&mut self, capacities: Capacities) {
        self.records = Some(Records::new(capacities));
        // What the page kept before is not of this observation.
        self.engine.record_causes(false);
        self.engine.record_causes(true);
    }

    /// Stop observing and let the records go.
    pub fn stop_observing(&mut self) {
        self.records = None;
        self.engine.record_causes(false);
    }

    /// What was recorded while observing; `None` when no one observes.
    pub fn records(&self) -> Option<&Records> {
        self.records.as_ref()
    }

    /// Move the causes the frame recorded to their ring, as the host's
    /// nodes, for frame number `frame`, the next sent to the raster. A
    /// record of a node gone by now is not kept.
    pub(crate) fn take_causes(&mut self, frame: u64) {
        if self.records.is_none() {
            return;
        }
        let taken: Vec<_> = self
            .engine
            .take_causes()
            .into_iter()
            .filter_map(|record| {
                let node = self.outward(record.node)?;
                let cause = records::cause(record.cause, |child| self.outward(child))?;
                Some((node, cause))
            })
            .collect();
        if let Some(records) = &mut self.records {
            for (node, cause) in taken {
                records.cause(node, cause, frame);
            }
        }
    }

    /// Start DevTools' pick mode (M7 plan, decision 3): until a pick, the
    /// pointer does not reach the page. A move highlights the node under
    /// it ([`Context::inspect_at`], [`Context::highlight`]), leaving the
    /// page takes the highlight away, and a primary-button press picks the
    /// node under it: the mode ends, the node stays highlighted and
    /// `picked` is called with it. The press and its release never reach
    /// the page; other buttons do nothing. Keys and the wheel still do.
    /// Picking again replaces `picked`; a new document ends the mode.
    pub fn pick(&mut self, picked: impl FnOnce(&mut Context, Node) + 'static) {
        self.pick = Some(Box::new(picked));
    }

    /// End the pick mode without a pick, taking its highlight away.
    pub fn cancel_pick(&mut self) {
        if self.pick.take().is_some() {
            self.engine.highlight(None);
        }
    }

    /// Whether the pick mode is on.
    pub fn picking(&self) -> bool {
        self.pick.is_some()
    }

    /// Take `pointer` for the pick mode: whether it was the mode's, and so
    /// must not reach the page.
    pub(crate) fn pick_input(&mut self, pointer: &PointerInput) -> bool {
        if pointer.kind == PointerKind::Up && std::mem::take(&mut self.picked_press) {
            return true;
        }
        if self.pick.is_none() {
            return false;
        }
        match pointer.kind {
            PointerKind::Move => {
                let under = self.engine.inspect_at(pointer.x, pointer.y);
                self.engine.highlight(under);
            }
            PointerKind::Leave => self.engine.highlight(None),
            PointerKind::Down if pointer.button == PointerButton::Primary => {
                let under = self.engine.inspect_at(pointer.x, pointer.y);
                if let Some((id, node)) = under.and_then(|id| Some((id, self.outward(id)?))) {
                    self.engine.highlight(Some(id));
                    self.picked_press = true;
                    let picked = self.pick.take().expect("picking");
                    picked(self, node);
                }
            }
            PointerKind::Down | PointerKind::Up => {}
        }
        true
    }

    /// Draw the developer tools' highlight over `node`'s boxes from the next
    /// frame on, or none. It is drawn over the page, never added to the
    /// document.
    pub fn highlight(&mut self, node: Option<Node>) -> Result<(), Status> {
        let id = match node {
            Some(node) => {
                let id = self.inward(node);
                if !self.engine.contains(id) {
                    return Err(Status::StaleNode);
                }
                Some(id)
            }
            None => None,
        };
        self.engine.highlight(id);
        Ok(())
    }

    /// Call `callback` when an event of `kind` reaches `node` at its target
    /// or on its way back up (the bubble phase). The callback is dropped,
    /// once, when the subscription ends: by [`Context::off`], when the node
    /// leaves the document, or with the app (p1-contract §5).
    pub fn on(
        &mut self,
        node: Node,
        kind: EventKind,
        callback: impl FnMut(&mut Context, &Event) + 'static,
    ) -> Result<Subscription, Status> {
        self.subscribe(node, kind, false, events::Callback::Own(Box::new(callback)))
    }

    /// Like [`Context::on`], in the capture phase: on the way down from the
    /// root, before the target, and at the target before the bubble
    /// subscriptions there.
    pub fn on_capture(
        &mut self,
        node: Node,
        kind: EventKind,
        callback: impl FnMut(&mut Context, &Event) + 'static,
    ) -> Result<Subscription, Status> {
        self.subscribe(node, kind, true, events::Callback::Own(Box::new(callback)))
    }

    /// Like [`Context::on`], for an app attached to another
    /// ([`App::attach`](crate::App::attach)): `callback` gets this app's
    /// context and then its owner's, so a tool's window can act on the page
    /// it inspects. It is called for input that came through the owner:
    /// the owner's window, or [`App::input_attached`](crate::App::input_attached).
    /// Input given to this app directly, attached or not, has no owner to
    /// pass, and the callback is not called; the other subscriptions are.
    pub fn on_with_owner(
        &mut self,
        node: Node,
        kind: EventKind,
        callback: impl FnMut(&mut Context, &mut Context, &Event) + 'static,
    ) -> Result<Subscription, Status> {
        let callback = events::Callback::WithOwner(Box::new(callback));
        self.subscribe(node, kind, false, callback)
    }

    fn subscribe(
        &mut self,
        node: Node,
        kind: EventKind,
        capture: bool,
        callback: events::Callback,
    ) -> Result<Subscription, Status> {
        let id = self.inward(node);
        if !self.engine.contains(id) {
            return Err(Status::StaleNode);
        }
        Ok(self.listeners.add(Listener {
            node: id,
            kind,
            capture,
            callback: Some(callback),
        }))
    }

    /// End `subscription`; its callback is dropped now or, when it is the
    /// one running, as soon as it returns. `NotFound` if it has ended
    /// already.
    pub fn off(&mut self, subscription: Subscription) -> Result<(), Status> {
        self.listeners
            .remove(subscription)
            .map(drop)
            .ok_or(Status::NotFound)
    }

    /// Inside an event callback: the event goes no further than the node it
    /// is at; the other subscriptions there still run.
    pub fn stop_propagation(&mut self) {
        self.stopped = true;
    }

    /// Inside an event callback: what the event does by default is not
    /// done (M5 plan, decision 7). For a key: Tab no longer moves the focus,
    /// Enter or Space no longer clicks the focused button or link. The
    /// event still goes on to the other subscriptions.
    pub fn prevent_default(&mut self) {
        self.prevented = true;
    }

    /// Close the app's window at the end of this turn (p1-contract §7):
    /// [`App::run`](crate::App::run) returns, and [`App::pump`](crate::App::pump)
    /// says the window is no longer open. From a callback too: a "Quit"
    /// button, or the host's own signal to stop. In an app attached to
    /// another ([`App::attach`](crate::App::attach)) only its own window
    /// closes, and its attachment ends; the owner goes on. A windowless app
    /// has no window, and this does nothing to it.
    pub fn close(&mut self) {
        self.closing = true;
    }

    /// Whether [`Context::close`] was called.
    pub(crate) fn closing(&self) -> bool {
        self.closing
    }

    /// A handle any thread may use to reach this app.
    pub fn handle(&self) -> AppHandle {
        AppHandle {
            inbox: self.entry.clone(),
        }
    }

    /// The answer to resource request `id`, for the provider.
    pub(crate) fn responder(&self, id: u64) -> Responder {
        Responder {
            id,
            inbox: Some(self.entry.clone()),
        }
    }

    /// From now on, a message from another thread also calls `wake`.
    pub(crate) fn wake_with(&self, wake: impl Fn() + Send + Sync + 'static) {
        self.entry.waker.set(wake);
    }

    /// Send `event` through its phases (p1-contract §5): down the path from
    /// the root element in the capture phase, at the target, and back up in
    /// the bubble phase for the kinds that bubble. A panic in a callback
    /// reaches the caller once the subscription is back in place. Whether a
    /// callback prevented what the event does by default. `owner` is the
    /// owner's context when the event came through it (M7.0): only then are
    /// the subscriptions that want it called.
    pub(crate) fn dispatch(
        &mut self,
        event: erk_renderer::Event,
        mut owner: Option<&mut Context>,
    ) -> bool {
        self.prevented = false;
        self.propagate(&event, &mut owner);
        if self.records.is_some()
            && let Some(target) = event.path.first().and_then(|id| self.outward(*id))
            && let Some(records) = &mut self.records
        {
            records.event(EventRecord {
                kind: event.kind,
                target,
                prevented: self.prevented,
                time_ns: None,
            });
        }
        self.prevented
    }

    fn propagate(&mut self, event: &erk_renderer::Event, owner: &mut Option<&mut Context>) {
        let Some(&target) = event.path.first() else {
            return;
        };
        let ancestors = &event.path[1..];
        self.stopped = false;
        for &node in ancestors.iter().rev() {
            if self.call(node, event, true, Phase::Capture, owner) {
                return;
            }
        }
        let capture_stopped = self.call(target, event, true, Phase::Target, owner);
        if self.call(target, event, false, Phase::Target, owner) || capture_stopped {
            return;
        }
        if events::bubbles(event.kind) {
            for &node in ancestors {
                if self.call(node, event, false, Phase::Bubble, owner) {
                    return;
                }
            }
        }
    }

    /// Call the subscriptions at `node`; whether propagation has stopped.
    fn call(
        &mut self,
        node: u64,
        event: &erk_renderer::Event,
        capture: bool,
        phase: Phase,
        owner: &mut Option<&mut Context>,
    ) -> bool {
        let (Some(target), Some(current_target)) = (self.outward(event.target), self.outward(node))
        else {
            return self.stopped;
        };
        let event = Event {
            kind: event.kind,
            phase,
            target,
            current_target,
            x: event.x,
            y: event.y,
            modifiers: event.modifiers,
            key: event.key.clone(),
            command: event.command.clone(),
            source: event.source.and_then(|source| self.outward(source)),
        };
        for id in self.listeners.at(node, event.kind, capture) {
            // Ended by an earlier callback: not called (DOM's removed flag).
            let Some(mut callback) = self.listeners.take(id) else {
                continue;
            };
            let result = catch_unwind(AssertUnwindSafe(|| match &mut callback {
                events::Callback::Own(callback) => callback(self, &event),
                events::Callback::WithOwner(callback) => {
                    if let Some(owner) = owner.as_deref_mut() {
                        callback(self, owner, &event);
                    }
                }
            }));
            self.listeners.put_back(id, callback);
            if let Err(panic) = result {
                resume_unwind(panic);
            }
        }
        self.stopped
    }

    /// Take what other threads sent off the inbox; whether there was any.
    pub(crate) fn collect(&mut self) -> bool {
        self.queued.extend(self.inbox.try_iter());
        !self.queued.is_empty()
    }

    /// Handle what other threads sent: posted work and resource answers.
    pub(crate) fn drain(&mut self) {
        self.collect();
        while let Some(message) = self.queued.pop_front() {
            match message {
                Message::Post(work) => work(self),
                Message::Resource(response) => {
                    if let Some(records) = &mut self.records {
                        let size = response.data.len();
                        records.answered(response.id, ResourceStatus::Loaded { size });
                    }
                    self.engine.complete_resource(&response);
                }
                Message::Missing(id) => {
                    if let Some(records) = &mut self.records {
                        records.answered(id, ResourceStatus::Missing);
                    }
                    self.engine.resource_missing(id);
                }
            }
        }
    }

    /// End the subscriptions to nodes no longer in the document.
    fn forget_gone_nodes(&mut self) {
        let engine = &self.engine;
        self.listeners.retain_nodes(|node| engine.contains(node));
    }

    pub(crate) fn inward(&self, node: Node) -> u64 {
        ids::inward(node, self.key)
    }

    pub(crate) fn outward(&self, id: u64) -> Option<Node> {
        ids::outward(id, self.key)
    }
}
