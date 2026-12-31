//! Erk Engine style: computes CSS styles for an [`erk_dom::Document`] with
//! Stylo, Servo's and Firefox's style engine.
//!
//! This crate is the only one that does not forbid `unsafe`: Stylo's
//! `TElement` trait declares five methods as `unsafe fn`, and implementing
//! them is an `unsafe_code` violation even with safe bodies. See
//! docs/design/p0-architecture.md §6.1.

mod inline;
mod node;
mod restyle;
mod rules;
mod side;
mod transition;

use std::collections::HashMap;
use std::sync::Arc as StdArc;

use app_units::Au;
use erk_dom::{Document, NodeData, NodeId, local_name, ns};
use euclid::{Scale, Size2D};
use selectors::Element as _;
use style::context::{QuirksMode, SharedStyleContext};
use style::device::Device;
use style::dom::TDocument;
use style::font_metrics::FontMetrics;
use style::global_style_data::GLOBAL_STYLE_DATA;
use style::media_queries::{MediaList, MediaType};
use style::properties::style_structs::Font;
use style::queries::values::PrefersColorScheme;
use style::selector_parser::SnapshotMap;
use style::servo::media_features::PointerCapabilities;
use style::servo_arc::Arc;
use style::shared_lock::{SharedRwLock, StylesheetGuards};
use style::stylesheets::{AllowImportRules, DocumentStyleSheet, Origin, Stylesheet, UrlExtraData};
use style::stylist::Stylist;
use style::thread_state::{self, ThreadState};
use style::traversal::DomTraversal;
use style::traversal_flags::TraversalFlags;
use style::values::computed::font::{GenericFontFamily, QueryFontMetricsFlags};
use style::values::computed::{CSSPixelLength, Length};
use style_dom::ElementState;

pub use style;
pub use style::device::servo::FontMetricsProvider;
pub use style::font_metrics::FontMetrics as StyleFontMetrics;
pub use style::properties::ComputedValues;

pub use crate::inline::{
    InvalidProperty, longhands, remove_style_property, set_style_property, style_property,
};
pub use crate::restyle::Restyler;
pub use crate::rules::{MatchedDeclaration, MatchedRule, RuleOrigin};
pub use crate::transition::Transitions;
pub use erk_invalidation::Invalidation;

use crate::node::{ErkNode, NoPainters, RecalcStyle};
use crate::side::{Slot, StyledTree, fresh_slots};

const UA_CSS: &str = include_str!("ua.css");

/// Computes styles for documents rendered into a viewport of a given size.
pub struct StyleEngine {
    viewport: Size2D<f32, style_traits::CSSPixel>,
    /// Device pixels per CSS pixel.
    device_scale: f32,
    guard: SharedRwLock,
    url: UrlExtraData,
    user_agent: DocumentStyleSheet,
    font_metrics: StdArc<dyn FontMetricsProvider + Send>,
}

impl StyleEngine {
    /// `width` and `height` are the viewport size in CSS pixels.
    ///
    /// Font-relative units (`ex`, `ch`, `cap`, `ic`) use fixed fractions of
    /// the font size; use [`StyleEngine::with_font_metrics`] to measure them
    /// from real fonts.
    pub fn new(width: f32, height: f32) -> Self {
        Self::with_font_metrics(width, height, StdArc::new(FixedFontMetrics))
    }

    /// Like [`StyleEngine::new`], with font metrics answered by `font_metrics`.
    /// This crate does not load fonts; the renderer, which does, supplies them.
    pub fn with_font_metrics(
        width: f32,
        height: f32,
        font_metrics: StdArc<dyn FontMetricsProvider + Send>,
    ) -> Self {
        // Servo mode parses `appearance` only behind this pref (M5.10): a
        // page that draws its own checkbox says `appearance: none`. It
        // lets Stylo parse the other properties Servo does not lay out
        // too; Erk ignores them as before, and the WPT and Chrome
        // reference results did not move with it. Process-wide, and the
        // same for every engine.
        style_config::set_pref!("layout.unimplemented", true);
        let guard = SharedRwLock::new();
        let url = UrlExtraData::from(url::Url::parse("about:blank").expect("valid URL"));
        let user_agent = stylesheet(UA_CSS, Origin::UserAgent, &guard, &url);
        Self {
            viewport: Size2D::new(width, height),
            device_scale: 1.0,
            guard,
            url,
            user_agent,
            font_metrics,
        }
    }

