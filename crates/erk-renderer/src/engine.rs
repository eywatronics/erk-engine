//! The engine (p1-contract §1.1): the document, its resources, the user's
//! input and the preparation of each frame, on the caller's thread. Changes
//! apply at once and questions are answered at once; painting is the
//! raster's (raster.rs), which gets a [`Prepared`] frame and nothing else.
//!
//! The embedding layer (`erk`) keeps an engine on its UI thread. A frame's
//! style, layout and display list run on the frame thread, which has a
//! large stack, while the caller waits: layout recurses once per level of
//! nesting, and the deepest document the parser builds needs more stack
//! than a UI thread has (1 MiB on Windows; the measurement is in the M3
//! plan).
//!
//! The frame thread is one for the whole process, started with the first
//! frame and never stopped. Stylo keeps its bloom filter and style sharing
//! cache in thread-local storage and leaks them on purpose, for worker
//! threads that live as long as the process; a thread per frame left
//! ~13 KB behind each frame (found by AddressSanitizer, M3.5). The page and
//! its resources move to the frame thread for the frame and back: moves of
//! a few pointers.

use std::any::Any;
use std::panic::{AssertUnwindSafe, catch_unwind, resume_unwind};
use std::sync::OnceLock;
use std::sync::mpsc::{Sender, channel};
use std::thread::ThreadId;

use erk_dom::NodeId;

use crate::list::Prepared;
use crate::messages::{
    AccessNode, BoxModel, CaretRect, ClipboardRequest, Cursor, Event, FontCatalog, ForcedState,
    FrameStats, InvalidationRecord, KeyInput, MatchedRule, NodeKind, PointerInput, ResourceRequest,
    ResourceResponse, Stage, Status,
};
use crate::page::Page;
use crate::resources::Resources;

/// The stack a frame is prepared on: the deepest document (512 levels)
/// needs 2 to 4 MiB in a release build and 4 to 8 in a debug one. It is
/// address space, committed only as it is used.
pub(crate) const FRAME_STACK: usize = 16 * 1024 * 1024;

/// Work for the frame thread: the page and its resources, moved there and
/// back.
struct FrameJob {
    page: Page,
    resources: Resources,
    width: u16,
    height: u16,
    scale: f32,
    task: Task,
    reply: Sender<FrameEvent>,
}

/// What the frame thread does with a page.
enum Task {
    /// Prepare its next frame.
    Frame,
    /// Recompute the last frame from nothing, changing nothing
    /// ([`Engine::verify`]).
    Oracle,
    /// Read a node's matched rules from the restyler the thread keeps for
    /// the page (M7.1).
    Rules(u64),
}

/// What the frame thread made of a task.
enum Output {
    List(crate::list::DisplayList, Vec<ResourceRequest>),
    Rules(Result<Option<Vec<MatchedRule>>, Status>),
}

/// The page and resources back, with what the task made.
type FrameOutput = (Page, Resources, Output);

enum FrameEvent {
    /// A stage ended.
    Mark(Stage),
    /// The frame, or the panic that ended it, and the thread it ran on.
    Done(Box<Result<FrameOutput, Box<dyn Any + Send>>>, ThreadId),
}

/// The frame thread, started with the first frame.
fn frame_thread() -> &'static Sender<FrameJob> {
    static THREAD: OnceLock<Sender<FrameJob>> = OnceLock::new();
    THREAD.get_or_init(|| {
        let (to, jobs) = channel::<FrameJob>();
        std::thread::Builder::new()
            .name("erk-frame".to_owned())
            .stack_size(FRAME_STACK)
            .spawn(move || {
                for job in jobs {
                    let FrameJob {
                        mut page,
                        mut resources,
                        width,
                        height,
                        scale,
                        task,
                        reply,
                    } = job;
                    let marks = reply.clone();
                    let done = catch_unwind(AssertUnwindSafe(move || {
                        let output = match task {
                            Task::Oracle => Output::List(
                                page.oracle(width, height, scale, &mut resources),
                                Vec::new(),
                            ),
                            Task::Frame => {
                                let (list, requests) = page.prepare(
                                    width,
                                    height,
                                    scale,
                                    &mut resources,
                                    &mut |stage| {
                                        let _ = marks.send(FrameEvent::Mark(stage));
                                    },
                                );
                                Output::List(list, requests)
                            }
                            Task::Rules(node) => Output::Rules(page.matched_rules(node)),
                        };
                        (page, resources, output)
                    }));
                    let _ = reply.send(FrameEvent::Done(
                        Box::new(done),
                        std::thread::current().id(),
                    ));
                }
            })
            .expect("the frame thread starts");
        to
    })
}

pub struct Engine {
    page: Page,
    resources: Resources,
    /// The viewport in device pixels; no frame is prepared before it is
    /// known.
    size: Option<(u16, u16)>,
    /// Device pixels per CSS pixel.
    scale: f32,
    /// Whether something that shows has changed since the last frame.
    changed: bool,
    /// Whether frames are kept to be checked against the oracle.
    verifying: bool,
    /// The last frame's display list and size, while verifying.
    last: Option<(crate::list::DisplayList, u16, u16)>,
    /// The document as the last frame saw it, and where the journal
    /// missed a change, while verifying.
    seen: Option<erk_invalidation::journal::Snapshot>,
    missed: Option<String>,
    /// How many transactions are open: no frame is prepared until the
    /// outermost closes.
    held: usize,
    /// The thread the last frame was prepared on, for the tests.
    #[cfg(test)]
    frame_thread: Option<ThreadId>,
}

impl Default for Engine {
    fn default() -> Self {
        Self::new()
    }
}

impl Engine {
    /// An engine with an empty document.
    pub fn new() -> Self {
        Self {
            page: Page::parse(""),
            resources: Resources::default(),
            size: None,
            scale: 1.0,
            changed: true,
            verifying: false,
            last: None,
            seen: None,
            missed: None,
            held: 0,
            #[cfg(test)]
            frame_thread: None,
        }
    }

    /// Show `html` instead of the document. The same arena: every id of the
    /// document before goes stale (p1-contract §2), and its resources go.
    pub fn load_html(&mut self, html: &str) {
        self.page.load(html);
        self.resources.new_document();
        self.changed = true;
    }

    /// The viewport is now `width` × `height` device pixels.
    pub fn resize(&mut self, width: u16, height: u16) {
        self.size = Some((width, height));
        self.changed = true;
    }

    /// The screen now has `factor` device pixels per CSS pixel.
    pub fn set_scale(&mut self, factor: f32) {
        self.scale = factor;
        self.changed = true;
    }

    /// The fonts the host can provide (p1-contract §6.2); kept across
    /// documents.
    pub fn set_fonts(&mut self, catalogue: FontCatalog) {
        self.resources.set_fonts(catalogue);
        self.changed = true;
    }

    /// The host's answer to a resource request.
    pub fn complete_resource(&mut self, response: &ResourceResponse) {
        self.resources.complete(response);
        self.changed = true;
    }

    /// The host has no resource for request `id`.
    pub fn resource_missing(&mut self, id: u64) {
        self.resources.missing(id);
        self.changed = true;
    }

    /// Resource `url` changed (p1-contract §6, M7.5): the next frame asks
    /// the host for it again. Whether the document had asked for it.
    pub fn resource_changed(&mut self, url: &str) -> bool {
        let known = self.resources.renew(url);
        self.changed |= known;
        known
    }

    /// Pointer input over the page; what happened that the host may answer.
    pub fn pointer(&mut self, input: &PointerInput) -> Vec<Event> {
        let events = self.restyled_by(|page| page.pointer(input));
        self.changed |= self.page.take_edited();
        events
    }

    /// A key went down or up while the page has the keyboard: its key
    /// event. What the key does by default comes from
    /// [`Engine::key_default`], once the host has seen the event and not
    /// prevented it (M5 plan, decision 7).
    pub fn key(&mut self, input: &KeyInput) -> Option<Event> {
        self.restyled_by(|page| page.key(input))
    }

    /// Move the focus to `node` without a pointer, as a screen reader or
    /// the host does (DOM's `focus()`): a focusable element takes it and
    /// shows it (`:focus-visible`); any other node leaves it where it is.
    /// The blur and focus events it causes. `StaleNode` for a node that
    /// is gone.
    pub fn focus(&mut self, node: u64) -> Result<Vec<Event>, Status> {
        let events = self.restyled_by(|page| page.focus_node(node))?;
        // The caret of a text field that took it (M5.8).
        self.changed |= self.page.take_edited();
        Ok(events)
    }

    /// What `input` does by default: Tab moves the focus, Enter and Space
    /// click the focused link or button. The events that follow from it.
    pub fn key_default(&mut self, input: &KeyInput) -> Vec<Event> {
        let events = self.restyled_by(|page| page.key_default(input));
        // A text field edited or its caret moved (M5.8).
        self.changed |= self.page.take_edited();
        events
    }

    /// What follows `event` once the host dispatched it, `prevented` saying
    /// whether a subscription prevented its default; the host dispatches
    /// the events that follow the same way, each before the next. A click
    /// not prevented does what it does by default: a press in a
    /// `details`' summary opens or closes it, a popover's button opens or
    /// closes its popover, a button with `commandfor` sends a `command`
    /// (M5.9). A popover's `beforetoggle` lets it open, unless prevented,
    /// or close; a dialog's `cancel` lets it close, a `command` its
    /// built-in command run.
    pub fn follow(&mut self, event: &Event, prevented: bool) -> Vec<Event> {
        let events = self.page.follow(event, prevented);
        // A checkbox a prevented click put back (M5.10).
        let edited = self.page.take_edited();
        self.changed |= edited || !events.is_empty();
        events
    }

    /// What the last key's default asked of the clipboard (Control with C,
    /// X or V in a text field), once: the embedding layer writes the text,
    /// or reads the clipboard and gives it to [`Engine::paste`].
    pub fn take_clipboard(&mut self) -> Option<ClipboardRequest> {
        self.page.take_clipboard()
    }

    /// `text` pasted in the focused text field, at its selection: the
    /// events that follow (an `input` event when it changed the value).
    pub fn paste(&mut self, text: &str) -> Vec<Event> {
        let events = self.page.paste(text);
        self.changed |= self.page.take_edited();
        events
    }

    /// What an input method is composing in the focused text field (M5
    /// plan, decision 6): `text`, shown at the caret and underlined but not
    /// yet in its value, with the caret `caret` bytes into it (at its end
    /// for `None`). Empty text ends the composition. The events that
    /// follow: an `input` event when starting over a selection deleted it.
    /// Nothing in a password field, which takes no composition.
    pub fn compose(&mut self, text: &str, caret: Option<usize>) -> Vec<Event> {
        let events = self.page.compose(text, caret);
        self.changed |= self.page.take_edited();
        events
    }

    /// What an input method composed, committed: the composition goes and
    /// `text` is typed in at the caret, then an `input` event, as a paste.
    pub fn commit_composition(&mut self, text: &str) -> Vec<Event> {
        let events = self.page.commit_composition(text);
        self.changed |= self.page.take_edited();
        events
    }

    /// Whether the focus is in a text field an input method may compose in:
    /// one that is not a password. A window lets the input method work
    /// only then.
    pub fn takes_composition(&self) -> bool {
        self.page.takes_composition()
    }

    /// The host's clock is at `now_ns` (p1-contract §7): what depends on
    /// time, the caret's blink and transitions, catches up, and a frame is
    /// due if it looks different.
    pub fn set_time(&mut self, now_ns: u64) {
        self.changed |= self.page.set_time(now_ns);
    }

    /// When the page next looks different with nothing done to it, on the
    /// host's clock: the caret's next blink, or the next frame while a
    /// transition runs. `None` while nothing on the page moves by itself.
    pub fn next_tick(&self) -> Option<u64> {
        self.page.next_tick()
    }

    /// The wheel scrolled by `dx`, `dy` CSS pixels at `x`, `y`.
    pub fn wheel(&mut self, (dx, dy): (f32, f32), (x, y): (f32, f32)) {
        let moved = self.restyled_by(|page| page.wheel((dx, dy), (x, y)));
        self.changed |= moved;
    }

    /// Run `input` on the page; the next frame is painted when what the
    /// user is doing now looks different.
    fn restyled_by<T>(&mut self, input: impl FnOnce(&mut Page) -> T) -> T {
        let before = self.page.interaction();
        let result = input(&mut self.page);
        self.changed |= self.page.shows_change_from(&before);
        result
    }

    /// The topmost node at `x`, `y` (CSS pixels) in the last frame.
    pub fn inspect_at(&self, x: f32, y: f32) -> Option<u64> {
        self.page.hit_test(x, y).map(NodeId::to_bits)
    }

    /// Draw the developer tools' highlight over `node`'s boxes, or nothing.
    pub fn highlight(&mut self, node: Option<u64>) {
        self.page.set_highlight(node);
        self.changed = true;
    }

    /// Force `state` on element `node` from the next frame on, or stop
    /// forcing it.
    pub fn force_state(&mut self, node: u64, state: ForcedState, on: bool) -> Result<(), Status> {
        self.changed |= self.page.force_state(node, state, on)?;
        Ok(())
    }

    /// Record why nodes become dirty from the next frame on (DevTools'
    /// invalidation ring, M7.1), or stop. Nothing is kept while off.
    pub fn record_causes(&mut self, on: bool) {
        self.page.record_causes(on);
    }

    /// The causes recorded since the last call, oldest first.
    pub fn take_causes(&mut self) -> Vec<InvalidationRecord> {
        self.page.take_causes()
    }

    /// The states forced on element `node`.
    pub fn forced_states(&self, node: u64) -> Result<Vec<ForcedState>, Status> {
        self.page.forced_states(node)
    }

    /// Whether `node` is a node of the document.
    pub fn contains(&self, node: u64) -> bool {
        self.page.contains(node)
    }

    /// What went wrong since the last call that the host may want to log:
    /// responses refused because they were not what was asked for.
    pub fn take_warnings(&mut self) -> Vec<String> {
        self.resources.take_warnings()
    }

    /// The document node.
    pub fn root(&self) -> u64 {
        self.page.root().to_bits()
    }

    /// The first element inside `scope` (the document for `None`) matching
    /// the CSS selector list `selector`.
    pub fn query(&self, scope: Option<u64>, selector: &str) -> Result<Option<u64>, Status> {
        self.page
            .query(scope, selector)
            .map(|node| node.map(NodeId::to_bits))
    }

    /// Every element inside `scope` (the document for `None`) matching the
    /// CSS selector list `selector`, in document order.
    pub fn query_all(&self, scope: Option<u64>, selector: &str) -> Result<Vec<u64>, Status> {
        Ok(self
            .page
            .query_all(scope, selector)?
            .into_iter()
            .map(NodeId::to_bits)
            .collect())
    }

    /// Set `node`'s text as `textContent` does.
    pub fn set_text(&mut self, node: u64, text: &str) -> Result<(), Status> {
        let result = self.page.set_text(node, text);
        self.changed |= result.is_ok();
        result
    }

    /// A new element named `tag`, not in the document yet; HTML lowercases
    /// the name. `InvalidArgument` for a name that is not one.
    pub fn create_element(&mut self, tag: &str) -> Result<u64, Status> {
        Ok(self.page.create_element(tag)?.to_bits())
    }

    /// A new text node, not in the document yet.
    pub fn create_text(&mut self, text: &str) -> u64 {
        self.page.create_text(text).to_bits()
    }

    /// Insert `child` into `parent`, before `before` or last, moving it from
    /// wherever it was (DOM's `insertBefore`). `InvalidArgument` where DOM
    /// refuses it: a node into itself, the document node, text into the
    /// document, `before` not a child of `parent`.
    pub fn insert(&mut self, parent: u64, child: u64, before: Option<u64>) -> Result<(), Status> {
        self.page.insert(parent, child, before)?;
        self.changed = true;
        Ok(())
    }

    /// Remove `node` and everything in it; their ids go stale.
    pub fn remove(&mut self, node: u64) -> Result<(), Status> {
        self.page.remove(node)?;
        self.changed = true;
        Ok(())
    }

    /// Set attribute `name` of element `node` to `value`.
    pub fn set_attr(&mut self, node: u64, name: &str, value: &str) -> Result<(), Status> {
        self.page.set_attr(node, name, value)?;
        self.changed = true;
        Ok(())
    }

    /// Show dialog `node` as DOM's `show()` does (M5.9): it gets `open`,
    /// and the focus goes into it. Nothing for one already shown so;
    /// `InvalidArgument` for an element that is not a dialog, or a modal
    /// one. No event: the host knows what it did.
    pub fn show_dialog(&mut self, node: u64) -> Result<(), Status> {
        self.page.show_dialog(node, false)?;
        self.changed = true;
        Ok(())
    }

    /// Show dialog `node` as DOM's `showModal()` does (M5.9): it gets
    /// `open` and joins the top layer, with a backdrop behind it, the page
    /// behind it inert, and the focus inside it. Nothing for a modal one;
    /// `InvalidArgument` for an element that is not a dialog, one shown
    /// otherwise, an open popover, or one outside the document. No event.
    pub fn show_modal_dialog(&mut self, node: u64) -> Result<(), Status> {
        self.page.show_dialog(node, true)?;
        self.changed = true;
        Ok(())
    }

    /// Close dialog `node` as DOM's `close()` does, its return value
    /// becoming `value` if given (M5.9); the focus goes back where it
    /// was. Nothing for a closed one; `InvalidArgument` for an element
    /// that is not a dialog. No event.
    pub fn close_dialog(&mut self, node: u64, value: Option<&str>) -> Result<(), Status> {
        self.page.close_dialog(node, value)?;
        self.changed = true;
        Ok(())
    }

    /// Dialog `node`'s return value: what it was last closed with, empty
    /// until then (M5.9).
    pub fn dialog_return_value(&self, node: u64) -> Result<String, Status> {
        self.page.dialog_return_value(node)
    }

    /// Show popover `node` as DOM's `showPopover()` does, with no event
    /// (M5.9): an `auto` one closes the `auto` popovers that are not its
    /// ancestors. Nothing for an open one; `InvalidArgument` for an element
    /// without `popover`, or one that cannot open.
    pub fn show_popover(&mut self, node: u64) -> Result<(), Status> {
        self.page.show_popover(node)?;
        self.changed = true;
        Ok(())
    }

    /// Hide popover `node` as DOM's `hidePopover()` does, with no event
    /// (M5.9). Nothing for a closed one; `InvalidArgument` for an element
    /// without `popover`.
    pub fn hide_popover(&mut self, node: u64) -> Result<(), Status> {
        self.page.hide_popover(node)?;
        self.changed = true;
        Ok(())
    }

    /// Remove attribute `name` of element `node`; whether it had one.
    pub fn remove_attr(&mut self, node: u64, name: &str) -> Result<bool, Status> {
        let removed = self.page.remove_attr(node, name)?;
        self.changed |= removed;
        Ok(removed)
    }

    /// Attribute `name` of element `node`, if it has one.
    pub fn attr(&self, node: u64, name: &str) -> Result<Option<String>, Status> {
        self.page.attr(node, name)
    }

    /// Element `node`'s value as DOM's `value` reads it: what was set, or
    /// else what the markup says (an `input`'s `value` attribute, a
    /// `textarea`'s text, a `select`'s selected option). `None` for an
    /// element that has no value.
    pub fn value(&self, node: u64) -> Result<Option<String>, Status> {
        self.page.value(node)
    }

    /// Set element `node`'s value as DOM's `value` does: a `select`
    /// selects its first option with that value. It is not an `input`
    /// event: those come from the user. `InvalidArgument` for an element
    /// that has no value.
    pub fn set_value(&mut self, node: u64, value: &str) -> Result<(), Status> {
        self.page.set_value(node, value)?;
        self.changed = true;
        Ok(())
    }

    /// Whether element `node`, a checkbox or radio button, is checked, or
    /// an `option` selected (DOM's `selected`); `None` for any other
    /// element.
    pub fn checked(&self, node: u64) -> Result<Option<bool>, Status> {
        self.page.checked(node)
    }

    /// Check or uncheck element `node`, a checkbox or radio button, or
    /// select or unselect an `option`; a radio button checked unchecks the
    /// others of its group, an option selected in a single-choice list the
    /// other options. `InvalidArgument` for any other element.
    pub fn set_checked(&mut self, node: u64, checked: bool) -> Result<(), Status> {
        self.page.set_checked(node, checked)?;
        self.changed = true;
        Ok(())
    }

    /// Set property `name` of element `node`'s inline style to `value`
    /// (CSSOM's `style.setProperty`); an empty value removes it.
    pub fn set_style_property(&mut self, node: u64, name: &str, value: &str) -> Result<(), Status> {
        self.page.set_style_property(node, name, value)?;
        self.changed = true;
        Ok(())
    }

    /// Remove property `name` from element `node`'s inline style.
    pub fn remove_style_property(&mut self, node: u64, name: &str) -> Result<(), Status> {
        self.page.remove_style_property(node, name)?;
        self.changed = true;
        Ok(())
    }

    /// Property `name` of element `node`'s inline style, if it is set.
    pub fn style_property(&self, node: u64, name: &str) -> Result<Option<String>, Status> {
        self.page.style_property(node, name)
    }

    /// The longhands property `name` sets (M7.3): a shorthand's, or the
    /// property itself; `InvalidArgument` for a name Erk does not know.
    pub fn longhands(name: &str) -> Result<Vec<String>, Status> {
        erk_style::longhands(name).map_err(|_| Status::InvalidArgument)
    }

    /// `node`'s text as `textContent` reads it.
    pub fn text(&self, node: u64) -> Result<String, Status> {
        self.page.text(node)
    }

    /// `node`'s parent; the document node has none.
    pub fn parent(&self, node: u64) -> Result<Option<u64>, Status> {
        Ok(self.page.parent(node)?.map(NodeId::to_bits))
    }

    /// `node`'s child at `index`, in document order.
    pub fn child_at(&self, node: u64, index: usize) -> Result<Option<u64>, Status> {
        Ok(self.page.child_at(node, index)?.map(NodeId::to_bits))
    }

    /// `node`'s children, in document order: one walk, where `child_at`
    /// counts from the first child each time.
    pub fn children(&self, node: u64) -> Result<Vec<u64>, Status> {
        let children = self.page.children(node)?;
        Ok(children.into_iter().map(NodeId::to_bits).collect())
    }

    /// How many children `node` has.
    pub fn child_count(&self, node: u64) -> Result<usize, Status> {
        self.page.child_count(node)
    }

    /// What `node` is.
    pub fn kind(&self, node: u64) -> Result<NodeKind, Status> {
        self.page.kind(node)
    }

    /// An element's tag name; `None` for other nodes.
    pub fn tag(&self, node: u64) -> Result<Option<String>, Status> {
        self.page.tag(node)
    }

    /// An element's attributes, in order; none for other nodes.
    pub fn attributes(&self, node: u64) -> Result<Vec<(String, String)>, Status> {
        self.page.attributes(node)
    }

    /// `node`'s box in the last frame, if it has one.
    pub fn node_box(&self, node: u64) -> Result<Option<BoxModel>, Status> {
        self.page.node_box(node)
    }

    /// The accessibility tree of the last frame (M5.11): the document
    /// node first, each node before what it holds, with its role, name,
    /// value, states and box. Only the document node before the first
    /// frame.
    pub fn access_tree(&self) -> Vec<AccessNode> {
        self.page.access_tree()
    }

    /// `node`'s computed style in the last frame, as `name: value;` lines;
    /// `None` for a node without a style.
    pub fn computed_style(&self, node: u64) -> Result<Option<String>, Status> {
        self.page.computed_style(node)
    }

    /// The rules of `node`'s cascade in the last frame, the strongest
    /// first (M7.1); `None` for a node the frame did not style. The
    /// cascade is kept on the frame thread, where the page goes to read
    /// it, so this takes the engine as a frame does.
    pub fn matched_rules(&mut self, node: u64) -> Result<Option<Vec<MatchedRule>>, Status> {
        let (width, height) = self.size.unwrap_or((0, 0));
        match self.on_frame_thread(width, height, Task::Rules(node), &mut |_| {}) {
            Output::Rules(rules) => rules,
            Output::List(..) => unreachable!("a query makes no list"),
        }
    }

    /// What the pointer should look like over the last frame.
    pub fn cursor(&self) -> Cursor {
        self.page.cursor()
    }

    /// Where the focused text field's caret is on the viewport, as of the
    /// last frame prepared; `None` without one. An input method's
    /// candidate window goes there (M5 plan, decision 6).
    pub fn caret_rect(&self) -> Option<CaretRect> {
        self.page.caret_rect()
    }

    /// Between frames, while the raster paints (M5.13): wake a few of the
    /// sleeping paragraphs near the viewport, so that a scroll into them
    /// does not shape them in its frame, and put those far from it to
    /// sleep. Returns how many woke; nothing to do before a frame.
    pub fn warm(&mut self) -> usize {
        self.page.warm(&self.resources)
    }

    /// Whether a frame should be prepared: something that shows has changed
    /// and the viewport is known.
    pub fn needs_frame(&self) -> bool {
        self.changed && self.size.is_some()
    }

    /// The next frame for the raster, if one is needed, and requests for the
    /// resources the document names that were not asked for yet. Style,
    /// layout and the display list run on a helper thread with
    /// [`FRAME_STACK`]; this waits for it.
    pub fn prepare(&mut self) -> (Option<Prepared>, Vec<ResourceRequest>) {
        self.prepare_marked(&mut |_| {})
    }

    /// [`Engine::prepare`], calling `mark` on this thread as each stage
    /// ends: the embedding layer times the stages, the core reads no clock
    /// (p1-contract §8.1).
    pub fn prepare_marked(
        &mut self,
        mark: &mut dyn FnMut(Stage),
    ) -> (Option<Prepared>, Vec<ResourceRequest>) {
        let Some((width, height)) = self.size.filter(|_| self.changed && self.held == 0) else {
            return (None, Vec::new());
        };
        let actual = self
            .seen
            .as_ref()
            .filter(|_| self.verifying)
            .map(|seen| self.page.difference(seen));
        let Output::List(list, mut requests) =
            self.on_frame_thread(width, height, Task::Frame, mark)
        else {
            unreachable!("a frame makes a list")
        };
        // What the host said changed is asked for again (M7.5).
        requests.extend(self.resources.renewed());
        if self.verifying {
            self.last = Some((list.clone(), width, height));
            let found = self.page.changes();
            if let Some(actual) = actual
                && !found.everything
                && *found != actual
                && self.missed.is_none()
            {
                self.missed = Some(format!(
                    "the journal found {found:?} but the document changed {actual:?}"
                ));
            }
            self.seen = Some(self.page.snapshot());
        }
        let updates = self.resources.table_updates(&list);
        self.changed = false;
        let prepared = Prepared {
            updates,
            list,
            width,
            height,
            scale: crate::device_scale(self.scale),
            pending: self.resources.pending(),
        };
        (Some(prepared), requests)
    }

    /// What the last frame did, counted.
    pub fn stats(&self) -> FrameStats {
        self.page.stats()
    }

    /// Keep each frame's display list to check it against the oracle with
    /// [`Engine::verify`]: for tests and fuzzing, since keeping a copy costs.
    pub fn set_verifying(&mut self, verifying: bool) {
        self.verifying = verifying;
        if !verifying {
            self.last = None;
            self.seen = None;
            self.missed = None;
        }
    }

    /// Open a transaction: until the outermost one is committed, no frame
    /// is prepared, so none shows the document halfway through the
    /// changes (M5.1; a host that awaits between changes needs it).
    pub fn begin(&mut self) {
        self.held += 1;
    }

    /// Close the innermost transaction; `InvalidArgument` if none is open.
    pub fn commit(&mut self) -> Result<(), Status> {
        self.held = self.held.checked_sub(1).ok_or(Status::InvalidArgument)?;
        Ok(())
    }

    /// Check the last frame against the oracle: the same document
    /// recomputed from nothing must give the same display list (M5 plan,
    /// decision 9). An error says where they part. Nothing to check before
    /// the first frame; the document must not have changed since the last.
    pub fn verify(&mut self) -> Result<(), String> {
        if !self.verifying {
            return Err("not verifying: call set_verifying(true) first".to_owned());
        }
        if let Some(missed) = self.missed.take() {
            return Err(missed);
        }
        if self.last.is_none() {
            return Ok(());
        }
        if self.changed {
            return Err("the document changed since the last frame".to_owned());
        }
        let Some((last, width, height)) = self.last.take() else {
            return Ok(());
        };
        let Output::List(oracle, _) =
            self.on_frame_thread(width, height, Task::Oracle, &mut |_| {})
        else {
            unreachable!("the oracle makes a list")
        };
        let result = compare(&last, &oracle);
        self.last = Some((last, width, height));
        result
    }

    /// Do `task` for the page on the frame thread, with its stack and the
    /// styling it keeps there.
    fn on_frame_thread(
        &mut self,
        width: u16,
        height: u16,
        task: Task,
        mark: &mut dyn FnMut(Stage),
    ) -> Output {
        let (reply, events) = channel();
        let job = FrameJob {
            page: std::mem::replace(&mut self.page, Page::empty()),
            resources: std::mem::take(&mut self.resources),
            width,
            height,
            scale: self.scale,
            task,
            reply,
        };
        frame_thread()
            .send(job)
            .unwrap_or_else(|_| panic!("the frame thread stopped"));
        loop {
            match events.recv() {
                Ok(FrameEvent::Mark(stage)) => mark(stage),
                Ok(FrameEvent::Done(done, _thread)) => match *done {
                    Ok((page, resources, output)) => {
                        self.page = page;
                        self.resources = resources;
                        #[cfg(test)]
                        {
                            self.frame_thread = Some(_thread);
                        }
                        return output;
                    }
                    // The page went with the panic; the empty one stays.
                    Err(panic) => resume_unwind(panic),
                },
                Err(_) => panic!("the frame thread stopped"),
            }
        }
    }
}