    /// The same engine on a device with `scale` device pixels per CSS pixel
    /// (2 on a typical HiDPI screen). The viewport stays in CSS pixels; the
    /// scale is what `resolution` media queries see. A scale that is not a
    /// positive number is taken as 1.
    pub fn with_device_scale(mut self, scale: f32) -> Self {
        self.device_scale = if scale.is_finite() && scale > 0.0 {
            scale
        } else {
            1.0
        };
        self
    }

    /// Style every element in `doc`, using the UA stylesheet and the
    /// document's `<style>` elements.
    pub fn style(&self, doc: &Document) -> Styles {
        self.style_with(doc, &Interaction::default())
    }

    /// Like [`StyleEngine::style`], with `:hover`, `:active`, `:focus` and
    /// `:focus-within` matching what the user is doing. Everything is styled
    /// from nothing: the oracle a [`Restyler`]'s frames must agree with.
    pub fn style_with(&self, doc: &Document, interaction: &Interaction) -> Styles {
        self.style_at(
            doc,
            interaction,
            &Transitions::default(),
            &LinkedSheets::default(),
        )
    }

    /// Like [`StyleEngine::style_with`], with `transitions` running at
    /// their time (M5.12) and the linked sheets `linked` has: the oracle
    /// for a [`Restyler`]'s frame, given [`Restyler::transitions`]. They
    /// are left as they were.
    pub fn style_at(
        &self,
        doc: &Document,
        interaction: &Interaction,
        transitions: &Transitions,
        linked: &LinkedSheets,
    ) -> Styles {
        let transitions = transitions.clone();
        let sources = author_styles(doc, linked);
        let sheets: Vec<_> = sources
            .iter()
            .map(|source| self.sheet(&source.css))
            .collect();
        let mut stylist = self.stylist(&sheets);
        let slots = fresh_slots(doc, &self.url, &self.guard, &states(doc, interaction));
        let (backdrops, _) =
            self.traverse(&mut stylist, doc, &slots, &SnapshotMap::new(), &transitions);
        let computed: Vec<_> = slots.iter().map(primary).collect();
        Styles {
            backdrops,
            reacts: reacts(&stylist),
            styled: computed.iter().flatten().count(),
            read: computed.len(),
            damage: Vec::new(),
            before: Vec::new(),
            moved: Vec::new(),
            animating: false,
            links: links(sources.iter().map(|source| source.href.as_ref())),
            computed: StdArc::new(computed),
        }
    }

    /// A stylist with the UA stylesheet and the author `sheets`, in order.
    fn stylist(&self, sheets: &[DocumentStyleSheet]) -> Stylist {
        let mut stylist = Stylist::new(self.device(), QuirksMode::NoQuirks);
        let read = self.guard.read();
        stylist.append_stylesheet(self.user_agent.clone(), &read);
        for sheet in sheets {
            stylist.append_stylesheet(sheet.clone(), &read);
        }
        stylist
    }

    /// An author style sheet parsed from `css`.
    fn sheet(&self, css: &str) -> DocumentStyleSheet {
        stylesheet(css, Origin::Author, &self.guard, &self.url)
    }