/// Where the frame's display list and the oracle's part, if they do.
fn compare(
    frame: &crate::list::DisplayList,
    oracle: &crate::list::DisplayList,
) -> Result<(), String> {
    if frame == oracle {
        return Ok(());
    }
    if frame.canvas != oracle.canvas {
        return Err(format!(
            "the canvas is {:?} in the frame and {:?} in the oracle",
            frame.canvas, oracle.canvas
        ));
    }
    let at = frame
        .items
        .iter()
        .zip(&oracle.items)
        .position(|(a, b)| a != b)
        .unwrap_or(frame.items.len().min(oracle.items.len()));
    Err(format!(
        "the frame ({} items) and the oracle ({} items) part at item {at}:\n  frame:  {:?}\n  oracle: {:?}",
        frame.items.len(),
        oracle.items.len(),
        frame.items.get(at),
        oracle.items.get(at),
    ))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::messages::{EventKind, Modifiers, PointerButton, PointerKind};

    /// The stack Windows gives a program's main thread, where a host's UI
    /// thread usually is.
    const MAIN_THREAD_STACK: usize = 1024 * 1024;

    #[test]
    fn a_frame_agrees_with_the_oracle_and_a_change_is_painted_before_it_is_checked() {
        let mut engine = Engine::new();
        engine.load_html("<p id=p>bir</p><p>iki</p>");
        engine.resize(120, 60);
        engine.set_verifying(true);
        assert_eq!(engine.verify(), Ok(()), "nothing to check yet");
        assert!(engine.prepare().0.is_some());
        assert_eq!(engine.verify(), Ok(()));
        let p = engine.query(None, "#p").unwrap().unwrap();
        engine.set_text(p, "üç").unwrap();
        assert!(engine.verify().is_err(), "the change is not painted yet");
        assert!(engine.prepare().0.is_some());
        assert_eq!(engine.verify(), Ok(()));
        engine.set_verifying(false);
        assert!(engine.verify().is_err());
    }

    #[test]
    fn every_kind_of_change_reaches_the_journal_one_frame_at_a_time() {
        let mut engine = Engine::new();
        engine.load_html(
            "<ul id=list><li id=a title=x>bir</li><li id=b>iki</li></ul><p id=p>metin</p>",
        );
        engine.resize(200, 100);
        engine.set_verifying(true);
        assert!(engine.prepare().0.is_some());
        let find = |engine: &Engine, selector| engine.query(None, selector).unwrap().unwrap();
        let (list, a, b, p) = (
            find(&engine, "#list"),
            find(&engine, "#a"),
            find(&engine, "#b"),
            find(&engine, "#p"),
        );
        let text = engine.child_at(p, 0).unwrap().unwrap();
        // Each change in a frame of its own: the journal must find it, and
        // what it finds must be what the document did (`verify`).
        let frame = |engine: &mut Engine, change: &dyn Fn(&mut Engine)| {
            change(engine);
            assert!(engine.prepare().0.is_some());
            assert_eq!(engine.verify(), Ok(()));
            engine.stats().changes
        };
        assert_eq!(
            frame(&mut engine, &|e| e.set_attr(a, "title", "y").unwrap()),
            1
        );
        assert_eq!(
            frame(&mut engine, &|e| assert!(
                e.remove_attr(a, "title").unwrap()
            )),
            1
        );
        assert_eq!(
            frame(&mut engine, &|e| e.set_text(text, "yazı").unwrap()),
            1
        );
        assert_eq!(frame(&mut engine, &|e| e.set_text(b, "üç").unwrap()), 1);
        // A move: the list loses it, the paragraph gains it.
        assert_eq!(frame(&mut engine, &|e| e.insert(p, a, None).unwrap()), 2);
        assert_eq!(frame(&mut engine, &|e| e.remove(a).unwrap()), 1);
        assert_eq!(
            frame(&mut engine, &|e| {
                let made = e.create_element("li").unwrap();
                e.insert(list, made, None).unwrap();
            }),
            1
        );
        // Made and removed in one frame, and set back: nothing.
        assert_eq!(
            frame(&mut engine, &|e| {
                let made = e.create_element("li").unwrap();
                e.insert(list, made, None).unwrap();
                e.remove(made).unwrap();
                e.set_attr(b, "class", "on").unwrap();
                e.remove_attr(b, "class").unwrap();
            }),
            0
        );
    }

    #[test]
    fn a_node_that_joins_the_document_is_new_however_long_it_waited_outside() {
        // Found by the mutation fuzz: a node made in one frame, attached in
        // the next and changed after that was taken for an old node whose
        // attributes changed; to the document it is all new.
        let mut engine = Engine::new();
        engine.load_html("<ul id=list></ul>");
        engine.resize(100, 50);
        engine.set_verifying(true);
        let list = engine.query(None, "#list").unwrap().unwrap();
        let item = engine.create_element("li").unwrap();
        let inner = engine.create_element("b").unwrap();
        engine.insert(item, inner, None).unwrap();
        assert!(engine.prepare().0.is_some());
        assert_eq!(engine.verify(), Ok(()));
        engine.insert(list, item, None).unwrap();
        engine.set_attr(item, "id", "yeni").unwrap();
        engine.set_attr(inner, "title", "iç").unwrap();
        assert!(engine.prepare().0.is_some());
        assert_eq!(engine.verify(), Ok(()));
        assert_eq!(
            engine.stats().changes,
            1,
            "the list's children, nothing else"
        );
    }

    #[test]
    fn no_frame_shows_a_transaction_halfway() {
        let mut engine = Engine::new();
        engine.load_html("<p id=p>bir</p>");
        engine.resize(100, 50);
        assert!(engine.prepare().0.is_some());
        let p = engine.query(None, "#p").unwrap().unwrap();
        engine.begin();
        engine.begin();
        engine.set_text(p, "iki").unwrap();
        assert!(engine.prepare().0.is_none(), "inside a transaction");
        engine.commit().unwrap();
        assert!(engine.prepare().0.is_none(), "the outer one is still open");
        engine.set_text(p, "üç").unwrap();
        engine.commit().unwrap();
        assert!(engine.prepare().0.is_some(), "all of it at once");
        // Both changes (each records the element and the text node it
        // makes), coalesced into one.
        assert_eq!(engine.stats().recorded, 4);
        assert_eq!(engine.stats().changes, 1);
        assert_eq!(engine.commit(), Err(Status::InvalidArgument));
    }

    #[test]
    fn the_oracle_says_where_a_frame_parts_from_it() {
        use crate::list::{DisplayItem, DisplayList};
        let rect = |x: f32| DisplayItem::Rect {
            x,
            y: 0.0,
            width: 10.0,
            height: 10.0,
            color: [0, 0, 0, 255],
        };
        let frame = DisplayList {
            canvas: [255; 4],
            items: vec![rect(0.0), rect(10.0)],
        };
        assert_eq!(compare(&frame, &frame.clone()), Ok(()));
        let moved = DisplayList {
            canvas: [255; 4],
            items: vec![rect(0.0), rect(11.0)],
        };
        let parted = compare(&frame, &moved).unwrap_err();
        assert!(parted.contains("item 1"), "{parted}");
        let shorter = DisplayList {
            canvas: [255; 4],
            items: vec![rect(0.0)],
        };
        let parted = compare(&frame, &shorter).unwrap_err();
        assert!(
            parted.contains("2 items") && parted.contains("1 items"),
            "{parted}"
        );
        let other_canvas = DisplayList {
            canvas: [0; 4],
            items: frame.items.clone(),
        };
        assert!(
            compare(&frame, &other_canvas)
                .unwrap_err()
                .contains("canvas")
        );
    }

    #[test]
    fn a_frame_counts_what_it_styled_laid_out_shaped_and_painted() {
        let mut engine = Engine::new();
        engine.load_html("<body><div><p>bir</p><p>iki</p></div><span>üç</span>");
        engine.resize(200, 100);
        assert_eq!(engine.stats(), FrameStats::default(), "no frame yet");
        let (prepared, _) = engine.prepare();
        let items = prepared.unwrap().list.items.len();
        // Styled: html, head, body, div, two p and the span. Boxes: the
        // document's (the initial containing block), html, body, div, the
        // two p, and the anonymous paragraph of the span's line. Shaped:
        // the two p and that anonymous paragraph.
        assert_eq!(
            engine.stats(),
            FrameStats {
                styled: 7,
                laid_out: 7,
                shaped: 3,
                items,
                // The first list: every item made from the document.
                listed: items,
                // A new document: all of it is new, nothing to coalesce.
                recorded: 0,
                changes: 0,
            }
        );
    }

    #[test]
    fn a_style_property_restyles_its_element_and_nothing_else() {
        let mut engine = Engine::new();
        let items: String = (0..100).map(|i| format!("<p id=p{i}>{i}</p>")).collect();
        engine.load_html(&format!(
            "<style>p {{ margin: 0 }}</style><div>{items}</div>"
        ));
        engine.resize(200, 100);
        engine.set_verifying(true);
        assert!(engine.prepare().0.is_some());
        // html, head, body, the div and the paragraphs.
        assert_eq!(engine.stats().styled, 104);
        let p = engine.query(None, "#p40").unwrap().unwrap();
        engine.set_style_property(p, "color", "red").unwrap();
        assert_eq!(
            engine.style_property(p, "color").unwrap().as_deref(),
            Some("red")
        );
        assert!(engine.prepare().0.is_some());
        assert_eq!(engine.verify(), Ok(()));
        assert_eq!(engine.stats().styled, 1);
        assert_eq!(
            engine.set_style_property(p, "color", "1px"),
            Err(Status::InvalidArgument)
        );
        engine.remove_style_property(p, "color").unwrap();
        assert!(engine.prepare().0.is_some());
        assert_eq!(engine.verify(), Ok(()));
        assert_eq!(engine.stats().styled, 1);
    }

    /// An engine showing `html`, verifying, with its first frame made.
    fn verifying(html: &str) -> Engine {
        let mut engine = Engine::new();
        engine.load_html(html);
        engine.resize(300, 200);
        engine.set_verifying(true);
        assert!(engine.prepare().0.is_some());
        engine
    }

    /// Make a frame, check it against the oracle, and say whether it laid
    /// anything out.
    fn laid_out(engine: &mut Engine) -> bool {
        assert!(engine.prepare().0.is_some());
        assert_eq!(engine.verify(), Ok(()));
        let stats = engine.stats();
        // Nothing laid out, nothing shaped.
        assert!(stats.laid_out > 0 || stats.shaped == 0, "{stats:?}");
        stats.laid_out > 0
    }

    /// Found by fuzzing: an element a host moved into an `img` kept the box
    /// it had before, painted where it was, while the oracle gave it none.
    #[test]
    fn what_a_host_moves_into_an_img_has_no_box() {
        for frame_between in [false, true] {
            let mut engine = verifying("<ul id=a><li>bir</ul><p id=p>iki</p>");
            let (body, a, p) = (
                engine.query(None, "body").unwrap().unwrap(),
                engine.query(None, "#a").unwrap().unwrap(),
                engine.query(None, "#p").unwrap().unwrap(),
            );
            let img = engine.create_element("img").unwrap();
            engine.insert(body, img, Some(a)).unwrap();
            if frame_between {
                assert!(laid_out(&mut engine));
            }
            engine.insert(img, a, None).unwrap();
            assert!(laid_out(&mut engine), "{frame_between}");
            assert_eq!(engine.node_box(a), Ok(None), "{frame_between}");
            // The paragraph after it is where it is under an empty `img`.
            let fresh = verifying("<img><p id=p>iki</p>");
            let expected = fresh.node_box(fresh.query(None, "#p").unwrap().unwrap());
            assert_eq!(engine.node_box(p), expected, "{frame_between}");
        }
    }

    /// Found by fuzzing: an element moved out of a `display: none` subtree
    /// was never styled, so the frame left it out; the oracle showed it.
    #[test]
    fn what_moves_out_of_display_none_is_styled_and_shown() {
        for hidden in [
            "<div style='display: none'>",
            "<div hidden>",
            "<div popover>",
        ] {
            let mut engine = verifying(&format!(
                "<style>.k {{ color: rgb(0, 0, 255) }}</style>\
                 <p id=x>a</p>{hidden}<div id=y><p>c <b class=k>d</b></p></div></div>"
            ));
            let (x, y) = (query_id(&engine, "x"), query_id(&engine, "y"));
            assert_eq!(engine.node_box(y), Ok(None), "{hidden}");
            engine.insert(x, y, None).unwrap();
            assert!(laid_out(&mut engine), "{hidden}");
            assert!(engine.node_box(y).unwrap().is_some(), "{hidden}");
            let b = engine.query(Some(y), "b").unwrap().unwrap();
            let style = engine.computed_style(b).unwrap().unwrap_or_default();
            assert!(
                style.contains("color: rgb(0, 0, 255);"),
                "{hidden}: {style}"
            );
        }
    }

    #[test]
    fn a_paragraph_far_from_the_viewport_sleeps_and_wakes_as_it_was() {
        // More paragraphs than wait awake for the list (`text::WAITING`):
        // those laid out after them sleep at once. Each has a bold run and
        // a background, which a sleeping paragraph keeps and a waking one
        // paints again.
        let items: String = (0..600)
            .map(|i| {
                format!("<p>satır {i} <b>kalın</b> <span style='background: #ff0'>arka</span></p>")
            })
            .collect();
        let mut engine = verifying(&format!("<div id=d>{items}</div>"));
        let awake = |engine: &Engine| engine.page.shape_cache().awake_count();
        assert_eq!(engine.page.shape_cache().len(), 600);
        // The viewport is 200 px high, its band two cells of it: a dozen
        // paragraphs or so, not 600.
        let first = awake(&engine);
        assert!((1..40).contains(&first), "{first}");
        // Down to the bottom, a little less than a band at a time, so that
        // every paragraph is in some band: every frame is the oracle's,
        // every list wakes what its band meets and puts the rest to sleep.
        let mut woken = 0;
        for _ in 0..100 {
            engine.wheel((0.0, 390.0), (10.0, 10.0));
            if engine.prepare().0.is_none() {
                break;
            }
            assert_eq!(engine.verify(), Ok(()));
            assert_eq!(engine.stats().laid_out, 0, "only scrolled");
            woken += engine.stats().shaped;
            let now = awake(&engine);
            assert!((1..40).contains(&now), "{now}");
        }
        assert!(woken > 550, "{woken}");
        // At the bottom, another width: every paragraph is broken again,
        // those in the band from the lines they have, the others shaped
        // again. The band's stay awake for the next list, not put to sleep
        // and woken again.
        let in_band = awake(&engine);
        let d = engine.query(None, "#d").unwrap().unwrap();
        engine.set_style_property(d, "width", "200px").unwrap();
        assert!(laid_out(&mut engine));
        assert_eq!(engine.stats().shaped, 600 - in_band);
        let now = awake(&engine);
        assert!((1..40).contains(&now), "{now}");
    }

    #[test]
    fn a_scroll_finds_the_text_near_the_band_awake() {
        // Every third item's text is an anonymous paragraph: a run of text
        // in a block beside a block.
        let items: String = (0..600)
            .map(|i| {
                if i % 3 == 0 {
                    format!("<div>anonim {i}<p>iç</p></div>")
                } else {
                    format!("<p>satır {i} <b>kalın</b></p>")
                }
            })
            .collect();
        let mut engine = verifying(&format!("<div>{items}</div>"));
        let awake = |engine: &Engine| engine.page.shape_cache().awake_count();
        // Before a frame there is nothing to warm.
        assert_eq!(Engine::new().warm(), 0);
        // Between frames, the viewport below the band wakes.
        let first = awake(&engine);
        assert!(engine.warm() > 0);
        assert!(awake(&engine) > first);
        // Down most of the page and back up a little, less than a viewport
        // (200 px) a frame, warming between frames: no frame shapes what
        // its band brings in, and the awake text stays near the band (the
        // band and three viewports on either side: some forty paragraphs).
        for step in 0..60 {
            let dy = if step % 10 == 9 { -190.0 } else { 150.0 };
            engine.wheel((0.0, dy), (10.0, 10.0));
            assert!(engine.prepare().0.is_some());
            assert_eq!(engine.verify(), Ok(()));
            assert_eq!(engine.stats().shaped, 0, "step {step}");
            engine.warm();
            let now = awake(&engine);
            assert!(now < 60, "step {step}: {now}");
        }
    }

    #[test]
    fn a_paragraph_is_shaped_again_only_when_its_content_changes() {
        let items: String = (0..50)
            .map(|i| format!("<p id=p{i}>satır {i} <b>kalın</b></p>"))
            .collect();
        // A viewport the page fits in, its band twice that: no paragraph
        // sleeps (a sleeping one is shaped again at another width, see
        // `a_paragraph_far_from_the_viewport_sleeps_and_wakes_as_it_was`).
        let mut engine = Engine::new();
        engine.load_html(&format!("<div id=d>{items}</div>"));
        engine.resize(300, 4000);
        engine.set_verifying(true);
        assert!(engine.prepare().0.is_some());
        // Every paragraph, the first time.
        assert_eq!(engine.stats().shaped, 50);
        let (d, p) = (
            engine.query(None, "#d").unwrap().unwrap(),
            engine.query(None, "#p7").unwrap().unwrap(),
        );
        // Another width: the lines are broken again, the text is not
        // shaped again.
        engine.set_style_property(d, "width", "60px").unwrap();
        assert!(laid_out(&mut engine));
        assert_eq!(engine.stats().shaped, 0);
        // One paragraph's text: that paragraph.
        engine.set_text(p, "yeni").unwrap();
        assert!(laid_out(&mut engine));
        assert_eq!(engine.stats().shaped, 1);
        // A font size: the paragraph that has it.
        engine.set_style_property(p, "font-size", "30px").unwrap();
        assert!(laid_out(&mut engine));
        assert_eq!(engine.stats().shaped, 1);
        // An atomic inline's width goes into the shaping too.
        let atom = engine.create_element("span").unwrap();
        engine
            .set_attr(atom, "style", "display: inline-block; width: 10px")
            .unwrap();
        engine.insert(p, atom, None).unwrap();
        assert!(laid_out(&mut engine));
        engine.set_style_property(atom, "width", "40px").unwrap();
        assert!(laid_out(&mut engine));
        assert_eq!(engine.stats().shaped, 1);
    }

    #[test]
    fn an_atomic_inline_grown_taller_makes_its_line_taller() {
        let mut engine = verifying(
            "<p>a <span id=s style='display: inline-block; width: 10px; height: 10px'></span> b</p>",
        );
        let atom = engine.query(None, "#s").unwrap().unwrap();
        // The same text and widths, broken at the same width: only the line
        // box's height changes, which the oracle sees.
        engine.set_style_property(atom, "height", "40px").unwrap();
        assert!(laid_out(&mut engine));
        assert_eq!(engine.stats().shaped, 0);
    }

    /// How many boxes the last frame laid out, checked against the oracle.
    fn boxes_laid_out(engine: &mut Engine) -> usize {
        assert!(engine.prepare().0.is_some());
        assert_eq!(engine.verify(), Ok(()));
        engine.stats().laid_out
    }

    #[test]
    fn only_the_boxes_a_change_reaches_are_laid_out_again() {
        let items: String = (0..100)
            .map(|i| format!("<p id=p{i}>satır {i}</p>"))
            .collect();
        let mut engine = verifying(&format!("<div id=d>{items}</div>"));
        let find = |engine: &Engine, selector| engine.query(None, selector).unwrap().unwrap();
        let (d, p) = (find(&engine, "#d"), find(&engine, "#p7"));
        // The paragraph and the boxes that hold it: the document's, html,
        // body, the div.
        engine.set_text(p, "yeni ve daha uzun bir satır").unwrap();
        assert_eq!(boxes_laid_out(&mut engine), 5);
        engine.set_style_property(p, "padding", "4px").unwrap();
        assert_eq!(boxes_laid_out(&mut engine), 5);
        // A new paragraph: it and its ancestors.
        let made = engine.create_element("p").unwrap();
        engine.set_text(made, "eklendi").unwrap();
        engine.insert(d, made, Some(p)).unwrap();
        assert_eq!(boxes_laid_out(&mut engine), 5);
        engine.remove(made).unwrap();
        assert_eq!(boxes_laid_out(&mut engine), 4);
        // The last one: what is left is what was before it.
        let last = find(&engine, "#p99");
        engine.remove(last).unwrap();
        assert_eq!(boxes_laid_out(&mut engine), 4);
        // Another width for the div: what is in it is laid out again.
        engine.set_style_property(d, "width", "80px").unwrap();
        assert!(boxes_laid_out(&mut engine) > 100);
    }

    #[test]
    fn a_containing_block_built_again_gets_back_what_was_taken_as_it_was() {
        // The block that finds the absolutely positioned element is taken
        // from the last tree as it is; its containing block is built again
        // and must get the element back.
        let mut engine = verifying(
            "<div style='position: relative; width: 200px'>\
             <div><span style='position: absolute; left: 30px; top: 5px'>mutlak</span>iç</div>\
             <p id=t>metin</p></div>",
        );
        let t = engine.query(None, "#t").unwrap().unwrap();
        for text in ["daha uzun bir metin", "kısa", ""] {
            engine.set_text(t, text).unwrap();
            boxes_laid_out(&mut engine);
        }
    }

    #[test]
    fn a_containing_block_built_again_gets_back_what_is_deep_in_a_box_taken_as_it_was() {
        // Only boxes that give an absolutely positioned element are visited
        // when taken as they are. The paragraph that finds it is three
        // blocks inside the one taken: each above must say so, the middle
        // one also when built in a frame that took the one below it.
        let mut engine = verifying(
            "<div style='position: relative; width: 200px'>\
             <div><section><div><p>iç <span style='position: absolute; left: 30px; top: 5px'>\
             mutlak</span></p></div></section><p id=t>orta</p></div>\
             <p id=u>metin</p></div>",
        );
        let find = |engine: &Engine, selector| engine.query(None, selector).unwrap().unwrap();
        let (t, u) = (find(&engine, "#t"), find(&engine, "#u"));
        for text in ["daha uzun bir metin", "kısa"] {
            // The section is taken; the block above it is built.
            engine.set_text(t, text).unwrap();
            boxes_laid_out(&mut engine);
            // That block is taken; the containing block is built.
            engine.set_text(u, text).unwrap();
            boxes_laid_out(&mut engine);
        }
    }

    #[test]
    fn what_moves_is_built_where_it_went_with_what_it_holds() {
        // The positioned element inside goes with it to another containing
        // block, though its own style does not change.
        let mut engine = verifying(
            "<div id=a style='position: relative; margin-left: 10px'>\
             <div id=m><b style='position: absolute; left: 5px'>x</b>m</div></div>\
             <div id=b style='position: relative; margin-left: 70px'></div>",
        );
        let find = |engine: &Engine, selector| engine.query(None, selector).unwrap().unwrap();
        let (a, b, m) = (
            find(&engine, "#a"),
            find(&engine, "#b"),
            find(&engine, "#m"),
        );
        engine.insert(b, m, None).unwrap();
        boxes_laid_out(&mut engine);
        engine.insert(a, m, None).unwrap();
        boxes_laid_out(&mut engine);
    }

    #[test]
    fn an_ancestor_that_changes_reaches_what_it_holds() {
        let mut engine = verifying(
            "<div id=d><p>başlık <span>İSTANBUL</span></p><div>iç <b>blok</b></div></div>",
        );
        let d = engine.query(None, "#d").unwrap().unwrap();
        // The language picks the case mapping of every text inside.
        engine.set_attr(d, "lang", "tr").unwrap();
        engine
            .set_style_property(d, "text-transform", "lowercase")
            .unwrap();
        boxes_laid_out(&mut engine);
        engine.set_style_property(d, "display", "none").unwrap();
        boxes_laid_out(&mut engine);
        engine.remove_style_property(d, "display").unwrap();
        boxes_laid_out(&mut engine);
    }

    #[test]
    fn the_arena_growing_moves_the_anonymous_boxes_up() {
        // Anonymous paragraphs and placeholders come after the element
        // boxes; an arena that outgrows the room kept moves them, and every
        // index that names one: an atom's parent, a placeholder.
        let mut engine = verifying(
            "<div id=d>önce <i id=atom style='display: inline-block; width: 10px'>a</i>\
             <b style='position: absolute; top: 2px'>çapa</b>\
             <p>blok</p><div style='position: absolute; left: 3px'>yer</div><p>ikinci</p>\
             sonra</div><ul id=list></ul>",
        );
        let find = |engine: &Engine, selector| engine.query(None, selector).unwrap().unwrap();
        let (list, atom) = (find(&engine, "#list"), find(&engine, "#atom"));
        for round in 0..3 {
            for i in 0..150 {
                let item = engine.create_element("li").unwrap();
                engine.set_text(item, &format!("{round}.{i}")).unwrap();
                engine.insert(list, item, None).unwrap();
            }
            boxes_laid_out(&mut engine);
            // What the moved boxes name must still be them.
            engine
                .set_style_property(atom, "width", &format!("{}px", 20 + round * 15))
                .unwrap();
            boxes_laid_out(&mut engine);
        }
    }

    #[test]
    fn an_inline_element_split_around_a_block_is_built_again_where_it_splits() {
        // CSS 2 §9.2.1.1: the link is split around the card, its text
        // before and after in anonymous boxes; each change moves where it
        // splits, or whether it does.
        let mut engine = verifying(
            "<div><a id=a style='border: 2px solid; background: #eee'>önce \
             <div id=card style='height: 20px'>kart</div> sonra</a><p>alt</p></div>",
        );
        let find = |engine: &Engine, selector| engine.query(None, selector).unwrap().unwrap();
        let (a, card) = (find(&engine, "#a"), find(&engine, "#card"));
        engine.set_text(card, "daha uzun bir kart").unwrap();
        boxes_laid_out(&mut engine);
        for display in ["inline", "none", "inline-block"] {
            engine.set_style_property(card, "display", display).unwrap();
            boxes_laid_out(&mut engine);
            engine.remove_style_property(card, "display").unwrap();
            boxes_laid_out(&mut engine);
        }
        engine.set_style_property(a, "display", "block").unwrap();
        boxes_laid_out(&mut engine);
        engine.remove_style_property(a, "display").unwrap();
        boxes_laid_out(&mut engine);
        // A second block: the part between the two holds nothing.
        let second = engine.create_element("div").unwrap();
        engine.set_text(second, "ikinci").unwrap();
        engine.insert(a, second, None).unwrap();
        boxes_laid_out(&mut engine);
        engine.remove(card).unwrap();
        boxes_laid_out(&mut engine);
    }

    #[test]
    fn the_parts_of_a_split_inline_element_are_not_laid_out_again_for_the_block() {
        // Each part is the box it was in the last frame: a change to the
        // block between them lays out the block and what holds it, not
        // the parts.
        let mut engine = verifying(
            "<div><span>önce<div id=card style='width: 200px'>kart</div>sonra</span></div>",
        );
        let card = engine.query(None, "#card").unwrap().unwrap();
        // The card, the div, body, html and the document's box.
        engine.set_text(card, "başka bir kart").unwrap();
        assert_eq!(boxes_laid_out(&mut engine), 5);
    }

    #[test]
    fn parts_of_a_split_inline_element_without_text_are_told_apart() {
        // Only the edges are in the parts before and after the blocks:
        // no text node tells their anonymous boxes apart.
        let mut engine = verifying(
            "<div id=d style='width: 200px'><span id=s style='padding: 0 6px; \
             border: 1px solid'><div id=x>x</div><div>y</div></span></div>",
        );
        let find = |engine: &Engine, selector| engine.query(None, selector).unwrap().unwrap();
        let (d, s, x) = (
            find(&engine, "#d"),
            find(&engine, "#s"),
            find(&engine, "#x"),
        );
        engine.set_text(x, "daha uzun").unwrap();
        boxes_laid_out(&mut engine);
        engine.set_style_property(s, "padding", "0 12px").unwrap();
        boxes_laid_out(&mut engine);
        engine.set_style_property(d, "width", "120px").unwrap();
        boxes_laid_out(&mut engine);
        engine
            .set_style_property(s, "border-left-width", "0")
            .unwrap();
        boxes_laid_out(&mut engine);
    }

    #[test]
    fn a_containing_block_that_changes_takes_what_is_deep_inside() {
        // Only the ancestor's style changes; the positioned element deep
        // inside goes to it all the same.
        let mut engine = verifying(
            "<div id=k style='margin-left: 40px'><div><p>iç <span style='position: absolute; left: 7px'>m</span></p></div></div>",
        );
        let k = engine.query(None, "#k").unwrap().unwrap();
        engine
            .set_style_property(k, "position", "relative")
            .unwrap();
        boxes_laid_out(&mut engine);
        engine.remove_style_property(k, "position").unwrap();
        boxes_laid_out(&mut engine);
    }

    #[test]
    fn a_slot_given_to_another_element_is_built_for_it() {
        let mut engine = verifying("<div id=d><p id=a style='height: 30px'></p><p>sonra</p></div>");
        let find = |engine: &Engine, selector| engine.query(None, selector).unwrap().unwrap();
        let (d, a) = (find(&engine, "#d"), find(&engine, "#a"));
        engine.remove(a).unwrap();
        // The arena gives the new element the removed one's slot.
        let made = engine.create_element("h1").unwrap();
        assert_eq!(
            NodeId::from_bits(made).unwrap().index(),
            NodeId::from_bits(a).unwrap().index()
        );
        engine.insert(d, made, None).unwrap();
        boxes_laid_out(&mut engine);
    }

    #[test]
    fn a_colour_that_changed_without_layout_is_in_the_next_layout() {
        // A colour that only repaints leaves the tree as it was; when a
        // later frame lays the paragraph out again, the tree must have it.
        let mut engine = verifying(
            "<p id=a style='width: 100px'>a</p><p>bir <span id=s style='color: red'>iki</span> üç</p>",
        );
        let find = |engine: &Engine, selector| engine.query(None, selector).unwrap().unwrap();
        let (a, s) = (find(&engine, "#a"), find(&engine, "#s"));
        engine.set_style_property(s, "color", "blue").unwrap();
        assert!(!laid_out(&mut engine));
        // The paragraph above grows: this one moves down.
        engine
            .set_text(a, "uzun bir metin ki birkaç satıra sarılır")
            .unwrap();
        boxes_laid_out(&mut engine);
    }

    #[test]
    fn what_changes_nothing_taffy_reads_lays_nothing_out() {
        // A caret blinking: `visibility` runs layout, but no box's inputs
        // change, the document's box included, which holds the viewport.
        let mut engine = verifying(
            "<p>a</p><span id=c style='display: inline-block; width: 1px; height: 16px'></span>",
        );
        let c = engine.query(None, "#c").unwrap().unwrap();
        for visibility in ["hidden", "visible"] {
            engine
                .set_style_property(c, "visibility", visibility)
                .unwrap();
            assert_eq!(boxes_laid_out(&mut engine), 0);
        }
        // Only the viewport changes.
        engine.resize(250, 200);
        assert!(boxes_laid_out(&mut engine) > 0);
    }

    /// The pointer moved onto the middle of `node`'s box.
    fn hover(engine: &mut Engine, node: u64) {
        let model = engine.node_box(node).unwrap().unwrap();
        engine.pointer(&PointerInput {
            kind: PointerKind::Move,
            x: model.x + model.width / 2.0,
            y: model.y + model.height / 2.0,
            button: PointerButton::None,
            modifiers: Modifiers::default(),
        });
    }

    #[test]
    fn a_style_the_pointer_changes_splits_the_text_again() {
        // Nothing in the document changes, but the hover makes the span's
        // colour its neighbours': the runs split elsewhere, and the
        // paragraph is laid out again.
        let mut engine = verifying(
            "<style>p { color: #000 } #s { color: #c00 } p:hover #s { color: #000 }</style>\
             <p id=p>bir <span id=s>iki</span> üç</p>",
        );
        let p = engine.query(None, "#p").unwrap().unwrap();
        hover(&mut engine, p);
        assert!(laid_out(&mut engine));
    }

    #[test]
    fn fonts_the_host_offers_later_are_asked_for() {
        // Nothing in the document changes, but the host's catalogue comes
        // after the first frame and has the family the page names.
        let mut engine = verifying("<p style='font-family: Erk Test'>bir</p>");
        engine.set_fonts(crate::FontCatalog {
            families: vec!["Erk Test".to_owned()],
            generic: Vec::new(),
            fallback: Vec::new(),
        });
        let (_, requests) = engine.prepare();
        assert!(
            requests
                .iter()
                .any(|request| request.url.starts_with("font:Erk Test")),
            "{requests:?}"
        );
    }

    /// The URLs asked for in the frame after `change`, which follows a
    /// frame that asked for every URL the page named and one that asked
    /// for none. The host has the family `Erk Test`, which draws Han.
    fn asked_after(html: &str, change: impl FnOnce(&mut Engine, u64)) -> Vec<String> {
        let mut engine = Engine::new();
        engine.set_fonts(crate::FontCatalog {
            families: vec!["Erk Test".to_owned()],
            generic: Vec::new(),
            fallback: vec![crate::ScriptFallback {
                script: "Hani".to_owned(),
                language: String::new(),
                families: vec!["Erk Test".to_owned()],
            }],
        });
        engine.load_html(html);
        engine.resize(300, 200);
        engine.set_verifying(true);
        let _ = engine.prepare();
        let (_, requests) = engine.prepare();
        assert!(requests.is_empty(), "{requests:?}");
        let node = engine.query(None, "#n").unwrap().unwrap();
        change(&mut engine, node);
        let (_, requests) = engine.prepare();
        assert_eq!(engine.verify(), Ok(()));
        requests.into_iter().map(|request| request.url).collect()
    }

    #[test]
    fn text_changed_in_place_asks_for_its_font() {
        // A text node's data changes: no node comes or goes, no style
        // changes. Text all of white space names no font.
        let asked = asked_after(
            "<p id=n style='font-family: Erk Test'> </p>",
            |engine, p| {
                let text = engine.child_at(p, 0).unwrap().unwrap();
                engine.set_text(text, "bir").unwrap();
            },
        );
        assert!(
            asked.iter().any(|url| url.starts_with("font:Erk Test")),
            "{asked:?}"
        );
    }

    #[test]
    fn text_added_asks_for_its_font() {
        let asked = asked_after("<p id=n style='font-family: Erk Test'></p>", |engine, p| {
            let text = engine.create_text("bir");
            engine.insert(p, text, None).unwrap();
        });
        assert!(
            asked.iter().any(|url| url.starts_with("font:Erk Test")),
            "{asked:?}"
        );
    }

    #[test]
    fn an_images_new_source_is_asked_for() {
        let asked = asked_after("<img id=n src=a.png>", |engine, img| {
            engine.set_attr(img, "src", "b.png").unwrap();
        });
        assert_eq!(asked, ["b.png"]);
    }

    /// The face `Erk Test` is asked for by.
    const ERK_TEST: &str = "font:Erk Test?weight=400&style=normal";

    // A field, an input button and a drop-down select show text that is
    // no text node: a character in it only a host font draws asks for
    // that font, as one in a paragraph does (M5.14).

    #[test]
    fn a_fields_value_asks_for_its_font() {
        let asked = asked_after("<input id=n>", |engine, field| {
            engine.set_value(field, "中").unwrap();
        });
        assert_eq!(asked, [ERK_TEST]);
    }

    #[test]
    fn what_an_input_method_composes_asks_for_its_font() {
        let asked = asked_after("<textarea id=n></textarea>", |engine, field| {
            engine.focus(field).unwrap();
            engine.compose("中", None);
        });
        assert_eq!(asked, [ERK_TEST]);
    }

    #[test]
    fn a_placeholder_asks_for_its_font() {
        let asked = asked_after("<input id=n placeholder=a>", |engine, field| {
            engine.set_attr(field, "placeholder", "中").unwrap();
        });
        assert_eq!(asked, [ERK_TEST]);
    }

    #[test]
    fn an_input_buttons_label_asks_for_its_font() {
        let asked = asked_after("<input id=n type=button value=a>", |engine, button| {
            engine.set_attr(button, "value", "中").unwrap();
        });
        assert_eq!(asked, [ERK_TEST]);
    }

    #[test]
    fn the_option_a_select_shows_asks_for_its_font() {
        // The option's label is an attribute: no text node holds it.
        let asked = asked_after(
            "<select id=n><option>a<option id=o label=中></select>",
            |engine, _| {
                let option = engine.query(None, "#o").unwrap().unwrap();
                engine.set_checked(option, true).unwrap();
            },
        );
        assert_eq!(asked, [ERK_TEST]);
    }

    #[test]
    fn a_url_the_pointer_names_is_asked_for() {
        // Nothing in the document changes, but the hover names an image.
        let mut engine =
            verifying("<style>p:hover { background-image: url(hover.png) }</style><p id=p>bir</p>");
        let p = engine.query(None, "#p").unwrap().unwrap();
        hover(&mut engine, p);
        let (_, requests) = engine.prepare();
        assert!(
            requests
                .iter()
                .any(|request| request.url.ends_with("hover.png")),
            "{requests:?}"
        );
    }

    #[test]
    fn a_scroll_inside_the_band_moves_the_last_list() {
        // The viewport is 200 px high: a band is two cells of 200 px.
        let lines: String = (0..60).map(|i| format!("<p>satır {i}</p>")).collect();
        let mut engine = verifying(&format!("<body style='margin: 0'>{lines}"));
        let scroll = |engine: &mut Engine, dy: f32| {
            engine.wheel((0.0, dy), (10.0, 10.0));
            assert!(engine.prepare().0.is_some());
            assert_eq!(engine.verify(), Ok(()));
            engine.stats().listed
        };
        // Inside the first cell, then into the next, then back. A box is
        // where it is painted.
        let p = engine.query(None, "p").unwrap().unwrap();
        let top = |engine: &Engine| engine.node_box(p).unwrap().unwrap().y;
        let before = top(&engine);
        assert_eq!(scroll(&mut engine, 50.0), 0);
        assert_eq!(top(&engine), before - 50.0);
        assert_eq!(scroll(&mut engine, 120.5), 0);
        assert!(scroll(&mut engine, 100.0) > 0);
        assert_eq!(scroll(&mut engine, 30.0), 0);
        assert!(scroll(&mut engine, -200.0) > 0);
    }

    #[test]
    fn a_page_that_grows_to_scroll_under_the_pointer_shows_its_scroll_bar() {
        // The page grows long enough to scroll in the frame the pointer
        // moves over it: that frame shows the document's scroll bar.
        let mut engine = verifying("<p id=p style='margin: 0'>kısa</p>");
        let p = engine.query(None, "#p").unwrap().unwrap();
        engine.set_style_property(p, "height", "1000px").unwrap();
        engine.pointer(&PointerInput {
            kind: PointerKind::Move,
            x: 10.0,
            y: 10.0,
            button: PointerButton::None,
            modifiers: Modifiers::default(),
        });
        let (prepared, _) = engine.prepare();
        assert_eq!(engine.verify(), Ok(()));
        let thumb = prepared.unwrap().list.items.into_iter().any(|item| {
            matches!(item, crate::list::DisplayItem::RoundedRect { color, .. } if color == [0, 0, 0, 102])
        });
        assert!(thumb, "no scroll bar");
    }

    #[test]
    fn the_pointer_moving_into_a_scroll_container_shows_its_scroll_bar() {
        // Nothing but the pointer changes: the last frame's list would do,
        // but the container's own scroll bar is in it.
        let mut engine = verifying(
            "<div style='height: 50px; overflow: auto'><p style='height: 500px'>uzun</p></div>",
        );
        engine.pointer(&PointerInput {
            kind: PointerKind::Move,
            x: 10.0,
            y: 20.0,
            button: PointerButton::None,
            modifiers: Modifiers::default(),
        });
        let (prepared, _) = engine.prepare();
        assert_eq!(engine.verify(), Ok(()));
        let thumb = prepared.unwrap().list.items.into_iter().any(|item| {
            matches!(item, crate::list::DisplayItem::RoundedRect { color, .. } if color == [0, 0, 0, 102])
        });
        assert!(thumb, "no scroll bar");
    }

    #[test]
    fn a_page_with_only_focus_visible_rules_shows_the_keyboards_focus() {
        // No `:focus` rule: the focus still matters to how the page looks.
        let mut engine = verifying(
            "<style>:focus-visible { color: rgb(255, 0, 0) }</style><button id=b>b</button>",
        );
        let b = engine.query(None, "#b").unwrap().unwrap();
        let tab = KeyInput {
            key: crate::messages::Key::Tab,
            state: crate::messages::KeyState::Down,
            modifiers: Modifiers::default(),
        };
        engine.key(&tab);
        engine.key_default(&tab);
        assert!(engine.prepare().0.is_some(), "the focus shows: a frame");
        assert_eq!(engine.verify(), Ok(()));
        let style = engine.computed_style(b).unwrap().unwrap();
        assert!(style.contains("color: rgb(255, 0, 0)"), "{style}");
    }

    #[test]
    fn a_checkboxs_value_set_is_its_attribute_and_restyles_it() {
        // A checkbox's value is its `value` attribute, which selectors see.
        let mut engine = verifying(
            "<style>input { display: block; width: 20px; height: 20px }\
             [value=a] { background: rgb(255, 0, 0) }</style><input type=checkbox id=k value=b>",
        );
        let k = engine.query(None, "#k").unwrap().unwrap();
        engine.set_value(k, "a").unwrap();
        assert!(engine.prepare().0.is_some(), "the value shows: a frame");
        assert_eq!(engine.verify(), Ok(()));
        let style = engine.computed_style(k).unwrap().unwrap();
        assert!(
            style.contains("background-color: rgb(255, 0, 0)"),
            "{style}"
        );
    }

    /// The text the frame paints, run by run.
    fn painted_text(prepared: &Prepared) -> String {
        prepared
            .list
            .items
            .iter()
            .filter_map(|item| match item {
                crate::list::DisplayItem::Glyphs(run) => Some(run.text.as_str()),
                _ => None,
            })
            .collect()
    }

    #[test]
    fn a_text_field_shows_its_value_and_a_value_set_is_laid_out_again() {
        let mut engine = verifying(
            "<p>ad <input id=t value=eski> son</p><textarea id=a>bir iki</textarea>\
             <input id=s type=password value=gizli><input type=checkbox value=evet>",
        );
        let (t, a, s) = (
            engine.query(None, "#t").unwrap().unwrap(),
            engine.query(None, "#a").unwrap().unwrap(),
            engine.query(None, "#s").unwrap().unwrap(),
        );
        engine.set_value(t, "yeni").unwrap();
        engine.set_value(a, "üç").unwrap();
        let (prepared, _) = engine.prepare();
        assert_eq!(engine.verify(), Ok(()));
        let text = painted_text(&prepared.unwrap());
        assert!(text.contains("yeni") && !text.contains("eski"), "{text}");
        assert!(text.contains("üç") && !text.contains("bir"), "{text}");
        // A password shows as many bullets as it has characters.
        assert!(text.contains("•••••") && !text.contains("gizli"), "{text}");
        // A checkbox is no text field: its value is not shown.
        assert!(!text.contains("evet"), "{text}");
        // Only the two fields are shaped again: the paragraph around the
        // input keeps its text, only measured again with the field.
        assert_eq!(engine.stats().shaped, 2, "{:?}", engine.stats());
        engine.set_value(s, "").unwrap();
        assert!(engine.prepare().0.is_some());
        assert_eq!(engine.verify(), Ok(()));
        // A field made a password hides what it shows.
        engine.set_attr(t, "type", "password").unwrap();
        let (prepared, _) = engine.prepare();
        assert_eq!(engine.verify(), Ok(()));
        let text = painted_text(&prepared.unwrap());
        assert!(text.contains("••••") && !text.contains("yeni"), "{text}");
    }

    #[test]
    fn what_a_field_shows_is_the_field_to_a_pointer() {
        // Its text is no node's: a point on it finds the field.
        let engine = verifying(
            "<body style='margin: 0'><input id=t value=metin style='font: 20px sans-serif; border: 0; padding: 0'>",
        );
        let t = engine.query(None, "#t").unwrap().unwrap();
        assert_eq!(engine.inspect_at(10.0, 10.0), Some(t));
    }

    #[test]
    fn a_field_paints_its_value_in_its_own_colour() {
        // Not in the colour of the element around it.
        let mut engine = verifying(
            "<p style='color: rgb(0, 0, 0)'><input id=t value=eski style='color: rgb(255, 0, 0)'></p>",
        );
        let t = engine.query(None, "#t").unwrap().unwrap();
        engine.set_value(t, "kırmızı").unwrap();
        let (prepared, _) = engine.prepare();
        assert_eq!(engine.verify(), Ok(()));
        let colours: Vec<[u8; 4]> = prepared
            .unwrap()
            .list
            .items
            .iter()
            .filter_map(|item| match item {
                crate::list::DisplayItem::Glyphs(run) => Some(run.color),
                _ => None,
            })
            .collect();
        assert_eq!(colours, [[255, 0, 0, 255]]);
    }

    #[test]
    fn a_fields_value_keeps_its_spaces_whatever_its_white_space() {
        // `white-space: normal` wraps a textarea's value but keeps its
        // spaces and line breaks (WPT textarea-always-preserves-spaces).
        let mut engine =
            verifying("<textarea id=a style='white-space: normal; width: 300px'>eski</textarea>");
        let a = engine.query(None, "#a").unwrap().unwrap();
        engine.set_value(a, "a    b\nc").unwrap();
        let (prepared, _) = engine.prepare();
        assert_eq!(engine.verify(), Ok(()));
        let prepared = prepared.unwrap();
        let text = painted_text(&prepared);
        assert!(text.contains("a    b"), "{text:?}");
        // The line break kept: "c" on the line below. (A textarea is as
        // high as its `rows`, not as what it holds.)
        let top = |wanted: &str| {
            prepared
                .list
                .items
                .iter()
                .find_map(|item| match item {
                    crate::list::DisplayItem::Glyphs(run) if run.text.contains(wanted) => {
                        run.glyphs.first().map(|glyph| glyph.y)
                    }
                    _ => None,
                })
                .expect("painted")
        };
        assert!(top("c") > top("a    b") + 5.0);
    }

    #[test]
    fn a_text_field_laid_out_inline_still_shows_its_value() {
        // What it shows is not its children's: an inline field is atomic.
        let mut engine = verifying(
            "<p>a <input id=t value=değer style='display: inline'> b <span><input value=iç style='display: inline'></span></p>",
        );
        let (prepared, _) = engine.prepare();
        assert!(prepared.is_none(), "nothing changed since the first frame");
        let t = engine.query(None, "#t").unwrap().unwrap();
        engine.set_value(t, "yeni").unwrap();
        let (prepared, _) = engine.prepare();
        assert_eq!(engine.verify(), Ok(()));
        let text = painted_text(&prepared.unwrap());
        assert!(text.contains("yeni") && text.contains("iç"), "{text}");
    }

    #[test]
    fn a_fields_value_attribute_shows_until_a_value_is_set() {
        let mut engine = verifying("<input id=t value=bir>");
        let t = engine.query(None, "#t").unwrap().unwrap();
        engine.set_attr(t, "value", "iki").unwrap();
        let (prepared, _) = engine.prepare();
        assert_eq!(engine.verify(), Ok(()));
        assert!(painted_text(&prepared.unwrap()).contains("iki"));
        engine.set_value(t, "üç").unwrap();
        assert!(engine.prepare().0.is_some());
        engine.set_attr(t, "value", "dört").unwrap();
        let (prepared, _) = engine.prepare();
        assert_eq!(engine.verify(), Ok(()));
        let text = painted_text(&prepared.unwrap());
        assert!(text.contains("üç") && !text.contains("dört"), "{text}");
    }

    #[test]
    fn a_text_field_sits_on_the_line_of_the_text_around_it() {
        // Its text's baseline is the line's, though it clips what overflows.
        let engine = verifying(
            "<p id=p style='font: 16px sans-serif; margin: 0'>ad <input id=t value=x style='font: 16px sans-serif; border: 0; padding: 0'></p>",
        );
        let p = engine.query(None, "#p").unwrap().unwrap();
        let t = engine.query(None, "#t").unwrap().unwrap();
        let (line, field) = (
            engine.node_box(p).unwrap().unwrap(),
            engine.node_box(t).unwrap().unwrap(),
        );
        // One line: the field's box is the line's height, at its top.
        assert!((field.y - line.y).abs() < 1.0, "{field:?} in {line:?}");
        assert!(field.height <= line.height + 0.5, "{field:?} in {line:?}");
        // And the line is no taller than the text's alone: on its bottom
        // edge (CSS 2 §10.8.1 for a box that clips) the field would push
        // the line down by its text's descent.
        let plain = verifying("<p id=p style='font: 16px sans-serif; margin: 0'>ad</p>");
        let p = plain.query(None, "#p").unwrap().unwrap();
        let alone = plain.node_box(p).unwrap().unwrap();
        assert!(
            line.height <= alone.height + 0.5,
            "{line:?} against the text alone {alone:?}"
        );
    }

    /// Press `key` (down and up) as a host does that prevents nothing: its
    /// events, then what it does by default.
    fn press(engine: &mut Engine, key: crate::messages::Key) -> Vec<EventKind> {
        let mut kinds = Vec::new();
        for state in [
            crate::messages::KeyState::Down,
            crate::messages::KeyState::Up,
        ] {
            let input = KeyInput {
                key: key.clone(),
                state,
                modifiers: Modifiers::default(),
            };
            kinds.extend(engine.key(&input).map(|event| event.kind));
            kinds.extend(
                engine
                    .key_default(&input)
                    .into_iter()
                    .map(|event| event.kind),
            );
        }
        kinds
    }

    fn type_text(engine: &mut Engine, text: &str) {
        for c in text.chars() {
            press(engine, crate::messages::Key::Character(c.to_string()));
        }
    }

    /// The caret the frame paints: a rectangle one pixel wide.
    fn caret(prepared: &Prepared) -> Option<(f32, f32)> {
        prepared.list.items.iter().find_map(|item| match item {
            crate::list::DisplayItem::Rect { x, y, width, .. } if *width == 1.0 => Some((*x, *y)),
            _ => None,
        })
    }

    /// B20's page (M5.14): a field above `rows` of B1's rows, focused
    /// with Tab, then `keys` typed one frame each. What each of those
    /// frames did, each checked against the oracle.
    fn typed_above_rows(rows: usize, keys: &str) -> Vec<crate::page::Work> {
        use crate::messages::Key;
        let mut html = String::from(
            "<input id=field><style>body { margin: 0; font-size: 12px } \
             .row { display: flex; gap: 4px }</style>",
        );
        for i in 0..rows {
            html.push_str(&format!(
                "<div class=row><span>satır {i}</span><span>bir</span><span>iki</span><span>üç</span></div>"
            ));
        }
        let mut engine = verifying(&html);
        press(&mut engine, Key::Tab);
        assert!(engine.prepare().0.is_some());
        assert_eq!(engine.verify(), Ok(()));
        keys.chars()
            .map(|key| {
                press(&mut engine, Key::Character(key.to_string()));
                assert!(engine.prepare().0.is_some());
                assert_eq!(engine.verify(), Ok(()));
                engine.page.work()
            })
            .collect()
    }

    #[test]
    fn a_key_typed_into_a_field_does_work_that_does_not_grow_with_the_page() {
        // M5's acceptance (B20): typing keeps within a frame however long
        // the page is. Time is B20's to measure, CI's machines are too
        // uneven for it; here the same keys typed above four times the
        // rows must do the same work, counted stage by stage.
        let keys = "yazı ğ";
        let small = typed_above_rows(100, keys);
        let large = typed_above_rows(400, keys);
        assert_eq!(small, large, "a keystroke's work grew with the page");
        // What that work is: nothing styled, and no style slot read; the
        // field and its ancestors laid out and placed, their
        // boxes written but the root's; the field's paragraph shaped; the
        // tables patched; the field's items alone listed again. The first
        // key lists the band, which does not grow with the page either:
        // the empty field had no items, and a relisting puts the new ones
        // where they were.
        for (key, work) in large.iter().enumerate() {
            let listed = if key == 0 { work.stats.listed } else { 1 };
            assert_eq!(
                (
                    work.stats.styled,
                    work.style_read,
                    work.stats.laid_out,
                    work.placed,
                    work.written,
                    work.stats.shaped,
                    work.stats.listed,
                    work.tables,
                ),
                (
                    0,
                    0,
                    5,
                    5,
                    4,
                    1,
                    listed,
                    Some(crate::page::TablesFrom::Patched)
                ),
                "key {key}: {work:?}"
            );
        }
    }

    #[test]
    fn typing_in_a_focused_field_edits_its_value_at_the_caret() {
        use crate::messages::Key;
        let mut engine = verifying("<input id=t value=ab><button id=b>b</button>");
        let t = engine.query(None, "#t").unwrap().unwrap();
        // Tab focuses the field: its caret is at the end.
        press(&mut engine, Key::Tab);
        let (prepared, _) = engine.prepare();
        assert_eq!(engine.verify(), Ok(()));
        let at_end = caret(&prepared.unwrap()).expect("a caret");
        // Each character typed is an input event and a frame.
        let kinds = press(&mut engine, Key::Character("ç".to_owned()));
        assert_eq!(
            kinds,
            [EventKind::KeyDown, EventKind::Input, EventKind::KeyUp]
        );
        assert_eq!(engine.value(t), Ok(Some("abç".to_owned())));
        let (prepared, _) = engine.prepare();
        assert_eq!(engine.verify(), Ok(()));
        let moved = caret(&prepared.unwrap()).expect("a caret");
        assert!(moved.0 > at_end.0, "{moved:?} after {at_end:?}");
        // The caret moves without editing: a frame, no input event.
        for key in [Key::ArrowLeft, Key::ArrowLeft] {
            assert_eq!(
                press(&mut engine, key),
                [EventKind::KeyDown, EventKind::KeyUp]
            );
        }
        let (prepared, _) = engine.prepare();
        assert_eq!(engine.verify(), Ok(()));
        let back = caret(&prepared.unwrap()).expect("a caret");
        assert!(back.0 < moved.0, "{back:?} before {moved:?}");
        press(&mut engine, Key::Space);
        type_text(&mut engine, "x");
        assert_eq!(engine.value(t), Ok(Some("a xbç".to_owned())));
        press(&mut engine, Key::Backspace);
        press(&mut engine, Key::Delete);
        assert_eq!(engine.value(t), Ok(Some("a ç".to_owned())));
        press(&mut engine, Key::Home);
        type_text(&mut engine, "[");
        press(&mut engine, Key::End);
        type_text(&mut engine, "]");
        assert_eq!(engine.value(t), Ok(Some("[a ç]".to_owned())));
        press(&mut engine, Key::Home);
        press(&mut engine, Key::ArrowRight);
        type_text(&mut engine, "-");
        press(&mut engine, Key::End);
        assert_eq!(engine.value(t), Ok(Some("[-a ç]".to_owned())));
        // Enter types nothing into one line, and is no input event; up and
        // down move nowhere.
        assert_eq!(
            press(&mut engine, Key::Enter),
            [EventKind::KeyDown, EventKind::KeyUp]
        );
        press(&mut engine, Key::ArrowUp);
        type_text(&mut engine, "!");
        assert_eq!(engine.value(t), Ok(Some("[-a ç]!".to_owned())));
        // Leaving the field: the caret goes with the focus.
        press(&mut engine, Key::Tab);
        let (prepared, _) = engine.prepare();
        assert_eq!(engine.verify(), Ok(()));
        assert_eq!(caret(&prepared.unwrap()), None);
    }

    #[test]
    fn the_caret_steps_over_a_grapheme_cluster_whole() {
        use crate::messages::Key;
        // "e" with a combining acute accent, and a flag of two regional
        // indicators: one step each, one deletion each.
        let mut engine = verifying("<input id=t value='ae\u{301}🇹🇷b'>");
        let t = engine.query(None, "#t").unwrap().unwrap();
        press(&mut engine, Key::Tab);
        press(&mut engine, Key::ArrowLeft);
        press(&mut engine, Key::Backspace);
        assert_eq!(engine.value(t), Ok(Some("ae\u{301}b".to_owned())));
        press(&mut engine, Key::ArrowLeft);
        press(&mut engine, Key::Delete);
        assert_eq!(engine.value(t), Ok(Some("ab".to_owned())));
    }

    #[test]
    fn a_textarea_takes_line_breaks_and_moves_between_its_lines() {
        use crate::messages::Key;
        let mut engine = verifying("<textarea id=a>bir\nikinci</textarea>");
        let a = engine.query(None, "#a").unwrap().unwrap();
        press(&mut engine, Key::Tab);
        // From the end of "ikinci", up: the first line is shorter.
        press(&mut engine, Key::ArrowUp);
        type_text(&mut engine, "!");
        assert_eq!(engine.value(a), Ok(Some("bir!\nikinci".to_owned())));
        // Down from the fourth column of the first line: after "ikin".
        press(&mut engine, Key::ArrowDown);
        press(&mut engine, Key::Enter);
        assert_eq!(engine.value(a), Ok(Some("bir!\nikin\nci".to_owned())));
        press(&mut engine, Key::Home);
        type_text(&mut engine, ">");
        assert_eq!(engine.value(a), Ok(Some("bir!\nikin\n>ci".to_owned())));
        // End: the end of the line the caret is on, not of the text.
        press(&mut engine, Key::ArrowUp);
        press(&mut engine, Key::End);
        type_text(&mut engine, "<");
        assert_eq!(engine.value(a), Ok(Some("bir!\nikin<\n>ci".to_owned())));
        let (prepared, _) = engine.prepare();
        assert_eq!(engine.verify(), Ok(()));
        assert!(caret(&prepared.unwrap()).is_some());
    }

    #[test]
    fn a_field_clicked_into_shows_its_caret_after_its_value() {
        // Focused by a press past its value, the field shows its caret at
        // its end: a password's after its last bullet.
        let mut engine = verifying(
            "<body style='margin: 0'><input id=t type=password value=abc style='font: 20px sans-serif; border: 0; padding: 0'>",
        );
        for kind in [PointerKind::Down, PointerKind::Up] {
            engine.pointer(&PointerInput {
                kind,
                x: 150.0,
                y: 5.0,
                button: PointerButton::Primary,
                modifiers: Modifiers::default(),
            });
        }
        let (prepared, _) = engine.prepare();
        assert_eq!(engine.verify(), Ok(()));
        let prepared = prepared.expect("the caret shows: a frame");
        let (x, _) = caret(&prepared).expect("a caret");
        let right = prepared
            .list
            .items
            .iter()
            .filter_map(|item| match item {
                crate::list::DisplayItem::Glyphs(run) => {
                    run.glyphs.iter().map(|glyph| glyph.x).reduce(f32::max)
                }
                _ => None,
            })
            .reduce(f32::max)
            .expect("bullets");
        assert!(x > right, "the caret at {x}, the last bullet at {right}");
    }

    #[test]
    fn the_caret_blinks_on_the_hosts_clock_and_shows_while_typing() {
        use crate::messages::Key;
        const MS: u64 = 1_000_000;
        let mut engine = verifying("<input id=t value=a><p>metin</p><button>b</button>");
        // No field focused: nothing moves by itself.
        assert_eq!(engine.next_tick(), None);
        engine.set_time(100 * MS);
        assert!(engine.prepare().0.is_none(), "no caret, no frame");
        press(&mut engine, Key::Tab);
        let (prepared, _) = engine.prepare();
        assert!(caret(&prepared.unwrap()).is_some(), "shows at once");
        // Half a second after it last moved, the caret hides.
        assert_eq!(engine.next_tick(), Some(600 * MS));
        engine.set_time(599 * MS);
        assert!(engine.prepare().0.is_none(), "not yet");
        engine.set_time(600 * MS);
        let (prepared, _) = engine.prepare();
        assert_eq!(engine.verify(), Ok(()));
        assert_eq!(caret(&prepared.unwrap()), None, "hidden");
        assert_eq!(engine.next_tick(), Some(1100 * MS));
        // Typing shows it at once, and the blink starts again from there.
        engine.set_time(800 * MS);
        type_text(&mut engine, "b");
        let (prepared, _) = engine.prepare();
        assert_eq!(engine.verify(), Ok(()));
        assert!(caret(&prepared.unwrap()).is_some(), "shows while typing");
        assert_eq!(engine.next_tick(), Some(1300 * MS));
        engine.set_time(1300 * MS);
        assert_eq!(caret(&engine.prepare().0.unwrap()), None);
        // A clock that goes back is taken as standing still.
        engine.set_time(200 * MS);
        assert_eq!(engine.next_tick(), Some(1800 * MS));
        // Leaving the field stops the blink.
        press(&mut engine, Key::Tab);
        assert_eq!(engine.next_tick(), None);
        assert!(engine.prepare().0.is_some(), "the caret goes");
        engine.set_time(1900 * MS);
        assert!(engine.prepare().0.is_none(), "no caret, no blink");
    }

    #[test]
    fn a_transition_asks_for_frames_on_the_hosts_clock_until_it_ends() {
        const MS: u64 = 1_000_000;
        const FRAME: u64 = 16_666_667;
        let mut engine = verifying(
            "<style>#a { width: 100px; height: 50px; background-color: rgb(0, 0, 0);\
             transition: background-color 1s linear } #a.on { background-color: rgb(200, 0, 0) }\
             </style><div id=a></div>",
        );
        let red = |prepared: Option<Prepared>| {
            prepared
                .expect("a frame")
                .list
                .items
                .iter()
                .find_map(|item| match item {
                    crate::list::DisplayItem::Rect { width, color, .. } if *width == 100.0 => {
                        Some(color[0])
                    }
                    _ => None,
                })
                .expect("the box")
        };
        assert_eq!(engine.next_tick(), None, "nothing moves by itself");
        let a = engine.query(None, "#a").unwrap().unwrap();
        engine.set_time(100 * MS);
        engine.set_attr(a, "class", "on").unwrap();
        assert_eq!(red(engine.prepare().0), 0, "it starts from the old value");
        assert_eq!(engine.verify(), Ok(()));
        // The next frame is due at the display's pace, with nothing else
        // done to the page.
        assert_eq!(engine.next_tick(), Some(100 * MS + FRAME));
        assert!(!engine.needs_frame());
        engine.set_time(600 * MS);
        assert!(engine.needs_frame());
        assert_eq!(red(engine.prepare().0), 100);
        assert_eq!(engine.verify(), Ok(()));
        // The clock standing still moves nothing.
        engine.set_time(600 * MS);
        assert!(!engine.needs_frame());
        // A new viewport does not cut the transition short.
        engine.resize(320, 200);
        engine.set_time(850 * MS);
        assert_eq!(red(engine.prepare().0), 150);
        assert_eq!(engine.verify(), Ok(()));
        // Its end: the new value, and nothing more to tick for.
        engine.set_time(1100 * MS);
        assert_eq!(red(engine.prepare().0), 200);
        assert_eq!(engine.verify(), Ok(()));
        assert_eq!(engine.next_tick(), None);
        engine.set_time(1200 * MS);
        assert!(engine.prepare().0.is_none(), "ended: no frame");
    }

    fn click(engine: &mut Engine, (x, y): (f32, f32)) {
        for kind in [PointerKind::Down, PointerKind::Up] {
            engine.pointer(&PointerInput {
                kind,
                x,
                y,
                button: PointerButton::Primary,
                modifiers: Modifiers::default(),
            });
        }
    }

    /// The painted glyphs' left and right edges.
    fn glyph_span(prepared: &Prepared) -> (f32, f32) {
        let xs: Vec<f32> = prepared
            .list
            .items
            .iter()
            .filter_map(|item| match item {
                crate::list::DisplayItem::Glyphs(run) => {
                    Some(run.glyphs.iter().map(|glyph| glyph.x))
                }
                _ => None,
            })
            .flatten()
            .collect();
        (
            xs.iter().copied().fold(f32::INFINITY, f32::min),
            xs.iter().copied().fold(f32::NEG_INFINITY, f32::max),
        )
    }

    #[test]
    fn a_press_puts_the_caret_where_it_pressed() {
        use crate::messages::Key;
        const FIELD: &str = "style='font: 20px sans-serif; border: 0; padding: 0; width: 300px'";
        let mut engine = verifying(&format!(
            "<body style='margin: 0'><input id=t value=abcdef {FIELD}><br>\
             <input id=s type=password value=gizli {FIELD}>"
        ));
        let (t, s) = (
            engine.query(None, "#t").unwrap().unwrap(),
            engine.query(None, "#s").unwrap().unwrap(),
        );
        // Where the third letter ends: a third of the way along "abcdef"
        // is near enough for even-width letters.
        engine.set_value(t, "abcdef").unwrap();
        let (prepared, _) = engine.prepare();
        let xs: Vec<f32> = prepared
            .unwrap()
            .list
            .items
            .iter()
            .filter_map(|item| match item {
                crate::list::DisplayItem::Glyphs(run) if run.text == "abcdef" => {
                    Some(run.glyphs.iter().map(|glyph| glyph.x).collect::<Vec<_>>())
                }
                _ => None,
            })
            .flatten()
            .collect();
        // Just before the fourth letter: after the third.
        click(&mut engine, (xs[3] - 1.0, 10.0));
        type_text(&mut engine, "X");
        assert_eq!(engine.value(t), Ok(Some("abcXdef".to_owned())));
        // Pressed again further on, in the same field.
        click(&mut engine, (2.0, 10.0));
        type_text(&mut engine, "<");
        assert_eq!(engine.value(t), Ok(Some("<abcXdef".to_owned())));
        // A password counts its bullets: pressed past the end, at the end;
        // pressed after the second bullet, after the second letter.
        let line = engine.node_box(s).unwrap().unwrap().y + 10.0;
        click(&mut engine, (290.0, line));
        press(&mut engine, Key::Backspace);
        assert_eq!(engine.value(s), Ok(Some("gizl".to_owned())));
        let (prepared, _) = engine.prepare();
        let bullets: Vec<f32> = prepared
            .unwrap()
            .list
            .items
            .iter()
            .filter_map(|item| match item {
                crate::list::DisplayItem::Glyphs(run) if run.text.starts_with('•') => {
                    Some(run.glyphs.iter().map(|glyph| glyph.x).collect::<Vec<_>>())
                }
                _ => None,
            })
            .flatten()
            .collect();
        click(&mut engine, (bullets[2] - 1.0, line));
        press(&mut engine, Key::Backspace);
        assert_eq!(engine.value(s), Ok(Some("gzl".to_owned())));
        let (prepared, _) = engine.prepare();
        assert_eq!(engine.verify(), Ok(()));
        assert!(caret(&prepared.unwrap()).is_some());
    }

    #[test]
    fn a_caret_out_of_view_scrolls_its_field_to_show_it() {
        use crate::messages::Key;
        let mut engine = verifying(
            "<body style='margin: 0'><input id=t value='bu değer dar alana hiç sığmayacak kadar uzun' \
             style='font: 16px sans-serif; border: 0; padding: 0; width: 60px'><button>b</button>",
        );
        // Focused, the caret is at the end: the field shows the end.
        press(&mut engine, Key::Tab);
        let (prepared, _) = engine.prepare();
        assert_eq!(engine.verify(), Ok(()));
        let prepared = prepared.unwrap();
        let (x, _) = caret(&prepared).expect("a caret");
        assert!((0.0..60.0).contains(&x), "the caret at {x}, in view");
        let (left, _) = glyph_span(&prepared);
        assert!(left < -100.0, "the start scrolled out, at {left}");
        // Home: back to the start.
        press(&mut engine, Key::Home);
        let (prepared, _) = engine.prepare();
        assert_eq!(engine.verify(), Ok(()));
        let (left, _) = glyph_span(&prepared.unwrap());
        assert!((0.0..2.0).contains(&left), "the start shows, at {left}");
    }

    #[test]
    fn a_textarea_scrolls_to_its_caret_but_not_back_from_the_users_scroll() {
        use crate::messages::Key;
        let lines: Vec<String> = (1..=12).map(|n| format!("satır {n}")).collect();
        let mut engine = verifying(&format!(
            "<body style='margin: 0'><textarea id=a style='font: 16px sans-serif; border: 0; padding: 0; \
             width: 200px; height: 40px; overflow: auto'>{}</textarea>",
            lines.join("\n")
        ));
        let a = engine.query(None, "#a").unwrap().unwrap();
        press(&mut engine, Key::Tab);
        let (prepared, _) = engine.prepare();
        assert_eq!(engine.verify(), Ok(()));
        let (_, y) = caret(&prepared.unwrap()).expect("a caret");
        assert!(
            (0.0..40.0).contains(&y),
            "the last line's caret at {y}, in view"
        );
        // The user scrolls the field up: its first line shows.
        let first_line = |prepared: &Prepared| {
            prepared.list.items.iter().find_map(|item| match item {
                crate::list::DisplayItem::Glyphs(run)
                    if run.text.starts_with("satır 1\n") || run.text == "satır 1" =>
                {
                    run.glyphs.first().map(|glyph| glyph.y)
                }
                _ => None,
            })
        };
        engine.wheel((0.0, -1000.0), (10.0, 10.0));
        let (prepared, _) = engine.prepare();
        assert_eq!(engine.verify(), Ok(()));
        let top = first_line(&prepared.unwrap()).expect("the first line shows");
        // Frames that do not move the caret (its blink) leave the field
        // where the user scrolled it.
        for blink in 1..=3 {
            engine.set_time(blink * 500_000_000);
            let (prepared, _) = engine.prepare();
            assert_eq!(engine.verify(), Ok(()));
            assert_eq!(
                first_line(&prepared.expect("a blink is a frame")),
                Some(top),
                "blink {blink}"
            );
        }
        assert!(engine.value(a).is_ok());
    }

    #[test]
    fn an_empty_field_shows_its_placeholder_in_grey() {
        use crate::messages::Key;
        let mut engine = verifying(
            "<input id=t placeholder='Adınız' style='color: rgb(0, 0, 255)'><button>b</button>",
        );
        let t = engine.query(None, "#t").unwrap().unwrap();
        let runs = |prepared: &Prepared| -> Vec<(String, [u8; 4])> {
            prepared
                .list
                .items
                .iter()
                .filter_map(|item| match item {
                    // The field's, not the button's.
                    crate::list::DisplayItem::Glyphs(run) if run.text != "b" => {
                        Some((run.text.clone(), run.color))
                    }
                    _ => None,
                })
                .collect()
        };
        press(&mut engine, Key::Tab);
        let (prepared, _) = engine.prepare();
        assert_eq!(engine.verify(), Ok(()));
        let prepared = prepared.unwrap();
        assert_eq!(
            runs(&prepared),
            [("Adınız".to_owned(), [117, 117, 117, 255])]
        );
        // The value is still empty, and the caret at its start.
        assert_eq!(engine.value(t), Ok(Some(String::new())));
        type_text(&mut engine, "a");
        let (prepared, _) = engine.prepare();
        assert_eq!(engine.verify(), Ok(()));
        assert_eq!(
            runs(&prepared.unwrap()),
            [("a".to_owned(), [0, 0, 255, 255])]
        );
        press(&mut engine, Key::Backspace);
        let (prepared, _) = engine.prepare();
        assert_eq!(engine.verify(), Ok(()));
        assert_eq!(runs(&prepared.unwrap())[0].0, "Adınız");
        // Its placeholder changed is laid out again.
        engine.set_attr(t, "placeholder", "Soyadınız").unwrap();
        let (prepared, _) = engine.prepare();
        assert_eq!(engine.verify(), Ok(()));
        assert_eq!(runs(&prepared.unwrap())[0].0, "Soyadınız");
    }

    fn press_with(engine: &mut Engine, key: crate::messages::Key, modifiers: Modifiers) {
        for state in [
            crate::messages::KeyState::Down,
            crate::messages::KeyState::Up,
        ] {
            let input = KeyInput {
                key: key.clone(),
                state,
                modifiers,
            };
            engine.key(&input);
            engine.key_default(&input);
        }
    }

    const SHIFT: Modifiers = Modifiers {
        shift: true,
        control: false,
        alt: false,
        meta: false,
    };
    const CONTROL: Modifiers = Modifiers {
        shift: false,
        control: true,
        alt: false,
        meta: false,
    };

    /// The selection the frame paints: its rectangles, in the selection's
    /// colour.
    fn selection(prepared: &Prepared) -> Vec<(f32, f32, f32, f32)> {
        prepared
            .list
            .items
            .iter()
            .filter_map(|item| match item {
                crate::list::DisplayItem::Rect {
                    x,
                    y,
                    width,
                    height,
                    color: [0, 120, 215, 90],
                } => Some((*x, *y, *width, *height)),
                _ => None,
            })
            .collect()
    }

    #[test]
    fn shift_and_an_arrow_select_and_what_is_typed_replaces_the_selection() {
        use crate::messages::Key;
        let mut engine = verifying("<input id=t value=abcdef><button>b</button>");
        let t = engine.query(None, "#t").unwrap().unwrap();
        press(&mut engine, Key::Tab);
        // Two characters back from the end, selected.
        press_with(&mut engine, Key::ArrowLeft, SHIFT);
        press_with(&mut engine, Key::ArrowLeft, SHIFT);
        let (prepared, _) = engine.prepare();
        assert_eq!(engine.verify(), Ok(()));
        assert_eq!(selection(&prepared.unwrap()).len(), 1, "one line selected");
        type_text(&mut engine, "X");
        assert_eq!(engine.value(t), Ok(Some("abcdX".to_owned())));
        // Home with Shift selects back to the start; without Shift an arrow
        // goes to the selection's edge.
        press_with(&mut engine, Key::Home, SHIFT);
        press(&mut engine, Key::ArrowRight);
        type_text(&mut engine, "!");
        assert_eq!(engine.value(t), Ok(Some("abcdX!".to_owned())));
        press_with(&mut engine, Key::Home, SHIFT);
        press(&mut engine, Key::ArrowLeft);
        type_text(&mut engine, "<");
        assert_eq!(engine.value(t), Ok(Some("<abcdX!".to_owned())));
        // Selected forward, from the start: the left arrow goes back to the
        // selection's start, not one step back from its end.
        press(&mut engine, Key::Home);
        press_with(&mut engine, Key::ArrowRight, SHIFT);
        press_with(&mut engine, Key::ArrowRight, SHIFT);
        press(&mut engine, Key::ArrowLeft);
        type_text(&mut engine, "|");
        assert_eq!(engine.value(t), Ok(Some("|<abcdX!".to_owned())));
        // Nothing selected after typing: no selection painted.
        let (prepared, _) = engine.prepare();
        assert_eq!(engine.verify(), Ok(()));
        assert!(selection(&prepared.unwrap()).is_empty());
    }

    #[test]
    fn control_a_selects_all_and_control_with_a_letter_types_nothing() {
        use crate::messages::Key;
        let mut engine = verifying("<input id=t value=abc><button>b</button>");
        let t = engine.query(None, "#t").unwrap().unwrap();
        press(&mut engine, Key::Tab);
        press_with(&mut engine, Key::Character("b".to_owned()), CONTROL);
        assert_eq!(
            engine.value(t),
            Ok(Some("abc".to_owned())),
            "a command, not typing"
        );
        press_with(&mut engine, Key::Character("a".to_owned()), CONTROL);
        let (prepared, _) = engine.prepare();
        assert_eq!(engine.verify(), Ok(()));
        assert_eq!(selection(&prepared.unwrap()).len(), 1);
        press(&mut engine, Key::Backspace);
        assert_eq!(engine.value(t), Ok(Some(String::new())));
        // A selection that runs past a scrolled field's edges is painted
        // inside the field.
        let mut wide = verifying(
            "<body style='margin: 0'><input id=n value='bu değer dar alana hiç sığmayacak kadar uzun' \
             style='font: 16px sans-serif; border: 0; padding: 0; width: 60px'><button>b</button>",
        );
        press(&mut wide, Key::Tab);
        press_with(&mut wide, Key::Character("a".to_owned()), CONTROL);
        let (prepared, _) = wide.prepare();
        assert_eq!(wide.verify(), Ok(()));
        let painted = selection(&prepared.unwrap());
        assert_eq!(painted.len(), 1);
        let (x, _, width, _) = painted[0];
        assert!(
            x >= 0.0 && x + width <= 60.5,
            "{painted:?} inside the 60 px field"
        );
        // AltGr, Control and Alt on Windows, types: @ on a Turkish keyboard.
        let altgr = Modifiers {
            shift: false,
            control: true,
            alt: true,
            meta: false,
        };
        press_with(&mut engine, Key::Character("@".to_owned()), altgr);
        assert_eq!(engine.value(t), Ok(Some("@".to_owned())));
    }

    #[test]
    fn a_drag_selects_and_shift_with_a_press_extends_the_selection() {
        use crate::messages::Key;
        const FIELD: &str = "style='font: 20px sans-serif; border: 0; padding: 0; width: 300px'";
        let mut engine = verifying(&format!(
            "<body style='margin: 0'><input id=t value=abcdef {FIELD}>"
        ));
        let t = engine.query(None, "#t").unwrap().unwrap();
        engine.set_value(t, "abcdef").unwrap();
        let (prepared, _) = engine.prepare();
        let xs: Vec<f32> = prepared
            .unwrap()
            .list
            .items
            .iter()
            .filter_map(|item| match item {
                crate::list::DisplayItem::Glyphs(run) if run.text == "abcdef" => {
                    Some(run.glyphs.iter().map(|glyph| glyph.x).collect::<Vec<_>>())
                }
                _ => None,
            })
            .flatten()
            .collect();
        let pointer = |engine: &mut Engine, kind, x: f32, modifiers| {
            engine.pointer(&PointerInput {
                kind,
                x,
                y: 10.0,
                button: if kind == PointerKind::Move {
                    PointerButton::None
                } else {
                    PointerButton::Primary
                },
                modifiers,
            });
        };
        // Pressed before "b", dragged to before "e": "bcd".
        pointer(
            &mut engine,
            PointerKind::Down,
            xs[1] - 1.0,
            Modifiers::default(),
        );
        pointer(
            &mut engine,
            PointerKind::Move,
            xs[4] - 1.0,
            Modifiers::default(),
        );
        pointer(
            &mut engine,
            PointerKind::Up,
            xs[4] - 1.0,
            Modifiers::default(),
        );
        let (prepared, _) = engine.prepare();
        assert_eq!(engine.verify(), Ok(()));
        let painted = selection(&prepared.unwrap());
        assert_eq!(painted.len(), 1);
        assert!(
            (painted[0].0 - xs[1]).abs() < 1.5,
            "{painted:?} from {}",
            xs[1]
        );
        type_text(&mut engine, "-");
        assert_eq!(engine.value(t), Ok(Some("a-ef".to_owned())));
        // Shift with a press: from the caret, after "-", to the end.
        pointer(&mut engine, PointerKind::Down, 290.0, SHIFT);
        pointer(&mut engine, PointerKind::Up, 290.0, SHIFT);
        press(&mut engine, Key::Delete);
        assert_eq!(engine.value(t), Ok(Some("a-".to_owned())));
        // A move with nothing pressed selects nothing.
        pointer(&mut engine, PointerKind::Move, 2.0, Modifiers::default());
        type_text(&mut engine, "!");
        assert_eq!(engine.value(t), Ok(Some("a-!".to_owned())));
    }

    #[test]
    fn copy_cut_and_paste_ask_the_clipboard_and_paste_types_its_text() {
        use crate::messages::{ClipboardRequest, Key};
        let command = |engine: &mut Engine, letter: &str| {
            press_with(engine, Key::Character(letter.to_owned()), CONTROL);
            engine.take_clipboard()
        };
        let mut engine = verifying(
            "<input id=t value=abcdef><input id=s type=password value=gizli><button>b</button>",
        );
        let (t, s) = (
            engine.query(None, "#t").unwrap().unwrap(),
            engine.query(None, "#s").unwrap().unwrap(),
        );
        press(&mut engine, Key::Tab);
        // Nothing selected: nothing to copy or cut.
        assert_eq!(command(&mut engine, "c"), None);
        assert_eq!(command(&mut engine, "x"), None);
        press_with(&mut engine, Key::ArrowLeft, SHIFT);
        press_with(&mut engine, Key::ArrowLeft, SHIFT);
        assert_eq!(
            command(&mut engine, "c"),
            Some(ClipboardRequest::Write("ef".to_owned()))
        );
        assert_eq!(
            engine.value(t),
            Ok(Some("abcdef".to_owned())),
            "copied, not cut"
        );
        assert_eq!(
            command(&mut engine, "x"),
            Some(ClipboardRequest::Write("ef".to_owned()))
        );
        assert_eq!(engine.value(t), Ok(Some("abcd".to_owned())));
        // Paste asks for the clipboard; what it holds is typed in at the
        // selection, an input event.
        press(&mut engine, Key::Home);
        press_with(&mut engine, Key::ArrowRight, SHIFT);
        assert_eq!(command(&mut engine, "v"), Some(ClipboardRequest::Read));
        let kinds: Vec<EventKind> = engine
            .paste("X\nY")
            .into_iter()
            .map(|event| event.kind)
            .collect();
        assert_eq!(kinds, [EventKind::Input]);
        assert_eq!(
            engine.value(t),
            Ok(Some("XYbcd".to_owned())),
            "an input drops line breaks"
        );
        let (prepared, _) = engine.prepare();
        assert_eq!(engine.verify(), Ok(()));
        assert!(caret(&prepared.unwrap()).is_some());
        // A password is never copied or cut.
        press(&mut engine, Key::Tab);
        press_with(&mut engine, Key::Character("a".to_owned()), CONTROL);
        assert_eq!(command(&mut engine, "c"), None);
        assert_eq!(command(&mut engine, "x"), None);
        assert_eq!(engine.value(s), Ok(Some("gizli".to_owned())));
        // With no field focused, a paste types nothing.
        press(&mut engine, Key::Tab);
        assert_eq!(engine.paste("z"), Vec::new());
    }

    #[test]
    fn leaving_a_field_the_user_changed_is_a_change_event() {
        use crate::messages::Key;
        let mut engine = verifying("<input id=t value=a><input id=u value=b>");
        press(&mut engine, Key::Tab);
        // Not changed: no change event.
        assert_eq!(
            press(&mut engine, Key::Tab),
            [
                EventKind::KeyDown,
                EventKind::Blur,
                EventKind::Focus,
                EventKind::KeyUp
            ]
        );
        type_text(&mut engine, "x");
        assert_eq!(
            press(&mut engine, Key::Tab),
            [
                EventKind::KeyDown,
                EventKind::Change,
                EventKind::Blur,
                EventKind::Focus,
                EventKind::KeyUp
            ]
        );
        // Changed by the host, not the user: no change event.
        let u = engine.query(None, "#u").unwrap().unwrap();
        press(&mut engine, Key::Tab);
        engine.set_value(u, "host").unwrap();
        assert_eq!(
            press(&mut engine, Key::Tab),
            [
                EventKind::KeyDown,
                EventKind::Blur,
                EventKind::Focus,
                EventKind::KeyUp
            ]
        );
        // Changed and changed back: the value is as it was.
        type_text(&mut engine, "y");
        press(&mut engine, Key::Backspace);
        assert_eq!(
            press(&mut engine, Key::Tab),
            [
                EventKind::KeyDown,
                EventKind::Blur,
                EventKind::Focus,
                EventKind::KeyUp
            ]
        );
    }

    #[test]
    fn a_paragraph_moved_by_a_fraction_of_a_pixel_is_measured_again() {
        // Nothing in the paragraph's box changes, and Taffy does not lay it
        // out again; but its rounded width follows where it lands, and a
        // relative offset in percent follows the width.
        let mut engine = verifying(
            "<div id=g style='margin-left: 0.3px'><div style='width: 100px'>\
             <p style='width: 50.5px'>a <span style='position: relative; left: 50%'>b</span></p>\
             </div></div>",
        );
        let g = engine.query(None, "#g").unwrap().unwrap();
        for margin in ["0.6px", "0.2px", "0.9px", "0.4px"] {
            engine.set_style_property(g, "margin-left", margin).unwrap();
            boxes_laid_out(&mut engine);
        }
    }

    #[test]
    fn a_float_that_changes_moves_the_text_beside_it() {
        // Taffy's cache keys a box by its inputs, not by the floats around
        // it; the oracle checks that the boxes beside a changed float are
        // laid out again.
        let mut engine = verifying(
            "<div style='width: 200px'><div id=f style='float: left; width: 60px; height: 20px'></div>             <p>yanındaki metin uzun bir satır olarak akıyor</p><p id=q>ikinci paragraf</p></div>",
        );
        let f = engine.query(None, "#f").unwrap().unwrap();
        for height in ["60px", "5px", "100px"] {
            engine.set_style_property(f, "height", height).unwrap();
            boxes_laid_out(&mut engine);
        }
        engine.set_style_property(f, "float", "right").unwrap();
        boxes_laid_out(&mut engine);
    }

    #[test]
    fn another_image_known_already_lays_out_again() {
        let mut engine = Engine::new();
        engine.load_html("<img id=a src=a.png><img id=b src=b.png>");
        engine.resize(300, 200);
        engine.set_verifying(true);
        let (_, requests) = engine.prepare();
        for request in requests {
            // The same ratio: the style is the same, the natural size not.
            let size = if request.url == "a.png" {
                (2, 1)
            } else {
                (40, 20)
            };
            engine.complete_resource(&ResourceResponse {
                id: request.id,
                mime: "image/png".to_owned(),
                data: crate::resources::tests::png_of(size.0, size.1),
            });
        }
        boxes_laid_out(&mut engine);
        // Both have arrived: nothing arrives now, the box changes.
        let a = engine.query(None, "#a").unwrap().unwrap();
        engine.set_attr(a, "src", "b.png").unwrap();
        boxes_laid_out(&mut engine);
    }

    #[test]
    fn what_arrives_shapes_every_paragraph_again() {
        let mut engine = Engine::new();
        engine.load_html("<p>bir</p><p>iki</p><img src=a.png>");
        engine.resize(300, 200);
        engine.set_verifying(true);
        let (_, requests) = engine.prepare();
        let request = requests
            .iter()
            .find(|r| r.url == "a.png")
            .expect("a.png is asked for");
        engine.complete_resource(&ResourceResponse {
            id: request.id,
            mime: "image/png".to_owned(),
            data: crate::resources::tests::tiny_png(),
        });
        // Fonts may have arrived too: every paragraph, the image's
        // anonymous one with them.
        assert!(laid_out(&mut engine));
        assert_eq!(engine.stats().shaped, 3);
    }

    #[test]
    fn an_inline_element_is_painted_in_its_own_colour() {
        let engine =
            verifying("<p style='color: black'>x <span style='color: red'>kırmızı</span> y</p>");
        let (list, ..) = engine.last.as_ref().expect("verifying keeps the frame");
        let painted = |color: [u8; 4]| -> String {
            list.items
                .iter()
                .filter_map(|item| match item {
                    crate::list::DisplayItem::Glyphs(run) if run.color == color => {
                        Some(run.text.clone())
                    }
                    _ => None,
                })
                .collect()
        };
        assert_eq!(painted([255, 0, 0, 255]).trim(), "kırmızı");
        assert_eq!(painted([0, 0, 0, 255]).replace(' ', ""), "xy");
    }

    #[test]
    fn a_frame_that_only_repaints_keeps_the_layout() {
        let mut engine = verifying(
            "<style>li:hover { color: red } .on { background: yellow }</style>             <p id=p>bir <span id=s style='background: #eee'>iki</span> üç</p>             <ul><li id=li>dört</li></ul>",
        );
        let find = |engine: &Engine, selector| engine.query(None, selector).unwrap().unwrap();
        let (p, s, li) = (
            find(&engine, "#p"),
            find(&engine, "#s"),
            find(&engine, "#li"),
        );
        // A text colour (B13), a block's background, a class.
        engine.set_style_property(p, "color", "blue").unwrap();
        assert!(engine.prepare().0.is_some());
        assert_eq!(engine.verify(), Ok(()));
        assert_eq!(engine.stats().laid_out, 0);
        // The kept text is painted in the frame's colour.
        let (list, ..) = engine.last.as_ref().expect("verifying keeps the frame");
        let blue = list.items.iter().any(|item| {
            matches!(item, crate::list::DisplayItem::Glyphs(run)
                if run.text.contains("bir") && run.color == [0, 0, 255, 255])
        });
        assert!(blue, "the text is not blue");
        engine.set_attr(li, "class", "on").unwrap();
        assert!(!laid_out(&mut engine));
        // An inline background that was painted before.
        engine.set_style_property(s, "background", "red").unwrap();
        assert!(!laid_out(&mut engine));
        // The pointer over an element whose colour follows it.
        let li_box = engine.node_box(li).unwrap().unwrap();
        engine.pointer(&PointerInput {
            kind: PointerKind::Move,
            x: li_box.x + 2.0,
            y: li_box.y + 2.0,
            button: PointerButton::Primary,
            modifiers: Modifiers::default(),
        });
        assert!(!laid_out(&mut engine));
    }

    #[test]
    fn a_colour_that_splits_the_text_otherwise_lays_it_out_again() {
        // A colour splits glyph runs, and fonts are picked per run: a
        // colour may change without layout only where the text stays split
        // as it was.
        let mut engine = verifying("<p>bir <span id=s>iki</span> üç</p>");
        let s = engine.query(None, "#s").unwrap().unwrap();
        // Like its neighbours before, unlike them now.
        engine.set_style_property(s, "color", "red").unwrap();
        assert!(laid_out(&mut engine));
        // Unlike them before and after.
        engine.set_style_property(s, "color", "blue").unwrap();
        assert!(!laid_out(&mut engine));
        // Like them again.
        engine.set_style_property(s, "color", "black").unwrap();
        assert!(laid_out(&mut engine));
    }

    #[test]
    fn a_joiner_shaped_with_its_neighbour_keeps_its_colour() {
        // The joiner at the start of the span shapes with the letter before
        // it, so the run in the span's colour holds text of the paragraph's:
        // it is still painted in the span's colour.
        let engine = verifying(
            "<div dir=rtl style='font-size: 40px'>\u{639}\u{200d}<span style='color: blue'>\u{200d}\u{639}\u{200d}</span>\u{200d}\u{639}</div>",
        );
        let (list, ..) = engine.last.as_ref().expect("verifying keeps the frame");
        let colours: Vec<(String, [u8; 4])> = list
            .items
            .iter()
            .filter_map(|item| match item {
                crate::list::DisplayItem::Glyphs(run) => Some((run.text.clone(), run.color)),
                _ => None,
            })
            .collect();
        let (black, blue) = ([0, 0, 0, 255], [0, 0, 255, 255]);
        assert_eq!(
            colours,
            [
                ("\u{639}".to_owned(), black),
                ("\u{200d}".to_owned(), blue),
                ("\u{200d}\u{639}\u{200d}".to_owned(), black)
            ]
        );
    }

    #[test]
    fn a_frame_that_changes_the_layout_lays_out_again() {
        let mut engine =
            verifying("<p id=p lang=en>bir <span id=s>iki</span></p><img id=img src=a.png>");
        let find = |engine: &Engine, selector| engine.query(None, selector).unwrap().unwrap();
        let (p, s, img) = (
            find(&engine, "#p"),
            find(&engine, "#s"),
            find(&engine, "#img"),
        );
        engine.set_style_property(p, "width", "50px").unwrap();
        assert!(laid_out(&mut engine));
        // An inline background where none was painted: the paragraph gets
        // a decoration.
        engine.set_style_property(s, "background", "red").unwrap();
        assert!(laid_out(&mut engine));
        // Hidden: its decoration goes.
        engine
            .set_style_property(s, "visibility", "hidden")
            .unwrap();
        assert!(laid_out(&mut engine));
        engine.set_text(s, "üç").unwrap();
        assert!(laid_out(&mut engine));
        // A text node's data, its element's children unchanged.
        let text = engine.child_at(s, 0).unwrap().unwrap();
        engine.set_text(text, "beş").unwrap();
        assert!(laid_out(&mut engine));
        // Attributes layout reads without styles: the language, the image.
        engine.set_attr(p, "lang", "tr").unwrap();
        assert!(laid_out(&mut engine));
        engine.set_attr(img, "src", "b.png").unwrap();
        let (_, requests) = engine.prepare();
        assert_eq!(engine.verify(), Ok(()));
        // An image arriving changes the layout without any change to the
        // document.
        let request = requests
            .iter()
            .find(|r| r.url == "b.png")
            .expect("b.png is asked for");
        engine.complete_resource(&ResourceResponse {
            id: request.id,
            mime: "image/png".to_owned(),
            data: crate::resources::tests::tiny_png(),
        });
        assert!(laid_out(&mut engine));
        // A viewport of another size.
        engine.resize(200, 200);
        assert!(laid_out(&mut engine));
    }

    #[test]
    fn the_deepest_document_runs_on_a_main_threads_stack() {
        // A stack overflow aborts the process: the test fails loudly, not
        // by a caught panic.
        let html = format!(
            "<body>{}derin{}",
            "<div>".repeat(5000),
            "</div>".repeat(5000)
        );
        std::thread::Builder::new()
            .stack_size(MAIN_THREAD_STACK)
            .spawn(move || {
                let mut engine = Engine::new();
                engine.load_html(&html);
                engine.resize(200, 100);
                let (prepared, _) = engine.prepare();
                assert!(prepared.is_some());
                let div = engine.query(None, "div").unwrap().unwrap();
                assert_eq!(engine.text(div).unwrap(), "derin");
                // Matching a descendant combinator walks every ancestor; the
                // parser's cap at 512 levels makes the rest siblings.
                let deeper = engine.query(None, "body div div div:not(:first-child)");
                assert!(matches!(deeper, Ok(Some(_))), "{deeper:?}");
                engine.pointer(&PointerInput {
                    kind: PointerKind::Move,
                    x: 10.0,
                    y: 10.0,
                    button: PointerButton::None,
                    modifiers: Modifiers::default(),
                });
                assert!(engine.inspect_at(10.0, 10.0).is_some());
                engine.set_text(div, "sığ").unwrap();
                let (prepared, _) = engine.prepare();
                assert!(prepared.is_some());
                engine.load_html("<p>sonra</p>");
            })
            .unwrap()
            .join()
            .unwrap();
    }

    #[test]
    fn every_frame_of_every_engine_is_prepared_on_one_thread() {
        // A thread per frame would leave Stylo's thread-local caches behind
        // each time; one thread keeps them for the next frame.
        let mut threads = Vec::new();
        for _ in 0..2 {
            let mut engine = Engine::new();
            engine.load_html("<p>Erk</p>");
            for width in [100, 120, 140] {
                engine.resize(width, 50);
                assert!(engine.prepare().0.is_some());
                threads.push(engine.frame_thread.expect("a frame was prepared"));
            }
        }
        assert!(
            threads.iter().all(|thread| *thread == threads[0]),
            "{threads:?}"
        );
        assert_ne!(threads[0], std::thread::current().id());
    }

    #[test]
    fn a_frame_is_prepared_only_after_a_change_that_shows() {
        let mut engine = Engine::new();
        engine.load_html("<p>Erk</p>");
        assert!(engine.prepare().0.is_none(), "no viewport yet");
        engine.resize(100, 50);
        assert!(engine.prepare().0.is_some());
        assert!(engine.prepare().0.is_none(), "nothing changed");
        let p = engine.query(None, "p").unwrap().unwrap();
        assert_eq!(engine.set_text(p + (1 << 32), "x"), Err(Status::StaleNode));
        assert!(
            engine.prepare().0.is_none(),
            "a failed change shows nothing"
        );
        engine.set_text(p, "Erk!").unwrap();
        assert!(engine.prepare().0.is_some());
    }

    #[test]
    fn a_removed_element_holds_no_state_the_next_input_reports() {
        // Focused, hovered and pressed, then removed: the next input must
        // not report it (a blur for a node the host can no longer use).
        let mut engine = Engine::new();
        engine.load_html(
            r#"<body style="margin: 0"><div id=a tabindex=0 style="height: 40px"></div><div id=b tabindex=0 style="height: 40px"></div>"#,
        );
        engine.resize(100, 100);
        engine.prepare();
        let a = engine.query(None, "#a").unwrap().unwrap();
        let tab = KeyInput {
            key: crate::messages::Key::Tab,
            state: crate::messages::KeyState::Down,
            modifiers: Modifiers::default(),
        };
        // The key event and what the key does by default.
        let press = |engine: &mut Engine| {
            let mut events: Vec<Event> = engine.key(&tab).into_iter().collect();
            events.extend(engine.key_default(&tab));
            events
        };
        let focused = press(&mut engine);
        assert!(focused.iter().any(|event| event.target == a), "{focused:?}");
        engine.pointer(&PointerInput {
            kind: PointerKind::Down,
            x: 10.0,
            y: 10.0,
            button: PointerButton::Primary,
            modifiers: Modifiers::default(),
        });
        engine.remove(a).unwrap();
        engine.prepare();
        let events = press(&mut engine);
        assert!(events.iter().all(|event| event.target != a), "{events:?}");
        let released = engine.pointer(&PointerInput {
            kind: PointerKind::Up,
            x: 10.0,
            y: 50.0,
            button: PointerButton::Primary,
            modifiers: Modifiers::default(),
        });
        assert!(
            released.iter().all(|event| event.target != a),
            "{released:?}"
        );
    }

    #[test]
    fn text_reads_as_text_content() {
        let mut engine = Engine::new();
        engine.load_html("<div id=a>bir <b>iki</b><!-- yok --> üç</div>");
        let a = engine.query(None, "#a").unwrap().unwrap();
        assert_eq!(engine.text(a).unwrap(), "bir iki üç");
        assert_eq!(engine.text(engine.root()).unwrap(), "");
        assert_eq!(engine.text(0), Err(Status::InvalidArgument));
        engine.load_html("<p>yeni</p>");
        assert_eq!(engine.text(a), Err(Status::StaleNode));
    }

    const FIELD: &str = "font: 20px sans-serif; border: 0; padding: 0; margin: 0";

    /// A focused field styled `style`, in a box that clips it, its frame
    /// made: the engine and that
    /// frame's display list.
    fn focused_field(style: &str) -> (Engine, Vec<crate::list::DisplayItem>) {
        let mut engine = verifying(&format!(
            "<body style='margin: 20px'><div style='overflow: hidden; padding: 50px'><input value=ab style='{FIELD}; {style}'></div><button>b</button>"
        ));
        assert_eq!(engine.caret_rect(), None, "no focus, no caret");
        press(&mut engine, crate::messages::Key::Tab);
        let (prepared, _) = engine.prepare();
        assert_eq!(engine.verify(), Ok(()));
        (engine, prepared.expect("a frame").list.items)
    }

    #[test]
    fn the_caret_rect_is_where_the_caret_is_painted_and_goes_with_the_focus() {
        let (mut engine, items) = focused_field("");
        let rect = engine.caret_rect().expect("a caret");
        let painted = items
            .iter()
            .find_map(|item| match item {
                crate::list::DisplayItem::Rect {
                    x,
                    y,
                    width: 1.0,
                    height,
                    ..
                } => Some(CaretRect {
                    x: *x,
                    y: *y,
                    width: 1.0,
                    height: *height,
                }),
                _ => None,
            })
            .expect("a painted caret");
        assert_eq!(rect, painted);
        // At the end of "ab", on the line of a 20px font.
        assert!(rect.x > 30.0 && rect.height > 15.0, "{rect:?}");
        // Blinking off, the caret is not painted but is still there.
        engine.set_time(CARET_BLINK_NS);
        let (prepared, _) = engine.prepare();
        assert_eq!(engine.verify(), Ok(()));
        assert_eq!(caret(&prepared.expect("a frame")), None);
        assert_eq!(engine.caret_rect(), Some(rect));
        // Leaving the field, it goes.
        press(&mut engine, crate::messages::Key::Tab);
        assert!(engine.prepare().0.is_some());
        assert_eq!(engine.caret_rect(), None);
    }

    const CARET_BLINK_NS: u64 = 500_000_000;

    /// Whether `items` paints `wanted` inside a transform: after a push of
    /// one that is not yet popped.
    fn inside_a_transform(
        items: &[crate::list::DisplayItem],
        wanted: impl Fn(&crate::list::DisplayItem) -> bool,
    ) -> bool {
        let mut open = 0;
        for item in items {
            match item {
                crate::list::DisplayItem::PushTransform(_) => open += 1,
                crate::list::DisplayItem::PopTransform => open -= 1,
                item if wanted(item) => return open > 0,
                _ => {}
            }
        }
        panic!("not painted")
    }

    fn is_caret(item: &crate::list::DisplayItem) -> bool {
        matches!(item, crate::list::DisplayItem::Rect { width: 1.0, .. })
    }

    fn is_selection(item: &crate::list::DisplayItem) -> bool {
        matches!(item, crate::list::DisplayItem::Rect { color, .. } if color[3] == 90)
    }

    #[test]
    fn a_transformed_fields_caret_is_painted_and_reported_where_the_field_went() {
        let (plain, items) = focused_field("");
        let at = plain.caret_rect().expect("a caret");
        assert!(!inside_a_transform(&items, is_caret));
        // Moved: the caret goes with it, painted in the field's transform.
        let (mut moved, items) = focused_field("transform: translate(40px, 30px)");
        let rect = moved.caret_rect().expect("a caret");
        assert!(
            (rect.x - at.x - 40.0).abs() < 0.01 && (rect.y - at.y - 30.0).abs() < 0.01,
            "{rect:?} from {at:?}"
        );
        assert_eq!((rect.width, rect.height), (at.width, at.height));
        assert!(inside_a_transform(&items, is_caret));
        // So is the selection.
        press_with(
            &mut moved,
            crate::messages::Key::Character("a".to_owned()),
            CONTROL,
        );
        let (prepared, _) = moved.prepare();
        assert_eq!(moved.verify(), Ok(()));
        assert!(inside_a_transform(
            &prepared.expect("a frame").list.items,
            is_selection
        ));
        // Turned a quarter: the caret lies across, and its box with it.
        let (turned, _) = focused_field("transform: rotate(90deg)");
        let rect = turned.caret_rect().expect("a caret");
        assert!(
            (rect.width - at.height).abs() < 0.01 && (rect.height - 1.0).abs() < 0.01,
            "{rect:?} from {at:?}"
        );
    }

    /// The text a frame paints in blue, its runs joined, and the underlines
    /// it draws: rectangles a pixel high in that blue.
    fn shown(prepared: &Prepared) -> (String, usize) {
        let text = prepared
            .list
            .items
            .iter()
            .filter_map(|item| match item {
                crate::list::DisplayItem::Glyphs(run) if run.color == [0, 0, 255, 255] => {
                    Some(run.text.as_str())
                }
                _ => None,
            })
            .collect();
        let underlines = prepared
            .list
            .items
            .iter()
            .filter(|item| {
                matches!(item, crate::list::DisplayItem::Rect { height: 1.0, width, color: [0, 0, 255, 255], .. } if *width > 1.0)
            })
            .count();
        (text, underlines)
    }

    /// A frame, checked against the oracle.
    fn frame(engine: &mut Engine) -> Prepared {
        let (prepared, _) = engine.prepare();
        assert_eq!(engine.verify(), Ok(()));
        prepared.expect("a frame")
    }

    const BLUE_FIELD: &str = "<input id=t value=ab style='color: rgb(0, 0, 255); font: 20px sans-serif'><button>b</button>";

    #[test]
    fn an_input_method_composes_at_the_caret_and_commits_into_the_value() {
        use crate::messages::Key;
        let mut engine = verifying(BLUE_FIELD);
        let t = engine.query(None, "#t").unwrap().unwrap();
        press(&mut engine, Key::Tab);
        press(&mut engine, Key::ArrowLeft);
        let before = caret(&frame(&mut engine)).expect("a caret");
        assert!(engine.takes_composition());
        // Shown and underlined at the caret, not in the value.
        assert_eq!(engine.compose("か", None), []);
        let prepared = frame(&mut engine);
        assert_eq!(shown(&prepared), ("aかb".to_owned(), 1));
        assert_eq!(engine.value(t), Ok(Some("ab".to_owned())));
        // The caret at the composition's end; the input method's window
        // at its start, where the caret was.
        let after = caret(&prepared).expect("a caret");
        assert!(after.0 > before.0 + 5.0, "{after:?} after {before:?}");
        assert_eq!(engine.caret_rect().map(|rect| rect.x), Some(before.0));
        // The caret inside it, where the input method puts it.
        engine.compose("かな", Some("か".len()));
        let prepared = frame(&mut engine);
        assert_eq!(shown(&prepared).0, "aかなb");
        let inside = caret(&prepared).expect("a caret");
        assert!((inside.0 - after.0).abs() < 1.0, "{inside:?} and {after:?}");
        // Keys are the input method's while it composes: none edits.
        assert_eq!(
            press(&mut engine, Key::Character("x".to_owned())),
            [EventKind::KeyDown, EventKind::KeyUp]
        );
        press(&mut engine, Key::Backspace);
        assert_eq!(engine.value(t), Ok(Some("ab".to_owned())));
        // Committed: typed in as a paste, an input event.
        let kinds: Vec<EventKind> = engine
            .commit_composition("仮名")
            .into_iter()
            .map(|event| event.kind)
            .collect();
        assert_eq!(kinds, [EventKind::Input]);
        assert_eq!(engine.value(t), Ok(Some("a仮名b".to_owned())));
        assert_eq!(shown(&frame(&mut engine)), ("a仮名b".to_owned(), 0));
        // Typing edits again, at the caret after what was committed.
        type_text(&mut engine, "!");
        assert_eq!(engine.value(t), Ok(Some("a仮名!b".to_owned())));
    }

    #[test]
    fn a_composition_takes_the_selections_place_and_ends_with_the_focus_or_a_press() {
        use crate::messages::Key;
        let mut engine = verifying(BLUE_FIELD);
        let t = engine.query(None, "#t").unwrap().unwrap();
        press(&mut engine, Key::Tab);
        press_with(&mut engine, Key::Character("a".to_owned()), CONTROL);
        // Starting over a selection deletes it, an input event.
        let kinds: Vec<EventKind> = engine
            .compose("k", None)
            .into_iter()
            .map(|event| event.kind)
            .collect();
        assert_eq!(kinds, [EventKind::Input]);
        assert_eq!(engine.value(t), Ok(Some(String::new())));
        assert_eq!(shown(&frame(&mut engine)), ("k".to_owned(), 1));
        // An empty composition ends it.
        engine.compose("", None);
        assert_eq!(shown(&frame(&mut engine)), (String::new(), 0));
        // The focus leaving takes it away; the value stays.
        engine.compose("k", None);
        frame(&mut engine);
        press(&mut engine, Key::Tab);
        assert_eq!(shown(&frame(&mut engine)), (String::new(), 0));
        // A press in the field ends it too.
        press(&mut engine, Key::Tab);
        engine.compose("k", None);
        let field = engine.node_box(t).unwrap().unwrap();
        click(&mut engine, (field.x + 2.0, field.y + field.height / 2.0));
        assert_eq!(shown(&frame(&mut engine)), (String::new(), 0));
        assert_eq!(engine.value(t), Ok(Some(String::new())));
    }

    #[test]
    fn a_press_past_a_composition_finds_its_place_in_the_value() {
        use crate::messages::Key;
        let mut engine = verifying(
            "<input id=t value=abcdef style='color: rgb(0, 0, 255); font: 20px sans-serif; border: 0; padding: 0; width: 290px'><button>b</button>",
        );
        let t = engine.query(None, "#t").unwrap().unwrap();
        press(&mut engine, Key::Tab);
        press(&mut engine, Key::Home);
        press(&mut engine, Key::ArrowRight);
        frame(&mut engine);
        // Where "c" ends, before anything is composed.
        for _ in 0..2 {
            press(&mut engine, Key::ArrowRight);
        }
        let after_c = caret(&frame(&mut engine)).expect("a caret").0;
        for _ in 0..2 {
            press(&mut engine, Key::ArrowLeft);
        }
        // Composed after "a", what follows moves right by its width.
        engine.compose("かな", None);
        let end = caret(&frame(&mut engine)).expect("a caret").0;
        let width = end - engine.caret_rect().expect("a caret").x;
        let y = engine.caret_rect().unwrap().y + 5.0;
        // A press where "c" now ends: there in the value, the composition
        // gone.
        click(&mut engine, (after_c + width + 0.5, y));
        frame(&mut engine);
        type_text(&mut engine, "!");
        assert_eq!(engine.value(t), Ok(Some("abc!def".to_owned())));
    }

    #[test]
    fn only_a_text_field_that_is_no_password_takes_a_composition() {
        use crate::messages::Key;
        let mut engine = verifying(
            "<input id=p type=password value=gizli style='color: rgb(255, 0, 0)'>\
             <input id=t placeholder=Adınız style='color: rgb(0, 0, 255)'>\
             <textarea id=a style='color: rgb(0, 0, 255)'></textarea><button>b</button>",
        );
        let (p, t, a) = (
            engine.query(None, "#p").unwrap().unwrap(),
            engine.query(None, "#t").unwrap().unwrap(),
            engine.query(None, "#a").unwrap().unwrap(),
        );
        assert!(!engine.takes_composition());
        assert_eq!(engine.compose("k", None), []);
        press(&mut engine, Key::Tab);
        assert!(!engine.takes_composition());
        assert_eq!(engine.compose("k", None), []);
        let lines = frame(&mut engine)
            .list
            .items
            .iter()
            .filter(|item| {
                matches!(item, crate::list::DisplayItem::Rect { height: 1.0, width, .. } if *width > 1.0)
            })
            .count();
        assert_eq!(lines, 0, "nothing composed, nothing underlined");
        // Text committed is typed, as in any field.
        engine.commit_composition("k");
        assert_eq!(engine.value(p), Ok(Some("gizlik".to_owned())));
        // A line takes no line break; the placeholder goes while it
        // composes.
        press(&mut engine, Key::Tab);
        assert!(engine.takes_composition());
        engine.compose("bir\niki", None);
        assert_eq!(shown(&frame(&mut engine)), ("biriki".to_owned(), 1));
        engine.commit_composition("bir\niki");
        assert_eq!(engine.value(t), Ok(Some("biriki".to_owned())));
        // A textarea keeps it.
        press(&mut engine, Key::Tab);
        engine.commit_composition("bir\niki");
        assert_eq!(engine.value(a), Ok(Some("bir\niki".to_owned())));
    }

    #[test]
    fn size_cols_and_rows_size_a_text_field_in_characters_and_lines() {
        const PLAIN: &str = "font: 16px monospace; line-height: 20px; border: 0; padding: 0";
        let mut engine = verifying(&format!(
            "<input id=a style='{PLAIN}'><input id=b size=40 style='{PLAIN}'>\
             <input id=c size=0 style='{PLAIN}'><input id=d size=' +5x' style='{PLAIN}'>\
             <input id=e type=checkbox size=40>\
             <textarea id=t cols=10 rows=3 style='{PLAIN}'></textarea>\
             <textarea id=u cols=-4 rows=two style='{PLAIN}'></textarea>"
        ));
        let size = |engine: &Engine, id: &str| {
            let node = engine.query(None, &format!("#{id}")).unwrap().unwrap();
            let found = engine.node_box(node).unwrap().unwrap();
            (found.width, found.height)
        };
        let (twenty, _) = size(&engine, "a");
        // Twenty characters by default, as many as `size` says if it is a
        // positive integer (layout rounds to whole pixels).
        assert!(twenty > 100.0, "{twenty}");
        assert!((size(&engine, "b").0 - 2.0 * twenty).abs() < 1.0);
        assert_eq!(size(&engine, "c").0, twenty);
        assert!((size(&engine, "d").0 - twenty / 4.0).abs() < 1.0);
        // Not on a checkbox: its natural size, not forty characters
        // (M5.10).
        assert_eq!(size(&engine, "e"), (13.0, 13.0));
        // A textarea: `cols` characters wide, `rows` lines high.
        let (width, height) = size(&engine, "t");
        assert!((width - twenty / 2.0).abs() < 1.0, "{width}");
        assert_eq!(height, 60.0);
        // Values that are no positive integer keep the defaults: twenty
        // characters, two lines.
        assert_eq!(size(&engine, "u"), (twenty, 40.0));
        // Set later, they size the field again; the frame is the oracle's.
        let t = engine.query(None, "#t").unwrap().unwrap();
        engine.set_attr(t, "rows", "5").unwrap();
        engine.set_attr(t, "cols", "20").unwrap();
        assert!(engine.prepare().0.is_some());
        assert_eq!(engine.verify(), Ok(()));
        assert_eq!(size(&engine, "t"), (twenty, 100.0));
        engine.remove_attr(t, "rows").unwrap();
        assert!(engine.prepare().0.is_some());
        assert_eq!(engine.verify(), Ok(()));
        assert_eq!(size(&engine, "t").1, 40.0);
    }

    #[test]
    fn a_presentational_attribute_set_later_restyles_its_element() {
        let mut engine = verifying("<div id=d style='height: 10px'>x</div>");
        let d = engine.query(None, "#d").unwrap().unwrap();
        engine.set_attr(d, "bgcolor", "#ff0000").unwrap();
        assert!(engine.prepare().0.is_some());
        assert_eq!(engine.verify(), Ok(()));
        let style = engine.computed_style(d).unwrap().unwrap();
        assert!(
            style.contains("background-color: rgb(255, 0, 0)"),
            "{style}"
        );
    }

    /// Press the primary button at `point` and let it go, as a host that
    /// prevents nothing: the events, and what each click does by default.
    fn press_at(engine: &mut Engine, (x, y): (f32, f32)) -> Vec<Event> {
        let mut events = Vec::new();
        for kind in [PointerKind::Down, PointerKind::Up] {
            for event in engine.pointer(&PointerInput {
                kind,
                x,
                y,
                button: PointerButton::Primary,
                modifiers: Modifiers::default(),
            }) {
                events.extend(deliver(engine, event));
            }
        }
        events
    }

    /// `event` dispatched by a host that prevents nothing, then what
    /// follows it, each the same way: all of them, in order.
    fn deliver(engine: &mut Engine, event: Event) -> Vec<Event> {
        let follow = engine.follow(&event, false);
        let mut events = vec![event];
        for next in follow {
            events.extend(deliver(engine, next));
        }
        events
    }

    /// The middle of `id`'s box.
    fn middle_of(engine: &Engine, id: u64) -> (f32, f32) {
        let found = engine.node_box(id).unwrap().unwrap();
        (found.x + found.width / 2.0, found.y + found.height / 2.0)
    }

    /// The focused element, else the body: where a key goes.
    fn focused(engine: &mut Engine) -> Option<u64> {
        engine
            .key(&KeyInput {
                key: crate::messages::Key::Other,
                state: crate::messages::KeyState::Up,
                modifiers: Modifiers::default(),
            })
            .map(|event| event.target)
    }

    fn query_id(engine: &Engine, id: &str) -> u64 {
        engine.query(None, &format!("#{id}")).unwrap().unwrap()
    }

    #[test]
    fn a_closed_details_shows_its_summary_alone_until_pressed_open() {
        use crate::messages::Key;
        let mut engine = verifying(
            "<details id=d><summary id=s>Özet</summary>çıplak metin<p id=p>paragraf</p>\
             <button id=b>iç</button></details><button id=after>sonra</button>",
        );
        let (d, s, p, b) = (
            query_id(&engine, "d"),
            query_id(&engine, "s"),
            query_id(&engine, "p"),
            query_id(&engine, "b"),
        );
        // A title makes a frame.
        engine.set_attr(d, "title", "t").unwrap();
        let (prepared, _) = engine.prepare();
        let text = painted_text(&prepared.unwrap_or_else(|| panic!("a frame")));
        assert!(
            text.contains("Özet") && !text.contains("çıplak") && !text.contains("iç"),
            "{text:?}"
        );
        // What it hides has no box and takes no focus: Tab goes from the
        // summary to the button after it.
        assert_eq!(engine.node_box(p), Ok(None));
        press(&mut engine, Key::Tab);
        assert_eq!(focused(&mut engine), Some(s));
        press(&mut engine, Key::Tab);
        assert_eq!(focused(&mut engine), Some(query_id(&engine, "after")));
        // A press on the summary opens it: a toggle event at the details.
        let at = middle_of(&engine, s);
        let events = press_at(&mut engine, at);
        let toggles: Vec<u64> = events
            .iter()
            .filter(|event| event.kind == EventKind::Toggle)
            .map(|event| event.target)
            .collect();
        assert_eq!(toggles, [d]);
        assert_eq!(engine.attr(d, "open"), Ok(Some(String::new())));
        let (prepared, _) = engine.prepare();
        assert_eq!(engine.verify(), Ok(()));
        let text = painted_text(&prepared.unwrap());
        assert!(
            text.contains("çıplak metin") && text.contains("paragraf"),
            "{text:?}"
        );
        assert!(engine.node_box(p).unwrap().is_some());
        // The press focused the summary; what it shows takes the focus now.
        assert_eq!(focused(&mut engine), Some(s));
        press(&mut engine, Key::Tab);
        assert_eq!(focused(&mut engine), Some(b));
        // From the keyboard: Enter on the focused summary is a click, which
        // closes it.
        press_with(&mut engine, Key::Tab, SHIFT);
        assert_eq!(focused(&mut engine), Some(s));
        let input = KeyInput {
            key: Key::Enter,
            state: crate::messages::KeyState::Down,
            modifiers: Modifiers::default(),
        };
        let clicks = engine.key_default(&input);
        assert_eq!(clicks.len(), 1);
        assert_eq!(clicks[0].kind, EventKind::Click);
        assert_eq!(engine.follow(&clicks[0], false).len(), 1);
        assert_eq!(engine.attr(d, "open"), Ok(None));
        assert!(engine.prepare().0.is_some());
        assert_eq!(engine.verify(), Ok(()));
        assert_eq!(engine.node_box(p), Ok(None));
    }

    #[test]
    fn opening_one_details_of_a_named_group_closes_the_others() {
        let mut engine = verifying(
            "<details id=a name=sss open><summary id=sa>A</summary>a</details>\
             <details id=b name=sss><summary id=sb>B</summary>b</details>\
             <details id=c name=baska open><summary>C</summary>c</details>",
        );
        let (a, b, c) = (
            query_id(&engine, "a"),
            query_id(&engine, "b"),
            query_id(&engine, "c"),
        );
        let at = middle_of(&engine, query_id(&engine, "sb"));
        let events = press_at(&mut engine, at);
        let mut toggles: Vec<u64> = events
            .iter()
            .filter(|event| event.kind == EventKind::Toggle)
            .map(|event| event.target)
            .collect();
        toggles.sort_unstable();
        let mut expected = [a, b];
        expected.sort_unstable();
        assert_eq!(toggles, expected);
        assert_eq!(engine.attr(a, "open"), Ok(None));
        assert_eq!(engine.attr(b, "open"), Ok(Some(String::new())));
        // Another name is another group.
        assert_eq!(engine.attr(c, "open"), Ok(Some(String::new())));
        assert!(engine.prepare().0.is_some());
        assert_eq!(engine.verify(), Ok(()));
        // Closing one opens nothing.
        let at = middle_of(&engine, query_id(&engine, "sb"));
        press_at(&mut engine, at);
        assert_eq!(engine.attr(a, "open"), Ok(None));
        assert_eq!(engine.attr(b, "open"), Ok(None));
    }

    #[test]
    fn a_link_in_a_summary_is_pressed_without_toggling_its_details() {
        let mut engine = verifying(
            "<style>a, b { display: inline-block }</style>\
             <details id=d><summary><a id=l href=#>bağlantı</a> ve metin <b id=t>kalın</b></summary>x</details>",
        );
        let d = query_id(&engine, "d");
        let at = middle_of(&engine, query_id(&engine, "l"));
        press_at(&mut engine, at);
        assert_eq!(engine.attr(d, "open"), Ok(None));
        // Text inside the summary toggles it.
        let at = middle_of(&engine, query_id(&engine, "t"));
        press_at(&mut engine, at);
        assert_eq!(engine.attr(d, "open"), Ok(Some(String::new())));
    }

    /// The disclosure markers a frame paints: a border with one side in
    /// colour, which side, and its colour.
    fn markers(prepared: &Prepared) -> Vec<(usize, crate::color::Rgba)> {
        prepared
            .list
            .items
            .iter()
            .filter_map(|item| match item {
                crate::list::DisplayItem::Border { colors, .. } => {
                    let shown: Vec<usize> = (0..4).filter(|side| colors[*side][3] != 0).collect();
                    (shown.len() == 1).then(|| (shown[0], colors[shown[0]]))
                }
                _ => None,
            })
            .collect()
    }

    #[test]
    fn a_summarys_marker_points_aside_closed_and_down_open() {
        let mut engine = verifying(
            "<style>details { color: rgb(255, 0, 0) } details:open { color: rgb(0, 0, 255) }</style>\
             <details id=d><summary>özet</summary>x</details>\
             <details><summary style='list-style: none'>işaretsiz</summary>y</details>\
             <details><summary style='list-style-position: outside'>dışarıda</summary>z</details>",
        );
        let d = query_id(&engine, "d");
        // Closed: the left side, a triangle pointing right, in the text's
        // colour; none where `list-style` is none, nor outside, which is not
        // drawn yet. (A title makes a frame.)
        engine.set_attr(d, "title", "t").unwrap();
        let (prepared, _) = engine.prepare();
        assert_eq!(markers(&prepared.unwrap()), [(3, [255, 0, 0, 255])]);
        // Open: the top side, pointing down; `:open` matched.
        engine.set_attr(d, "open", "").unwrap();
        let (prepared, _) = engine.prepare();
        assert_eq!(engine.verify(), Ok(()));
        assert_eq!(markers(&prepared.unwrap()), [(0, [0, 0, 255, 255])]);
    }

    #[test]
    fn open_set_by_the_host_shows_what_a_details_without_a_summary_hides() {
        // No summary: no style follows `open`, only what has a box.
        let mut engine = verifying("<details id=d>çıplak<p id=p>paragraf</p></details>");
        let (d, p) = (query_id(&engine, "d"), query_id(&engine, "p"));
        assert_eq!(engine.node_box(p), Ok(None));
        engine.set_attr(d, "open", "").unwrap();
        assert!(engine.prepare().0.is_some());
        assert_eq!(engine.verify(), Ok(()));
        assert!(engine.node_box(p).unwrap().is_some());
        engine.remove_attr(d, "open").unwrap();
        assert!(engine.prepare().0.is_some());
        assert_eq!(engine.verify(), Ok(()));
        assert_eq!(engine.node_box(p), Ok(None));
    }

    /// A page of popovers, its buttons boxes of their own (Erk draws no
    /// button yet: M5.10).
    fn popover_page(html: &str) -> Engine {
        verifying(&format!(
            "<style>button {{ display: inline-block }}</style>{html}"
        ))
    }

    /// Escape pressed and let go, as a host that prevents nothing: the
    /// events, and what follows each.
    fn escape(engine: &mut Engine) -> Vec<Event> {
        let mut events = Vec::new();
        for state in [
            crate::messages::KeyState::Down,
            crate::messages::KeyState::Up,
        ] {
            let input = KeyInput {
                key: crate::messages::Key::Escape,
                state,
                modifiers: Modifiers::default(),
            };
            events.extend(engine.key(&input));
            for event in engine.key_default(&input) {
                events.extend(deliver(engine, event));
            }
        }
        events
    }

    /// The `beforetoggle` and `toggle` events among `events`: what
    /// popovers did.
    fn toggles(events: &[Event]) -> Vec<(EventKind, u64)> {
        events
            .iter()
            .filter(|event| matches!(event.kind, EventKind::BeforeToggle | EventKind::Toggle))
            .map(|event| (event.kind, event.target))
            .collect()
    }

    /// A press in the middle of `id`'s box, as [`press_at`].
    fn press_on(engine: &mut Engine, id: u64) -> Vec<Event> {
        let at = middle_of(engine, id);
        press_at(engine, at)
    }

    /// The open popovers, in document order.
    fn open_popovers(engine: &Engine) -> Vec<u64> {
        engine.query_all(None, ":popover-open").unwrap()
    }

    /// Make a frame and check it against the oracle.
    fn checked_frame(engine: &mut Engine) -> Prepared {
        let (prepared, _) = engine.prepare();
        assert_eq!(engine.verify(), Ok(()));
        prepared.unwrap_or_else(|| panic!("a frame"))
    }

    /// A primary press at `at` and its release, the events as they come.
    fn press_events(engine: &mut Engine, at: (f32, f32)) -> Vec<Vec<Event>> {
        [PointerKind::Down, PointerKind::Up]
            .into_iter()
            .map(|kind| {
                engine.pointer(&PointerInput {
                    kind,
                    x: at.0,
                    y: at.1,
                    button: PointerButton::Primary,
                    modifiers: Modifiers::default(),
                })
            })
            .collect()
    }

    #[test]
    fn a_popovers_button_opens_it_above_the_page_in_the_middle_and_closes_it() {
        let mut engine = popover_page(
            "<style>body { margin: 0 } #cover { position: relative; z-index: 99; \
             height: 300px; background: red }</style>\
             <button id=b popovertarget=p>menü</button><div id=cover></div>\
             <div id=p popover>içerik</div>",
        );
        let (b, p) = (query_id(&engine, "b"), query_id(&engine, "p"));
        assert_eq!(engine.node_box(p), Ok(None));
        let events = press_on(&mut engine, b);
        // Asked, then opened.
        assert_eq!(
            toggles(&events),
            [(EventKind::BeforeToggle, p), (EventKind::Toggle, p)]
        );
        assert_eq!(open_popovers(&engine), [p]);
        let text = painted_text(&checked_frame(&mut engine));
        assert!(text.ends_with("içerik"), "{text:?}");
        // In the middle of the viewport, as wide as what it holds, above
        // the cover and its z-index.
        let found = engine.node_box(p).unwrap().unwrap();
        assert!(
            (found.x * 2.0 + found.width - 300.0).abs() < 1.0,
            "{found:?}"
        );
        assert!(
            (found.y * 2.0 + found.height - 200.0).abs() < 1.0,
            "{found:?}"
        );
        assert!(found.width < 100.0, "{found:?}");
        assert_eq!(engine.inspect_at(150.0, 100.0), Some(p));
        // The button again closes it; the press on its button is not a
        // press outside it.
        let events = press_on(&mut engine, b);
        assert_eq!(
            toggles(&events),
            [(EventKind::BeforeToggle, p), (EventKind::Toggle, p)]
        );
        assert!(open_popovers(&engine).is_empty());
        checked_frame(&mut engine);
        assert_eq!(engine.node_box(p), Ok(None));
    }

    #[test]
    fn a_press_outside_or_escape_closes_auto_popovers_from_the_top() {
        let mut engine = popover_page(
            "<style>body { margin: 0 } [popover] { padding: 20px }</style>\
             <button id=ba popovertarget=a>a</button>\
             <button id=bm popovertarget=m>m</button>\
             <div id=a popover><button id=bc popovertarget=c>c</button></div>\
             <div id=c popover=bogus>c</div>\
             <div id=m popover=manual>m</div>",
        );
        let id = |name: &str| query_id(&engine, name);
        let (ba, bm, a, bc, c, m) = (id("ba"), id("bm"), id("a"), id("bc"), id("c"), id("m"));
        press_on(&mut engine, ba);
        checked_frame(&mut engine);
        // A press that starts in `a` and ends outside it is no press
        // outside: it stays open.
        let inside = {
            let found = engine.node_box(a).unwrap().unwrap();
            (found.x + 2.0, found.y + 2.0)
        };
        for (kind, at) in [
            (PointerKind::Down, inside),
            (PointerKind::Up, (290.0, 190.0)),
        ] {
            engine.pointer(&PointerInput {
                kind,
                x: at.0,
                y: at.1,
                button: PointerButton::Primary,
                modifiers: Modifiers::default(),
            });
        }
        assert_eq!(open_popovers(&engine), [a]);
        // An unknown value is manual: a press outside leaves it open.
        press_on(&mut engine, bc);
        checked_frame(&mut engine);
        assert_eq!(open_popovers(&engine), [a, c]);
        press_at(&mut engine, (290.0, 190.0));
        assert_eq!(open_popovers(&engine), [c]);
        press_on(&mut engine, ba);
        checked_frame(&mut engine);
        press_on(&mut engine, bc);
        checked_frame(&mut engine);
        assert_eq!(open_popovers(&engine), [a]);
        engine.set_attr(c, "popover", "auto").unwrap();
        // A press on another button is outside `a`: it closes, then the
        // manual popover opens.
        let events = press_on(&mut engine, bm);
        assert_eq!(
            toggles(&events),
            [
                (EventKind::BeforeToggle, a),
                (EventKind::Toggle, a),
                (EventKind::BeforeToggle, m),
                (EventKind::Toggle, m),
            ]
        );
        checked_frame(&mut engine);
        // A manual popover stays: neither a press outside nor Escape
        // closes it.
        press_at(&mut engine, (290.0, 190.0));
        assert!(toggles(&escape(&mut engine)).is_empty());
        assert_eq!(open_popovers(&engine), [m]);
        // `a` again, above `m`; a button in it opens `c`, whose ancestor it
        // is through the button: it stays.
        press_on(&mut engine, ba);
        checked_frame(&mut engine);
        let events = press_on(&mut engine, bc);
        assert_eq!(
            toggles(&events),
            [(EventKind::BeforeToggle, c), (EventKind::Toggle, c)]
        );
        checked_frame(&mut engine);
        assert_eq!(open_popovers(&engine), [a, c, m]);
        // Escape closes the top one, then the next.
        assert_eq!(
            toggles(&escape(&mut engine)),
            [(EventKind::BeforeToggle, c), (EventKind::Toggle, c)]
        );
        assert_eq!(open_popovers(&engine), [a, m]);
        checked_frame(&mut engine);
        assert_eq!(toggles(&escape(&mut engine)).len(), 2);
        assert_eq!(open_popovers(&engine), [m]);
        // Both auto ones again; a press outside closes both, the top one
        // first.
        press_on(&mut engine, ba);
        checked_frame(&mut engine);
        press_on(&mut engine, bc);
        checked_frame(&mut engine);
        let events = press_at(&mut engine, (290.0, 190.0));
        assert_eq!(
            toggles(&events),
            [
                (EventKind::BeforeToggle, c),
                (EventKind::Toggle, c),
                (EventKind::BeforeToggle, a),
                (EventKind::Toggle, a),
            ]
        );
        assert_eq!(open_popovers(&engine), [m]);
        checked_frame(&mut engine);
    }

    #[test]
    fn a_prevented_beforetoggle_keeps_a_popover_closed() {
        let mut engine =
            popover_page("<button id=b popovertarget=p>b</button><div id=p popover>p</div>");
        let at = middle_of(&engine, query_id(&engine, "b"));
        let mut seen = Vec::new();
        for events in press_events(&mut engine, at) {
            for event in events {
                let mut queue = vec![event];
                while let Some(event) = queue.pop() {
                    let prevented = event.kind == EventKind::BeforeToggle;
                    seen.push(event.kind);
                    let mut follow = engine.follow(&event, prevented);
                    follow.reverse();
                    queue.extend(follow);
                }
            }
        }
        assert!(seen.contains(&EventKind::BeforeToggle), "{seen:?}");
        assert!(!seen.contains(&EventKind::Toggle), "{seen:?}");
        assert!(open_popovers(&engine).is_empty());
        // A click prevented asks nothing.
        let clicks = press_events(&mut engine, at).pop().unwrap();
        assert_eq!(clicks.len(), 1);
        assert!(engine.follow(&clicks[0], true).is_empty());
        assert!(open_popovers(&engine).is_empty());
    }

    #[test]
    fn the_focus_in_a_popover_closed_by_escape_goes_back_to_its_button() {
        use crate::messages::Key;
        let mut engine = popover_page(
            "<button id=b popovertarget=p>b</button>\
             <div id=p popover><button id=in>in</button></div><button id=after>after</button>",
        );
        let (b, inner) = (query_id(&engine, "b"), query_id(&engine, "in"));
        press_on(&mut engine, b);
        checked_frame(&mut engine);
        assert_eq!(focused(&mut engine), Some(b));
        press(&mut engine, Key::Tab);
        assert_eq!(focused(&mut engine), Some(inner));
        let kinds: Vec<EventKind> = escape(&mut engine)
            .iter()
            .filter(|event| !matches!(event.kind, EventKind::KeyDown | EventKind::KeyUp))
            .map(|event| event.kind)
            .collect();
        assert_eq!(
            kinds,
            [
                EventKind::BeforeToggle,
                EventKind::Blur,
                EventKind::Focus,
                EventKind::Toggle
            ]
        );
        assert_eq!(focused(&mut engine), Some(b));
        assert!(open_popovers(&engine).is_empty());
        checked_frame(&mut engine);
    }

    #[test]
    fn a_popover_moved_removed_or_made_another_kind_by_the_host_closes() {
        let mut engine = popover_page(
            "<button id=b popovertarget=p>b</button><div id=box style='transform: \
             translateX(40px); opacity: 0.5'><div id=p popover>p</div></div>",
        );
        let (b, p) = (query_id(&engine, "b"), query_id(&engine, "p"));
        let open = |engine: &mut Engine| {
            press_on(engine, b);
            let prepared = checked_frame(engine);
            assert_eq!(open_popovers(engine), [p]);
            prepared
        };
        // Laid out against the viewport, not its transformed ancestor, and
        // painted after its translucent one's group, outside it.
        let prepared = open(&mut engine);
        let found = engine.node_box(p).unwrap().unwrap();
        assert!(
            (found.x * 2.0 + found.width - 300.0).abs() < 1.0,
            "{found:?}"
        );
        let items = &prepared.list.items;
        let last_group = items
            .iter()
            .rposition(|item| matches!(item, crate::list::DisplayItem::PopOpacity))
            .unwrap();
        let last_text = items
            .iter()
            .rposition(|item| matches!(item, crate::list::DisplayItem::Glyphs(_)))
            .unwrap();
        assert!(last_text > last_group, "{items:?}");
        // Painted once: the button's text and its own.
        let runs = items
            .iter()
            .filter(|item| matches!(item, crate::list::DisplayItem::Glyphs(_)))
            .count();
        assert_eq!(runs, 2, "{items:?}");
        // Made manual: closed, with no event.
        engine.set_attr(p, "popover", "manual").unwrap();
        assert!(open_popovers(&engine).is_empty());
        checked_frame(&mut engine);
        engine.set_attr(p, "popover", "").unwrap();
        // Another value of the same state keeps it open.
        open(&mut engine);
        engine.set_attr(p, "popover", "auto").unwrap();
        assert_eq!(open_popovers(&engine), [p]);
        checked_frame(&mut engine);
        // Moved: closed, in a frame of its own, the move alone telling
        // the journal.
        let container = query_id(&engine, "box");
        let body = engine.parent(container).unwrap().unwrap();
        engine.insert(body, p, None).unwrap();
        assert!(open_popovers(&engine).is_empty());
        checked_frame(&mut engine);
        // Its ancestor removed: gone, and out of the top layer.
        engine.insert(container, p, None).unwrap();
        open(&mut engine);
        engine.remove(container).unwrap();
        assert!(open_popovers(&engine).is_empty());
        checked_frame(&mut engine);
        assert_eq!(engine.node_box(b).map(|found| found.is_some()), Ok(true));
    }

    #[test]
    fn a_buttons_action_says_what_it_does_and_some_buttons_do_nothing() {
        let mut engine = popover_page(
            "<style>body { margin: 0 } #a { inset: auto; top: 0; right: 0; margin: 0 } \
             #c { inset: auto; bottom: 0; right: 0; margin: 0 }</style>\
             <form><button id=submit popovertarget=a>s</button>\
             <button id=plain type=button popovertarget=a>p</button></form>\
             <button id=off disabled popovertarget=a>d</button>\
             <button id=show popovertarget=a popovertargetaction=show>show</button>\
             <div id=a popover><button id=bc popovertarget=c>c</button></div>\
             <div id=c popover><button id=hide popovertarget=a popovertargetaction=hide>h</button></div>",
        );
        let id = |name: &str| query_id(&engine, name);
        let (submit, plain, off, show, a, bc, c, hide) = (
            id("submit"),
            id("plain"),
            id("off"),
            id("show"),
            id("a"),
            id("bc"),
            id("c"),
            id("hide"),
        );
        // A form's submit button submits; a disabled one does nothing.
        for button in [submit, off] {
            assert!(toggles(&press_on(&mut engine, button)).is_empty());
        }
        press_on(&mut engine, plain);
        assert_eq!(open_popovers(&engine), [a]);
        checked_frame(&mut engine);
        // Show on an open one: nothing, and the press is in it through
        // its button, so it stays.
        assert!(toggles(&press_on(&mut engine, show)).is_empty());
        assert_eq!(open_popovers(&engine), [a]);
        press_on(&mut engine, bc);
        checked_frame(&mut engine);
        assert_eq!(open_popovers(&engine), [a, c]);
        // Hide `a` from inside `c`: what is above it closes first.
        let events = press_on(&mut engine, hide);
        assert_eq!(
            toggles(&events),
            [
                (EventKind::BeforeToggle, c),
                (EventKind::Toggle, c),
                (EventKind::BeforeToggle, a),
                (EventKind::Toggle, a),
            ]
        );
        assert!(open_popovers(&engine).is_empty());
        checked_frame(&mut engine);
    }

    #[test]
    fn the_popover_opened_last_is_on_top_and_takes_the_press() {
        let mut engine = popover_page(
            "<style>body { margin: 0 } [popover] { width: 100px; height: 60px; padding: 0 }</style>\
             <button id=ba popovertarget=a>a</button><button id=bb popovertarget=b>b</button>\
             <div id=a popover=manual>a</div><div id=b popover=manual>b</div>",
        );
        let (ba, bb, a, b) = (
            query_id(&engine, "ba"),
            query_id(&engine, "bb"),
            query_id(&engine, "a"),
            query_id(&engine, "b"),
        );
        // `b` first, then `a`: `a` is on top, though later in the document.
        press_on(&mut engine, bb);
        press_on(&mut engine, ba);
        let text = painted_text(&checked_frame(&mut engine));
        assert!(text.ends_with("ba"), "{text:?}");
        assert_eq!(engine.inspect_at(150.0, 100.0), Some(a));
        // Closed and opened again, `b` goes on top.
        press_on(&mut engine, bb);
        press_on(&mut engine, bb);
        checked_frame(&mut engine);
        assert_eq!(engine.inspect_at(150.0, 100.0), Some(b));
    }

    #[test]
    fn joining_the_top_layer_with_no_style_change_lays_it_out_again() {
        // An author rule keeps the popover shown: opening it changes no
        // style, only its containing block, the transformed box or the
        // viewport.
        let mut engine = popover_page(
            "<style>body { margin: 0 } [popover] { display: block; width: 50px; height: 20px; \
             padding: 0; border: 0 }</style><button id=b popovertarget=p>b</button>\
             <div style='transform: translateX(40px); width: 100px; height: 50px'>\
             <div id=p popover>p</div></div>",
        );
        let (b, p) = (query_id(&engine, "b"), query_id(&engine, "p"));
        let x = |engine: &Engine| engine.node_box(p).unwrap().unwrap().x;
        // Centred in the transformed box (the box query is before
        // transforms), then in the viewport.
        assert_eq!(x(&engine), 25.0);
        press_on(&mut engine, b);
        checked_frame(&mut engine);
        assert_eq!(x(&engine), 125.0);
        press_on(&mut engine, b);
        checked_frame(&mut engine);
        assert_eq!(x(&engine), 25.0);
    }

    #[test]
    fn an_auto_popover_opened_from_the_keyboard_closes_the_other() {
        use crate::messages::Key;
        let mut engine = popover_page(
            "<button id=ba popovertarget=a>a</button><button id=bb popovertarget=b>b</button>             <div id=a popover>a</div><div id=b popover>b</div>",
        );
        let (ba, a, b) = (
            query_id(&engine, "ba"),
            query_id(&engine, "a"),
            query_id(&engine, "b"),
        );
        press_on(&mut engine, ba);
        checked_frame(&mut engine);
        // No press outside: Tab to the other button and Enter. `b` is
        // asked first, then `a` closes, then `b` opens.
        press(&mut engine, Key::Tab);
        let input = KeyInput {
            key: Key::Enter,
            state: crate::messages::KeyState::Down,
            modifiers: Modifiers::default(),
        };
        let mut events = Vec::new();
        for event in engine.key_default(&input) {
            events.extend(deliver(&mut engine, event));
        }
        assert_eq!(
            toggles(&events),
            [
                (EventKind::BeforeToggle, b),
                (EventKind::BeforeToggle, a),
                (EventKind::Toggle, a),
                (EventKind::Toggle, b),
            ]
        );
        assert_eq!(open_popovers(&engine), [b]);
        checked_frame(&mut engine);
    }

    /// The kinds of `events` but key and pointer ones: what dialogs and
    /// the focus did.
    fn dialog_kinds(events: &[Event]) -> Vec<(EventKind, u64)> {
        events
            .iter()
            .filter(|event| !matches!(event.kind, EventKind::KeyDown | EventKind::KeyUp))
            .map(|event| (event.kind, event.target))
            .collect()
    }

    /// The colour of every rectangle filling the whole 300 × 200 viewport.
    fn viewport_fills(prepared: &Prepared) -> Vec<crate::color::Rgba> {
        prepared
            .list
            .items
            .iter()
            .filter_map(|item| match item {
                crate::list::DisplayItem::Rect {
                    width,
                    height,
                    color,
                    ..
                } if *width >= 300.0 && *height >= 200.0 => Some(*color),
                _ => None,
            })
            .collect()
    }

    #[test]
    fn a_modal_dialog_shows_above_an_inert_page_with_its_backdrop() {
        use crate::messages::Key;
        let mut engine = popover_page(
            "<style>body { margin: 0 } dialog::backdrop { background: rgb(0, 0, 255) } \
             #cover { position: relative; z-index: 9; height: 200px; background: red }</style>\
             <button id=outer>outer</button><div id=cover></div>\
             <dialog id=d><input id=field><button id=ok>ok</button></dialog>",
        );
        let id = |name: &str| query_id(&engine, name);
        let (outer, d, field, ok) = (id("outer"), id("d"), id("field"), id("ok"));
        press(&mut engine, Key::Tab);
        assert_eq!(focused(&mut engine), Some(outer));
        engine.show_modal_dialog(d).unwrap();
        assert_eq!(engine.query_all(None, ":modal").unwrap(), [d]);
        assert_eq!(engine.attr(d, "open"), Ok(Some(String::new())));
        // The focus goes to the first element in it that Tab visits.
        assert_eq!(focused(&mut engine), Some(field));
        let prepared = checked_frame(&mut engine);
        // In the middle of the viewport, above the cover, with the
        // backdrop under it, over the page.
        // (Boxes snap to whole pixels: a margin of 69.5 comes out 70.)
        let found = engine.node_box(d).unwrap().unwrap();
        assert!(
            (found.x * 2.0 + found.width - 300.0).abs() <= 1.0,
            "{found:?}"
        );
        assert!(
            (found.y * 2.0 + found.height - 200.0).abs() <= 1.0,
            "{found:?}"
        );
        assert_eq!(viewport_fills(&prepared).last(), Some(&[0, 0, 255, 255]));
        // The page behind is inert: a press on it is the dialog's, and
        // takes the focus nowhere outside.
        let events = press_at(&mut engine, (5.0, 5.0));
        let click = events
            .iter()
            .find(|event| event.kind == EventKind::Click)
            .unwrap();
        assert_eq!(click.target, d);
        assert_eq!(engine.inspect_at(5.0, 5.0), Some(d));
        assert_ne!(focused(&mut engine), Some(outer));
        // Tab goes round inside it.
        press_on(&mut engine, field);
        press(&mut engine, Key::Tab);
        assert_eq!(focused(&mut engine), Some(ok));
        press(&mut engine, Key::Tab);
        assert_eq!(focused(&mut engine), Some(field));
        // Closed by the host with a value: no backdrop, the page live, the
        // focus back on the button that had it.
        engine.close_dialog(d, Some("tamam")).unwrap();
        assert_eq!(engine.dialog_return_value(d), Ok("tamam".to_owned()));
        assert_eq!(engine.attr(d, "open"), Ok(None));
        assert_eq!(focused(&mut engine), Some(outer));
        let prepared = checked_frame(&mut engine);
        assert!(
            viewport_fills(&prepared)
                .iter()
                .all(|fill| *fill != [0, 0, 255, 255])
        );
        assert_eq!(engine.node_box(d), Ok(None));
        assert_eq!(engine.inspect_at(5.0, 5.0), Some(outer));
        // Closed again without a value: the value stays.
        engine.show_modal_dialog(d).unwrap();
        engine.close_dialog(d, None).unwrap();
        assert_eq!(engine.dialog_return_value(d), Ok("tamam".to_owned()));
        checked_frame(&mut engine);
    }

    #[test]
    fn escape_asks_a_modal_dialog_to_close_with_a_cancel_the_host_can_prevent() {
        let mut engine = popover_page(
            "<button id=b>b</button><dialog id=d><button id=p popovertarget=menu>menu</button>\
             <div id=menu popover>m</div></dialog><dialog id=fixed closedby=none>f</dialog>",
        );
        let id = |name: &str| query_id(&engine, name);
        let (d, p, menu, fixed) = (id("d"), id("p"), id("menu"), id("fixed"));
        engine.show_modal_dialog(d).unwrap();
        checked_frame(&mut engine);
        // Prevented: asked, and it stays.
        let mut seen = Vec::new();
        for state in [
            crate::messages::KeyState::Down,
            crate::messages::KeyState::Up,
        ] {
            let input = KeyInput {
                key: crate::messages::Key::Escape,
                state,
                modifiers: Modifiers::default(),
            };
            for event in engine.key_default(&input) {
                seen.push(event.kind);
                let prevented = event.kind == EventKind::Cancel;
                for next in engine.follow(&event, prevented) {
                    seen.push(next.kind);
                }
            }
        }
        assert_eq!(seen, [EventKind::Cancel]);
        assert_eq!(engine.query_all(None, ":modal").unwrap(), [d]);
        // A popover opened in it is closed first.
        press_on(&mut engine, p);
        checked_frame(&mut engine);
        assert_eq!(open_popovers(&engine), [menu]);
        assert_eq!(
            toggles(&escape(&mut engine)),
            [(EventKind::BeforeToggle, menu), (EventKind::Toggle, menu)]
        );
        // Then the dialog: cancel, the focus leaves it, close.
        let events = escape(&mut engine);
        let kinds = dialog_kinds(&events);
        assert_eq!(kinds.first(), Some(&(EventKind::Cancel, d)));
        assert_eq!(kinds.last(), Some(&(EventKind::Close, d)));
        assert!(engine.query_all(None, ":modal").unwrap().is_empty());
        assert_eq!(engine.attr(d, "open"), Ok(None));
        checked_frame(&mut engine);
        // One with `closedby=none` does not listen.
        engine.show_modal_dialog(fixed).unwrap();
        assert!(
            escape(&mut engine)
                .iter()
                .all(|event| !matches!(event.kind, EventKind::Cancel | EventKind::Close))
        );
        assert_eq!(engine.query_all(None, ":modal").unwrap(), [fixed]);
        checked_frame(&mut engine);
    }

    #[test]
    fn a_dialog_shown_without_modal_stays_in_the_page_and_leaves_it_live() {
        let mut engine = popover_page(
            "<style>body { margin: 0 } p { margin: 0; height: 50px }</style>\
             <p>önce</p><dialog id=d><button id=in>in</button></dialog>\
             <button id=after>after</button><div id=plain>x</div>",
        );
        let id = |name: &str| query_id(&engine, name);
        let (d, inner, after, plain) = (id("d"), id("in"), id("after"), id("plain"));
        engine.show_dialog(d).unwrap();
        assert_eq!(focused(&mut engine), Some(inner));
        // No input yet: the focus the host moved shows, as a script's
        // does in browsers.
        assert_eq!(engine.query_all(None, ":focus-visible").unwrap(), [inner]);
        checked_frame(&mut engine);
        assert!(engine.query_all(None, ":modal").unwrap().is_empty());
        // Where it would have been, across the page's width; nothing
        // inert, no backdrop.
        let found = engine.node_box(d).unwrap().unwrap();
        assert_eq!(found.y, 50.0);
        assert!(
            (found.x * 2.0 + found.width - 300.0).abs() < 1.0,
            "{found:?}"
        );
        press_on(&mut engine, after);
        assert_eq!(focused(&mut engine), Some(after));
        // Escape does not close it.
        assert!(dialog_kinds(&escape(&mut engine)).is_empty());
        assert_eq!(engine.attr(d, "open"), Ok(Some(String::new())));
        // Shown the other way, or not a dialog: refused.
        assert_eq!(engine.show_modal_dialog(d), Err(Status::InvalidArgument));
        assert_eq!(engine.show_dialog(d), Ok(()));
        assert_eq!(engine.show_dialog(plain), Err(Status::InvalidArgument));
        assert_eq!(
            engine.close_dialog(plain, None),
            Err(Status::InvalidArgument)
        );
        assert_eq!(
            engine.dialog_return_value(plain),
            Err(Status::InvalidArgument)
        );
        engine.close_dialog(d, None).unwrap();
        // After a press, it does not.
        press_on(&mut engine, after);
        engine.show_modal_dialog(d).unwrap();
        assert_eq!(focused(&mut engine), Some(inner));
        assert!(engine.query_all(None, ":focus-visible").unwrap().is_empty());
        assert_eq!(engine.show_dialog(d), Err(Status::InvalidArgument));
        checked_frame(&mut engine);
        // Outside the document: refused.
        let loose = engine.create_element("dialog").unwrap();
        assert_eq!(
            engine.show_modal_dialog(loose),
            Err(Status::InvalidArgument)
        );
    }

    #[test]
    fn a_modal_dialog_the_host_takes_open_from_or_moves_leaves_the_top_layer() {
        let mut engine = popover_page(
            "<style>body { margin: 0 }</style><button id=b>b</button>\
             <div id=box><dialog id=d>d</dialog></div>",
        );
        let (b, d) = (query_id(&engine, "b"), query_id(&engine, "d"));
        engine.show_modal_dialog(d).unwrap();
        checked_frame(&mut engine);
        engine.remove_attr(d, "open").unwrap();
        assert!(engine.query_all(None, ":modal").unwrap().is_empty());
        checked_frame(&mut engine);
        assert_eq!(engine.inspect_at(5.0, 5.0), Some(b));
        // Moved: out of the top layer, but still open in its new place.
        engine.show_modal_dialog(d).unwrap();
        checked_frame(&mut engine);
        let body = engine.parent(query_id(&engine, "box")).unwrap().unwrap();
        engine.insert(body, d, None).unwrap();
        assert!(engine.query_all(None, ":modal").unwrap().is_empty());
        assert_eq!(engine.attr(d, "open"), Ok(Some(String::new())));
        checked_frame(&mut engine);
        assert_eq!(engine.inspect_at(5.0, 5.0), Some(b));
    }

    #[test]
    fn the_host_shows_and_hides_popovers_without_events() {
        let mut engine = popover_page(
            "<div id=a popover>a<div id=inner popover>i</div></div><div id=b popover>b</div>\
             <div id=m popover=manual>m</div><p id=plain>p</p><dialog id=d popover>d</dialog>",
        );
        let id = |name: &str| query_id(&engine, name);
        let (a, inner, b, m, plain, d) =
            (id("a"), id("inner"), id("b"), id("m"), id("plain"), id("d"));
        engine.show_popover(m).unwrap();
        engine.show_popover(a).unwrap();
        // Its ancestor stays open.
        engine.show_popover(inner).unwrap();
        assert_eq!(open_popovers(&engine), [a, inner, m]);
        checked_frame(&mut engine);
        // Another auto one closes the others but the manual one.
        engine.show_popover(b).unwrap();
        assert_eq!(open_popovers(&engine), [b, m]);
        engine.show_popover(b).unwrap();
        checked_frame(&mut engine);
        // Hiding `a` again with `inner` open closes `inner` too.
        engine.show_popover(a).unwrap();
        engine.show_popover(inner).unwrap();
        engine.hide_popover(a).unwrap();
        assert_eq!(open_popovers(&engine), [m]);
        engine.hide_popover(a).unwrap();
        checked_frame(&mut engine);
        assert_eq!(engine.show_popover(plain), Err(Status::InvalidArgument));
        assert_eq!(engine.hide_popover(plain), Err(Status::InvalidArgument));
        // An open dialog cannot open as a popover; a modal one is not one.
        engine.show_dialog(d).unwrap();
        assert_eq!(engine.show_popover(d), Err(Status::InvalidArgument));
        engine.close_dialog(d, None).unwrap();
        engine.show_modal_dialog(d).unwrap();
        assert_eq!(engine.show_popover(d), Err(Status::InvalidArgument));
        assert_eq!(open_popovers(&engine), [m]);
        checked_frame(&mut engine);
    }

    #[test]
    fn a_dialog_focuses_what_has_autofocus_and_a_later_popover_stays_live() {
        let mut engine = popover_page(
            "<style>body { margin: 0 } #menu { inset: auto; top: 0; left: 0; margin: 0; \
             width: 60px; height: 30px; padding: 0 }</style>\
             <dialog id=d><button id=first>first</button><button id=chosen autofocus>c</button>\
             </dialog><div id=menu popover=manual><button id=item>item</button></div>",
        );
        let id = |name: &str| query_id(&engine, name);
        let (d, chosen, menu, item) = (id("d"), id("chosen"), id("menu"), id("item"));
        engine.show_modal_dialog(d).unwrap();
        assert_eq!(focused(&mut engine), Some(chosen));
        // A popover opened after the dialog is above it, and not inert:
        // a press reaches it, and its button takes the focus.
        engine.show_popover(menu).unwrap();
        checked_frame(&mut engine);
        assert_eq!(engine.inspect_at(10.0, 10.0), Some(item));
        press_on(&mut engine, item);
        assert_eq!(focused(&mut engine), Some(item));
        // Below the dialog it would be inert.
        engine.hide_popover(menu).unwrap();
        engine.close_dialog(d, None).unwrap();
        engine.show_popover(menu).unwrap();
        engine.show_modal_dialog(d).unwrap();
        checked_frame(&mut engine);
        assert_eq!(engine.inspect_at(10.0, 10.0), Some(d));
    }

    /// The kinds and targets of the `command`, `beforetoggle`, `toggle`,
    /// `cancel` and `close` events among `events`: what commands did.
    fn commands(events: &[Event]) -> Vec<(EventKind, u64)> {
        events
            .iter()
            .filter(|event| {
                matches!(
                    event.kind,
                    EventKind::Command
                        | EventKind::BeforeToggle
                        | EventKind::Toggle
                        | EventKind::Cancel
                        | EventKind::Close
                )
            })
            .map(|event| (event.kind, event.target))
            .collect()
    }

    /// The `command` event among `events`.
    fn command_event(events: &[Event]) -> &Event {
        events
            .iter()
            .find(|event| event.kind == EventKind::Command)
            .unwrap_or_else(|| panic!("a command event"))
    }

    /// A press on `id`, dispatched by a host that prevents the events of
    /// kind `prevent` and nothing else: every event, in order.
    fn press_preventing(engine: &mut Engine, id: u64, prevent: EventKind) -> Vec<Event> {
        fn deliver_preventing(engine: &mut Engine, event: Event, prevent: EventKind) -> Vec<Event> {
            let follow = engine.follow(&event, event.kind == prevent);
            let mut events = vec![event];
            for next in follow {
                events.extend(deliver_preventing(engine, next, prevent));
            }
            events
        }
        let (x, y) = middle_of(engine, id);
        let mut events = Vec::new();
        for kind in [PointerKind::Down, PointerKind::Up] {
            for event in engine.pointer(&PointerInput {
                kind,
                x,
                y,
                button: PointerButton::Primary,
                modifiers: Modifiers::default(),
            }) {
                events.extend(deliver_preventing(engine, event, prevent));
            }
        }
        events
    }

    #[test]
    fn a_buttons_command_opens_and_closes_popovers_after_a_command_event() {
        let mut engine = popover_page(
            "<style>#menu, #alt, #note { inset: auto; margin: 0; left: 0; width: 80px; \
             height: 20px; padding: 0 } #menu { top: 100px } #alt { top: 130px } \
             #note { top: 160px }</style>\
             <button id=t commandfor=menu command=toggle-popover>t</button>\
             <button id=s commandfor=note command=SHOW-Popover>s</button>\
             <button id=h commandfor=note command=hide-popover>h</button>\
             <div id=menu popover><button id=sub commandfor=alt command=toggle-popover>\
             sub</button></div><div id=alt popover>alt</div><div id=note popover=manual>n</div>",
        );
        let id = |name: &str| query_id(&engine, name);
        let (t, s, h, sub) = (id("t"), id("s"), id("h"), id("sub"));
        let (menu, alt, note) = (id("menu"), id("alt"), id("note"));
        let (body, html) = (
            engine.query(None, "body").unwrap().unwrap(),
            engine.query(None, "html").unwrap().unwrap(),
        );
        // The command event first, telling the command and its button; then
        // the popover opens as one its own button opens.
        let events = press_on(&mut engine, t);
        assert_eq!(
            commands(&events),
            [
                (EventKind::Command, menu),
                (EventKind::BeforeToggle, menu),
                (EventKind::Toggle, menu)
            ]
        );
        let command = command_event(&events);
        assert_eq!(command.command.as_deref(), Some("toggle-popover"));
        assert_eq!(command.source, Some(t));
        assert_eq!(command.path, [menu, body, html]);
        checked_frame(&mut engine);
        // A button in the menu opens another above it, which keeps it.
        press_on(&mut engine, sub);
        assert_eq!(open_popovers(&engine), [menu, alt]);
        checked_frame(&mut engine);
        // A press on the menu's button counts as one in the menu: what is
        // above it closes, then the command closes it, and it stays closed.
        let events = press_on(&mut engine, t);
        assert_eq!(open_popovers(&engine), Vec::<u64>::new());
        assert_eq!(
            commands(&events),
            [
                (EventKind::BeforeToggle, alt),
                (EventKind::Toggle, alt),
                (EventKind::Command, menu),
                (EventKind::BeforeToggle, menu),
                (EventKind::Toggle, menu)
            ]
        );
        checked_frame(&mut engine);
        // A keyword in any case; the event names it as HTML does. Showing an
        // open one tells the host and does nothing else.
        let events = press_on(&mut engine, s);
        assert_eq!(open_popovers(&engine), [note]);
        assert_eq!(
            command_event(&events).command.as_deref(),
            Some("show-popover")
        );
        assert_eq!(
            commands(&press_on(&mut engine, s)),
            [(EventKind::Command, note)]
        );
        assert_eq!(open_popovers(&engine), [note]);
        checked_frame(&mut engine);
        let events = press_on(&mut engine, h);
        assert_eq!(
            commands(&events),
            [
                (EventKind::Command, note),
                (EventKind::BeforeToggle, note),
                (EventKind::Toggle, note)
            ]
        );
        assert_eq!(open_popovers(&engine), Vec::<u64>::new());
        checked_frame(&mut engine);
    }

    #[test]
    fn a_command_prevented_custom_or_unknown_does_nothing_but_tell() {
        let mut engine = popover_page(
            "<button id=custom commandfor=p command=--Yenile>c</button>\
             <button id=unknown commandfor=p command=ac popovertarget=p>u</button>\
             <button id=wrong commandfor=d command=toggle-popover>w</button>\
             <button id=none commandfor=p>n</button>\
             <button id=t commandfor=p command=toggle-popover>t</button>\
             <form><button id=submit type=submit commandfor=p command=toggle-popover>s\
             </button><button id=auto commandfor=p command=toggle-popover>a</button></form>\
             <div id=p popover>p</div><dialog id=d>d</dialog>",
        );
        let id = |name: &str| query_id(&engine, name);
        let (custom, unknown, wrong, none, t) = (
            id("custom"),
            id("unknown"),
            id("wrong"),
            id("none"),
            id("t"),
        );
        let (submit, auto, p) = (id("submit"), id("auto"), id("p"));
        // A custom command is the host's: the event, as written, and no more.
        let events = press_on(&mut engine, custom);
        assert_eq!(commands(&events), [(EventKind::Command, p)]);
        let command = command_event(&events);
        assert_eq!(command.command.as_deref(), Some("--Yenile"));
        assert_eq!(command.source, Some(custom));
        assert_eq!(open_popovers(&engine), Vec::<u64>::new());
        // One HTML does not know, or none, does nothing, and the button's
        // `popovertarget` is not used either; a popover command at a
        // dialog without `popover` sends no event.
        for button in [unknown, none, wrong] {
            assert_eq!(commands(&press_on(&mut engine, button)), []);
        }
        assert_eq!(open_popovers(&engine), Vec::<u64>::new());
        // Prevented, a built-in command does not run.
        let events = press_preventing(&mut engine, t, EventKind::Command);
        assert_eq!(commands(&events), [(EventKind::Command, p)]);
        assert_eq!(open_popovers(&engine), Vec::<u64>::new());
        // A form's submit button submits; one without a type is a plain
        // button when it has `commandfor`.
        assert_eq!(commands(&press_on(&mut engine, submit)), []);
        press_on(&mut engine, auto);
        assert_eq!(open_popovers(&engine), [p]);
        checked_frame(&mut engine);
        // Nor does its `popovertarget` make a press on it one in that
        // popover: it is outside, and light dismiss closes the popover.
        press_on(&mut engine, unknown);
        assert_eq!(open_popovers(&engine), Vec::<u64>::new());
        checked_frame(&mut engine);
    }

    #[test]
    fn a_buttons_command_shows_closes_and_asks_to_close_a_dialog() {
        let mut engine = popover_page(
            "<style>body { margin: 0 } #menu { inset: auto; top: 150px; left: 0; margin: 0; \
             width: 60px; height: 20px; padding: 0 }</style>\
             <button id=open commandfor=d command=show-modal>o</button>\
             <button id=pm popovertarget=menu>m</button><div id=menu popover>\
             <button id=inner commandfor=d command=show-modal>i</button></div>\
             <dialog id=d><button id=yes commandfor=d command=close value=evet>y</button>\
             <button id=ask commandfor=d command=request-close value=belki>a</button>\
             <button id=keep commandfor=d command=close>k</button></dialog>\
             <dialog id=fixed closedby=none><button id=go commandfor=fixed \
             command=request-close>g</button></dialog>",
        );
        let id = |name: &str| query_id(&engine, name);
        let (open, pm, menu, d) = (id("open"), id("pm"), id("menu"), id("d"));
        let inner = id("inner");
        let (yes, ask, keep, fixed, go) = (id("yes"), id("ask"), id("keep"), id("fixed"), id("go"));
        press_on(&mut engine, pm);
        assert_eq!(open_popovers(&engine), [menu]);
        checked_frame(&mut engine);
        // Showing it as modal from a button in a popover (no light dismiss)
        // closes the popover first, which tells; the focus goes in, with
        // its events.
        let events = press_on(&mut engine, inner);
        assert_eq!(
            commands(&events),
            [
                (EventKind::Command, d),
                (EventKind::BeforeToggle, menu),
                (EventKind::Toggle, menu)
            ]
        );
        assert!(
            events
                .iter()
                .any(|event| event.kind == EventKind::Focus && event.target == yes)
        );
        assert_eq!(engine.query_all(None, ":modal").unwrap(), [d]);
        assert_eq!(open_popovers(&engine), Vec::<u64>::new());
        assert_eq!(focused(&mut engine), Some(yes));
        checked_frame(&mut engine);
        press_on(&mut engine, yes);
        checked_frame(&mut engine);
        // Closing it with the button's value: a close, the focus back.
        press_on(&mut engine, open);
        checked_frame(&mut engine);
        assert_eq!(focused(&mut engine), Some(yes));
        let events = press_on(&mut engine, yes);
        assert_eq!(
            commands(&events),
            [(EventKind::Command, d), (EventKind::Close, d)]
        );
        assert_eq!(engine.dialog_return_value(d).unwrap(), "evet");
        assert_eq!(engine.attr(d, "open"), Ok(None));
        assert_eq!(focused(&mut engine), Some(open));
        checked_frame(&mut engine);
        // Asking first: a cancel the host can prevent.
        press_on(&mut engine, open);
        checked_frame(&mut engine);
        let events = press_preventing(&mut engine, ask, EventKind::Cancel);
        assert_eq!(
            commands(&events),
            [(EventKind::Command, d), (EventKind::Cancel, d)]
        );
        assert_eq!(engine.query_all(None, ":modal").unwrap(), [d]);
        let events = press_on(&mut engine, ask);
        assert_eq!(
            commands(&events),
            [
                (EventKind::Command, d),
                (EventKind::Cancel, d),
                (EventKind::Close, d)
            ]
        );
        assert_eq!(engine.dialog_return_value(d).unwrap(), "belki");
        checked_frame(&mut engine);
        // A button without a value keeps the last.
        press_on(&mut engine, open);
        checked_frame(&mut engine);
        press_on(&mut engine, keep);
        assert_eq!(engine.attr(d, "open"), Ok(None));
        assert_eq!(engine.dialog_return_value(d).unwrap(), "belki");
        // Escape cannot close one with `closedby=none`, but its button can
        // ask; a dialog shown without modal takes the commands too.
        engine.show_dialog(fixed).unwrap();
        checked_frame(&mut engine);
        let events = press_on(&mut engine, go);
        assert_eq!(
            commands(&events),
            [
                (EventKind::Command, fixed),
                (EventKind::Cancel, fixed),
                (EventKind::Close, fixed)
            ]
        );
        assert_eq!(engine.attr(fixed, "open"), Ok(None));
        checked_frame(&mut engine);
        // The host showing it as modal closes the popovers too, telling
        // nothing.
        press_on(&mut engine, pm);
        assert_eq!(open_popovers(&engine), [menu]);
        engine.show_modal_dialog(d).unwrap();
        assert_eq!(open_popovers(&engine), Vec::<u64>::new());
        checked_frame(&mut engine);
    }

    #[test]
    fn a_command_at_an_element_taken_out_of_the_document_meanwhile_does_not_run() {
        let mut engine = popover_page(
            "<button id=c commandfor=d command=close>c</button>\
             <div id=box><dialog id=d open>d</dialog></div>",
        );
        let (c, d, holder) = (
            query_id(&engine, "c"),
            query_id(&engine, "d"),
            query_id(&engine, "box"),
        );
        let (x, y) = middle_of(&engine, c);
        let mut kinds = Vec::new();
        for kind in [PointerKind::Down, PointerKind::Up] {
            let mut queue = engine.pointer(&PointerInput {
                kind,
                x,
                y,
                button: PointerButton::Primary,
                modifiers: Modifiers::default(),
            });
            queue.reverse();
            while let Some(event) = queue.pop() {
                kinds.push(event.kind);
                // A subscription moves the dialog's box out of the document.
                if event.kind == EventKind::Command {
                    let outside = engine.create_element("div").unwrap();
                    engine.insert(outside, holder, None).unwrap();
                }
                let mut next = engine.follow(&event, false);
                next.reverse();
                queue.extend(next);
            }
        }
        assert!(kinds.contains(&EventKind::Command));
        assert!(!kinds.contains(&EventKind::Close));
        assert_eq!(engine.attr(d, "open"), Ok(Some(String::new())));
        checked_frame(&mut engine);
    }

    /// The kinds of `events` that a click on a control makes, in order.
    fn control_kinds(events: &[Event]) -> Vec<EventKind> {
        events
            .iter()
            .map(|event| event.kind)
            .filter(|kind| {
                matches!(
                    kind,
                    EventKind::Click | EventKind::Input | EventKind::Change
                )
            })
            .collect()
    }

    /// Whether the display list paints the blue of a checked control.
    fn paints_accent(prepared: &Prepared) -> bool {
        prepared.list.items.iter().any(|item| {
            matches!(item, crate::list::DisplayItem::RoundedRect { color, .. } if *color == [0, 117, 255, 255])
        })
    }

    #[test]
    fn a_click_checks_a_checkbox_before_the_host_sees_it_then_tells_input_and_change() {
        let mut engine = verifying(
            "<style>input:checked + span { color: rgb(0, 128, 0) }</style>\
             <input type=checkbox id=c><span id=s>etiket</span>",
        );
        let (c, s) = (query_id(&engine, "c"), query_id(&engine, "s"));
        // The host's click callback reads the new checkedness.
        let (x, y) = middle_of(&engine, c);
        let mut seen = None;
        let mut events = Vec::new();
        for kind in [PointerKind::Down, PointerKind::Up] {
            for event in engine.pointer(&PointerInput {
                kind,
                x,
                y,
                button: PointerButton::Primary,
                modifiers: Modifiers::default(),
            }) {
                if event.kind == EventKind::Click {
                    seen = Some(engine.checked(c));
                }
                events.extend(deliver(&mut engine, event));
            }
        }
        assert_eq!(seen, Some(Ok(Some(true))));
        assert_eq!(
            control_kinds(&events),
            [EventKind::Click, EventKind::Input, EventKind::Change]
        );
        assert!(
            events
                .iter()
                .filter(|e| matches!(e.kind, EventKind::Input | EventKind::Change))
                .all(|e| e.target == c)
        );
        assert!(engine.needs_frame());
        assert!(paints_accent(&checked_frame(&mut engine)));
        let style = engine.computed_style(s).unwrap().unwrap();
        assert!(style.contains("color: rgb(0, 128, 0);"), "{style}");
        // Prevented: it goes back, and tells nothing more.
        let events = press_preventing(&mut engine, c, EventKind::Click);
        assert_eq!(control_kinds(&events), [EventKind::Click]);
        assert_eq!(engine.checked(c), Ok(Some(true)));
        // Not prevented again: unchecked.
        press_on(&mut engine, c);
        assert_eq!(engine.checked(c), Ok(Some(false)));
        assert!(engine.needs_frame());
        assert!(!paints_accent(&checked_frame(&mut engine)));
        let style = engine.computed_style(s).unwrap().unwrap();
        assert!(!style.contains("color: rgb(0, 128, 0);"), "{style}");
    }

    #[test]
    fn a_prevented_click_puts_the_checkbox_back_in_the_next_frame() {
        let mut engine = verifying("<input type=checkbox id=c>");
        let c = query_id(&engine, "c");
        press_preventing(&mut engine, c, EventKind::Click);
        assert_eq!(engine.checked(c), Ok(Some(false)));
        // Checked and put back between frames: a frame all the same, the
        // same as the last.
        assert!(engine.needs_frame());
        assert!(!paints_accent(&checked_frame(&mut engine)));
        // A host that awaits before it dispatches the click: a frame
        // shows the box checked meanwhile, and putting it back asks for
        // another.
        let (x, y) = middle_of(&engine, c);
        let mut clicks = Vec::new();
        for kind in [PointerKind::Down, PointerKind::Up] {
            clicks.extend(
                engine
                    .pointer(&PointerInput {
                        kind,
                        x,
                        y,
                        button: PointerButton::Primary,
                        modifiers: Modifiers::default(),
                    })
                    .into_iter()
                    .filter(|event| event.kind == EventKind::Click),
            );
        }
        assert!(paints_accent(&checked_frame(&mut engine)));
        assert!(!engine.needs_frame());
        assert!(engine.follow(&clicks[0], true).is_empty());
        assert!(engine.needs_frame());
        assert!(!paints_accent(&checked_frame(&mut engine)));
    }

    #[test]
    fn a_radio_button_clicked_unchecks_its_group_and_tells_only_when_it_changes() {
        let mut engine =
            verifying("<input type=radio name=r id=a checked><input type=radio name=r id=b>");
        let (a, b) = (query_id(&engine, "a"), query_id(&engine, "b"));
        let events = press_on(&mut engine, b);
        assert_eq!(
            control_kinds(&events),
            [EventKind::Click, EventKind::Input, EventKind::Change]
        );
        assert_eq!(
            (engine.checked(a), engine.checked(b)),
            (Ok(Some(false)), Ok(Some(true)))
        );
        checked_frame(&mut engine);
        // Checked already: nothing changes, nothing is told.
        let events = press_on(&mut engine, b);
        assert_eq!(control_kinds(&events), [EventKind::Click]);
        // Prevented: the group is as it was.
        press_preventing(&mut engine, a, EventKind::Click);
        assert_eq!(
            (engine.checked(a), engine.checked(b)),
            (Ok(Some(false)), Ok(Some(true)))
        );
        checked_frame(&mut engine);
    }

    #[test]
    fn a_label_clicks_its_control_and_a_disabled_control_takes_no_click() {
        let mut engine = verifying(
            "<style>label { display: block; padding-left: 60px }</style>\
             <label id=l1><input type=checkbox id=c1> bir</label>\
             <label id=l2 for=c2>iki</label><input type=checkbox id=c2>\
             <label id=l3>üç <input type=checkbox id=d disabled></label>\
             <fieldset disabled><input type=checkbox id=f></fieldset>",
        );
        let [l1, c1, l2, c2, l3, d, f] =
            ["l1", "c1", "l2", "c2", "l3", "d", "f"].map(|id| query_id(&engine, id));
        for (label, control) in [(l1, c1), (l2, c2)] {
            let events = press_on(&mut engine, label);
            assert_eq!(
                control_kinds(&events),
                [
                    EventKind::Click,
                    EventKind::Click,
                    EventKind::Input,
                    EventKind::Change
                ]
            );
            let clicks: Vec<u64> = events
                .iter()
                .filter(|e| e.kind == EventKind::Click)
                .map(|e| e.target)
                .collect();
            assert_eq!(clicks[1], control);
            assert_eq!(engine.checked(control), Ok(Some(true)));
            // The label focused its control, as browsers do.
            assert!(
                events
                    .iter()
                    .any(|e| e.kind == EventKind::Focus && e.target == control),
                "{events:?}"
            );
        }
        checked_frame(&mut engine);
        // A disabled control takes no click, from itself or its label.
        for at in [d, f, l3] {
            let events = press_on(&mut engine, at);
            assert!(
                events
                    .iter()
                    .all(|e| e.target != d && e.target != f && e.kind != EventKind::Input),
                "{events:?}"
            );
        }
        assert_eq!(
            (engine.checked(d), engine.checked(f)),
            (Ok(Some(false)), Ok(Some(false)))
        );
    }

    #[test]
    fn space_checks_the_focused_checkbox_and_enter_does_not() {
        use crate::messages::Key;
        let mut engine = verifying("<input type=checkbox id=c>");
        let c = query_id(&engine, "c");
        press(&mut engine, Key::Tab);
        let mut kinds = Vec::new();
        for key in [Key::Enter, Key::Space] {
            for state in [
                crate::messages::KeyState::Down,
                crate::messages::KeyState::Up,
            ] {
                let input = KeyInput {
                    key: key.clone(),
                    state,
                    modifiers: Modifiers::default(),
                };
                engine.key(&input);
                for event in engine.key_default(&input) {
                    kinds.extend(control_kinds(&deliver(&mut engine, event)));
                }
            }
            if key == Key::Enter {
                assert_eq!(engine.checked(c), Ok(Some(false)));
            }
        }
        assert_eq!(
            kinds,
            [EventKind::Click, EventKind::Input, EventKind::Change]
        );
        assert_eq!(engine.checked(c), Ok(Some(true)));
        checked_frame(&mut engine);
    }

    #[test]
    fn disabled_and_enabled_follow_a_fieldset_and_the_host_checks_too() {
        let mut engine = verifying(
            "<style>input:disabled { color: rgb(1, 2, 3) } input:enabled { color: rgb(4, 5, 6) }\
             input:checked { color: rgb(7, 8, 9) }</style>\
             <fieldset id=fs><legend><input type=checkbox id=in-legend></legend>\
             <input type=checkbox id=held></fieldset>",
        );
        let (fs, in_legend, held) = (
            query_id(&engine, "fs"),
            query_id(&engine, "in-legend"),
            query_id(&engine, "held"),
        );
        let color = |engine: &Engine, id| {
            let style = engine.computed_style(id).unwrap().unwrap();
            style
                .lines()
                .find(|line| line.trim_start().starts_with("color:"))
                .map(|line| line.trim().to_owned())
        };
        assert_eq!(
            color(&engine, held).as_deref(),
            Some("color: rgb(4, 5, 6);")
        );
        engine.set_attr(fs, "disabled", "").unwrap();
        checked_frame(&mut engine);
        assert_eq!(
            color(&engine, held).as_deref(),
            Some("color: rgb(1, 2, 3);")
        );
        assert_eq!(
            color(&engine, in_legend).as_deref(),
            Some("color: rgb(4, 5, 6);")
        );
        // The host checks: a frame, and `:checked`.
        engine.set_checked(in_legend, true).unwrap();
        assert!(engine.needs_frame());
        checked_frame(&mut engine);
        assert_eq!(
            color(&engine, in_legend).as_deref(),
            Some("color: rgb(7, 8, 9);")
        );
    }

    #[test]
    fn appearance_none_leaves_the_checkbox_to_the_page() {
        let mut engine = verifying(
            "<input type=checkbox id=c checked style='appearance: none; width: 20px; \
             height: 20px; background: rgb(250, 0, 0)'>",
        );
        let c = query_id(&engine, "c");
        engine.set_attr(c, "title", "x").unwrap();
        assert!(!paints_accent(&checked_frame(&mut engine)));
        assert_eq!(engine.node_box(c).unwrap().unwrap().width, 20.0);
        engine.remove_attr(c, "style").unwrap();
        assert!(paints_accent(&checked_frame(&mut engine)));
        assert_eq!(engine.node_box(c).unwrap().unwrap().width, 13.0);
    }

    /// The nodes with the ids `names`, in order.
    fn ids<const N: usize>(engine: &Engine, names: [&str; N]) -> [u64; N] {
        names.map(|name| query_id(engine, name))
    }

    /// The `submit` events among `events`: the form and the button that
    /// sent it (0 for none).
    fn submits(events: &[Event]) -> Vec<(u64, u64)> {
        events
            .iter()
            .filter(|event| event.kind == EventKind::Submit)
            .map(|event| (event.target, event.source.unwrap_or(0)))
            .collect()
    }

    /// `key` pressed and let go at the focus, by a host that prevents
    /// nothing: the events, and what each does by default.
    fn press_delivered(engine: &mut Engine, key: crate::messages::Key) -> Vec<Event> {
        let mut events = Vec::new();
        for state in [
            crate::messages::KeyState::Down,
            crate::messages::KeyState::Up,
        ] {
            let input = KeyInput {
                key: key.clone(),
                state,
                modifiers: Modifiers::default(),
            };
            events.extend(engine.key(&input));
            for event in engine.key_default(&input) {
                events.extend(deliver(engine, event));
            }
        }
        events
    }

    #[test]
    fn a_submit_button_submits_its_form_after_its_click_and_is_its_source() {
        let mut engine = verifying(
            "<form id=f><button id=auto>a</button><button id=sub type=submit>s</button>\
             <input id=input type=submit><button id=plain type=button>p</button>\
             <button id=reset type=reset>r</button>\
             <button id=off disabled>o</button><span><button id=deep><b id=b style='display: inline-block'>d</b></button>\
             </span></form><button id=outside>x</button>",
        );
        let [f, auto, sub, input, plain, reset, off, deep, b, outside] = ids(
            &engine,
            [
                "f", "auto", "sub", "input", "plain", "reset", "off", "deep", "b", "outside",
            ],
        );
        // A button without a type or one of type submit, and a submit
        // input: the click, then the form's submit, the button its source.
        for button in [auto, sub, input] {
            let events = press_on(&mut engine, button);
            let at = |kind| events.iter().position(|event| event.kind == kind);
            assert!(at(EventKind::Click) < at(EventKind::Submit), "{events:?}");
            assert_eq!(submits(&events), [(f, button)], "{button}");
            checked_frame(&mut engine);
        }
        // A press on what a submit button holds submits as it.
        assert_eq!(submits(&press_on(&mut engine, b)), [(f, deep)]);
        // Plain, reset and disabled buttons, and one outside a form,
        // submit nothing.
        for button in [plain, reset, off, outside] {
            assert_eq!(submits(&press_on(&mut engine, button)), [], "{button}");
        }
        // A prevented click submits nothing.
        let (x, y) = middle_of(&engine, auto);
        let mut prevented = Vec::new();
        for kind in [PointerKind::Down, PointerKind::Up] {
            for event in engine.pointer(&PointerInput {
                kind,
                x,
                y,
                button: PointerButton::Primary,
                modifiers: Modifiers::default(),
            }) {
                let follow = engine.follow(&event, event.kind == EventKind::Click);
                prevented.extend(follow);
            }
        }
        assert_eq!(submits(&prevented), []);
    }

    #[test]
    fn enter_in_a_one_line_field_clicks_its_forms_default_button() {
        let mut engine = verifying(
            "<form id=f><input id=t><textarea id=area></textarea>\
             <button id=first>1</button><button id=second>2</button></form>\
             <form id=g><input id=u><button id=off disabled>o</button>\
             <button id=after>a</button></form>",
        );
        let [f, t, area, first, u] = ids(&engine, ["f", "t", "area", "first", "u"]);
        press_on(&mut engine, t);
        let events = press_delivered(&mut engine, crate::messages::Key::Enter);
        // The first submit button in tree order is clicked, and submits.
        let clicks: Vec<u64> = events
            .iter()
            .filter(|event| event.kind == EventKind::Click)
            .map(|event| event.target)
            .collect();
        assert_eq!(clicks, [first]);
        assert_eq!(submits(&events), [(f, first)]);
        // Enter in a textarea is a line break, not a submission.
        press_on(&mut engine, area);
        assert_eq!(
            submits(&press_delivered(&mut engine, crate::messages::Key::Enter)),
            []
        );
        assert_eq!(engine.value(area), Ok(Some("\n".to_owned())));
        // A disabled default button submits nothing, though one after it
        // would.
        press_on(&mut engine, u);
        assert_eq!(
            submits(&press_delivered(&mut engine, crate::messages::Key::Enter)),
            []
        );
        checked_frame(&mut engine);
    }

    #[test]
    fn enter_submits_a_form_without_a_button_when_no_other_field_blocks_it() {
        let mut engine = verifying(
            "<form id=one><input id=a><input type=checkbox><input type=hidden></form>\
             <form id=two><input id=b><input type=email></form>\
             <div><input id=c></div>",
        );
        let [one, a, b, c] = ids(&engine, ["one", "a", "b", "c"]);
        // One field that takes text: the form submits, from no button.
        press_on(&mut engine, a);
        assert_eq!(
            submits(&press_delivered(&mut engine, crate::messages::Key::Enter)),
            [(one, 0)]
        );
        // Two: nothing. Outside a form: nothing.
        for field in [b, c] {
            press_on(&mut engine, field);
            assert_eq!(
                submits(&press_delivered(&mut engine, crate::messages::Key::Enter)),
                [],
                "{field}"
            );
        }
    }

    #[test]
    fn a_submit_in_a_dialogs_form_closes_it_with_its_buttons_value_unless_prevented() {
        let mut engine = verifying(
            "<dialog id=d open><form id=f method=dialog><input id=t>\
             <button id=ok value=tamam>ok</button></form></dialog>\
             <dialog id=e open><form id=g><button id=via formmethod=dialog value=v>v\
             </button><button id=no>n</button></form></dialog>",
        );
        let [d, e, f, ok, via, no] = ids(&engine, ["d", "e", "f", "ok", "via", "no"]);
        // Prevented, the dialog stays open.
        let submit = Event {
            kind: EventKind::Submit,
            target: f,
            path: vec![f],
            x: 0.0,
            y: 0.0,
            modifiers: Modifiers::default(),
            key: None,
            command: None,
            source: Some(ok),
        };
        assert_eq!(engine.follow(&submit, true), []);
        assert!(engine.query(None, "#d[open]").unwrap().is_some());
        // Let through, it closes with the button's value, and says so.
        let events = press_on(&mut engine, ok);
        assert_eq!(commands(&events), [(EventKind::Close, d)]);
        assert_eq!(engine.dialog_return_value(d), Ok("tamam".to_owned()));
        assert!(engine.query(None, "#d[open]").unwrap().is_none());
        checked_frame(&mut engine);
        // A form without the method submits and closes nothing; a
        // button's formmethod makes it a dialog's.
        assert_eq!(commands(&press_on(&mut engine, no)), []);
        assert!(engine.query(None, "#e[open]").unwrap().is_some());
        assert_eq!(
            commands(&press_on(&mut engine, via)),
            [(EventKind::Close, e)]
        );
        assert_eq!(engine.dialog_return_value(e), Ok("v".to_owned()));
        checked_frame(&mut engine);
    }

    #[test]
    fn an_input_button_shows_its_value_or_its_default_label() {
        // Chrome's labels for a submit and a reset button without a value;
        // what it holds in the document, it does not show (M5.10).
        let mut engine = Engine::new();
        engine.load_html(
            "<input type=submit id=s><input type=reset id=r><input type=button>\
             <input type=button id=b value=Tamam>",
        );
        engine.resize(300, 200);
        engine.set_verifying(true);
        let (prepared, _) = engine.prepare();
        assert_eq!(painted_text(&prepared.unwrap()), "SubmitResetTamam");
        let [s, b] = ids(&engine, ["s", "b"]);
        let box_of = |engine: &Engine, id| engine.node_box(id).unwrap().unwrap();
        let narrow = box_of(&engine, b).width;
        // A value set, a type changed: shown again, as the oracle has it.
        engine.set_attr(b, "value", "Kaydet ve kapat").unwrap();
        engine.set_attr(s, "type", "reset").unwrap();
        assert_eq!(
            painted_text(&checked_frame(&mut engine)),
            "ResetResetKaydet ve kapat"
        );
        assert!(box_of(&engine, b).width > narrow);
        engine.remove_attr(b, "value").unwrap();
        assert_eq!(painted_text(&checked_frame(&mut engine)), "ResetReset");
        // Text the host puts in one is not shown.
        let text = engine.create_text("içinde");
        engine.insert(s, text, None).unwrap();
        assert_eq!(painted_text(&checked_frame(&mut engine)), "ResetReset");
        // In Turkish, the labels are Turkish; the language is the
        // element's, as `lang` says.
        engine.set_attr(s, "lang", "tr-TR").unwrap();
        assert_eq!(painted_text(&checked_frame(&mut engine)), "SıfırlaReset");
    }

    #[test]
    fn a_drop_down_select_shows_its_selected_label_as_wide_as_its_widest_option() {
        let mut engine = Engine::new();
        engine.load_html(
            "<select id=a><option>kısa</option><option id=long>en uzun seçenek</option>\
             </select><select id=b><option>kısa</option><option selected>en uzun seçenek\
             </option></select><select id=c><option label=etiket>metin</option></select>",
        );
        engine.resize(400, 200);
        engine.set_verifying(true);
        let (prepared, _) = engine.prepare();
        let [a, b, long] = ids(&engine, ["a", "b", "long"]);
        let width = |engine: &Engine, id| engine.node_box(id).unwrap().unwrap().width;
        // Each shows its selected option, by its label if it has one, and
        // none what else it holds; the two with the same options are as
        // wide, whichever is selected.
        assert_eq!(
            painted_text(&prepared.unwrap()),
            "kısaen uzun seçeneketiket"
        );
        // Rounded to whole pixels where they are: within one.
        assert!((width(&engine, a) - width(&engine, b)).abs() <= 1.0);
        // The host selects another: the label follows, the width does not.
        let before = width(&engine, a);
        engine.set_value(a, "en uzun seçenek").unwrap();
        assert_eq!(
            painted_text(&checked_frame(&mut engine)),
            "en uzun seçeneken uzun seçeneketiket"
        );
        assert_eq!(width(&engine, a), before);
        // An option not shown that grows widens its select.
        let text = engine.create_text(" ve daha da uzun");
        engine.insert(long, text, None).unwrap();
        engine.set_value(a, "kısa").unwrap();
        checked_frame(&mut engine);
        assert!(width(&engine, a) > before);
        // With no option left, an empty label keeps a line's height.
        engine.remove(long).unwrap();
        let first = engine.query(Some(a), "option").unwrap().unwrap();
        engine.remove(first).unwrap();
        checked_frame(&mut engine);
        assert_eq!(
            engine.node_box(a).unwrap().unwrap().height,
            engine.node_box(b).unwrap().unwrap().height
        );
    }

    #[test]
    fn arrows_home_and_end_change_a_focused_selects_option_and_tell_input_and_change() {
        let mut engine = verifying(
            "<select id=s><option>a</option><option disabled>b</option><option>c</option>\
             <optgroup label=g><option>d</option></optgroup></select>\
             <select id=off disabled><option>x</option><option>y</option></select>",
        );
        let [s, off] = ids(&engine, ["s", "off"]);
        // The press that focuses it opens its list; Escape closes that.
        press_on(&mut engine, s);
        press(&mut engine, crate::messages::Key::Escape);
        let value = |engine: &Engine| engine.value(s).unwrap().unwrap();
        // Down skips the disabled option and tells input and change.
        assert_eq!(
            press(&mut engine, crate::messages::Key::ArrowDown),
            [
                EventKind::KeyDown,
                EventKind::Input,
                EventKind::Change,
                EventKind::KeyUp
            ]
        );
        assert_eq!(value(&engine), "c");
        checked_frame(&mut engine);
        press(&mut engine, crate::messages::Key::ArrowRight);
        assert_eq!(value(&engine), "d");
        // At the end, Down changes nothing and tells nothing.
        assert_eq!(
            press(&mut engine, crate::messages::Key::ArrowDown),
            [EventKind::KeyDown, EventKind::KeyUp]
        );
        press(&mut engine, crate::messages::Key::Home);
        assert_eq!(value(&engine), "a");
        press(&mut engine, crate::messages::Key::End);
        assert_eq!(value(&engine), "d");
        press(&mut engine, crate::messages::Key::ArrowUp);
        press(&mut engine, crate::messages::Key::ArrowLeft);
        assert_eq!(value(&engine), "a");
        checked_frame(&mut engine);
        // Alt with an arrow opens the list instead (see the list's tests):
        // it changes nothing.
        let alt_down = KeyInput {
            key: crate::messages::Key::ArrowDown,
            state: crate::messages::KeyState::Down,
            modifiers: Modifiers {
                alt: true,
                ..Modifiers::default()
            },
        };
        assert_eq!(engine.key_default(&alt_down), []);
        assert_eq!(value(&engine), "a");
        // A select disabled while focused changes nothing; nor does a press
        // reach one disabled from the start.
        engine.set_attr(s, "disabled", "").unwrap();
        assert_eq!(
            press(&mut engine, crate::messages::Key::ArrowDown),
            [EventKind::KeyDown, EventKind::KeyUp]
        );
        assert_eq!(value(&engine), "a");
        checked_frame(&mut engine);
        assert!(
            press_on(&mut engine, off)
                .iter()
                .all(|event| event.target != off)
        );
    }

    /// The frame of `node`'s hit region in `prepared`, if it has one: an
    /// option's row in an open list.
    fn hit_frame(prepared: &Prepared, node: u64) -> Option<crate::list::Frame> {
        prepared.list.items.iter().find_map(|item| match item {
            crate::list::DisplayItem::Hit {
                node: hit, frame, ..
            } if *hit == node => Some(*frame),
            _ => None,
        })
    }

    /// The kinds of `events`, in order.
    fn kinds(events: &[Event]) -> Vec<EventKind> {
        events.iter().map(|event| event.kind).collect()
    }

    /// The middle of `frame`.
    fn middle(frame: crate::list::Frame) -> (f32, f32) {
        (frame.x + frame.width / 2.0, frame.y + frame.height / 2.0)
    }

    #[test]
    fn a_press_on_a_select_opens_its_list_and_a_press_on_an_option_chooses_it() {
        let mut engine = verifying(
            "<body style='margin: 0'><select id=s><option id=a>bir</option>\
             <option id=b disabled>iki</option><optgroup label=grup>\
             <option id=c>üç</option></optgroup></select><p id=p>dışarı</p>",
        );
        let [s, a, b, c, p] = ids(&engine, ["s", "a", "b", "c", "p"]);
        // Open: every option and the group's label, over the page.
        press_on(&mut engine, s);
        let open = checked_frame(&mut engine);
        assert_eq!(painted_text(&open), "birdışarıbirikigrupüç");
        let row = |option| middle(hit_frame(&open, option).expect("a row"));
        let (row_b, row_c) = (row(b), row(c));
        assert!(hit_frame(&open, a).unwrap().y >= engine.node_box(s).unwrap().unwrap().height);
        // A disabled option chooses nothing and keeps the list open: no
        // frame changes, and its rows still take presses.
        assert_eq!(kinds(&press_at(&mut engine, row_b)), [EventKind::Click]);
        assert!(engine.prepare().0.is_none());
        // An option: the click, then input and change at the select; the
        // list closes, the label follows.
        let events = press_at(&mut engine, row_c);
        assert_eq!(
            events
                .iter()
                .map(|event| (event.kind, event.target))
                .collect::<Vec<_>>(),
            [
                (EventKind::Click, c),
                (EventKind::Input, s),
                (EventKind::Change, s)
            ]
        );
        assert_eq!(engine.value(s), Ok(Some("üç".to_owned())));
        assert_eq!(painted_text(&checked_frame(&mut engine)), "üçdışarı");
        // The selected option again: nothing to tell.
        press_on(&mut engine, s);
        let open = checked_frame(&mut engine);
        let events = press_at(&mut engine, middle(hit_frame(&open, c).unwrap()));
        assert_eq!(kinds(&events), [EventKind::Click]);
        // A press elsewhere closes it choosing nothing; on the select, too.
        press_on(&mut engine, s);
        checked_frame(&mut engine);
        press_on(&mut engine, p);
        assert_eq!(painted_text(&checked_frame(&mut engine)), "üçdışarı");
        press_on(&mut engine, s);
        checked_frame(&mut engine);
        press_on(&mut engine, s);
        assert_eq!(painted_text(&checked_frame(&mut engine)), "üçdışarı");
        assert_eq!(engine.value(s), Ok(Some("üç".to_owned())));
    }

    #[test]
    fn keys_open_a_selects_list_move_in_it_choose_and_close_it() {
        let mut engine = verifying(
            "<body style='margin: 0'><select id=s><option>a</option><option disabled>b\
             </option><option>c</option><option>d</option></select><input id=t>",
        );
        let [s, t] = ids(&engine, ["s", "t"]);
        // The press opens it; Escape closes it.
        press_on(&mut engine, s);
        checked_frame(&mut engine);
        press(&mut engine, crate::messages::Key::Escape);
        assert_eq!(painted_text(&checked_frame(&mut engine)), "a");
        // Alt with Down opens it; Down moves the highlight past the
        // disabled option without choosing; Enter chooses.
        let alt_down = KeyInput {
            key: crate::messages::Key::ArrowDown,
            state: crate::messages::KeyState::Down,
            modifiers: Modifiers {
                alt: true,
                ..Modifiers::default()
            },
        };
        assert_eq!(engine.key_default(&alt_down), []);
        assert_eq!(painted_text(&checked_frame(&mut engine)), "aabcd");
        assert_eq!(
            press(&mut engine, crate::messages::Key::ArrowDown),
            [EventKind::KeyDown, EventKind::KeyUp]
        );
        assert_eq!(engine.value(s), Ok(Some("a".to_owned())));
        checked_frame(&mut engine);
        assert_eq!(
            press(&mut engine, crate::messages::Key::Enter),
            [
                EventKind::KeyDown,
                EventKind::Input,
                EventKind::Change,
                EventKind::KeyUp
            ]
        );
        assert_eq!(engine.value(s), Ok(Some("c".to_owned())));
        assert_eq!(painted_text(&checked_frame(&mut engine)), "c");
        // Space opens it, End goes to the last, Tab closes it choosing
        // nothing and moves the focus on.
        press(&mut engine, crate::messages::Key::Space);
        checked_frame(&mut engine);
        press(&mut engine, crate::messages::Key::End);
        press(&mut engine, crate::messages::Key::Tab);
        assert_eq!(painted_text(&checked_frame(&mut engine)), "c");
        assert_eq!(engine.value(s), Ok(Some("c".to_owned())));
        type_text(&mut engine, "x");
        assert_eq!(engine.value(t), Ok(Some("x".to_owned())));
    }

    #[test]
    fn a_selects_list_opens_above_it_without_room_below_and_goes_with_it() {
        let mut engine = verifying(
            "<body style='margin: 0'><select id=s style='margin-top: 170px'>\
             <option id=a>bir</option><option>iki</option><option>üç</option></select>",
        );
        let [s, a] = ids(&engine, ["s", "a"]);
        press_on(&mut engine, s);
        let open = checked_frame(&mut engine);
        let select = engine.node_box(s).unwrap().unwrap();
        assert!(hit_frame(&open, a).unwrap().y < select.y);
        // Disabled while open, the select shows no list.
        engine.set_attr(s, "disabled", "").unwrap();
        let closed = checked_frame(&mut engine);
        assert_eq!(hit_frame(&closed, a), None);
        assert_eq!(painted_text(&closed), "bir");
    }

    /// The accessibility tree as lines: each node's depth, role, and what
    /// it says besides, in tree order.
    fn access_lines(engine: &Engine) -> Vec<String> {
        let tree = engine.access_tree();
        let mut depth = std::collections::HashMap::new();
        let mut lines = Vec::new();
        for node in &tree {
            let at = depth.get(&node.node).copied().unwrap_or(0);
            for child in &node.children {
                depth.insert(*child, at + 1);
            }
            let mut line = format!("{}{:?}", "  ".repeat(at), node.role);
            if let Some(name) = &node.name {
                line.push_str(&format!(" {name:?}"));
            }
            if let Some(value) = &node.value {
                line.push_str(&format!(" value={value:?}"));
            }
            for (flag, set) in [
                ("checked", node.checked),
                ("selected", node.selected),
                ("expanded", node.expanded),
            ] {
                if let Some(set) = set {
                    line.push_str(&format!(" {flag}={set}"));
                }
            }
            if let Some(level) = node.level {
                line.push_str(&format!(" level={level}"));
            }
            if node.disabled {
                line.push_str(" disabled");
            }
            if node.focusable {
                line.push_str(" focusable");
            }
            if node.focused {
                line.push_str(" focused");
            }
            lines.push(line);
        }
        lines
    }

    #[test]
    fn the_access_tree_names_controls_by_their_labels_and_roles() {
        let engine = verifying(
            "<title>Ayarlar</title><h2>Hesap</h2>\
             <form><label for=ad>Ad</label><input id=ad value=Ece>\
             <label><input type=checkbox checked> Haberler</label>\
             <label>Şehir <select><option>Van</option><option selected>Muş</option>\
             </select></label>\
             <textarea aria-label=Not>yazı</textarea><input type=password disabled>\
             <button>Kaydet</button><input type=submit></form>\
             <img alt='Logo' src=x><a href=#>Yardım</a><div role=button aria-label=Kapat>×</div>\
             <p style='display: none'>gizli</p><p aria-hidden=true>saklı</p>\
             <p style='visibility: hidden'>görünmez</p>",
        );
        assert_eq!(
            access_lines(&engine),
            [
                "Document \"Ayarlar\"",
                "  Generic",
                "    Generic",
                "      Heading \"Hesap\" level=2",
                "        Text \"Hesap\"",
                "      Form",
                "        Label \"Ad\"",
                "          Text \"Ad\"",
                "        TextInput \"Ad\" value=\"Ece\" focusable",
                "        Label \"Haberler\"",
                "          CheckBox \"Haberler\" checked=true focusable",
                "          Text \"Haberler\"",
                "        Label \"Şehir Muş\"",
                "          Text \"Şehir\"",
                "          ComboBox \"Şehir\" value=\"Muş\" expanded=false focusable",
                "            Option \"Van\" selected=false",
                "            Option \"Muş\" selected=true",
                "        MultilineTextInput \"Not\" value=\"yazı\" focusable",
                "        PasswordInput disabled",
                "        Button \"Kaydet\" focusable",
                "        Button \"Submit\" focusable",
                "      Image \"Logo\"",
                "      Link \"Yardım\" focusable",
                "        Text \"Yardım\"",
                // A role makes no element focusable; `tabindex` does.
                "      Button \"Kapat\"",
            ]
        );
    }

    #[test]
    fn the_access_tree_follows_focus_values_checkedness_and_what_is_open() {
        let mut engine = verifying(
            "<body style='margin: 0'><input id=t><input type=checkbox id=c>\
             <details id=d><summary id=s>Daha</summary>içi</details>\
             <select id=l><option>a</option><option>b</option></select>",
        );
        let [t, c, s, l] = ids(&engine, ["t", "c", "s", "l"]);
        let line = |engine: &Engine, id| {
            let tree = engine.access_tree();
            let node = tree.iter().find(|node| node.node == id).cloned();
            node.unwrap()
        };
        press_on(&mut engine, t);
        type_text(&mut engine, "yeni");
        checked_frame(&mut engine);
        let field = line(&engine, t);
        assert_eq!(
            (field.value.as_deref(), field.focused),
            (Some("yeni"), true)
        );
        assert!(
            field
                .bounds
                .is_some_and(|(_, _, width, height)| width > 0.0 && height > 0.0)
        );
        press_on(&mut engine, c);
        press_on(&mut engine, s);
        press_on(&mut engine, l);
        checked_frame(&mut engine);
        assert_eq!(line(&engine, c).checked, Some(true));
        assert_eq!(line(&engine, s).expanded, Some(true));
        assert_eq!(line(&engine, l).expanded, Some(true));
        assert!(!line(&engine, t).focused && line(&engine, l).focused);
        // What the open details shows is in the tree.
        assert!(
            access_lines(&engine)
                .iter()
                .any(|line| line.ends_with("Text \"içi\""))
        );
    }

    #[test]
    fn a_screen_reader_moves_the_focus_to_what_can_take_it() {
        let mut engine = verifying(
            "<style>:focus-visible { background-color: rgb(255, 0, 0) }</style>\
             <input id=t value=Ece><input type=checkbox id=c><p id=p>metin</p>\
             <button id=b disabled>Kapalı</button><span id=r>gider</span>",
        );
        let [t, c, p, b, r] = ids(&engine, ["t", "c", "p", "b", "r"]);
        let focused = |engine: &Engine| -> Vec<u64> {
            let tree = engine.access_tree();
            tree.iter()
                .filter(|node| node.focused)
                .map(|node| node.node)
                .collect()
        };
        let kinds = |events: Vec<Event>| -> Vec<(EventKind, u64)> {
            events
                .into_iter()
                .map(|event| (event.kind, event.target))
                .collect()
        };
        let shown = |engine: &Engine, node| {
            engine
                .computed_style(node)
                .unwrap()
                .unwrap()
                .contains("background-color: rgb(255, 0, 0)")
        };
        assert_eq!(kinds(engine.focus(t).unwrap()), [(EventKind::Focus, t)]);
        // The page looks different: a frame is due.
        assert!(engine.needs_frame());
        checked_frame(&mut engine);
        assert_eq!(focused(&engine), [t]);
        // A text field takes it with its caret at the end.
        assert!(engine.caret_rect().is_some());
        assert_eq!(
            kinds(engine.focus(c).unwrap()),
            [(EventKind::Blur, t), (EventKind::Focus, c)]
        );
        // Shown as the keyboard's focus is, even on a control that takes
        // no typing (a press would not show it there).
        checked_frame(&mut engine);
        assert!(shown(&engine, c) && !shown(&engine, t));
        // What cannot take the focus leaves it where it is: text, a
        // disabled control, the focused element itself.
        for node in [p, b, c] {
            assert_eq!(kinds(engine.focus(node).unwrap()), []);
        }
        // Nothing changed, so no frame is due.
        assert!(!engine.needs_frame());
        assert_eq!(focused(&engine), [c]);
        engine.remove(r).unwrap();
        assert_eq!(engine.focus(r), Err(Status::StaleNode));
    }

    #[test]
    fn the_access_tree_takes_names_from_references_titles_and_known_roles() {
        let engine = verifying(
            "<span id=a>İlk</span><span id=b>ikinci</span>\
             <input aria-labelledby='a b' aria-label=yok>\
             <input title=İpucu><div role='kaydırıcı navigation'>n</div>\
             <h3 role=none>düz</h3><div role=checkbox aria-disabled=true>k</div>\
             <h1 aria-level=4>dört</h1>",
        );
        let lines = access_lines(&engine);
        for wanted in [
            "TextInput \"İlk ikinci\" value=\"\" focusable",
            "TextInput \"İpucu\" value=\"\" focusable",
            "Navigation",
            "Generic",
            "CheckBox checked=false disabled",
            "Heading \"dört\" level=4",
        ] {
            assert!(
                lines.iter().any(|line| line.trim_start() == wanted),
                "{wanted} in {lines:#?}"
            );
        }
        // A heading made generic is no heading.
        assert!(!lines.iter().any(|line| line.contains("\"düz\" level")));
    }

    #[test]
    fn a_drawn_checkboxs_natural_size_follows_what_its_box_becomes() {
        // Stretched, then not, then a block, then left to the page: each
        // frame is the oracle's (M5.10).
        let mut engine = verifying(
            "<div id=f style='display: flex; height: 50px'><input type=checkbox id=c              style='margin: 0'></div>",
        );
        let (f, c) = (query_id(&engine, "f"), query_id(&engine, "c"));
        let size = |engine: &Engine| {
            let found = engine.node_box(c).unwrap().unwrap();
            (found.width, found.height)
        };
        assert_eq!(size(&engine), (13.0, 50.0));
        engine
            .set_style_property(f, "align-items", "start")
            .unwrap();
        checked_frame(&mut engine);
        assert_eq!(size(&engine), (13.0, 13.0));
        engine.set_style_property(f, "display", "block").unwrap();
        engine.set_style_property(c, "display", "block").unwrap();
        checked_frame(&mut engine);
        assert_eq!(size(&engine), (13.0, 13.0));
        // Left to the page, a block like any: as wide as its container,
        // as high as nothing.
        engine.set_style_property(c, "appearance", "none").unwrap();
        checked_frame(&mut engine);
        let (width, height) = size(&engine);
        assert!(width > 13.0 && height == 0.0, "{width} {height}");
        // A checkbox the host puts in it has no box there, whatever box it
        // had before (found by fuzzing).
        let inner = engine.create_element("input").unwrap();
        engine.set_attr(inner, "type", "radio").unwrap();
        engine.insert(f, inner, None).unwrap();
        checked_frame(&mut engine);
        assert!(engine.node_box(inner).unwrap().is_some());
        engine.insert(c, inner, None).unwrap();
        checked_frame(&mut engine);
        assert_eq!(engine.node_box(inner), Ok(None));
    }

    #[test]
    fn a_drawn_checkbox_sits_on_the_line_by_its_border_box_and_one_left_to_the_page_by_its_margin()
    {
        let page = |appearance: &str| {
            format!(
                "<p>a <input type=checkbox id=c style='appearance: {appearance}; \
                 margin: 0 0 10px 0; width: 13px; height: 13px'></p>"
            )
        };
        let y = |engine: &Engine| engine.node_box(query_id(engine, "c")).unwrap().unwrap().y;
        let (drawn, own) = (verifying(&page("auto")), verifying(&page("none")));
        // The bottom margin hangs below the line for the drawn one, as
        // Chrome sets it; the page's sits on it, raising the box.
        assert!(y(&own) < y(&drawn), "{} {}", y(&own), y(&drawn));
        // Only `appearance` changing moves it: the box is laid out again.
        let mut engine = verifying(&page("auto"));
        let c = query_id(&engine, "c");
        engine.set_style_property(c, "appearance", "none").unwrap();
        assert!(laid_out(&mut engine));
        assert_eq!(y(&engine), y(&own));
    }
}