    /// Run Stylo's traversal over `doc` from its root element: it styles
    /// the elements without style, those with a restyle hint and those a
    /// snapshot in `snapshots` invalidates, and goes down only where an
    /// element has dirty descendants.
    /// Style what `slots` say needs it, and return the `::backdrop` style
    /// of each modal dialog: Stylo computes it when asked (a lazy
    /// pseudo-element), from the dialog's style, every frame.
    /// `transitions` run at their time; Stylo starts, turns and cancels
    /// them as styles change. With them, the elements whose style data the
    /// traversal reached, in no order and some more than once: no other
    /// element's style changed.
    fn traverse(
        &self,
        stylist: &mut Stylist,
        doc: &Document,
        slots: &[Slot],
        snapshots: &SnapshotMap,
        transitions: &Transitions,
    ) -> (Vec<(NodeId, Arc<ComputedValues>)>, Vec<NodeId>) {
        let tree = StyledTree::new(doc, &self.guard, slots);
        tree.link();
        let Some(root) = TDocument::as_node(&ErkNode::new(&tree, doc.root())).first_element_child()
        else {
            return (Vec::new(), Vec::new());
        };

        let read = self.guard.read();
        thread_state::enter(ThreadState::LAYOUT);
        let guards = StylesheetGuards {
            author: &read,
            ua_or_user: &read,
        };
        stylist.flush(&guards).process_style(root, Some(snapshots));

        let context = SharedStyleContext {
            traversal_flags: TraversalFlags::empty(),
            stylist,
            options: GLOBAL_STYLE_DATA.options.clone(),
            guards,
            visited_styles_enabled: false,
            animations: transitions.set.clone(),
            current_time_for_animations: transitions.now,
            snapshot_map: snapshots,
            registered_speculative_painters: &NoPainters,
        };
        let token = RecalcStyle::pre_traverse(root, &context);
        if token.should_traverse() {
            // No thread pool: styling runs sequentially until the DOM is
            // proven safe to share across threads.
            style::driver::traverse_dom(&RecalcStyle::new(context), token, None);
        }
        let guards = StylesheetGuards {
            author: &read,
            ua_or_user: &read,
        };
        let backdrops = doc
            .top_layer()
            .iter()
            .filter(|id| doc.is_modal(**id))
            .filter_map(|id| {
                let dialog = slots.get(id.index() as usize).and_then(primary)?;
                let backdrop = stylist.lazily_compute_pseudo_element_style(
                    &guards,
                    ErkNode::new(&tree, *id),
                    &style::selector_parser::PseudoElement::Backdrop,
                    style::stylist::RuleInclusion::All,
                    &dialog,
                    false,
                    None,
                )?;
                Some((*id, backdrop))
            })
            .collect();
        thread_state::exit(ThreadState::LAYOUT);
        (backdrops, tree.take_touched())
    }

    fn device(&self) -> Device {
        Device::new(
            MediaType::screen(),
            QuirksMode::NoQuirks,
            self.viewport,
            Size2D::new(
                self.viewport.width * self.device_scale,
                self.viewport.height * self.device_scale,
            ),
            Scale::new(self.device_scale),
            Box::new(SharedFontMetrics(self.font_metrics.clone())),
            ComputedValues::initial_values_with_font_override(Font::initial_values()),
            PrefersColorScheme::Light,
            PointerCapabilities::default(),
            PointerCapabilities::default(),
        )
    }
}

/// A selector that does not parse.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct InvalidSelector;

/// The elements inside `scope` (not `scope` itself) that match the CSS
/// selector list `selector`, in document order, as `querySelectorAll`
/// finds them. `:scope` is `scope` when it is an element. State
/// pseudo-classes (`:hover`, `:focus`) follow `interaction`. Nothing is
/// found inside a subtree the document does not contain (M4 plan, decision
/// 2): it has no style to match against.
pub fn query(
    doc: &Document,
    scope: NodeId,
    selector: &str,
    interaction: &Interaction,
) -> Result<Vec<NodeId>, InvalidSelector> {
    use selectors::context::{
        MatchingContext, MatchingForInvalidation, MatchingMode, NeedsSelectorFlags, SelectorCaches,
    };
    use style::selector_parser::SelectorParser;

    let url = UrlExtraData::from(url::Url::parse("about:blank").expect("valid URL"));
    let list = SelectorParser::parse_author_origin_no_namespace(selector, &url)
        .map_err(|_| InvalidSelector)?;
    let guard = SharedRwLock::new();
    let slots = fresh_slots(doc, &url, &guard, &states(doc, interaction));
    let tree = StyledTree::new(doc, &guard, &slots);
    tree.link();
    if tree.node(scope).id().is_none() {
        return Ok(Vec::new());
    }
    let mut caches = SelectorCaches::default();
    let mut context = MatchingContext::new(
        MatchingMode::Normal,
        None,
        &mut caches,
        QuirksMode::NoQuirks,
        NeedsSelectorFlags::No,
        MatchingForInvalidation::No,
    );
    let is_element = |id: NodeId| doc.node(id).is_some_and(|node| node.as_element().is_some());
    if is_element(scope) {
        context.scope_element = Some(ErkNode::new(&tree, scope).opaque());
    }
    let mut found = Vec::new();
    let mut stack: Vec<NodeId> = doc.children(scope).collect();
    stack.reverse();
    while let Some(id) = stack.pop() {
        if is_element(id)
            && selectors::matching::matches_selector_list(
                &list,
                &ErkNode::new(&tree, id),
                &mut context,
            )
        {
            found.push(id);
        }
        let mut children: Vec<NodeId> = doc.children(id).collect();
        children.reverse();
        stack.extend(children);
    }
    Ok(found)
}

/// What the user is doing with a document, for the pseudo-classes that
/// follow it. An element matches `:hover` when it or a descendant is under
/// the pointer, `:active` likewise for the pressed element, `:focus` when
/// it has the focus, `:focus-within` when it or a descendant has it, and
/// `:focus-visible` when it has the focus and shows it.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Interaction {
    /// The element under the pointer.
    pub hover: Option<NodeId>,
    /// The element the primary button went down on, while it is down.
    pub active: Option<NodeId>,
    /// The element that has the focus.
    pub focus: Option<NodeId>,
    /// Whether the focused element shows that it has the focus: what moved
    /// the focus there is for the embedding to say (Selectors 4 §9.4).
    pub focus_visible: bool,
    /// The states the developer tools force, element by element (M7.1).
    pub forced: Vec<(NodeId, ForcedState)>,
}

/// A user action's state that the developer tools force on an element, as
/// if the user had put it there. It stays on that element: a forced
/// `:hover` does not reach the element's ancestors, as the user's does, nor
/// a forced `:focus` give them `:focus-within` (as in Chrome's DevTools).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum ForcedState {
    Hover,
    Active,
    Focus,
    FocusWithin,
    FocusVisible,
}

/// The result of styling one document.
#[derive(Default)]
pub struct Styles {
    /// Each arena slot's style, shared with the restyler that made them.
    computed: StdArc<Vec<Option<Arc<ComputedValues>>>>,
    /// The style each element of `damage` had at the last frame.
    before: Vec<Option<Arc<ComputedValues>>>,
    /// Each modal dialog's `::backdrop` style.
    backdrops: Vec<(NodeId, Arc<ComputedValues>)>,
    reacts: Reacts,
    /// How many elements were styled.
    styled: usize,
    /// How many arena slots were read for the styles that changed.
    read: usize,
    /// What each element whose style changed makes dirty (M5.3).
    damage: Vec<(NodeId, Invalidation)>,
    /// The elements that moved to another parent since the last frame.
    moved: Vec<NodeId>,
    /// Whether a transition is still running (M5.12).
    animating: bool,
    /// The URLs of the linked sheets.
    links: StdArc<[String]>,
}

/// Which parts of an [`Interaction`] some selector of the document's
/// stylesheets depends on.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
struct Reacts {
    hover: bool,
    active: bool,
    focus: bool,
}

impl Styles {
    /// The styles of a frame in which nothing that styles depend on
    /// changed: these, with nothing styled, damaged or moved.
    pub fn unchanged(mut self) -> Self {
        self.styled = 0;
        self.read = 0;
        self.damage.clear();
        self.before.clear();
        self.moved.clear();
        self
    }

    /// Whether styling with `after` instead of `before` can change any
    /// style: a page with no `:hover` rule looks the same wherever the
    /// pointer is.
    pub fn react_to(&self, before: &Interaction, after: &Interaction) -> bool {
        (self.reacts.hover && before.hover != after.hover)
            || (self.reacts.active && before.active != after.active)
            || (self.reacts.focus && before.focus != after.focus)
    }

    /// The URL of every linked style sheet of the document, in tree order:
    /// what the host is asked for (p1-contract §6). A URL linked twice is
    /// here twice. Styling reads the sheets' elements, and only when they
    /// may have changed: walking the document for them once more cost each
    /// changed frame 0.8 ms on 10 000 elements (M7.7).
    pub fn linked_sheets(&self) -> &[String] {
        &self.links
    }

    /// The computed style of an element, or `None` for non-elements and
    /// elements that were not styled (for example inside `display: none`).
    ///
    /// `id` must come from the document these styles were computed for.
    pub fn computed(&self, id: NodeId) -> Option<Arc<ComputedValues>> {
        self.computed.get(id.index() as usize)?.clone()
    }

    /// The `::backdrop` style of modal dialog `id` (M5.9); `None` for an
    /// element that is not one.
    pub fn backdrop(&self, id: NodeId) -> Option<Arc<ComputedValues>> {
        self.backdrops
            .iter()
            .find(|(dialog, _)| *dialog == id)
            .map(|(_, style)| style.clone())
    }

    /// How many elements were styled: all of them when styling from
    /// nothing, those whose style was computed again when restyling. What
    /// styling cost (M5.0's counters).
    pub fn styled(&self) -> usize {
        self.styled
    }

    /// How many arena slots styling read for the styles that changed:
    /// every one when styling from nothing or after walking the tree for
    /// what came and went, only those Stylo's traversal reached otherwise.
    /// What a frame that kept the tree's shape saved (M5.14): B20's
    /// keystroke read all 18 000 of them.
    pub fn read(&self) -> usize {
        self.read
    }

    /// The elements whose style changed since the last frame, each with
    /// what the change makes dirty: repainting, layout, shaping (M5 plan,
    /// decision 10). Empty when styling from nothing.
    pub fn damage(&self) -> &[(NodeId, Invalidation)] {
        &self.damage
    }

    /// The style each element of [`Self::damage`] had at the last frame,
    /// in its order: what the frame's new styles are compared with once
    /// the last frame's styles are let go (M5.14).
    pub fn before(&self) -> &[Option<Arc<ComputedValues>>] {
        &self.before
    }

    /// The elements that moved to another parent since the last frame:
    /// what their new place gives them (a containing block, a language)
    /// may not show in their style. Empty when styling from nothing.
    pub fn moved(&self) -> &[NodeId] {
        &self.moved
    }

    /// Whether a transition is still running or waiting for its delay: the
    /// styles change with the clock alone, and a frame is due at the next
    /// tick (M5.12). False when styling from nothing.
    pub fn animating(&self) -> bool {
        self.animating
    }
}

/// Which parts of an [`Interaction`] some selector of `stylist`'s sheets
/// depends on.
fn reacts(stylist: &Stylist) -> Reacts {
    let depends = |state| {
        stylist
            .iter_origins()
            .any(|(data, _)| data.has_state_dependency(state))
    };
    Reacts {
        hover: depends(ElementState::HOVER),
        active: depends(ElementState::ACTIVE),
        focus: depends(ElementState::FOCUS | ElementState::FOCUS_WITHIN | ElementState::FOCUSRING),
    }
}

/// A slot's element style, if it has one.
fn primary(slot: &Slot) -> Option<Arc<ComputedValues>> {
    slot.borrow_data()?.styles.get_primary().cloned()
}

/// Each arena slot's element state: a link's, an open `details` or
/// `dialog`'s (`:open`, from its `open` attribute), an open popover's
/// (`:popover-open`: one in the top layer), a modal dialog's (`:modal`),
/// a form control's (`:checked`, `:disabled`, `:enabled`; M5.10), and
/// what `interaction` puts on the element under the pointer, the pressed
/// one and the focused one and on their ancestors.
fn states(doc: &Document, interaction: &Interaction) -> Vec<ElementState> {
    let mut states = marked_states(doc, interaction);
    let mut stack = vec![doc.root()];
    while let Some(id) = stack.pop() {
        stack.extend(doc.children(id));
        let Some(element) = doc.node(id).and_then(|node| node.as_element()) else {
            continue;
        };
        states[id.index() as usize] |= own_state(doc, id, element);
    }
    states
}

/// The state element `id` has of itself: a link's, an open `details` or
/// `dialog`'s, a form control's. [`states`] without the top layer and
/// what the user is doing.
fn own_state(doc: &Document, id: NodeId, element: &erk_dom::ElementData) -> ElementState {
    let html = element.name.ns == ns!(html);
    let attr = |name| element.attr(&name).is_some();
    let mut state = ElementState::empty();
    match element.name.local {
        local_name!("a") if attr(local_name!("href")) => {
            state |= ElementState::UNVISITED;
        }
        local_name!("details") | local_name!("dialog") if html && attr(local_name!("open")) => {
            state |= ElementState::OPEN;
        }
        _ => {}
    }
    if html && doc.checked(id) == Ok(Some(true)) {
        state |= ElementState::CHECKED;
    }
    match doc.disabled(id) {
        Some(true) => state |= ElementState::DISABLED,
        Some(false) => state |= ElementState::ENABLED,
        None => {}
    }
    state
}

/// Each arena slot's state from the top layer and from what `interaction`
/// puts on elements and their ancestors: [`states`] without the state each
/// element has of itself.
fn marked_states(doc: &Document, interaction: &Interaction) -> Vec<ElementState> {
    let mut states = vec![ElementState::empty(); doc.capacity_hint()];
    for (id, state) in marks(doc, interaction) {
        states[id.index() as usize] |= state;
    }
    states
}

/// The states [`marked_states`] gives, node by node: a node may come more
/// than once, its state being all of them. A few nodes, where
/// [`marked_states`] has a slot for every one.
fn marks(doc: &Document, interaction: &Interaction) -> Vec<(NodeId, ElementState)> {
    let mut marks = Vec::new();
    for id in doc.top_layer() {
        if doc.is_modal(*id) {
            marks.push((*id, ElementState::MODAL));
            continue;
        }
        let popover = doc
            .node(*id)
            .and_then(|node| node.as_element())
            .is_some_and(|element| element.attr(&local_name!("popover")).is_some());
        if popover {
            marks.push((*id, ElementState::POPOVER_OPEN));
        }
    }
    let mut mark = |node: Option<NodeId>, own: ElementState, inherited: ElementState| {
        let Some(node) = node.filter(|id| doc.node(*id).is_some()) else {
            return;
        };
        marks.push((node, own));
        let mut current = Some(node);
        while let Some(id) = current {
            let Some(found) = doc.node(id) else {
                break;
            };
            if found.as_element().is_some() {
                marks.push((id, inherited));
            }
            current = found.parent();
        }
    };
    mark(
        interaction.hover,
        ElementState::empty(),
        ElementState::HOVER,
    );
    mark(
        interaction.active,
        ElementState::empty(),
        ElementState::ACTIVE,
    );
    let ring = if interaction.focus_visible {
        ElementState::FOCUSRING
    } else {
        ElementState::empty()
    };
    mark(
        interaction.focus,
        ElementState::FOCUS | ring,
        ElementState::FOCUS_WITHIN,
    );
    for (id, state) in &interaction.forced {
        let element = doc.node(*id).and_then(|node| node.as_element());
        if element.is_some() {
            marks.push((*id, forced(*state)));
        }
    }
    marks
}

/// The element state a forced state puts on its element.
fn forced(state: ForcedState) -> ElementState {
    match state {
        ForcedState::Hover => ElementState::HOVER,
        ForcedState::Active => ElementState::ACTIVE,
        ForcedState::Focus => ElementState::FOCUS,
        ForcedState::FocusWithin => ElementState::FOCUS_WITHIN,
        ForcedState::FocusVisible => ElementState::FOCUSRING,
    }
}

/// Whether two computed styles are equal, property by property.
pub fn same_style(a: &ComputedValues, b: &ComputedValues) -> bool {
    a.custom_properties() == b.custom_properties()
        && a.writing_mode == b.writing_mode
        && a.effective_zoom == b.effective_zoom
        && a.get_background() == b.get_background()
        && a.get_border() == b.get_border()
        && a.get_box() == b.get_box()
        && a.get_column() == b.get_column()
        && a.get_counters() == b.get_counters()
        && a.get_effects() == b.get_effects()
        && a.get_font() == b.get_font()
        && a.get_inherited_box() == b.get_inherited_box()
        && a.get_inherited_svg() == b.get_inherited_svg()
        && a.get_inherited_table() == b.get_inherited_table()
        && a.get_inherited_text() == b.get_inherited_text()
        && a.get_inherited_ui() == b.get_inherited_ui()
        && a.get_list() == b.get_list()
        && a.get_margin() == b.get_margin()
        && a.get_outline() == b.get_outline()
        && a.get_padding() == b.get_padding()
        && a.get_position() == b.get_position()
        && a.get_svg() == b.get_svg()
        && a.get_table() == b.get_table()
        && a.get_text() == b.get_text()
        && a.get_ui() == b.get_ui()
}

/// The text of the linked style sheets the host has given (p1-contract §6,
/// `<link rel=stylesheet>`), by URL as their links name it. A sheet not
/// here is empty: not asked for yet, not answered yet, or missing.
#[derive(Clone, Debug, Default)]
pub struct LinkedSheets {
    by_url: HashMap<String, StdArc<str>>,
    revision: u64,
}

impl LinkedSheets {
    /// Sheet `url`'s text is `css` from now on.
    pub fn set(&mut self, url: &str, css: &str) {
        self.by_url.insert(url.to_owned(), StdArc::from(css));
        self.revision += 1;
    }

    /// Sheet `url` has no text: it did not load.
    pub fn remove(&mut self, url: &str) {
        if self.by_url.remove(url).is_some() {
            self.revision += 1;
        }
    }

    /// Forget every sheet, for a new document.
    pub fn clear(&mut self) {
        if !self.by_url.is_empty() {
            self.by_url.clear();
            self.revision += 1;
        }
    }

    /// Sheet `url`'s text, if it has any.
    pub fn get(&self, url: &str) -> Option<&str> {
        self.by_url.get(url).map(|css| &**css)
    }

    /// Counts the changes: a restyler that saw this revision has every
    /// sheet as it is.
    pub fn revision(&self) -> u64 {
        self.revision
    }
}

/// An author sheet of a document: the `<style>` or `<link>` element it
/// comes from, the URL a link names, and its text.
pub(crate) struct Source {
    pub(crate) owner: NodeId,
    pub(crate) href: Option<String>,
    pub(crate) css: StdArc<str>,
}

/// The author sheets: the text of every `<style>` element and of every
/// linked sheet, in tree order (p1-contract §6). A link whose sheet
/// `linked` lacks is an empty sheet in its place.
fn author_styles(doc: &Document, linked: &LinkedSheets) -> Vec<Source> {
    let mut sheets = Vec::new();
    let mut stack = vec![doc.root()];
    while let Some(id) = stack.pop() {
        let mut children: Vec<_> = doc.children(id).collect();
        children.reverse();
        stack.extend(children);
        let Some(element) = doc.node(id).and_then(|node| node.as_element()) else {
            continue;
        };
        if is_style(element) {
            let css: String = doc
                .children(id)
                .filter_map(|child| match &doc.node(child)?.data {
                    NodeData::Text(text) => Some(text.as_str()),
                    _ => None,
                })
                .collect();
            sheets.push(Source {
                owner: id,
                href: None,
                css: StdArc::from(css),
            });
        } else if let Some(href) = stylesheet_href(element) {
            sheets.push(Source {
                owner: id,
                href: Some(href.to_owned()),
                css: linked
                    .by_url
                    .get(href)
                    .cloned()
                    .unwrap_or_else(|| StdArc::from("")),
            });
        }
    }
    sheets
}

/// The URLs `sources` link, in tree order ([`Styles::linked_sheets`]).
fn links<'a>(hrefs: impl Iterator<Item = Option<&'a String>>) -> StdArc<[String]> {
    hrefs.flatten().cloned().collect()
}

/// Whether `element` is a `<style>` element, whose text is a sheet.
fn is_style(element: &erk_dom::ElementData) -> bool {
    element.name.ns == ns!(html) && element.name.local == local_name!("style")
}

/// The URL of the style sheet `element` links, if it is a `<link>` whose
/// `rel` has the `stylesheet` keyword (in any case) and not `alternate`,
/// with an `href` that is not blank.
fn stylesheet_href(element: &erk_dom::ElementData) -> Option<&str> {
    if element.name.ns != ns!(html) || element.name.local != local_name!("link") {
        return None;
    }
    let rel = element.attr(&local_name!("rel"))?;
    let has = |keyword: &str| {
        rel.split_ascii_whitespace()
            .any(|token| token.eq_ignore_ascii_case(keyword))
    };
    if !has("stylesheet") || has("alternate") {
        return None;
    }
    let href = element.attr(&local_name!("href"))?.trim();
    (!href.is_empty()).then_some(href)
}

/// Whether `id` is a `<link>` element, whose `rel` and `href` say which
/// sheet it links.
fn is_link(doc: &Document, id: NodeId) -> bool {
    doc.node(id)
        .and_then(|node| node.as_element())
        .is_some_and(|element| {
            element.name.ns == ns!(html) && element.name.local == local_name!("link")
        })
}

/// Whether text node `text` is in a `<style>` element: whether its text is
/// part of a sheet [`author_styles`] reads.
fn in_style(doc: &Document, text: NodeId) -> bool {
    doc.node(text)
        .and_then(|node| node.parent())
        .and_then(|parent| doc.node(parent)?.as_element())
        .is_some_and(is_style)
}

fn stylesheet(
    css: &str,
    origin: Origin,
    guard: &SharedRwLock,
    url: &UrlExtraData,
) -> DocumentStyleSheet {
    DocumentStyleSheet(Arc::new(Stylesheet::from_str(
        css,
        url.clone(),
        origin,
        Arc::new(guard.wrap(MediaList::empty())),
        guard.clone(),
        None,
        None,
        QuirksMode::NoQuirks,
        AllowImportRules::Yes,
    )))
}

/// Stylo's `Device` wants to own its provider, but one engine styles many
/// documents; this lets every `Device` share the engine's provider.
#[derive(Debug)]
struct SharedFontMetrics(StdArc<dyn FontMetricsProvider + Send>);

impl FontMetricsProvider for SharedFontMetrics {
    fn query_font_metrics(
        &self,
        vertical: bool,
        font: &Font,
        font_size: CSSPixelLength,
        flags: QueryFontMetricsFlags,
    ) -> FontMetrics {
        self.0.query_font_metrics(vertical, font, font_size, flags)
    }

    fn base_size_for_generic(&self, generic: GenericFontFamily) -> Length {
        self.0.base_size_for_generic(generic)
    }
}

/// Font metrics as fixed fractions of the font size, for when no fonts are
/// loaded (this crate's own tests). They only affect font-relative units
/// such as `ex` and `ch`.
#[derive(Debug)]
struct FixedFontMetrics;

impl FontMetricsProvider for FixedFontMetrics {
    fn query_font_metrics(
        &self,
        _vertical: bool,
        _font: &Font,
        font_size: CSSPixelLength,
        _flags: QueryFontMetricsFlags,
    ) -> FontMetrics {
        let size = font_size.px();
        FontMetrics {
            ascent: CSSPixelLength::new(size * 0.8),
            x_height: Some(CSSPixelLength::new(size * 0.5)),
            cap_height: Some(CSSPixelLength::new(size * 0.7)),
            zero_advance_measure: Some(CSSPixelLength::new(size * 0.5)),
            ic_width: Some(CSSPixelLength::new(size)),
            script_percent_scale_down: None,
            script_script_percent_scale_down: None,
        }
    }

    fn base_size_for_generic(&self, generic: GenericFontFamily) -> Length {
        let px = match generic {
            GenericFontFamily::Monospace => 13.0,
            _ => 16.0,
        };
        Length::from(Au::from_f32_px(px))
    }
}
