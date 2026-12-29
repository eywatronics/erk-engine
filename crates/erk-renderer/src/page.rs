//! A document that lives between frames (M2). It is parsed once, when it is
//! loaded, and every frame styles, lays out and paints it again: the element
//! state input brings (`:hover`, `:focus`), scroll positions and the host's
//! changes need a document that outlasts a frame. Styling is incremental
//! (M5.3): a frame restyles what the change journal and the user's input
//! reach. A frame whose changes only repaint keeps the last frame's layout
//! (M5.4); otherwise layout and the display list are computed in full.
//!
//! Pointer input is answered from the last frame: its hit regions, in paint
//! order, say which node is topmost at a point. What the user does (the
//! element under the pointer, the one pressed, the one focused) is kept here
//! and styled into the next frame.

mod access;
mod activation;
mod command;
mod dialog;
mod form;
mod picker;
mod popover;
mod select;

use std::cell::RefCell;
use std::sync::{Arc, Weak};

use erk_dom::{Document, ElementData, NodeData, NodeId, local_name};
use erk_style::style::computed_values::visibility::T as Visibility;
use erk_style::style::values::computed::Display;
use erk_style::{ComputedValues, Interaction, Invalidation, Restyler, StyleEngine, Styles};

use crate::display::{Content, Cull, DisplayItem, DisplayList, Extents, Frame as Rect};
use crate::layout;
use crate::messages::{
    BoxModel, CaretRect, ClipboardRequest, Cursor, Event, EventKind, ForcedState, Frame,
    FrameStats, InvalidationRecord, Key, KeyInput, KeyState, MatchedDeclaration, MatchedRule,
    Modifiers, NodeKind, PointerButton, PointerInput, PointerKind, ResourceRequest, RuleOrigin,
    Stage, Status,
};
use crate::paint;
use crate::resources::Resources;
use crate::scroll::{Offsets, Scrolling};
use crate::tables::Tables;
use crate::text::{EmbeddedFontMetrics, ShapeCache, TextEngine};
use crate::transform::Matrix;
use erk_invalidation::journal::{Changes, Journal, Snapshot};

pub(crate) struct Page {
    doc: Document,
    /// The last frame's hit regions, in paint order.
    hits: Vec<HitRegion>,
    /// Where the pointer is, while it is over the page.
    pointer_at: Option<(f32, f32)>,
    /// The last frame's styles: which elements are shown, for the focus.
    styles: Styles,
    /// The node under the pointer.
    hover: Option<NodeId>,
    /// The node the primary button went down on, until it comes up.
    pressed: Option<NodeId>,
    /// The element that has the keyboard focus.
    focus: Option<NodeId>,
    /// Whether the focused element shows it (`:focus-visible`): the
    /// keyboard moved the focus there, or it takes typing.
    focus_visible: bool,
    /// The states the developer tools force, in the order they were
    /// forced (M7.1).
    forced: Vec<(NodeId, ForcedState)>,
    /// Why nodes became dirty, while the developer tools observe (M7.1).
    causes: Option<crate::dirt::CauseLog>,
    /// Whether the user's last input was the pointer's: a focus the host
    /// moves shows unless it was, as browsers show one a script moves.
    pointer_last: bool,
    /// The node the developer tools highlight.
    highlight: Option<NodeId>,
    /// The focused text field's caret: a byte offset in its value (M5.8).
    caret: Option<(NodeId, usize)>,
    /// Where the focused field's selection starts: the caret is its other
    /// end, and with nothing selected the two are one.
    anchor: usize,
    /// What the last key asked of the clipboard, for the embedding layer.
    clipboard: Option<ClipboardRequest>,
    /// The focused text field's value when it took the focus, and whether
    /// the user has edited it since: leaving it changed is a `change`.
    focus_value: Option<(String, bool)>,
    /// Whether input moved a caret, edited a field or checked a control
    /// since the last look: the next frame shows it, though nothing the
    /// pointer is on changed.
    edited: bool,
    /// The host's clock at its last tick, in nanoseconds (p1-contract §7:
    /// the core reads no clock), and when the caret last moved: it shows
    /// for a blink from then, hides for one, and so on.
    now: u64,
    caret_since: u64,
    /// Whether the caret moved since the last frame: that frame scrolls its
    /// field to show it. Only then, so that a field the user scrolled
    /// stays where they left it.
    reveal_caret: bool,
    /// Where the last frame put the caret on the viewport.
    caret_rect: Option<CaretRect>,
    /// The last frame's viewport, in CSS pixels.
    viewport: (f32, f32),
    /// How far the user has scrolled each scroll container.
    offsets: Offsets,
    /// The last frame's scroll containers the user can scroll, innermost
    /// last, with how far each can go.
    scrollers: Vec<Scroller>,
    /// The last frame's element boxes, for the inspection queries.
    /// The last frame's list before the document's scroll, and where its
    /// boxes were.
    list: Option<KeptList>,
    /// What the last frame did, counted.
    stats: FrameStats,
    /// What changed in the document since the last frame (M5.1).
    journal: Journal,
    /// What the last frame found had changed, coalesced.
    changes: Changes,
    /// The page's key to what styling keeps between frames, and how many
    /// frames it has prepared (see [`RESTYLERS`]).
    style_key: Arc<()>,
    frames: u64,
    /// The last frame's layout, for a frame whose changes only repaint.
    layout: Option<KeptLayout>,
    /// Paragraphs as they were shaped, and the resources' revision they
    /// were shaped at (M5.4, M5.5).
    shapes: (ShapeCache, u64),
    /// What changed since the last frame that was laid out, for building
    /// only what it reaches (M5.4): a frame that only repaints does not
    /// build, and passes its changes on.
    touched: layout::Touched,
    /// The popovers' plan and memory (M5.9).
    popovers: popover::Popovers,
    /// Each dialog's return value, once it has one.
    dialogs: Vec<(NodeId, String)>,
    /// A checkbox or radio button a click changed, until the host has
    /// dispatched the click (M5.10).
    activation: Option<activation::Activation>,
    /// A drop-down select's open list (M5.10).
    picker: Option<picker::Picker>,
}

/// What earlier frames left for a frame to build on: the last frame's
/// layout when it still holds, and the paragraphs as they were shaped.
struct Last<'a> {
    kept: Option<layout::Layouts>,
    shapes: &'a mut ShapeCache,
    /// The last layout's tree, and where this one's goes.
    tree: &'a mut Option<layout::LayoutState>,
    /// The last frame's list, when the layout, the styles and the
    /// resources still hold.
    list: Option<KeptList>,
    /// The last frame's list, when the document's structure, the styles
    /// and the resources still hold but the layout does not: a layout that
    /// left every box as it was keeps its tables. With the fields whose
    /// value changed, if nothing else did: its list keeps all but their
    /// items.
    before: Option<(KeptList, Option<Vec<NodeId>>)>,
    /// The last frame's layout, when it does not hold: a layout that
    /// places again only some boxes writes those again in it (M5.14).
    stale: Option<layout::Layouts>,
    /// Whether a list may leave out boxes by their extents. The oracle
    /// walks every box: a wrong extent shows as a difference.
    bounded: bool,
}

/// A frame's layout, and the resources' revision it was made at. Another
/// viewport needs no check here: it styles everything from nothing, and a
/// style that comes is layout's damage.
struct KeptLayout {
    layouts: layout::Layouts,
    revision: u64,
}

/// The attributes layout reads besides those styles see: an image's
/// source, the language that picks fonts and case mapping, and what a
/// text field shows: its value until one is set, its type (a password's
/// bullets), its placeholder and a textarea's lines; and whether a
/// `details` is open, which decides what of it has a box.
const LAYOUT_ATTRIBUTES: [&str; 7] = [
    "src",
    "lang",
    "value",
    "type",
    "placeholder",
    "rows",
    "open",
];

/// Whether an element with `style` puts a decoration (a background or a
/// border) in its paragraph: an inline element that paints one.
fn decorated(style: &ComputedValues) -> bool {
    style.clone_display() == Display::Inline && crate::text::decoration_colors(style).2
}

/// Whether going from `old` to `new` styles, with `changes`, only
/// repaints (M5 plan, decision 10): no node or text came, went or moved,
/// no attribute layout reads changed, and every element whose style
/// changed needs no layout or shaping, and paints an inline background or
/// border only if it did before (whether one paints decides the
/// paragraph's decorations; their colours are the frame's).
fn only_repaints(new: &Styles, changes: &Changes) -> bool {
    let layout =
        Invalidation::LAYOUT_SELF | Invalidation::LAYOUT_ANCESTOR | Invalidation::TEXT_SHAPE;
    !changes.everything
        && changes.children.is_empty()
        && changes.text.is_empty()
        && changes.values.is_empty()
        && changes.layers.is_empty()
        && changes.attrs.iter().all(|change| {
            !change
                .names
                .iter()
                .any(|name| LAYOUT_ATTRIBUTES.contains(&name.as_str()))
        })
        && new
            .damage()
            .iter()
            .zip(new.before())
            .all(|((node, bits), old)| {
                !bits.intersects(layout)
                    && match (old, new.computed(*node)) {
                        (Some(old), Some(new)) => decorated(old) == decorated(&new),
                        _ => false,
                    }
            })
}

thread_local! {
    /// What styling keeps between frames (M5.3), for each page whose
    /// frames this thread prepares. It cannot travel with the page: Stylo's
    /// stylist holds a font metrics provider that is not `Send`, and the
    /// page goes to the frame thread and back every frame. So it stays on
    /// the thread that made it, found by the page's key. An entry whose
    /// page is gone is dropped at this thread's next frame.
    static RESTYLERS: RefCell<Vec<Kept>> = const { RefCell::new(Vec::new()) };
}

/// The last frame's list before the document's scroll, where its boxes
/// were, and what they were made with besides the document, its styles and
/// layout: a frame that changes none of it and scrolls the document inside
/// the band the list was made for only moves the list (p2-incremental
/// §3.7.1).
/// How far beyond the band, in viewports, sleeping text wakes between
/// frames (M5.13): a scroll of up to a viewport a frame finds what it
/// brings into the band awake.
const WARM_ZONE: f32 = 1.0;

/// How far beyond the band, in viewports, awake text stays awake: a
/// scroll back and forth does not put the warm zone to sleep and wake it
/// again.
const AWAKE_LIMIT: f32 = 3.0;

/// How many paragraphs wake between two frames, at most: ~25 µs each on
/// the card page, under a millisecond in all, while the raster paints.
const WARM_BUDGET: usize = 32;

struct KeptList {
    scrolling: Scrolling,
    /// Where each box and what it holds may paint: a list for another
    /// band walks only what may meet it.
    extents: Extents,
    content: Content,
    /// The scroll offsets but the document's.
    inner: Offsets,
    /// The scroll containers whose scroll bars showed. Another viewport
    /// needs no check here: it styles everything from nothing, and the
    /// frame is not quiet.
    bars: Vec<NodeId>,
    /// Where the scrolling and extent tables came from, for the tests.
    #[cfg(test)]
    tables: TablesFrom,
}

/// What a frame did, counted more finely than [`FrameStats`]: for the
/// tests that bound a frame's work (M5.14).
#[cfg(test)]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct Work {
    pub(crate) stats: FrameStats,
    /// The slots styling read (`Styles::read`).
    pub(crate) style_read: usize,
    /// The boxes layout placed and wrote (`layout::Layouts`).
    pub(crate) placed: usize,
    pub(crate) written: usize,
    /// Where the scrolling and extent tables came from.
    pub(crate) tables: Option<TablesFrom>,
}

/// Where a frame's scrolling and extent tables came from.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum TablesFrom {
    /// The last frame's, as they were: only the document scrolled.
    Kept,
    /// The last frame's, with the fields whose text changed measured
    /// again.
    Patched,
    /// A walk of every box.
    Walked,
}

/// What a frame asks the host for: URLs it names that are not known yet.
enum Ask {
    Nothing,
    /// Every URL the document names.
    Everything,
    /// The fonts of the text these elements show in place of what they
    /// hold (see [`crate::layout::shown_text`]).
    Shown(Vec<NodeId>),
}

/// A page's restyler, kept on a thread.
struct Kept {
    page: Weak<()>,
    /// The page's frame it last styled: one that missed frames knows
    /// nothing of their changes.
    frame: u64,
    /// What the user was doing in that frame.
    interaction: Interaction,
    /// The revision of the linked sheets it styled with.
    sheets: u64,
    /// The viewport (CSS pixels) and scale it styles for.
    viewport: (f32, f32, f32),
    restyler: Restyler,
    /// The last layout's tree and the resources' revision it was made at
    /// (M5.4). It stays here for the same reason: Taffy's styles name
    /// `calc()` values by address, which is not `Send`.
    tree: Option<(layout::LayoutState, u64)>,
}

/// What [`Page::build`] makes of the document: the display list and what
/// the page keeps of the frame.
struct Built {
    list: DisplayList,
    styles: Styles,
    layouts: layout::Layouts,
    viewport: (f32, f32),
    kept_list: KeptList,
    offsets: Offsets,
    scrollers: Vec<Scroller>,
    hits: Vec<HitRegion>,
    caret_rect: Option<CaretRect>,
    stats: FrameStats,
    /// The last frame's layout, if this one did not write in it: freed
    /// after the frame.
    stale: Option<layout::Layouts>,
}

/// The viewport of a `width` × `height` frame of device pixels at `scale`:
/// its size in CSS pixels, and the device scale.
fn viewport(width: u16, height: u16, scale: f32) -> (f32, f32, f32) {
    let scale = crate::device_scale(scale);
    (f32::from(width) / scale, f32::from(height) / scale, scale)
}

/// The style engine for a viewport.
fn style_engine((width, height, scale): (f32, f32, f32)) -> StyleEngine {
    StyleEngine::with_font_metrics(width, height, Arc::new(EmbeddedFontMetrics))
        .with_device_scale(scale)
}

/// A scroll container of the last frame.
struct Scroller {
    node: NodeId,
    max: (f32, f32),
}

impl Page {
    pub(crate) fn parse(html: &str) -> Self {
        Self::with_document(Document::parse_html(html))
    }

    /// Show `html` instead, in the same arena: every id of the document
    /// before is stale from now on (p1-contract §2). What the user was
    /// doing with the old document goes with it.
    pub(crate) fn load(&mut self, html: &str) {
        let mut doc = std::mem::take(&mut self.doc);
        doc.load_html(html);
        *self = Self::with_document(doc);
    }

    /// A page with an empty document, standing in for one that is away
    /// being prepared on the frame thread.
    pub(crate) fn empty() -> Self {
        Self::with_document(Document::new())
    }

    fn with_document(doc: Document) -> Self {
        Self {
            doc,
            hits: Vec::new(),
            pointer_at: None,
            styles: Styles::default(),
            hover: None,
            pressed: None,
            focus: None,
            focus_visible: false,
            forced: Vec::new(),
            causes: None,
            pointer_last: false,
            highlight: None,
            caret: None,
            anchor: 0,
            clipboard: None,
            focus_value: None,
            edited: false,
            now: 0,
            caret_since: 0,
            reveal_caret: false,
            caret_rect: None,
            viewport: (0.0, 0.0),
            offsets: Offsets::new(),
            scrollers: Vec::new(),
            list: None,
            stats: FrameStats::default(),
            journal: Journal::new_document(),
            changes: Changes::default(),
            style_key: Arc::new(()),
            frames: 0,
            layout: None,
            shapes: (ShapeCache::sleeping(), 0),
            touched: layout::Touched::default(),
            popovers: popover::Popovers::default(),
            dialogs: Vec::new(),
            activation: None,
            picker: None,
        }
    }

    /// Style, lay out and paint the page into a `width` × `height` frame of
    /// device pixels with the resources that have arrived, bringing the
    /// raster's `tables` up to date for it first; also return
    /// requests for the URLs it names that were not known before.
    pub(crate) fn render(
        &mut self,
        width: u16,
        height: u16,
        scale: f32,
        resources: &mut Resources,
        tables: &mut Tables,
    ) -> (Frame, Vec<ResourceRequest>) {
        let (list, requests) = self.prepare(width, height, scale, resources, &mut |_| {});
        tables.apply(resources.table_updates(&list));
        let scale = crate::device_scale(scale);
        let pixmap = paint::paint(&list, tables, width, height, scale);
        let frame = Frame::new(
            width,
            height,
            pixmap.data_as_u8_slice().to_vec(),
            list.dump(),
        );
        (frame, requests)
    }

    /// Style and lay out the page for a `width` × `height` frame of device
    /// pixels and build its display list, as [`Page::render`] paints it.
    pub(crate) fn prepare(
        &mut self,
        width: u16,
        height: u16,
        scale: f32,
        resources: &mut Resources,
        mark: &mut dyn FnMut(Stage),
    ) -> (DisplayList, Vec<ResourceRequest>) {
        let (changes, recorded) = self.journal.take(&self.doc);
        let viewport = viewport(width, height, scale);
        let styles = self.restyle(viewport, &changes, resources.sheets());
        self.touch(&changes, &styles);
        let (w, h, _) = viewport;
        let revision = resources.revision();
        if let Some(causes) = &mut self.causes {
            causes.frame(&self.doc, &changes, &styles, viewport, revision);
        }
        let last = self.layout.take();
        // Neither the document nor any element's style changed: what was
        // true of them last frame still is. The colours split the text as
        // they did; and with the same resources (the host's font catalogue
        // among them), no URL is named that was not asked for.
        let quiet = changes.count() == 0 && styles.damage().is_empty();
        let same_resources = last.as_ref().is_some_and(|kept| kept.revision == revision);
        // URLs come from `src`, from styles, and for fonts from text and
        // `lang`, and from the text fields, input buttons and drop-down
        // selects show. A frame that changed no text, attribute, child or
        // element's style, with the same resources (a new document is a
        // new revision of them), names none the last frame did not ask for
        // but in the text of the fields whose value or composition changed
        // and of the selects whose option did: only those are read, not
        // the whole document, which B20's keystroke walked (M5.14).
        let still = same_resources
            && changes.text.is_empty()
            && changes.attrs.is_empty()
            && changes.children.is_empty()
            && styles.damage().is_empty();
        let ask = if still {
            let shown: Vec<NodeId> = changes
                .values
                .iter()
                .copied()
                .chain(
                    changes
                        .checked
                        .iter()
                        .filter_map(|node| self.select_around(*node)),
                )
                .collect();
            if shown.is_empty() {
                Ask::Nothing
            } else {
                Ask::Shown(shown)
            }
        } else {
            Ask::Everything
        };
        let reusable = last.as_ref().is_some_and(|kept| {
            kept.revision == revision
                && only_repaints(&styles, &changes)
                // An option selected changes its select's label (M5.10).
                && !changes
                    .checked
                    .iter()
                    .any(|node| self.select_around(*node).is_some())
                && (quiet || kept.layouts.colours_split_alike(&self.doc, &styles))
        });
        // A layout that does not hold is dropped after the frame: freeing
        // ten thousand boxes takes milliseconds, which are no stage's.
        let (kept, stale) = if reusable {
            (last.map(|kept| kept.layouts), None)
        } else {
            (None, last)
        };
        // Fonts or images that arrived may shape the text otherwise.
        let (mut shapes, shaped_at) = std::mem::take(&mut self.shapes);
        // The last layout's tree, made at the same revision.
        let mut tree = self
            .take_tree()
            .filter(|(_, at)| *at == revision)
            .map(|(tree, _)| tree);
        if shaped_at != revision {
            shapes = ShapeCache::sleeping();
        }
        // A list holds while the layout, the styles and the resources do;
        // its tables may while only the fields' text changed.
        // Only values changed: what else the list shows is as it was.
        let fields = (changes.checked.is_empty() && changes.layers.is_empty())
            .then(|| changes.values.clone());
        let (list, before) = match self.list.take() {
            Some(list) if reusable && quiet && same_resources => (Some(list), None),
            Some(list) if still && !reusable => (None, stale.as_ref().map(|_| (list, fields))),
            _ => (None, None),
        };
        let (mut built, requests) = self.build(
            (w, h),
            styles,
            Last {
                kept,
                shapes: &mut shapes,
                tree: &mut tree,
                list,
                before,
                stale: stale.map(|stale| stale.layouts),
                bounded: true,
            },
            resources,
            ask,
            mark,
        );
        self.shapes = (shapes, revision);
        if let Some(tree) = tree {
            self.put_tree((tree, revision));
        }
        drop(built.stale.take());
        if !reusable {
            // Laid out: the tree has what changed.
            self.touched = layout::Touched::default();
        }
        let Built {
            list,
            styles,
            layouts,
            viewport,
            kept_list,
            offsets,
            scrollers,
            hits,
            caret_rect,
            stats,
            ..
        } = built;
        self.layout = Some(KeptLayout { layouts, revision });
        self.caret_rect = caret_rect;
        self.viewport = viewport;
        self.list = Some(kept_list);
        self.offsets = offsets;
        self.reveal_caret = false;
        self.scrollers = scrollers;
        self.hits = hits;
        self.styles = styles;
        self.stats = FrameStats {
            recorded,
            changes: changes.count(),
            ..stats
        };
        self.changes = changes;
        (list, requests)
    }

    /// Style the document for `viewport` with what styling kept from the
    /// last frame, `changes` being what changed since, and the linked
    /// sheets `linked` has.
    fn restyle(
        &mut self,
        viewport: (f32, f32, f32),
        changes: &Changes,
        linked: &erk_style::LinkedSheets,
    ) -> Styles {
        self.frames += 1;
        let interaction = self.interaction();
        RESTYLERS.with_borrow_mut(|kept| {
            kept.retain(|entry| entry.page.strong_count() > 0);
            let mine = kept
                .iter()
                .position(|entry| std::ptr::eq(entry.page.as_ptr(), Arc::as_ptr(&self.style_key)));
            let (mut entry, continues) = match mine.map(|at| kept.swap_remove(at)) {
                // It saw every frame, at this viewport: another viewport may
                // change media queries and viewport units anywhere.
                Some(entry) if entry.frame + 1 == self.frames && entry.viewport == viewport => {
                    (entry, true)
                }
                last => {
                    let engine = style_engine(viewport);
                    // Another viewport does not cut the transitions short;
                    // a restyler that missed a frame may hold those of
                    // nodes gone since (M5.12).
                    let restyler = match last {
                        Some(last) if last.frame + 1 == self.frames => {
                            Restyler::taking_over(engine, last.restyler)
                        }
                        _ => Restyler::new(engine),
                    };
                    (
                        Kept {
                            page: Arc::downgrade(&self.style_key),
                            frame: 0,
                            interaction: interaction.clone(),
                            sheets: linked.revision(),
                            viewport,
                            restyler,
                            tree: None,
                        },
                        false,
                    )
                }
            };
            entry.frame = self.frames;
            entry.restyler.set_time(self.now);
            // Nothing styles depend on changed: neither the document nor
            // what the user is doing (a scroll, a frame the host asked
            // for), nor a linked sheet, nor the clock for a transition. The
            // last frame's styles hold, and the restyler, which saw this
            // frame, stays in step.
            let styles = if continues
                && changes.count() == 0
                && entry.interaction == interaction
                && entry.sheets == linked.revision()
                && !self.styles.animating()
            {
                std::mem::take(&mut self.styles).unchanged()
            } else {
                // The restyler changes the styles it shares with the last
                // frame's in place once they are let go (M5.14).
                drop(std::mem::take(&mut self.styles));
                entry
                    .restyler
                    .restyle(&self.doc, &interaction, changes, linked)
            };
            entry.interaction = interaction;
            entry.sheets = linked.revision();
            kept.push(entry);
            styles
        })
    }

    /// Note what the frame's `changes` and restyle touched, as the layout
    /// tree's build reads it: elements whose style or attributes changed
    /// or that moved are built again with all they hold; nodes whose
    /// children or text changed are built again themselves.
    fn touch(&mut self, changes: &Changes, styles: &Styles) {
        let touched = &mut self.touched;
        touched
            .deep
            .extend(styles.damage().iter().map(|(node, _)| *node));
        touched.deep.extend(styles.moved());
        touched
            .deep
            .extend(changes.attrs.iter().map(|change| change.node));
        touched.shallow.extend(&changes.children);
        // A text field shows its value.
        touched.shallow.extend(&changes.values);
        // An element that joined or left the top layer has another
        // containing block, which the build gives it from its parent.
        touched.deep.extend(&changes.layers);
        touched.shallow.extend(
            changes
                .text
                .iter()
                .filter_map(|text| self.doc.node(*text)?.parent()),
        );
        // A drop-down select shows its selected option's label and is as
        // wide as its widest: whatever changed in it, or which option is
        // selected, builds it again (M5.10).
        let selects: Vec<NodeId> = self
            .touched
            .deep
            .iter()
            .chain(self.touched.shallow.iter())
            .chain(&changes.checked)
            .chain(&changes.text)
            .filter_map(|node| self.select_around(*node))
            .collect();
        self.touched.shallow.extend(selects);
    }

    /// The drop-down select `node` is in, or is.
    fn select_around(&self, node: NodeId) -> Option<NodeId> {
        let mut at = Some(node);
        while let Some(id) = at {
            if crate::layout::is_dropdown(&self.doc, id) {
                return Some(id);
            }
            at = self.doc.node(id).and_then(|found| found.parent());
        }
        None
    }

    /// The last layout's tree, from this thread's entry for the page.
    fn take_tree(&self) -> Option<(layout::LayoutState, u64)> {
        RESTYLERS.with_borrow_mut(|kept| {
            kept.iter_mut()
                .find(|entry| std::ptr::eq(entry.page.as_ptr(), Arc::as_ptr(&self.style_key)))
                .and_then(|entry| entry.tree.take())
        })
    }

    /// Keep `tree` in this thread's entry for the page, which the frame's
    /// restyle made.
    fn put_tree(&self, tree: (layout::LayoutState, u64)) {
        RESTYLERS.with_borrow_mut(|kept| {
            if let Some(entry) = kept
                .iter_mut()
                .find(|entry| std::ptr::eq(entry.page.as_ptr(), Arc::as_ptr(&self.style_key)))
            {
                entry.tree = Some(tree);
            }
        })
    }

    /// The document's state now, to check the next frame's journal with.
    pub(crate) fn snapshot(&self) -> Snapshot {
        erk_invalidation::journal::snapshot(&self.doc)
    }

    /// What really changed since `before`.
    pub(crate) fn difference(&self, before: &Snapshot) -> Changes {
        erk_invalidation::journal::difference(before, &self.doc)
    }

    /// What the last frame found had changed.
    pub(crate) fn changes(&self) -> &Changes {
        &self.changes
    }

    /// What the last frame did, counted.
    pub(crate) fn stats(&self) -> FrameStats {
        self.stats
    }

    /// What the last frame did, counted more finely.
    #[cfg(test)]
    pub(crate) fn work(&self) -> Work {
        let layouts = self.layout.as_ref().map(|kept| &kept.layouts);
        Work {
            stats: self.stats,
            style_read: self.styles.read(),
            placed: layouts.map_or(0, layout::Layouts::placed),
            written: layouts.map_or(0, layout::Layouts::written),
            tables: self.list.as_ref().map(|list| list.tables),
        }
    }

    /// The display list of the page as it is now, recomputed from nothing
    /// and changing nothing: the oracle every incremental path must agree
    /// with (M5 plan, decision 9). Today the frame is built the same way.
    pub(crate) fn oracle(
        &self,
        width: u16,
        height: u16,
        scale: f32,
        resources: &mut Resources,
    ) -> DisplayList {
        let viewport = viewport(width, height, scale);
        // The transitions as the last frame ran them, at its time (M5.12).
        let transitions = RESTYLERS.with_borrow(|kept| {
            kept.iter()
                .find(|entry| std::ptr::eq(entry.page.as_ptr(), Arc::as_ptr(&self.style_key)))
                .map(|entry| entry.restyler.transitions())
                .unwrap_or_default()
        });
        let styles = style_engine(viewport).style_at(
            &self.doc,
            &self.interaction(),
            &transitions,
            resources.sheets(),
        );
        self.build(
            (viewport.0, viewport.1),
            styles,
            Last {
                kept: None,
                shapes: &mut ShapeCache::default(),
                tree: &mut None,
                list: None,
                before: None,
                stale: None,
                bounded: false,
            },
            resources,
            Ask::Nothing,
            &mut |_| {},
        )
        .0
        .list
    }

    /// The pipeline from the document's `styles` to the display list,
    /// writing nothing back: the requests for new URLs (as `ask` says), layout
    /// (unless the last frame's, `kept`, still holds), scrolling, the
    /// display list, the hit regions and the highlight. `(w, h)` is the
    /// viewport in CSS pixels.
    fn build(
        &self,
        (w, h): (f32, f32),
        styles: Styles,
        last: Last<'_>,
        resources: &mut Resources,
        ask: Ask,
        mark: &mut dyn FnMut(Stage),
    ) -> (Built, Vec<ResourceRequest>) {
        let doc = &self.doc;
        let requests = match ask {
            Ask::Nothing => Vec::new(),
            Ask::Everything => resources.requests(doc, &styles),
            Ask::Shown(shown) => resources.requests_shown(doc, &styles, &shown),
        };
        mark(Stage::Style);
        let Last {
            kept,
            shapes,
            tree,
            list: last_list,
            before,
            stale,
            bounded,
        } = last;
        let reused = kept.is_some();
        let (layouts, since) = match kept {
            Some(layouts) => (layouts, None),
            None => {
                shapes.start_frame();
                let mut text =
                    TextEngine::with_fonts(resources.fonts()).with_cache(std::mem::take(shapes));
                let (layouts, state, since) = layout::layout_over(
                    doc,
                    &styles,
                    resources,
                    &mut text,
                    (w, h),
                    tree.take().map(|tree| (tree, &self.touched)),
                    stale,
                );
                *tree = Some(state);
                *shapes = text.into_cache();
                shapes.end_frame();
                (layouts, Some(since))
            }
        };
        mark(Stage::Layout);
        // Only what may show in the viewport.
        let view = Rect {
            x: 0.0,
            y: 0.0,
            width: w,
            height: h,
        };
        // A caret that moved scrolls its field to show it.
        let mut offsets = self.offsets.clone();
        if let Some((field, offset)) = self.caret_scroll(&layouts)
            && offsets.get(&field).copied().unwrap_or_default() != offset
        {
            offsets.insert(field, offset);
        }
        let inner: Offsets = offsets
            .iter()
            .filter(|(node, _)| **node != doc.root())
            .map(|(node, offset)| (*node, *offset))
            .collect();
        let document = offsets.get(&doc.root()).copied().unwrap_or_default();
        // The last frame's list, its bars and the fields whose items alone
        // changed, if its tables were patched.
        let mut relisting = None;
        // The last frame's boxes, if only the document scrolled.
        let (scrolling, extents, kept_content, _tables) =
            match last_list.filter(|kept| kept.inner == inner) {
                Some(mut kept) => {
                    kept.scrolling.scroll_document(document);
                    (
                        kept.scrolling,
                        kept.extents,
                        Some((kept.content, kept.bars)),
                        TablesFrom::Kept,
                    )
                }
                None => {
                    // The last frame's tables, if layout moved no box and only
                    // the text of fields changed: B20's keystroke walked every
                    // box for both (M5.14).
                    let patched = before.and_then(|(kept, fields)| {
                        let changed = since.as_ref()?.text_changed(&layouts)?;
                        let KeptList {
                            scrolling,
                            extents,
                            content,
                            bars,
                            ..
                        } = kept;
                        let (scrolling, ids) =
                            scrolling.with_text_changed(doc, &layouts, &changed, &offsets)?;
                        let extents =
                            extents.with_text_changed(doc, &styles, &layouts, &scrolling, &ids);
                        relisting = fields.map(|fields| (content, bars, fields));
                        Some((scrolling, extents))
                    });
                    let walk = || {
                        let scrolling = Scrolling::new(doc, &styles, &layouts, (w, h), &offsets);
                        let extents = Extents::new(doc, &styles, &layouts, &scrolling);
                        (scrolling, extents)
                    };
                    // A patch is what a walk makes, bit for bit: every test and
                    // fuzzed frame checks it.
                    debug_assert!(
                        patched.as_ref().is_none_or(|patched| *patched == walk()),
                        "the patched tables are not those a walk makes"
                    );
                    let (tables, (scrolling, extents)) = match patched {
                        Some(patched) => (TablesFrom::Patched, patched),
                        None => (TablesFrom::Walked, walk()),
                    };
                    (scrolling, extents, None, tables)
                }
            };
        // The scroll bars of this frame's scroll containers: a document that
        // has just grown long enough to scroll shows its own.
        let bars = self.bars_in(&scrolling, self.hover);
        let band = Some(crate::display::band(view, scrolling.document_offset()));
        // The last frame's list with the fields whose value changed listed
        // again, inside its band, with the same bars: B20's keystroke
        // listed the band again for one field (M5.14).
        let relisted = relisting
            .filter(
                |(content, kept_bars, _): &(Content, Vec<NodeId>, Vec<NodeId>)| {
                    *kept_bars == bars && content.band == band
                },
            )
            .and_then(|(content, _, fields)| {
                content.with_relisted(
                    doc, &styles, &layouts, resources, &scrolling, &bars, view, &fields,
                )
            });
        // A relisting is what a fresh list makes, item for item: every
        // test and fuzzed frame checks it.
        debug_assert!(
            relisted.as_ref().is_none_or(|(content, _)| {
                *content
                    == Content::fresh(
                        doc,
                        &styles,
                        &layouts,
                        resources,
                        &scrolling,
                        &bars,
                        (view, bounded.then_some(&extents)),
                    )
            }),
            "the relisted list is not the one a fresh list makes"
        );
        // How many items were made from the document, and whether the
        // whole band was listed.
        let (content, listed, built) = match (kept_content, relisted) {
            // The last frame's list too, inside its band, with the same bars.
            (Some((content, kept_bars)), _) if kept_bars == bars && content.band == band => {
                (content, 0, false)
            }
            (_, Some((content, made))) => (content, made, false),
            _ => {
                let cull = Cull {
                    view,
                    extents: bounded.then_some(&extents),
                    shapes: Some(&mut *shapes),
                };
                let (content, _) = Content::build(
                    doc,
                    &styles,
                    &layouts,
                    resources,
                    &scrolling,
                    &bars,
                    Some(cull),
                );
                let listed = content.len();
                (content, listed, true)
            }
        };
        let mut list = content.scrolled(&scrolling, &bars);
        let hits = hits(&list.items);
        // The selection and the caret go over the content, through the
        // transforms around their field: those its hit region was made in.
        let around = self.caret.map_or(crate::transform::IDENTITY, |(field, _)| {
            transforms_around(&hits, field)
        });
        let mut marks: Vec<DisplayItem> = self
            .selection_items(&layouts, &scrolling)
            .into_iter()
            .collect();
        marks.extend(self.composition_items(&layouts, &scrolling, &styles));
        marks.extend(self.caret_item(&layouts, &scrolling, &styles));
        if !marks.is_empty() && around != crate::transform::IDENTITY {
            list.items.push(DisplayItem::PushTransform(around));
            list.items.append(&mut marks);
            list.items.push(DisplayItem::PopTransform);
        } else {
            list.items.append(&mut marks);
        }
        let caret_rect = self
            .ime_line(&layouts, &scrolling)
            .map(|line| bounds(&around, &line));
        // A select's open list over everything, its rows hit regions of
        // their options (M5.10).
        let select_frame = self.open_picker().and_then(|(select, _)| {
            hits.iter()
                .find(|hit| hit.node == select)
                .and_then(HitRegion::frame)
        });
        let picker = self.picker_items(&styles, resources, select_frame, (w, h));
        let hits = if picker.is_empty() {
            hits
        } else {
            list.items.extend(picker);
            self::hits(&list.items)
        };
        if let Some(node) = self.highlight {
            let frames: Vec<Rect> = hits
                .iter()
                .filter(|hit| hit.node == node)
                .filter_map(HitRegion::frame)
                .collect();
            list.items.extend(highlight(&frames, layouts.get(node)));
        }
        let (laid_out, shaped) = if reused { (0, 0) } else { layouts.counts() };
        // Waking a sleeping paragraph shapes it again (M5.13).
        let shaped = shaped + if built { shapes.woken() } else { 0 };
        let stats = FrameStats {
            styled: styles.styled(),
            laid_out,
            shaped,
            items: list.items.len(),
            listed,
            // The journal's counts are the frame's, set by `prepare`.
            ..FrameStats::default()
        };
        let built = Built {
            stale: since.and_then(layout::Since::into_last),
            // What the user scrolled, as far as it still goes.
            offsets: scrolling
                .scopes
                .iter()
                .filter(|scope| scope.offset != (0.0, 0.0))
                .map(|scope| (scope.node, scope.offset))
                .collect(),
            scrollers: scrolling
                .scopes
                .iter()
                .filter(|scope| scope.user && (scope.max.0 > 0.0 || scope.max.1 > 0.0))
                .map(|scope| Scroller {
                    node: scope.node,
                    max: scope.max,
                })
                .collect(),
            kept_list: KeptList {
                scrolling,
                extents,
                content,
                inner,
                bars,
                #[cfg(test)]
                tables: _tables,
            },
            list,
            styles,
            layouts,
            viewport: (w, h),
            hits,
            caret_rect,
            stats,
        };
        mark(Stage::DisplayList);
        (built, requests)
    }

    /// Whether what the user is doing now looks different from `before`
    /// under the last frame's styles, or shows other scroll bars.
    pub(crate) fn shows_change_from(&self, before: &Interaction) -> bool {
        self.styles.react_to(before, &self.interaction())
            || self.bars(before.hover) != self.bars(self.hover)
    }

    /// The last frame's scroll containers whose scroll bars show while the
    /// pointer is over `hover`: those it is in, the document's among them.
    fn bars(&self, hover: Option<NodeId>) -> Vec<NodeId> {
        self.over(hover, self.scrollers.iter().map(|scroller| scroller.node))
    }

    /// Like [`Page::bars`], for the scroll containers of `scrolling`, the
    /// frame being made.
    fn bars_in(&self, scrolling: &Scrolling, hover: Option<NodeId>) -> Vec<NodeId> {
        self.over(
            hover,
            scrolling
                .scopes
                .iter()
                .filter(|scope| scope.user && (scope.max.0 > 0.0 || scope.max.1 > 0.0))
                .map(|scope| scope.node),
        )
    }

    /// Those of `scrollers` that `hover` is in.
    fn over(&self, hover: Option<NodeId>, scrollers: impl Iterator<Item = NodeId>) -> Vec<NodeId> {
        let Some(hover) = hover else {
            return Vec::new();
        };
        let mut path = self.element_path(hover);
        path.push(self.doc.root());
        scrollers.filter(|node| path.contains(node)).collect()
    }

    /// The wheel turned by `dx`, `dy` CSS pixels (positive: towards the
    /// end) at `x`, `y`: the innermost scroll container there that can move
    /// that way scrolls, and what it cannot take goes to the one around it,
    /// up to the document. Whether anything scrolled.
    pub(crate) fn wheel(&mut self, (dx, dy): (f32, f32), (x, y): (f32, f32)) -> bool {
        let mut path = self
            .hit_test(x, y)
            .map(|target| self.element_path(target))
            .unwrap_or_default();
        path.push(self.doc.root());
        let mut left = (dx, dy);
        let mut moved = false;
        for node in path {
            let Some(scroller) = self.scrollers.iter().find(|s| s.node == node) else {
                continue;
            };
            let offset = self.offsets.get(&node).copied().unwrap_or_default();
            let next = (
                (offset.0 + left.0).clamp(0.0, scroller.max.0),
                (offset.1 + left.1).clamp(0.0, scroller.max.1),
            );
            left = (left.0 - (next.0 - offset.0), left.1 - (next.1 - offset.1));
            if next != offset {
                moved = true;
                self.offsets.insert(node, next);
            }
            if left == (0.0, 0.0) {
                break;
            }
        }
        moved
    }

    /// What the user is doing with the page, as the next frame styles it.
    pub(crate) fn interaction(&self) -> Interaction {
        Interaction {
            hover: self.hover,
            active: self.pressed,
            focus: self.focus,
            focus_visible: self.focus_visible,
            forced: self
                .forced
                .iter()
                .map(|(id, state)| (*id, forced(*state)))
                .collect(),
        }
    }

    /// The topmost node that takes pointer input at `x`, `y` (CSS pixels) in
    /// the last frame. A point in the viewport that no box covers is the
    /// root element's, as in browsers: the canvas belongs to it.
    pub(crate) fn hit_test(&self, x: f32, y: f32) -> Option<NodeId> {
        self.hit(x, y).map(|(node, _)| node)
    }

    /// Like [`Page::hit_test`], and whether the point is on a line of text.
    fn hit(&self, x: f32, y: f32) -> Option<(NodeId, bool)> {
        let hit = self
            .hits
            .iter()
            .rev()
            .find(|hit| hit.contains((x, y)))
            .map(|hit| (hit.node, hit.text));
        let in_viewport = x >= 0.0 && y >= 0.0 && x < self.viewport.0 && y < self.viewport.1;
        // Behind a modal dialog the page is inert: a press there is the
        // dialog's (its backdrop's).
        if let Some(modal) = self.blocking_modal() {
            return match hit {
                Some((node, text)) if !self.inert(node) => Some((node, text)),
                _ => in_viewport.then_some((modal, false)),
            };
        }
        hit.or_else(|| {
            in_viewport
                .then(|| {
                    self.doc.children(self.doc.root()).find(|child| {
                        self.doc
                            .node(*child)
                            .is_some_and(|n| n.as_element().is_some())
                    })
                })
                .flatten()
                .map(|root| (root, false))
        })
    }

    /// How the pointer should look where it is: the `cursor` of what it is
    /// over; `auto` is a text cursor over text and the arrow elsewhere.
    pub(crate) fn cursor(&self) -> Cursor {
        use erk_style::style::values::specified::ui::CursorKind as Kind;
        let Some((node, text)) = self.pointer_at.and_then(|(x, y)| self.hit(x, y)) else {
            return Cursor::Default;
        };
        let Some(style) = self.styles.computed(node) else {
            return Cursor::Default;
        };
        match style.get_inherited_ui().cursor.keyword {
            Kind::Auto if text => Cursor::Text,
            Kind::Auto | Kind::Default => Cursor::Default,
            Kind::None => Cursor::None,
            Kind::ContextMenu => Cursor::ContextMenu,
            Kind::Help => Cursor::Help,
            Kind::Pointer => Cursor::Pointer,
            Kind::Progress => Cursor::Progress,
            Kind::Wait => Cursor::Wait,
            Kind::Cell => Cursor::CellSelect,
            Kind::Crosshair => Cursor::Crosshair,
            Kind::Text => Cursor::Text,
            Kind::VerticalText => Cursor::VerticalText,
            Kind::Alias => Cursor::Alias,
            Kind::Copy => Cursor::Copy,
            Kind::Move => Cursor::Move,
            Kind::NoDrop => Cursor::NoDrop,
            Kind::NotAllowed => Cursor::NotAllowed,
            Kind::Grab => Cursor::Grab,
            Kind::Grabbing => Cursor::Grabbing,
            Kind::EResize => Cursor::EResize,
            Kind::NResize => Cursor::NResize,
            Kind::NeResize => Cursor::NeResize,
            Kind::NwResize => Cursor::NwResize,
            Kind::SResize => Cursor::SResize,
            Kind::SeResize => Cursor::SeResize,
            Kind::SwResize => Cursor::SwResize,
            Kind::WResize => Cursor::WResize,
            Kind::EwResize => Cursor::EwResize,
            Kind::NsResize => Cursor::NsResize,
            Kind::NeswResize => Cursor::NeswResize,
            Kind::NwseResize => Cursor::NwseResize,
            Kind::ColResize => Cursor::ColResize,
            Kind::RowResize => Cursor::RowResize,
            Kind::AllScroll => Cursor::AllScroll,
            Kind::ZoomIn => Cursor::ZoomIn,
            Kind::ZoomOut => Cursor::ZoomOut,
        }
    }

    /// Pointer input: the node under the pointer hovers; a press of the
    /// primary button makes it active and moves the focus; a press and a
    /// release make a click on the deepest node both are in (UI Events §3.5,
    /// as browsers do when the pointer moves between the two).
    pub(crate) fn pointer(&mut self, input: &PointerInput) -> Vec<Event> {
        let target = self.hit_test(input.x, input.y);
        // A drag that started in the focused text field selects in it.
        if input.kind == PointerKind::Move
            && let Some((field, _)) = self.caret
            && self.pressed == Some(field)
            && let Some(at) = self.caret_at_point(field, (input.x, input.y))
            && self.caret != Some((field, at))
        {
            self.caret = Some((field, at));
            self.caret_since = self.now;
            self.reveal_caret = true;
            self.edited = true;
        }
        self.hover = match input.kind {
            PointerKind::Leave => None,
            _ => target,
        };
        self.pointer_at = match input.kind {
            PointerKind::Leave => None,
            _ => Some((input.x, input.y)),
        };
        match (input.kind, input.button) {
            (PointerKind::Down, PointerButton::Primary) => {
                self.pointer_last = true;
                self.pressed = target;
                self.popover_press_down(target);
                self.picker_press_down(target);
                // The focus goes to the focusable element pressed, or away
                // when there is none, as in browsers.
                let focus = target.and_then(|target| {
                    self.element_path(target)
                        .into_iter()
                        .find(|node| self.focusable(*node))
                });
                let events = self.move_focus(focus, input.modifiers, false);
                // A press in a text field puts its caret where it pressed.
                if let Some(field) = focus
                    && let Some(at) = self.caret_at_point(field, (input.x, input.y))
                {
                    // A press ends what an input method was composing.
                    self.end_composition();
                    // Shift extends the selection to the press, as it
                    // extends it to where an arrow moves.
                    let extends = input.modifiers.shift && events.is_empty();
                    if !extends {
                        self.anchor = at;
                    }
                    self.caret = Some((field, at));
                    self.caret_since = self.now;
                    self.reveal_caret = true;
                    self.edited = true;
                }
                events
            }
            (PointerKind::Up, PointerButton::Primary) => {
                // Light dismiss comes before the click (HTML §6.12.4).
                let mut events = self.popover_press_up(target);
                let (Some(down), Some(up)) = (self.pressed.take(), target) else {
                    return events;
                };
                let Some(clicked) = self.common_ancestor(down, up) else {
                    return events;
                };
                events.extend(self.click(clicked, (input.x, input.y), input.modifiers));
                events
            }
            _ => Vec::new(),
        }
    }

    /// Keyboard input: the key itself, at the focused element or else the
    /// body, as DOM's keydown and keyup. What it does by default is
    /// [`Page::key_default`], done only if the host does not prevent it.
    pub(crate) fn key(&mut self, input: &KeyInput) -> Option<Event> {
        let target = self.key_target()?;
        let kind = match input.state {
            KeyState::Down => EventKind::KeyDown,
            KeyState::Up => EventKind::KeyUp,
        };
        let mut event = self.event(kind, target, (0.0, 0.0), input.modifiers);
        event.key = Some(input.key.clone());
        Some(event)
    }

    /// Where a key event goes: the focused element, else the body, else
    /// the root element.
    fn key_target(&self) -> Option<NodeId> {
        if let Some(focused) = self.focus.filter(|node| self.doc.node(*node).is_some()) {
            return Some(focused);
        }
        let html = self.doc.children(self.doc.root()).find(|child| {
            self.doc
                .node(*child)
                .is_some_and(|node| node.as_element().is_some())
        })?;
        let body = self.doc.children(html).find(|child| {
            self.doc
                .node(*child)
                .and_then(|node| node.as_element())
                .is_some_and(|element| element.name.local == local_name!("body"))
        });
        Some(body.unwrap_or(html))
    }

    /// What a key does by default: Tab and Shift+Tab move the focus through
    /// the page in sequential focus order (HTML §6.6.3), wrapping around;
    /// Enter on a focused link or button and Space released on a focused
    /// button click it, as browsers do. Keyboard clicks are at 0, 0.
    pub(crate) fn key_default(&mut self, input: &KeyInput) -> Vec<Event> {
        if input.state == KeyState::Down {
            self.pointer_last = false;
        }
        let focused = self.focus.filter(|node| self.doc.node(*node).is_some());
        // In a text field, a key edits or moves the caret (M5.8).
        if input.state == KeyState::Down
            && let Some(field) = focused
            && let Some(events) = self.edit(field, input)
        {
            return events;
        }
        // A select's open list takes the keys that move in it (M5.10).
        if let Some(events) = self.picker_key(input) {
            return events;
        }
        // A drop-down select's arrows, Home and End change its selection
        // (M5.10).
        if let Some(select) = focused
            && let Some(events) = self.select_key(select, input)
        {
            return events;
        }
        match (&input.key, input.state) {
            (Key::Tab, KeyState::Down) => {
                let order = self.focus_order();
                let Some(last) = order.len().checked_sub(1) else {
                    return Vec::new();
                };
                let at = focused.and_then(|node| order.iter().position(|n| *n == node));
                let next = match (at, input.modifiers.shift) {
                    (None, false) => 0,
                    (None, true) => last,
                    (Some(i), false) => {
                        if i == last {
                            0
                        } else {
                            i + 1
                        }
                    }
                    (Some(i), true) => {
                        if i == 0 {
                            last
                        } else {
                            i - 1
                        }
                    }
                };
                self.move_focus(Some(order[next]), input.modifiers, true)
            }
            // A close request: the top `auto` popover closes.
            (Key::Escape, KeyState::Down) => self.close_request().unwrap_or_default(),
            (Key::Enter, KeyState::Down) | (Key::Space, KeyState::Up) => {
                let Some(node) = focused else {
                    return Vec::new();
                };
                // Enter in a one-line field submits its form (M5.10).
                if input.key == Key::Enter
                    && let Some(events) = self.implicit_submit(node)
                {
                    return events;
                }
                let Some(element) = self.doc.node(node).and_then(|found| found.as_element()) else {
                    return Vec::new();
                };
                let name = &element.name.local;
                let checkable = *name == local_name!("input")
                    && element.attr(&local_name!("type")).is_some_and(|kind| {
                        kind.eq_ignore_ascii_case("checkbox") || kind.eq_ignore_ascii_case("radio")
                    });
                let activates = *name == local_name!("button")
                    || (input.key == Key::Space && checkable)
                    || self.details_of_summary(node).is_some()
                    || (input.key == Key::Enter
                        && *name == local_name!("a")
                        && element.attr(&local_name!("href")).is_some());
                if activates {
                    self.click(node, (0.0, 0.0), input.modifiers)
                        .into_iter()
                        .collect()
                } else {
                    Vec::new()
                }
            }
            _ => Vec::new(),
        }
    }

    /// Move the focus to `node` without a pointer, as a screen reader or
    /// the host does (DOM's `focus()`): a focusable element takes it and
    /// shows it (`:focus-visible`), as the keyboard's would; any other
    /// node leaves it where it is.
    pub(crate) fn focus_node(&mut self, node: u64) -> Result<Vec<Event>, Status> {
        let node = self.node(node)?;
        if !self.focusable(node) {
            return Ok(Vec::new());
        }
        Ok(self.move_focus(Some(node), Modifiers::default(), true))
    }

    /// Move the focus to `focus`: a blur event for the element that had it,
    /// then a focus event for the one that has it. It shows the focus
    /// (`:focus-visible`) when the keyboard moved it, or when it takes
    /// typing, as browsers do (Selectors 4 §9.4); focus that stays where it
    /// is keeps showing or not.
    fn move_focus(
        &mut self,
        focus: Option<NodeId>,
        modifiers: Modifiers,
        by_keyboard: bool,
    ) -> Vec<Event> {
        if focus == self.focus {
            return Vec::new();
        }
        // What an input method was composing goes with the focus.
        self.end_composition();
        self.focus_visible = focus.is_some_and(|node| by_keyboard || self.takes_typing(node));
        let mut events = Vec::new();
        if let Some(old) = self
            .focus
            .take()
            .filter(|node| self.doc.node(*node).is_some())
        {
            // A field the user changed: `change` before `blur`, as
            // browsers send them.
            if let Some((before, true)) = self.focus_value.take()
                && self
                    .doc
                    .value(old)
                    .ok()
                    .flatten()
                    .is_some_and(|now| now != before)
            {
                events.push(self.event(EventKind::Change, old, (0.0, 0.0), modifiers));
            }
            events.push(self.event(EventKind::Blur, old, (0.0, 0.0), modifiers));
        }
        self.focus = focus;
        // A text field taking the focus has its caret at the end.
        let value = focus
            .filter(|node| crate::layout::text_field(&self.doc, *node).is_some())
            .and_then(|node| Some((node, self.doc.value(node).ok()??)));
        self.caret = value.as_ref().map(|(node, value)| (*node, value.len()));
        self.anchor = value.as_ref().map_or(0, |(_, value)| value.len());
        self.focus_value = value.map(|(_, value)| (value, false));
        self.edited = true;
        self.caret_since = self.now;
        self.reveal_caret = true;
        if let Some(new) = focus {
            events.push(self.event(EventKind::Focus, new, (0.0, 0.0), modifiers));
        }
        events
    }

    /// What key `input` does in text field `field`: edit its value at the
    /// caret, then an `input` event, or move the caret. `None` for a key
    /// that does neither there (Tab, Escape, Enter in a one-line field).
    fn edit(&mut self, field: NodeId, input: &KeyInput) -> Option<Vec<Event>> {
        // While an input method composes, keys are its: none edits, as in
        // browsers.
        if self.doc.composing() == Some(field) {
            return None;
        }
        let kind = crate::layout::text_field(&self.doc, field)?;
        let value = self.doc.value(field).ok()??;
        let at = self
            .caret
            .filter(|(node, _)| *node == field)
            .map_or(value.len(), |(_, at)| at);
        let at = floor_boundary(&value, at.min(value.len()));
        let anchor = floor_boundary(&value, self.anchor.min(value.len()));
        let (low, high) = (anchor.min(at), anchor.max(at));
        let selected = low < high;
        let lines = kind == crate::layout::TextField::Area;
        let (start, end) = line_around(&value, at, lines);
        // What is typed takes the selection's place.
        let replaced = |typed: &str| {
            let mut edited = value.clone();
            edited.replace_range(low..high, typed);
            (edited, low + typed.len())
        };
        // Control (not AltGr, which is Control and Alt on Windows) or Meta
        // with a key is a command, not typing.
        let command = (input.modifiers.control && !input.modifiers.alt) || input.modifiers.meta;
        let shift = input.modifiers.shift;
        let (new_value, caret) = match &input.key {
            Key::Character(typed) if command => match typed.to_lowercase().as_str() {
                "a" => {
                    // Select all: the caret at the end, the anchor at the start.
                    self.anchor = 0;
                    self.caret = Some((field, value.len()));
                    self.edited = true;
                    return Some(Vec::new());
                }
                // Copy and cut the selection, but never a password's, as
                // browsers keep it.
                "c" | "x" if selected && kind != crate::layout::TextField::Password => {
                    self.clipboard = Some(ClipboardRequest::Write(value[low..high].to_owned()));
                    if typed.eq_ignore_ascii_case("c") {
                        return Some(Vec::new());
                    }
                    replaced("")
                }
                "v" => {
                    self.clipboard = Some(ClipboardRequest::Read);
                    return Some(Vec::new());
                }
                _ => return None,
            },
            Key::Character(typed) => replaced(typed),
            Key::Space => replaced(" "),
            Key::Enter if lines => replaced("\n"),
            Key::Backspace | Key::Delete if selected => replaced(""),
            Key::Backspace => {
                let from = previous_grapheme(&value, at);
                let mut edited = value.clone();
                edited.replace_range(from..at, "");
                (edited, from)
            }
            Key::Delete => {
                let to = next_grapheme(&value, at);
                let mut edited = value.clone();
                edited.replace_range(at..to, "");
                (edited, at)
            }
            // Without Shift an arrow across a selection goes to its edge.
            Key::ArrowLeft if selected && !shift => (value.clone(), low),
            Key::ArrowRight if selected && !shift => (value.clone(), high),
            Key::ArrowLeft => (value.clone(), previous_grapheme(&value, at)),
            Key::ArrowRight => (value.clone(), next_grapheme(&value, at)),
            Key::Home => (value.clone(), start),
            Key::End => (value.clone(), end),
            Key::ArrowUp if lines => (value.clone(), line_beside(&value, at, false)),
            Key::ArrowDown if lines => (value.clone(), line_beside(&value, at, true)),
            // A one-line field has no line above or below.
            Key::ArrowUp | Key::ArrowDown => (value.clone(), at),
            _ => return None,
        };
        self.edited = true;
        // A caret that moves shows at once, as it does while typing, and
        // in view.
        self.caret_since = self.now;
        self.reveal_caret = true;
        if new_value == value {
            // Moved: with Shift the selection grows from its anchor.
            if !shift {
                self.anchor = caret;
            }
            self.caret = Some((field, caret));
            return Some(Vec::new());
        }
        self.journal.touch(&self.doc, field);
        self.doc.set_typed_value(field, &new_value).ok()?;
        // An input's line breaks are dropped: the caret stays in the value.
        let typed = self.doc.value(field).ok()??;
        let caret = floor_boundary(&typed, caret.min(typed.len()));
        self.caret = Some((field, caret));
        self.anchor = caret;
        if let Some((_, edited)) = self.focus_value.as_mut() {
            *edited = true;
        }
        Some(vec![self.event(
            EventKind::Input,
            field,
            (0.0, 0.0),
            input.modifiers,
        )])
    }

    /// The focused field's selection, painted over its text: a translucent
    /// rectangle for each line it covers, kept inside the field's content
    /// box.
    fn selection_items(
        &self,
        layouts: &layout::Layouts,
        scrolling: &Scrolling,
    ) -> Vec<DisplayItem> {
        // While an input method composes there is no selection: it took
        // the selection's place.
        let Some((field, at)) = self.caret.filter(|_| self.doc.composing().is_none()) else {
            return Vec::new();
        };
        let (Some(anchor), Some(focus)) =
            (self.shown_at(field, self.anchor), self.shown_at(field, at))
        else {
            return Vec::new();
        };
        if anchor == focus {
            return Vec::new();
        }
        let (Some(text), Some(origin), Some(field_box)) = (
            layouts.text(field),
            text_origin(layouts, scrolling, field),
            box_model(layouts, scrolling, field),
        ) else {
            return Vec::new();
        };
        // A text field's lines never sleep.
        let Some(lines) = text.layout.awake() else {
            return Vec::new();
        };
        let layout = &lines.layout;
        let cursor = |index| {
            parley::layout::Cursor::from_byte_index(
                layout,
                index,
                parley::layout::Affinity::Downstream,
            )
        };
        // The content box, in the viewport.
        let left = field_box.x + field_box.border[3] + field_box.padding[3];
        let top = field_box.y + field_box.border[0] + field_box.padding[0];
        let right = field_box.x + field_box.width - field_box.border[1] - field_box.padding[1];
        let bottom = field_box.y + field_box.height - field_box.border[2] - field_box.padding[2];
        parley::layout::Selection::new(cursor(anchor), cursor(focus))
            .geometry(layout)
            .into_iter()
            .filter_map(|(rect, _)| {
                let x0 = (origin.0 + rect.x0 as f32).max(left);
                let y0 = (origin.1 + rect.y0 as f32).max(top);
                let x1 = (origin.0 + rect.x1 as f32).min(right);
                let y1 = (origin.1 + rect.y1 as f32).min(bottom);
                (x0 < x1 && y0 < y1).then_some(DisplayItem::Rect {
                    x: x0,
                    y: y0,
                    width: x1 - x0,
                    height: y1 - y0,
                    color: SELECTION,
                })
            })
            .collect()
    }

    /// Where in text field `field`'s value a press at `point` puts the
    /// caret: the boundary nearest it in the last frame's text, a
    /// password's counted in its bullets. A placeholder's text is no
    /// value: the empty value has its one boundary.
    fn caret_at_point(&self, field: NodeId, (x, y): (f32, f32)) -> Option<usize> {
        let kind = crate::layout::text_field(&self.doc, field)?;
        let value = self.doc.value(field).ok()??;
        let layouts = &self.layout.as_ref()?.layouts;
        let scrolling = &self.list.as_ref()?.scrolling;
        let (left, top) = text_origin(layouts, scrolling, field)?;
        let text = layouts.text(field)?.layout.awake()?;
        let shown = parley::layout::Cursor::from_point(&text.layout, x - left, y - top).index();
        Some(match kind {
            crate::layout::TextField::Password => {
                let chars = shown / '\u{2022}'.len_utf8();
                value
                    .char_indices()
                    .nth(chars)
                    .map_or(value.len(), |(at, _)| at)
            }
            crate::layout::TextField::Line | crate::layout::TextField::Area => {
                // A press in what is composed is at its place in the value.
                let shown = match self.doc.composition(field) {
                    Some(composition) => {
                        let start = crate::layout::composed_at(&value, composition);
                        let end = start + composition.text.len();
                        if shown >= end {
                            shown - composition.text.len()
                        } else {
                            shown.min(start)
                        }
                    }
                    None => shown,
                };
                floor_boundary(&value, shown.min(value.len()))
            }
        })
    }

    /// If the caret moved since the last frame and is out of its field's
    /// view, the field's scroll offset that shows it: a one-line field
    /// scrolls across, a textarea down or up, by no more than it takes.
    fn caret_scroll(&self, layouts: &layout::Layouts) -> Option<(NodeId, (f32, f32))> {
        let (field, shown) = self.shown_caret().filter(|_| self.reveal_caret)?;
        let kind = crate::layout::text_field(&self.doc, field)?;
        let text = layouts.text(field)?.layout.awake()?;
        let line = parley::layout::Cursor::from_byte_index(
            &text.layout,
            shown,
            parley::layout::Affinity::Downstream,
        )
        .geometry(&text.layout, 1.0);
        let layout = layouts.get(field)?;
        let width = layout.size.width
            - layout.border.left
            - layout.border.right
            - layout.padding.left
            - layout.padding.right;
        let height = layout.size.height
            - layout.border.top
            - layout.border.bottom
            - layout.padding.top
            - layout.padding.bottom;
        let (mut x, mut y) = self.offsets.get(&field).copied().unwrap_or_default();
        let reveal = |offset: &mut f32, start: f32, end: f32, room: f32| {
            if end - *offset > room {
                *offset = end - room;
            }
            if start < *offset {
                *offset = start;
            }
            *offset = offset.max(0.0);
        };
        if kind == crate::layout::TextField::Area {
            reveal(&mut y, line.y0 as f32, line.y1 as f32, height);
        } else {
            // The caret is a pixel wide.
            reveal(&mut x, line.x0 as f32, line.x0 as f32 + 1.0, width);
        }
        Some((field, (x, y)))
    }

    /// What the last key asked of the clipboard, once.
    pub(crate) fn take_clipboard(&mut self) -> Option<ClipboardRequest> {
        self.clipboard.take()
    }

    /// `text`, from the clipboard, pasted in the focused text field: typed
    /// in at the selection, then an `input` event. Nothing without one.
    pub(crate) fn paste(&mut self, text: &str) -> Vec<Event> {
        // The caret goes with the focus: there is one only in a focused field.
        let Some((field, _)) = self.caret else {
            return Vec::new();
        };
        let typed = KeyInput {
            key: Key::Character(text.to_owned()),
            state: KeyState::Down,
            modifiers: Modifiers::default(),
        };
        self.edit(field, &typed).unwrap_or_default()
    }

    /// What an input method is composing in the focused text field (M5
    /// plan, decision 6): `text`, shown at the caret and underlined but not
    /// yet in the value, with the caret `caret` bytes into it (at its end
    /// without one). Empty text takes the composition away. A composition
    /// starting over a selection deletes it first, an `input` event. Not in
    /// a password, which takes no composition, as in browsers.
    pub(crate) fn compose(&mut self, text: &str, caret: Option<usize>) -> Vec<Event> {
        let Some((field, _)) = self.caret else {
            return Vec::new();
        };
        let Some(kind) = crate::layout::text_field(&self.doc, field)
            .filter(|kind| *kind != crate::layout::TextField::Password)
        else {
            return Vec::new();
        };
        if text.is_empty() {
            self.end_composition();
            return Vec::new();
        }
        let mut events = Vec::new();
        if self.doc.composing() != Some(field) && self.selected() {
            let delete = KeyInput {
                key: Key::Backspace,
                state: KeyState::Down,
                modifiers: Modifiers::default(),
            };
            events = self.edit(field, &delete).unwrap_or_default();
        }
        // A line takes no line break, typed or composed.
        let text: String = match kind {
            crate::layout::TextField::Area => text.to_owned(),
            _ => text.chars().filter(|c| !matches!(c, '\r' | '\n')).collect(),
        };
        let Some((_, at)) = self.caret else {
            return events;
        };
        let caret = caret.unwrap_or(text.len());
        self.journal.touch(&self.doc, field);
        let _ = self
            .doc
            .set_composition(field, Some(erk_dom::Composition { at, text, caret }));
        self.edited = true;
        self.caret_since = self.now;
        self.reveal_caret = true;
        events
    }

    /// What an input method composed, committed: the composition goes and
    /// `text` is typed in at the caret, an `input` event, as a paste is.
    pub(crate) fn commit_composition(&mut self, text: &str) -> Vec<Event> {
        self.end_composition();
        if text.is_empty() {
            return Vec::new();
        }
        self.paste(text)
    }

    /// Take away what an input method was composing, if anything: the
    /// focus moved, the user pressed elsewhere, or the method ended it.
    fn end_composition(&mut self) {
        if let Some(field) = self.doc.composing() {
            self.journal.touch(&self.doc, field);
            let _ = self.doc.set_composition(field, None);
            self.edited = true;
        }
    }

    /// Whether the focus is in a text field that takes a composition: one
    /// that is not a password.
    pub(crate) fn takes_composition(&self) -> bool {
        self.caret.is_some_and(|(field, _)| {
            crate::layout::text_field(&self.doc, field)
                .is_some_and(|kind| kind != crate::layout::TextField::Password)
        })
    }

    /// Whether the focused field has text selected.
    fn selected(&self) -> bool {
        self.caret.is_some_and(|(_, at)| at != self.anchor)
    }

    /// What an input method composes, underlined: a line a pixel high
    /// under each line of it, in the field's colour, kept inside the
    /// field's content box.
    fn composition_items(
        &self,
        layouts: &layout::Layouts,
        scrolling: &Scrolling,
        styles: &Styles,
    ) -> Vec<DisplayItem> {
        let Some((field, _)) = self.caret else {
            return Vec::new();
        };
        let (Some(composition), Some(value)) = (
            self.doc.composition(field),
            self.doc.value(field).ok().flatten(),
        ) else {
            return Vec::new();
        };
        let (Some(text), Some(origin), Some(field_box), Some(style)) = (
            layouts.text(field),
            text_origin(layouts, scrolling, field),
            box_model(layouts, scrolling, field),
            styles.computed(field),
        ) else {
            return Vec::new();
        };
        let color = crate::color::srgb_bytes(style.clone_color());
        let start = crate::layout::composed_at(&value, composition);
        let Some(lines) = text.layout.awake() else {
            return Vec::new();
        };
        let layout = &lines.layout;
        let cursor = |index| {
            parley::layout::Cursor::from_byte_index(
                layout,
                index,
                parley::layout::Affinity::Downstream,
            )
        };
        let left = field_box.x + field_box.border[3] + field_box.padding[3];
        let top = field_box.y + field_box.border[0] + field_box.padding[0];
        let right = field_box.x + field_box.width - field_box.border[1] - field_box.padding[1];
        let bottom = field_box.y + field_box.height - field_box.border[2] - field_box.padding[2];
        parley::layout::Selection::new(cursor(start), cursor(start + composition.text.len()))
            .geometry(layout)
            .into_iter()
            .filter_map(|(rect, _)| {
                let x0 = (origin.0 + rect.x0 as f32).max(left);
                let x1 = (origin.0 + rect.x1 as f32).min(right);
                let y = origin.1 + rect.y1 as f32 - 1.0;
                (x0 < x1 && y >= top && y + 1.0 <= bottom).then_some(DisplayItem::Rect {
                    x: x0,
                    y,
                    width: x1 - x0,
                    height: 1.0,
                    color,
                })
            })
            .collect()
    }

    /// Whether input moved a caret or edited a field since the last call.
    pub(crate) fn take_edited(&mut self) -> bool {
        std::mem::take(&mut self.edited)
    }

    /// The host's clock is at `now`. Whether the caret shows or hides
    /// otherwise than before, or a transition moved on: a frame is due.
    pub(crate) fn set_time(&mut self, now: u64) -> bool {
        let before = (self.caret_shown(), self.now);
        self.now = now.max(self.now);
        let blinked = self.caret.is_some() && before.0 != self.caret_shown();
        blinked || (self.styles.animating() && self.now > before.1)
    }

    /// When the page next looks different with nothing done to it: the
    /// caret's next blink, if there is a caret, or the next frame while a
    /// transition runs (M5.12).
    pub(crate) fn next_tick(&self) -> Option<u64> {
        let blink = self.caret.map(|_| {
            let blinks = (self.now - self.caret_since) / CARET_BLINK;
            self.caret_since + (blinks + 1) * CARET_BLINK
        });
        let frame = self
            .styles
            .animating()
            .then(|| self.now.saturating_add(FRAME_INTERVAL));
        blink.into_iter().chain(frame).min()
    }

    /// Whether the caret shows now: in the first half of each blink since
    /// it last moved.
    fn caret_shown(&self) -> bool {
        (self.now.saturating_sub(self.caret_since) / CARET_BLINK).is_multiple_of(2)
    }

    /// The focused text field's caret, painted: a line one pixel wide in
    /// the field's colour, as tall as the line it is on, where the field's
    /// text puts it.
    fn caret_item(
        &self,
        layouts: &layout::Layouts,
        scrolling: &Scrolling,
        styles: &Styles,
    ) -> Option<DisplayItem> {
        if !self.caret_shown() {
            return None;
        }
        let (field, line) = self.caret_line(layouts, scrolling)?;
        let color = crate::color::srgb_bytes(styles.computed(field)?.clone_color());
        Some(DisplayItem::Rect {
            x: line.x,
            y: line.y,
            width: line.width,
            height: line.height,
            color,
        })
    }

    /// The focused text field and where its caret is, before the
    /// transforms around the field: a line one pixel wide, as tall as the
    /// line of text it is on. Blinking does not move it.
    fn caret_line(
        &self,
        layouts: &layout::Layouts,
        scrolling: &Scrolling,
    ) -> Option<(NodeId, Rect)> {
        let (field, shown) = self.shown_caret()?;
        Some((field, line_at(layouts, scrolling, field, shown)?))
    }

    /// Where an input method's candidate window goes: at the caret, or
    /// while it composes at the start of what it composes (M5 plan,
    /// decision 6), before the transforms around the field.
    fn ime_line(&self, layouts: &layout::Layouts, scrolling: &Scrolling) -> Option<Rect> {
        let (field, at) = self.caret?;
        let shown = match self.doc.composition(field) {
            Some(composition) => {
                crate::layout::composed_at(&self.doc.value(field).ok()??, composition)
            }
            None => self.shown_at(field, at)?,
        };
        line_at(layouts, scrolling, field, shown)
    }

    /// The focused text field, and where its caret is in the text the
    /// field shows: a password's counted in bullets, past what an input
    /// method composes before it, and while it composes at its caret.
    fn shown_caret(&self) -> Option<(NodeId, usize)> {
        // The caret goes with the focus: moving it sets or clears it.
        let (field, at) = self.caret?;
        if let Some(composition) = self.doc.composition(field) {
            let value = self.doc.value(field).ok()??;
            let start = crate::layout::composed_at(&value, composition);
            let into = floor_boundary(
                &composition.text,
                composition.caret.min(composition.text.len()),
            );
            return Some((field, start + into));
        }
        Some((field, self.shown_at(field, at)?))
    }

    /// Where byte `at` of text field `field`'s value is in the text the
    /// field shows while nothing is composed in it: a password shows a
    /// bullet for each character. (While an input method composes, the
    /// caret and its window have their own places, and nothing is selected.)
    fn shown_at(&self, field: NodeId, at: usize) -> Option<usize> {
        let kind = crate::layout::text_field(&self.doc, field)?;
        let value = self.doc.value(field).ok()??;
        let at = floor_boundary(&value, at.min(value.len()));
        Some(match kind {
            crate::layout::TextField::Password => {
                value[..at].chars().count() * '\u{2022}'.len_utf8()
            }
            crate::layout::TextField::Line | crate::layout::TextField::Area => at,
        })
    }

    /// Where the focused field's caret is on the viewport (see
    /// [`CaretRect`]), as of the last frame.
    pub(crate) fn caret_rect(&self) -> Option<CaretRect> {
        self.caret_rect
    }

    fn event(
        &self,
        kind: EventKind,
        target: NodeId,
        (x, y): (f32, f32),
        modifiers: Modifiers,
    ) -> Event {
        Event {
            kind,
            target: target.to_bits(),
            path: self
                .element_path(target)
                .into_iter()
                .map(NodeId::to_bits)
                .collect(),
            x,
            y,
            modifiers,
            key: None,
            command: None,
            source: None,
        }
    }

    /// Whether `node` takes typed text: a `textarea`, or an `input` whose
    /// type is a text field's.
    fn takes_typing(&self, node: NodeId) -> bool {
        let Some(element) = self.doc.node(node).and_then(|found| found.as_element()) else {
            return false;
        };
        match &element.name.local {
            name if *name == local_name!("textarea") => true,
            name if *name == local_name!("input") => {
                element.attr(&local_name!("type")).is_none_or(|kind| {
                    [
                        "text", "search", "url", "tel", "email", "password", "number",
                    ]
                    .iter()
                    .any(|text| kind.eq_ignore_ascii_case(text))
                })
            }
            _ => false,
        }
    }

    /// Whether `node` can take the focus (HTML §6.6.2): a link, an enabled
    /// form control or an element with a `tabindex`, shown in the last frame.
    fn focusable(&self, node: NodeId) -> bool {
        let Some(element) = self.doc.node(node).and_then(|found| found.as_element()) else {
            return false;
        };
        let shown = self.styles.computed(node).is_some_and(|style| {
            style.get_box().clone_display() != Display::None
                && style.clone_visibility() == Visibility::Visible
        });
        let name = &element.name.local;
        let control = [
            local_name!("button"),
            local_name!("input"),
            local_name!("select"),
            local_name!("textarea"),
        ]
        .contains(name);
        let focusable = if control {
            // Disabled by its attribute or a fieldset (M5.10).
            self.doc.disabled(node) != Some(true)
                && !(*name == local_name!("input")
                    && element
                        .attr(&local_name!("type"))
                        .is_some_and(|kind| kind.eq_ignore_ascii_case("hidden")))
        } else {
            tabindex(element).is_some()
                || (*name == local_name!("a") && element.attr(&local_name!("href")).is_some())
                || self.details_of_summary(node).is_some()
        };
        shown
            && focusable
            && !crate::layout::hidden_in_details(&self.doc, node)
            && !self.inert(node)
    }

    /// The `details` element `node` is the summary of, if it is one.
    fn details_of_summary(&self, node: NodeId) -> Option<NodeId> {
        let details = self.doc.node(node)?.parent()?;
        (crate::layout::details_summary(&self.doc, details) == Some(node)).then_some(details)
    }

    /// What a click on `target` does by default (HTML §4.11.1): pressed in
    /// a `details`' summary, and not in a link or a control inside it, the
    /// `details` opens or closes, and a `toggle` event goes to it. Opening
    /// one of a group that shares a `name` closes the others, each with its
    /// own `toggle`. Nothing for a click anywhere else.
    pub(crate) fn click_default(&mut self, target: NodeId) -> Vec<Event> {
        // An option of a select's open list chooses itself (M5.10).
        if let Some(events) = self.choose_in_picker(target) {
            return events;
        }
        let mut node = Some(target);
        let details = loop {
            let Some(current) = node else {
                return Vec::new();
            };
            if let Some(details) = self.details_of_summary(current) {
                break details;
            }
            // A link or a control does what it does itself: a button runs
            // its command, opens or closes its popover, or submits its
            // form (M5.10).
            if self.interactive(current) {
                return self
                    .invoke_command(current)
                    .or_else(|| self.invoke_popover(current))
                    .or_else(|| self.invoke_submit(current))
                    .or_else(|| self.invoke_select(current))
                    .unwrap_or_default();
            }
            // A label focuses its control, as browsers do, then clicks it
            // (M5.10).
            if let Some(control) = self.labeled_control(current) {
                let mut events = if self.focusable(control) {
                    self.move_focus(Some(control), Modifiers::default(), false)
                } else {
                    Vec::new()
                };
                events.extend(self.click(control, (0.0, 0.0), Modifiers::default()));
                return events;
            }
            node = self.doc.node(current).and_then(|found| found.parent());
        };
        let open = |doc: &Document, id: NodeId| {
            doc.node(id)
                .and_then(|found| found.as_element())
                .is_some_and(|element| element.attr(&local_name!("open")).is_some())
        };
        let mut toggled = vec![details];
        if !open(&self.doc, details) {
            let name = self
                .doc
                .node(details)
                .and_then(|found| found.as_element())
                .and_then(|element| element.attr(&local_name!("name")))
                .filter(|name| !name.is_empty())
                .map(str::to_owned);
            if let Some(name) = name {
                let mut stack = vec![self.doc.root()];
                while let Some(id) = stack.pop() {
                    stack.extend(self.doc.children(id));
                    let same = self
                        .doc
                        .node(id)
                        .and_then(|found| found.as_element())
                        .is_some_and(|element| {
                            element.attr(&local_name!("name")) == Some(name.as_str())
                        });
                    if id != details && same && self.is_details(id) && open(&self.doc, id) {
                        toggled.push(id);
                    }
                }
            }
        }
        for id in &toggled {
            let bits = id.to_bits();
            let result = if open(&self.doc, *id) {
                self.remove_attr(bits, "open").map(|_| ())
            } else {
                self.set_attr(bits, "open", "")
            };
            debug_assert!(result.is_ok());
        }
        toggled
            .into_iter()
            .map(|id| self.event(EventKind::Toggle, id, (0.0, 0.0), Modifiers::default()))
            .collect()
    }

    /// Click the elements a `<meta name="erk-press" content="id …">` names,
    /// in order, as DOM's `click()` does: what each click does by default,
    /// with nothing prevented and the events that follow dispatched
    /// alike, and no focus moved by the click itself. What the
    /// render_html family draws a page with a popover or a dialog open
    /// from; the reference tests do the same in Chrome.
    pub(crate) fn press_from_meta(&mut self) {
        let mut ids = Vec::new();
        let mut stack = vec![self.doc.root()];
        while let Some(node) = stack.pop() {
            let mut children: Vec<_> = self.doc.children(node).collect();
            children.reverse();
            stack.extend(children);
            let Some(element) = self.doc.node(node).and_then(|found| found.as_element()) else {
                continue;
            };
            if element.name.local == local_name!("meta")
                && element.attr(&local_name!("name")) == Some("erk-press")
                && let Some(content) = element.attr(&local_name!("content"))
            {
                ids.extend(content.split_ascii_whitespace().map(str::to_owned));
            }
        }
        for token in ids {
            let Some(target) = self.element_with_id(&token) else {
                continue;
            };
            // The click itself first: a checkbox changes with it, and a
            // disabled control takes none (M5.10).
            let mut queue: Vec<Event> = self
                .click(target, (0.0, 0.0), Modifiers::default())
                .into_iter()
                .collect();
            while let Some(event) = queue.pop() {
                let mut follow = self.follow(&event, false);
                follow.reverse();
                queue.extend(follow);
            }
        }
    }

    /// What follows `event` once the host dispatched it (see
    /// [`crate::Engine::follow`]).
    pub(crate) fn follow(&mut self, event: &Event, prevented: bool) -> Vec<Event> {
        let Some(target) = NodeId::from_bits(event.target) else {
            return Vec::new();
        };
        match event.kind {
            EventKind::Click => self.after_click(target, prevented),
            EventKind::BeforeToggle => self.after_before_toggle(target, prevented),
            EventKind::Cancel => self.after_cancel(target, prevented),
            EventKind::Command => self.after_command(target, prevented),
            EventKind::Submit => {
                let submitter = event.source.and_then(NodeId::from_bits);
                self.after_submit(target, submitter, prevented)
            }
            _ => Vec::new(),
        }
    }

    /// The document, for a caller done with the page.
    pub(crate) fn into_document(self) -> Document {
        self.doc
    }

    /// Whether element `node` is a `details` element.
    fn is_details(&self, node: NodeId) -> bool {
        self.doc
            .node(node)
            .and_then(|found| found.as_element())
            .is_some_and(|element| {
                element.name.ns == erk_dom::ns!(html)
                    && element.name.local == local_name!("details")
            })
    }

    /// Whether element `node` does something of its own when pressed: a
    /// link or a control, which a summary around it leaves to it.
    fn interactive(&self, node: NodeId) -> bool {
        let Some(element) = self.doc.node(node).and_then(|found| found.as_element()) else {
            return false;
        };
        let name = &element.name.local;
        [
            local_name!("button"),
            local_name!("input"),
            local_name!("select"),
            local_name!("textarea"),
        ]
        .contains(name)
            || (*name == local_name!("a") && element.attr(&local_name!("href")).is_some())
    }

    /// The elements Tab visits, in order: positive `tabindex` values from
    /// the lowest, then the rest in document order; a negative `tabindex`
    /// takes the focus only from the pointer.
    fn focus_order(&self) -> Vec<NodeId> {
        let mut first = Vec::new();
        let mut rest = Vec::new();
        let mut stack = vec![self.doc.root()];
        while let Some(node) = stack.pop() {
            let mut children: Vec<_> = self.doc.children(node).collect();
            children.reverse();
            stack.extend(children);
            if !self.focusable(node) {
                continue;
            }
            let index = self
                .doc
                .node(node)
                .and_then(|found| found.as_element())
                .and_then(tabindex);
            match index {
                Some(index) if index < 0 => {}
                Some(index) if index > 0 => first.push((index, node)),
                _ => rest.push(node),
            }
        }
        first.sort_by_key(|(index, _)| *index);
        first
            .into_iter()
            .map(|(_, node)| node)
            .chain(rest)
            .collect()
    }

    /// `node` and its ancestor elements, up to the root element.
    fn element_path(&self, node: NodeId) -> Vec<NodeId> {
        let mut path = Vec::new();
        let mut current = Some(node);
        while let Some(id) = current {
            let Some(found) = self.doc.node(id) else {
                break;
            };
            if found.as_element().is_some() {
                path.push(id);
            }
            current = found.parent();
        }
        path
    }

    fn common_ancestor(&self, a: NodeId, b: NodeId) -> Option<NodeId> {
        let ancestors_of_b = self.element_path(b);
        self.element_path(a)
            .into_iter()
            .find(|node| ancestors_of_b.contains(node))
    }

    /// Draw the developer tools' highlight over `node`'s boxes from the next
    /// frame on; a node that is not in the document highlights nothing.
    /// Force `state` on element `node`, or stop forcing it. Whether that
    /// changed what is forced.
    pub(crate) fn force_state(
        &mut self,
        node: u64,
        state: ForcedState,
        on: bool,
    ) -> Result<bool, Status> {
        let id = self.element(node)?;
        // An element gone since takes its states with it.
        let doc = &self.doc;
        self.forced.retain(|(id, _)| doc.node(*id).is_some());
        let at = self.forced.iter().position(|kept| *kept == (id, state));
        match (at, on) {
            (None, true) => self.forced.push((id, state)),
            (Some(at), false) => {
                self.forced.remove(at);
            }
            _ => return Ok(false),
        }
        Ok(true)
    }

    /// The states forced on element `node`, in the order of
    /// [`ForcedState`]'s variants.
    pub(crate) fn forced_states(&self, node: u64) -> Result<Vec<ForcedState>, Status> {
        let id = self.element(node)?;
        let mut states: Vec<ForcedState> = self
            .forced
            .iter()
            .filter(|(kept, _)| *kept == id)
            .map(|(_, state)| *state)
            .collect();
        states.sort_by_key(|state| *state as u8);
        Ok(states)
    }

    /// Record why nodes become dirty from the next frame on, or stop and
    /// forget what was recorded.
    pub(crate) fn record_causes(&mut self, on: bool) {
        if on != self.causes.is_some() {
            self.causes = on.then(crate::dirt::CauseLog::default);
        }
    }

    /// What was recorded since the last call, oldest first.
    pub(crate) fn take_causes(&mut self) -> Vec<InvalidationRecord> {
        self.causes
            .as_mut()
            .map(crate::dirt::CauseLog::take)
            .unwrap_or_default()
    }

    /// Element `node` of the document.
    fn element(&self, node: u64) -> Result<NodeId, Status> {
        let id = self.node(node)?;
        let element = self.doc.node(id).and_then(|node| node.as_element());
        element.map(|_| id).ok_or(Status::InvalidArgument)
    }

    pub(crate) fn set_highlight(&mut self, node: Option<u64>) {
        self.highlight = node
            .and_then(NodeId::from_bits)
            .filter(|id| self.doc.node(*id).is_some());
    }

    /// The first element inside `scope` (the document for `None`) matching
    /// the selector list `selector`, in document order.
    pub(crate) fn query(
        &self,
        scope: Option<u64>,
        selector: &str,
    ) -> Result<Option<NodeId>, Status> {
        Ok(self.query_all(scope, selector)?.first().copied())
    }

    /// Every element inside `scope` (the document for `None`) matching the
    /// selector list `selector`, in document order.
    pub(crate) fn query_all(
        &self,
        scope: Option<u64>,
        selector: &str,
    ) -> Result<Vec<NodeId>, Status> {
        let scope = match scope {
            None => self.doc.root(),
            Some(bits) => self.node(bits)?,
        };
        erk_style::query(&self.doc, scope, selector, &self.interaction())
            .map_err(|_| Status::InvalidArgument)
    }

    /// `node`'s parent; the document node has none.
    pub(crate) fn parent(&self, node: u64) -> Result<Option<NodeId>, Status> {
        let id = self.node(node)?;
        Ok(self.doc.node(id).and_then(|node| node.parent()))
    }

    /// `node`'s child at `index`, in document order.
    pub(crate) fn child_at(&self, node: u64, index: usize) -> Result<Option<NodeId>, Status> {
        Ok(self.doc.children(self.node(node)?).nth(index))
    }

    /// `node`'s children, in document order.
    pub(crate) fn children(&self, node: u64) -> Result<Vec<NodeId>, Status> {
        Ok(self.doc.children(self.node(node)?).collect())
    }

    /// How many children `node` has.
    pub(crate) fn child_count(&self, node: u64) -> Result<usize, Status> {
        Ok(self.doc.children(self.node(node)?).count())
    }

    /// What `node` is.
    pub(crate) fn kind(&self, node: u64) -> Result<NodeKind, Status> {
        let id = self.node(node)?;
        Ok(match self.doc.node(id).map(|node| &node.data) {
            Some(NodeData::Document) => NodeKind::Document,
            Some(NodeData::Element(_)) => NodeKind::Element,
            Some(NodeData::Text(_)) => NodeKind::Text,
            Some(NodeData::Comment(_)) => NodeKind::Comment,
            _ => NodeKind::Other,
        })
    }

    /// An element's tag name, as HTML lowercases it; `None` for a node that
    /// is not an element.
    pub(crate) fn tag(&self, node: u64) -> Result<Option<String>, Status> {
        let id = self.node(node)?;
        Ok(self
            .doc
            .node(id)
            .and_then(|node| node.as_element())
            .map(|element| element.name.local.to_string()))
    }

    /// An element's attributes as written, in order; none for other nodes.
    pub(crate) fn attributes(&self, node: u64) -> Result<Vec<(String, String)>, Status> {
        let id = self.node(node)?;
        Ok(self
            .doc
            .node(id)
            .and_then(|node| node.as_element())
            .map(|element| {
                element
                    .attrs()
                    .iter()
                    .map(|attr| (attr.name.local.to_string(), attr.value.clone()))
                    .collect()
            })
            .unwrap_or_default())
    }

    /// `node`'s box in the last frame; `None` for a node without one (a
    /// text node, an inline element, one not displayed, one not yet laid
    /// out).
    pub(crate) fn node_box(&self, node: u64) -> Result<Option<BoxModel>, Status> {
        let id = self.node(node)?;
        Ok(self
            .layout
            .as_ref()
            .zip(self.list.as_ref())
            .and_then(|(kept, list)| box_model(&kept.layouts, &list.scrolling, id)))
    }

    /// `node`'s computed style in the last frame, as `name: value;` lines in
    /// the order of their names; `None` for a node without a style.
    pub(crate) fn computed_style(&self, node: u64) -> Result<Option<String>, Status> {
        let id = self.node(node)?;
        Ok(self.styles.computed(id).map(|style| {
            let mut out = String::new();
            for (name, value) in serialized(&style) {
                out.push_str(&format!("{name}: {value};\n"));
            }
            out
        }))
    }

    /// The rules of `node`'s cascade in the last frame, the strongest
    /// first; `None` for a node the frame did not style. The restyler that
    /// made the frame keeps what they are read from.
    pub(crate) fn matched_rules(&self, node: u64) -> Result<Option<Vec<MatchedRule>>, Status> {
        let id = self.node(node)?;
        Ok(RESTYLERS.with_borrow(|kept| {
            let entry = kept
                .iter()
                .find(|entry| std::ptr::eq(entry.page.as_ptr(), Arc::as_ptr(&self.style_key)))?;
            let rules = entry
                .restyler
                .matched_rules(&self.doc, id, &entry.interaction)?;
            Some(rules.into_iter().map(matched_rule).collect())
        }))
    }

    /// Whether `node` is a node of the document.
    pub(crate) fn contains(&self, node: u64) -> bool {
        self.node(node).is_ok()
    }

    /// The document node.
    pub(crate) fn root(&self) -> NodeId {
        self.doc.root()
    }

    /// Between frames (M5.13): wake a few of the sleeping paragraphs near
    /// the band of the last list, nearest first, so that a scroll into
    /// them does not shape them in its frame; put the awake ones far from
    /// it to sleep. Returns how many woke.
    pub(crate) fn warm(&mut self, resources: &Resources) -> usize {
        let (Some(kept), Some(list)) = (&self.layout, &self.list) else {
            return 0;
        };
        let Some(band) = list.content.band else {
            return 0;
        };
        // A band is two viewports high.
        let view = band.height / 2.0;
        let (top, bottom) = (band.y, band.y + band.height);
        let near = crate::display::paragraphs_near(
            &self.doc,
            &kept.layouts,
            &list.scrolling,
            &list.extents,
            (top - AWAKE_LIMIT * view, bottom + AWAKE_LIMIT * view),
        )
        .into_iter()
        .map(|(layout, (from, to))| (layout, (top - to).max(from - bottom).max(0.0)))
        .collect();
        self.shapes
            .0
            .warm(resources.fonts(), near, WARM_ZONE * view, WARM_BUDGET)
    }

    /// The cache its frames shape text with.
    #[cfg(test)]
    pub(crate) fn shape_cache(&self) -> &ShapeCache {
        &self.shapes.0
    }

    /// `node`'s text as `textContent` reads it: a text node's own text,
    /// else the text of every text node under it, in document order. The
    /// document node has none (DOM §4.4). Walked without recursion: the
    /// caller's stack may be a UI thread's.
    pub(crate) fn text(&self, node: u64) -> Result<String, Status> {
        let node = self.node(node)?;
        if node == self.doc.root() {
            return Ok(String::new());
        }
        if let Some(NodeData::Comment(data)) = self.doc.node(node).map(|node| &node.data) {
            // A comment's own `textContent` is its data; inside an element
            // it adds nothing, as the walk below leaves it out.
            return Ok(data.clone());
        }
        let mut text = String::new();
        let mut stack = vec![node];
        while let Some(id) = stack.pop() {
            match self.doc.node(id).map(|node| &node.data) {
                Some(NodeData::Text(own)) => text.push_str(own),
                Some(NodeData::Element(_) | NodeData::DocumentFragment) => {
                    let mut children: Vec<_> = self.doc.children(id).collect();
                    children.reverse();
                    stack.extend(children);
                }
                _ => {}
            }
        }
        Ok(text)
    }

    /// Set `node`'s text as `textContent` does; the next frame shows it.
    pub(crate) fn set_text(&mut self, node: u64, text: &str) -> Result<(), Status> {
        let node = self.node(node)?;
        self.journal.touch(&self.doc, node);
        self.doc
            .set_text(node, text)
            .map_err(|_| Status::StaleNode)?;
        // An element's text is a new text node.
        if self
            .doc
            .node(node)
            .is_some_and(|n| n.as_element().is_some())
            && let Some(child) = self.doc.children(node).next()
        {
            self.journal.created(child);
        }
        self.forget_gone_nodes();
        Ok(())
    }

    /// A new element, not in the document yet (DOM's `createElement`).
    pub(crate) fn create_element(&mut self, tag: &str) -> Result<NodeId, Status> {
        let made = self.doc.create_element(tag).map_err(status)?;
        self.journal.created(made);
        Ok(made)
    }

    /// A new text node, not in the document yet.
    pub(crate) fn create_text(&mut self, text: &str) -> NodeId {
        let made = self.doc.create_text(text);
        self.journal.created(made);
        made
    }

    /// Insert `child` into `parent`, before `before` or last, moving it from
    /// wherever it was.
    pub(crate) fn insert(
        &mut self,
        parent: u64,
        child: u64,
        before: Option<u64>,
    ) -> Result<(), Status> {
        let (parent, child) = (self.node(parent)?, self.node(child)?);
        let before = before.map(|before| self.node(before)).transpose()?;
        // The parent it leaves and the one it joins.
        if let Some(old) = self.doc.node(child).and_then(|n| n.parent()) {
            self.journal.touch(&self.doc, old);
            self.touch_list(old);
        }
        self.journal.touch(&self.doc, parent);
        self.touch_list(parent);
        let joins = !erk_invalidation::journal::connected(&self.doc, child);
        // Into an element outside the document: it may come back this
        // frame, to be compared with what it was.
        if !joins && !erk_invalidation::journal::connected(&self.doc, parent) {
            self.journal.leaving(&self.doc, child);
        }
        // A popover moved closes (HTML's removing steps).
        self.touch_top_layer(None);
        self.doc.insert(parent, child, before).map_err(status)?;
        // From outside the document into it: all of it is new there.
        if joins && erk_invalidation::journal::connected(&self.doc, child) {
            self.journal.arrived(&self.doc, child);
        }
        Ok(())
    }

    /// Remove `node` and everything in it; their ids go stale. The document
    /// node stays.
    pub(crate) fn remove(&mut self, node: u64) -> Result<(), Status> {
        let node = self.node(node)?;
        if let Some(parent) = self.doc.node(node).and_then(|n| n.parent()) {
            self.journal.touch(&self.doc, parent);
            self.touch_list(parent);
        }
        self.touch_top_layer(None);
        if !self.doc.remove(node) {
            return Err(Status::InvalidArgument);
        }
        self.forget_gone_nodes();
        Ok(())
    }

    /// Set attribute `name` of element `node`.
    pub(crate) fn set_attr(&mut self, node: u64, name: &str, value: &str) -> Result<(), Status> {
        let node = self.node(node)?;
        self.journal.touch(&self.doc, node);
        self.touch_list(node);
        let before = self.popover_kind(node);
        self.doc.set_attr(node, name, value).map_err(status)?;
        self.popover_attribute_changed(node, name, before);
        self.dialog_attribute_changed(node, name);
        Ok(())
    }

    /// Remove attribute `name` of element `node`; whether it had one.
    pub(crate) fn remove_attr(&mut self, node: u64, name: &str) -> Result<bool, Status> {
        let node = self.node(node)?;
        self.journal.touch(&self.doc, node);
        self.touch_list(node);
        let before = self.popover_kind(node);
        let had = self.doc.remove_attr(node, name).map_err(status)?;
        self.popover_attribute_changed(node, name, before);
        self.dialog_attribute_changed(node, name);
        Ok(had)
    }

    /// Note in the journal every option of the select `node` is or is in,
    /// before a change there: which option a list shows selected follows
    /// from all of them (HTML's selectedness setting algorithm), so adding,
    /// removing, disabling or marking one can select or unselect another
    /// (found by fuzzing, M5.10).
    fn touch_list(&mut self, node: NodeId) {
        let mut at = Some(node);
        while let Some(id) = at {
            let is_select = self
                .doc
                .node(id)
                .and_then(|found| found.as_element())
                .is_some_and(|element| {
                    element.name.ns == erk_dom::ns!(html)
                        && element.name.local == local_name!("select")
                });
            if is_select {
                for option in self.doc.options(id) {
                    self.journal.touch(&self.doc, option);
                }
                return;
            }
            at = self.doc.node(id).and_then(|found| found.parent());
        }
    }

    /// Attribute `name` of element `node`; `None` without one, or for a node
    /// that is not an element.
    pub(crate) fn attr(&self, node: u64, name: &str) -> Result<Option<String>, Status> {
        let node = self.node(node)?;
        let local = erk_dom::LocalName::from(name.to_ascii_lowercase());
        Ok(self
            .doc
            .node(node)
            .and_then(|node| node.as_element())
            .and_then(|element| element.attr(&local))
            .map(str::to_owned))
    }

    /// Element `node`'s value (DOM's `value`); `None` for an element that
    /// has none.
    pub(crate) fn value(&self, node: u64) -> Result<Option<String>, Status> {
        let node = self.node(node)?;
        self.doc.value(node).map_err(|_| Status::StaleNode)
    }

    /// Set element `node`'s value as DOM's `value` does. A checkbox's, a
    /// radio button's or an option's is its `value` attribute, which
    /// selectors see; the others are not painted yet (M5.8, M5.10).
    pub(crate) fn set_value(&mut self, node: u64, value: &str) -> Result<(), Status> {
        let node = self.node(node)?;
        self.journal.touch(&self.doc, node);
        // A select's value is which option is selected: the journal notes
        // its options, whose selectedness it changes (found by the oracle,
        // M5.10).
        for option in self.doc.options(node) {
            self.journal.touch(&self.doc, option);
        }
        self.doc.set_value(node, value).map_err(status)
    }

    /// Whether element `node`, a checkbox or radio button, is checked, or
    /// an option selected; `None` for any other element.
    pub(crate) fn checked(&self, node: u64) -> Result<Option<bool>, Status> {
        let node = self.node(node)?;
        self.doc.checked(node).map_err(|_| Status::StaleNode)
    }

    /// Check or uncheck element `node`, a checkbox or radio button, or
    /// select an option; a radio button checked unchecks its group, which
    /// the journal notes with it (`:checked`, M5.10).
    pub(crate) fn set_checked(&mut self, node: u64, checked: bool) -> Result<(), Status> {
        let node = self.node(node)?;
        for with in self.doc.checked_with(node) {
            self.journal.touch(&self.doc, with);
        }
        self.doc.set_checked(node, checked).map_err(status)
    }

    /// Set property `name` of element `node`'s inline style to `value`, as
    /// CSSOM's `style.setProperty` does: the `style` attribute is rewritten
    /// with it, an empty value removes it. `InvalidArgument` for a name
    /// Erk does not know or a value the property does not take; nothing
    /// changes then.
    pub(crate) fn set_style_property(
        &mut self,
        node: u64,
        name: &str,
        value: &str,
    ) -> Result<(), Status> {
        let style = self.attr(node, "style")?.unwrap_or_default();
        let style = erk_style::set_style_property(&style, name, value)
            .map_err(|_| Status::InvalidArgument)?;
        self.set_attr(node, "style", &style)
    }

    /// Remove property `name` from element `node`'s inline style.
    pub(crate) fn remove_style_property(&mut self, node: u64, name: &str) -> Result<(), Status> {
        let style = self.attr(node, "style")?.unwrap_or_default();
        let style =
            erk_style::remove_style_property(&style, name).map_err(|_| Status::InvalidArgument)?;
        self.set_attr(node, "style", &style)
    }

    /// Property `name` of element `node`'s inline style, as CSSOM's
    /// `style.getPropertyValue` serializes it; `None` when it is not set.
    pub(crate) fn style_property(&self, node: u64, name: &str) -> Result<Option<String>, Status> {
        let style = self.attr(node, "style")?.unwrap_or_default();
        erk_style::style_property(&style, name).map_err(|_| Status::InvalidArgument)
    }

    /// Let go of the scroll positions of scroll containers no longer in the
    /// document: a page that keeps making and removing scrolled boxes would
    /// otherwise keep one entry for each. The hovered, pressed, focused and
    /// highlighted node need nothing: every use checks the node is there.
    fn forget_gone_nodes(&mut self) {
        let doc = &self.doc;
        self.offsets.retain(|id, _| doc.node(*id).is_some());
        self.dialogs.retain(|(id, _)| doc.node(*id).is_some());
    }

    /// The node `bits` names: 0 and other numbers no id has are invalid, an
    /// id whose node is gone is stale.
    fn node(&self, bits: u64) -> Result<NodeId, Status> {
        let id = NodeId::from_bits(bits).ok_or(Status::InvalidArgument)?;
        self.doc.node(id).map(|_| id).ok_or(Status::StaleNode)
    }
}

/// A forced state as styling takes it.
fn forced(state: ForcedState) -> erk_style::ForcedState {
    match state {
        ForcedState::Hover => erk_style::ForcedState::Hover,
        ForcedState::Active => erk_style::ForcedState::Active,
        ForcedState::Focus => erk_style::ForcedState::Focus,
        ForcedState::FocusWithin => erk_style::ForcedState::FocusWithin,
        ForcedState::FocusVisible => erk_style::ForcedState::FocusVisible,
    }
}

/// A refused change as the API's status.
fn status(error: erk_dom::MutationError) -> Status {
    match error {
        erk_dom::MutationError::Stale => Status::StaleNode,
        erk_dom::MutationError::Hierarchy
        | erk_dom::MutationError::InvalidName
        | erk_dom::MutationError::NotAControl => Status::InvalidArgument,
    }
}

/// The box of `id`, where the last frame placed it: in CSS pixels
/// relative to the viewport, scrolled as painted. Made when asked: making
/// every element's each frame took milliseconds on a large page.
/// A matched rule as plain data, its sheet's element as the host's id.
fn matched_rule(rule: erk_style::MatchedRule) -> MatchedRule {
    use erk_style::RuleOrigin as From;
    MatchedRule {
        origin: match rule.origin {
            From::UserAgent { line, column } => RuleOrigin::UserAgent { line, column },
            From::Style {
                element,
                line,
                column,
            } => RuleOrigin::Style {
                element: element.to_bits(),
                line,
                column,
            },
            From::Linked {
                element,
                href,
                line,
                column,
            } => RuleOrigin::Linked {
                element: element.to_bits(),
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
        declarations: rule
            .declarations
            .into_iter()
            .map(|d| MatchedDeclaration {
                name: d.name,
                value: d.value,
                important: d.important,
                overridden: d.overridden,
            })
            .collect(),
    }
}

/// The highlight over a node whose border boxes on the page are `frames`
/// (p1-contract §8.1): one box with a layout shows its four zones, each in
/// its colour and none over another, margins below zero left out; the
/// fragments of an inline element, which have no box model, the content's
/// colour each.
fn highlight(frames: &[Rect], layout: Option<&taffy::Layout>) -> Vec<DisplayItem> {
    use crate::display::{
        HIGHLIGHT_BORDER, HIGHLIGHT_CONTENT, HIGHLIGHT_MARGIN, HIGHLIGHT_PADDING,
    };
    let ([border_box], Some(layout)) = (frames, layout) else {
        return frames
            .iter()
            .map(|frame| DisplayItem::Highlight(*frame, HIGHLIGHT_CONTENT))
            .collect();
    };
    let sides = |rect: &taffy::Rect<f32>| [rect.top, rect.right, rect.bottom, rect.left];
    // Grown by `by` (top, right, bottom, left), or shrunk where it is
    // negative, never below nothing.
    let grow = |frame: Rect, [top, right, bottom, left]: [f32; 4]| Rect {
        x: frame.x - left,
        y: frame.y - top,
        width: (frame.width + left + right).max(0.0),
        height: (frame.height + top + bottom).max(0.0),
    };
    let margin_box = grow(*border_box, sides(&layout.margin).map(|side| side.max(0.0)));
    let padding_box = grow(*border_box, sides(&layout.border).map(|side| -side));
    let content_box = grow(padding_box, sides(&layout.padding).map(|side| -side));
    let mut items = Vec::new();
    for (outer, inner, color) in [
        (margin_box, *border_box, HIGHLIGHT_MARGIN),
        (*border_box, padding_box, HIGHLIGHT_BORDER),
        (padding_box, content_box, HIGHLIGHT_PADDING),
    ] {
        // The ring between the two: the strips above and below, then the
        // ones to the left and right of the inner box.
        let (top, bottom) = (
            inner.y - outer.y,
            outer.y + outer.height - inner.y - inner.height,
        );
        let (left, right) = (
            inner.x - outer.x,
            outer.x + outer.width - inner.x - inner.width,
        );
        for strip in [
            Rect {
                height: top,
                ..outer
            },
            Rect {
                y: inner.y + inner.height,
                height: bottom,
                ..outer
            },
            Rect {
                y: inner.y,
                width: left,
                height: inner.height,
                ..outer
            },
            Rect {
                x: inner.x + inner.width,
                y: inner.y,
                width: right,
                height: inner.height,
            },
        ] {
            if strip.width > 0.0 && strip.height > 0.0 {
                items.push(DisplayItem::Highlight(strip, color));
            }
        }
    }
    if content_box.width > 0.0 && content_box.height > 0.0 {
        items.push(DisplayItem::Highlight(content_box, HIGHLIGHT_CONTENT));
    }
    items
}

fn box_model(layouts: &layout::Layouts, scrolling: &Scrolling, id: NodeId) -> Option<BoxModel> {
    let sides = |rect: &taffy::Rect<f32>| [rect.top, rect.right, rect.bottom, rect.left];
    // Only elements are laid out under their own id: a text node's
    // anonymous box (a line, a flex item) is not the node's.
    let layout = layouts.get(id)?;
    let (mut x, mut y) = scrolling.position(id).unwrap_or_default();
    if scrolling.moves(scrolling.scope(id)) {
        let (dx, dy) = scrolling.document_offset();
        (x, y) = (x - dx, y - dy);
    }
    Some(BoxModel {
        x,
        y,
        width: layout.size.width,
        height: layout.size.height,
        margin: sides(&layout.margin),
        border: sides(&layout.border),
        padding: sides(&layout.padding),
    })
}

/// The properties the inspection query reports, in the order of their
/// names: the longhands Erk computes and uses (docs/css-support.md). Stylo
/// offers no walk over every longhand, and most of the rest would report
/// values Erk ignores.
const INSPECTED: &[&str] = &[
    "align-items",
    "align-self",
    "background-color",
    "background-image",
    "background-position-x",
    "background-position-y",
    "background-repeat",
    "background-size",
    "border-bottom-color",
    "border-bottom-left-radius",
    "border-bottom-right-radius",
    "border-bottom-style",
    "border-bottom-width",
    "border-left-color",
    "border-left-style",
    "border-left-width",
    "border-right-color",
    "border-right-style",
    "border-right-width",
    "border-top-color",
    "border-top-left-radius",
    "border-top-right-radius",
    "border-top-style",
    "border-top-width",
    "bottom",
    "box-shadow",
    "box-sizing",
    "color",
    "column-gap",
    "cursor",
    "display",
    "flex-basis",
    "flex-direction",
    "flex-grow",
    "flex-shrink",
    "flex-wrap",
    "font-family",
    "font-size",
    "font-style",
    "font-weight",
    "height",
    "justify-content",
    "left",
    "letter-spacing",
    "line-height",
    "margin-bottom",
    "margin-left",
    "margin-right",
    "margin-top",
    "max-height",
    "max-width",
    "min-height",
    "min-width",
    "opacity",
    "overflow-x",
    "overflow-y",
    "padding-bottom",
    "padding-left",
    "padding-right",
    "padding-top",
    "pointer-events",
    "position",
    "right",
    "row-gap",
    "text-align",
    "text-decoration-line",
    "text-indent",
    "text-transform",
    "text-wrap-mode",
    "top",
    "vertical-align",
    "visibility",
    "white-space-collapse",
    "width",
    "word-spacing",
    "z-index",
];

/// The computed value of each property in [`INSPECTED`] that Stylo knows,
/// serialized as `getComputedStyle` does.
fn serialized(style: &ComputedValues) -> Vec<(&'static str, String)> {
    use erk_style::style::properties::{PropertyDeclarationId, PropertyId};
    INSPECTED
        .iter()
        .filter_map(|&name| {
            let id = PropertyId::parse_enabled_for_all_content(name)
                .ok()?
                .longhand_id()?;
            Some((
                name,
                style.computed_value_to_string(PropertyDeclarationId::Longhand(id)),
            ))
        })
        .collect()
}

/// Where a node takes pointer input: rectangles the point must be in, each
/// in the coordinates of the transforms around it (its own region and the
/// clips around it), and whether it is a line of text.
struct HitRegion {
    node: NodeId,
    within: Vec<(Matrix, Rect)>,
    text: bool,
}

impl HitRegion {
    fn contains(&self, point: (f32, f32)) -> bool {
        self.within.iter().all(|(matrix, rect)| {
            crate::transform::unapply(matrix, point).is_some_and(|(x, y)| {
                x >= rect.x && y >= rect.y && x < rect.x + rect.width && y < rect.y + rect.height
            })
        })
    }

    /// The region as a box on the page, for the highlight: its own
    /// rectangle, clipped, unless a transform moves it.
    fn frame(&self) -> Option<Rect> {
        match self.within.as_slice() {
            [(matrix, rect)] if *matrix == crate::transform::IDENTITY => Some(*rect),
            _ => None,
        }
    }
}

/// `rect` added to `within`: intersected with the last rectangle if they
/// are in the same coordinates, after it if not. `None` if nothing is left.
fn narrowed(within: &[(Matrix, Rect)], matrix: Matrix, rect: Rect) -> Option<Vec<(Matrix, Rect)>> {
    let mut out = within.to_vec();
    match out.last_mut() {
        Some((last, outer)) if *last == matrix => *outer = intersect(outer, &rect),
        _ => out.push((matrix, rect)),
    }
    let (_, last) = out.last().expect("one was just added");
    (last.width > 0.0 && last.height > 0.0).then_some(out)
}

/// The hit regions of `items` in paint order, each cut to the clips around
/// it, through the transforms around it; a region clipped away entirely is
/// gone.
fn hits(items: &[DisplayItem]) -> Vec<HitRegion> {
    let mut transforms: Vec<Matrix> = vec![crate::transform::IDENTITY];
    // The constraints of the clips open, innermost last; `None` for a clip
    // that leaves nothing.
    let mut clips: Vec<Option<Vec<(Matrix, Rect)>>> = vec![Some(Vec::new())];
    let mut hits = Vec::new();
    for item in items {
        let matrix = *transforms.last().expect("the page's own");
        match item {
            DisplayItem::PushTransform(local) => {
                transforms.push(crate::transform::then(local, &matrix));
            }
            DisplayItem::PopTransform => {
                if transforms.len() > 1 {
                    transforms.pop();
                }
            }
            // A rounded clip is taken as its rectangle: a point in a cut-off
            // corner still finds what is under it.
            DisplayItem::PushClip { frame, .. } => {
                let outer = clips.last().cloned().flatten();
                clips.push(outer.and_then(|outer| narrowed(&outer, matrix, *frame)));
            }
            DisplayItem::PopClip => {
                if clips.len() > 1 {
                    clips.pop();
                }
            }
            DisplayItem::Hit { node, frame, text } => {
                if let Some(Some(within)) = clips.last()
                    && let Some(within) = narrowed(within, matrix, *frame)
                    && let Some(node) = NodeId::from_bits(*node)
                {
                    hits.push(HitRegion {
                        node,
                        within,
                        text: *text,
                    });
                }
            }
            _ => {}
        }
    }
    hits
}

/// The transforms around `node`, as its hit regions were made in them (a
/// node's regions are all in its own); none for a node without one
/// (clipped away entirely).
fn transforms_around(hits: &[HitRegion], node: NodeId) -> Matrix {
    hits.iter()
        .find(|hit| hit.node == node)
        .and_then(|hit| hit.within.last())
        .map_or(crate::transform::IDENTITY, |(matrix, _)| *matrix)
}

/// The box on the viewport around `rect` once `matrix` has moved it.
fn bounds(matrix: &Matrix, rect: &Rect) -> CaretRect {
    let corners = [
        (rect.x, rect.y),
        (rect.x + rect.width, rect.y),
        (rect.x, rect.y + rect.height),
        (rect.x + rect.width, rect.y + rect.height),
    ]
    .map(|corner| crate::transform::apply(matrix, corner));
    let (mut left, mut top) = corners[0];
    let (mut right, mut bottom) = corners[0];
    for (x, y) in corners {
        (left, top) = (left.min(x), top.min(y));
        (right, bottom) = (right.max(x), bottom.max(y));
    }
    CaretRect {
        x: left,
        y: top,
        width: right - left,
        height: bottom - top,
    }
}

fn intersect(a: &Rect, b: &Rect) -> Rect {
    let (left, top) = (a.x.max(b.x), a.y.max(b.y));
    let right = (a.x + a.width).min(b.x + b.width);
    let bottom = (a.y + a.height).min(b.y + b.height);
    Rect {
        x: left,
        y: top,
        width: (right - left).max(0.0),
        height: (bottom - top).max(0.0),
    }
}

/// An element's `tabindex`, read as HTML reads integers: leading white
/// space, a sign, digits, and anything after them ignored.
fn tabindex(element: &ElementData) -> Option<i32> {
    let value = element
        .attr(&local_name!("tabindex"))?
        .trim_start_matches(|c: char| c.is_ascii_whitespace());
    let (negative, digits) = match value.as_bytes().first() {
        Some(b'-') => (true, &value[1..]),
        Some(b'+') => (false, &value[1..]),
        _ => (false, value),
    };
    let end = digits
        .find(|c: char| !c.is_ascii_digit())
        .unwrap_or(digits.len());
    let magnitude: i64 = digits[..end].parse().ok()?;
    let value = if negative { -magnitude } else { magnitude };
    Some(i32::try_from(value).unwrap_or(if negative { i32::MIN } else { i32::MAX }))
}

/// Where text field `field`'s text is measured from, in the viewport as
/// painted: its content box's corner, moved by the field's own scroll.
fn text_origin(
    layouts: &layout::Layouts,
    scrolling: &Scrolling,
    field: NodeId,
) -> Option<(f32, f32)> {
    let layout = layouts.get(field)?;
    let (mut x, mut y) = scrolling.content_origin(field)?;
    if scrolling.moves(scrolling.scope(field)) {
        let (dx, dy) = scrolling.document_offset();
        (x, y) = (x - dx, y - dy);
    }
    Some((
        x + layout.border.left + layout.padding.left,
        y + layout.border.top + layout.padding.top,
    ))
}

/// The caret's line at byte `shown` of the text field `field` shows: one
/// pixel wide, as tall as the line of text, in the viewport before the
/// transforms around the field.
fn line_at(
    layouts: &layout::Layouts,
    scrolling: &Scrolling,
    field: NodeId,
    shown: usize,
) -> Option<Rect> {
    let text = layouts.text(field)?.layout.awake()?;
    let line = parley::layout::Cursor::from_byte_index(
        &text.layout,
        shown,
        parley::layout::Affinity::Downstream,
    )
    .geometry(&text.layout, 1.0);
    let (left, top) = text_origin(layouts, scrolling, field)?;
    Some(Rect {
        x: left + line.x0 as f32,
        y: top + line.y0 as f32,
        width: 1.0,
        height: (line.y1 - line.y0) as f32,
    })
}

/// The colour a field's selection is painted over its text with: a
/// translucent blue, Erk's own (no `::selection` yet).
const SELECTION: crate::color::Rgba = [0, 120, 215, 90];

/// How long a caret shows, then hides, in nanoseconds: half a second, as
/// browsers blink it on most systems.
const CARET_BLINK: u64 = 500_000_000;

/// How long after a frame the next is due while a transition runs, in
/// nanoseconds: 60 frames a second. A host may tick sooner or later, at its
/// display's pace; the values come from the clock, so they do not drift.
const FRAME_INTERVAL: u64 = 16_666_667;

/// `at` or the nearest character boundary of `text` before it.
fn floor_boundary(text: &str, mut at: usize) -> usize {
    while !text.is_char_boundary(at) {
        at -= 1;
    }
    at
}

/// The grapheme cluster boundaries of `text`: where a caret may stand.
fn graphemes(text: &str) -> Vec<usize> {
    icu_segmenter::GraphemeClusterSegmenter::new()
        .segment_str(text)
        .collect()
}

/// Where the caret goes back to from `at`: one grapheme cluster back.
fn previous_grapheme(text: &str, at: usize) -> usize {
    graphemes(text)
        .into_iter()
        .rev()
        .find(|boundary| *boundary < at)
        .unwrap_or(0)
}

/// Where the caret goes on to from `at`: one grapheme cluster on.
fn next_grapheme(text: &str, at: usize) -> usize {
    graphemes(text)
        .into_iter()
        .find(|boundary| *boundary > at)
        .unwrap_or(text.len())
}

/// The start and end of the line `at` is on: the whole value of a
/// one-line field, a textarea's text between line breaks.
fn line_around(text: &str, at: usize, lines: bool) -> (usize, usize) {
    if !lines {
        return (0, text.len());
    }
    let start = text[..at].rfind('\n').map_or(0, |found| found + 1);
    let end = text[at..].find('\n').map_or(text.len(), |found| at + found);
    (start, end)
}

/// Where the caret goes from `at` to the line below (or above): as many
/// grapheme clusters in, or the line's end if it is shorter. The lines
/// are the text's, between its line breaks.
fn line_beside(text: &str, at: usize, below: bool) -> usize {
    let (start, end) = line_around(text, at, true);
    let column = graphemes(&text[start..at]).len().saturating_sub(1);
    let (from, to) = if below {
        if end == text.len() {
            return text.len();
        }
        line_around(text, end + 1, true)
    } else {
        if start == 0 {
            return 0;
        }
        line_around(text, start - 1, true)
    };
    graphemes(&text[from..to])
        .into_iter()
        .nth(column)
        .map_or(to, |boundary| from + boundary)
}

#[cfg(test)]
mod tests {
    use super::*;

    const HTML: &str = r#"<body style="margin: 0"><p style="background: #cde">Erk <b>sayfayı</b> bir kez okur.</p><div style="width: 50%; height: 20px; background: red"></div>"#;

    #[test]
    fn a_removed_scroller_leaves_no_scroll_position_behind() {
        let mut page = Page::parse(
            r#"<body style="margin: 0"><div id=s style="height: 40px; overflow: auto"><div style="height: 400px"></div></div>"#,
        );
        let mut resources = Resources::default();
        page.prepare(100, 100, 1.0, &mut resources, &mut |_| {});
        assert!(page.wheel((0.0, 50.0), (10.0, 10.0)));
        page.prepare(100, 100, 1.0, &mut resources, &mut |_| {});
        assert_eq!(page.offsets.len(), 1);
        let scroller = page.query(None, "#s").unwrap().unwrap();
        page.remove(scroller.to_bits()).unwrap();
        assert!(page.offsets.is_empty());
    }

    /// The list of the page's last frame, and its text fragments, with
    /// what lies outside `view` left out.
    fn list_in(
        page: &Page,
        resources: &Resources,
        view: Option<Rect>,
    ) -> (DisplayList, Vec<crate::display::TextFragment>) {
        let layouts = &page.layout.as_ref().expect("laid out").layouts;
        let scrolling = Scrolling::new(
            &page.doc,
            &page.styles,
            layouts,
            page.viewport,
            &page.offsets,
        );
        let bars = page.bars(page.hover);
        DisplayList::build(
            &page.doc,
            &page.styles,
            layouts,
            resources,
            &scrolling,
            &bars,
            view,
        )
    }

    /// Check the frame `page` makes now against the one with nothing left
    /// out: the same pixels, the same node under every point, and outside
    /// the transforms nothing in it that misses the band around the
    /// viewport. Whether it left something out.
    fn leaves_out_only_what_would_not_show(
        page: &mut Page,
        resources: &mut Resources,
        tables: &mut Tables,
        at: f32,
    ) -> bool {
        let (list, _) = page.prepare(200, 150, 1.0, resources, &mut |_| {});
        let (all, _) = list_in(page, resources, None);
        tables.apply(resources.table_updates(&all));
        assert!(
            paint::paint(&list, tables, 200, 150, 1.0).data_as_u8_slice()
                == paint::paint(&all, tables, 200, 150, 1.0).data_as_u8_slice(),
            "scrolled to {at}"
        );
        // A point no region covers is the root element's.
        let all_hits = hits(&all.items);
        let html = page.query(None, "html").unwrap();
        for y in (0..150).step_by(4) {
            for x in (0..200).step_by(8) {
                let point = (x as f32 + 0.5, y as f32 + 0.5);
                let topmost = all_hits.iter().rev().find(|hit| hit.contains(point));
                assert_eq!(
                    page.hit_test(point.0, point.1),
                    topmost.map(|hit| hit.node).or(html),
                    "scrolled to {at}, at {point:?}"
                );
            }
        }
        let view = Rect {
            x: 0.0,
            y: 0.0,
            width: 200.0,
            height: 150.0,
        };
        // What moves with the document is left out by the band, in the
        // document's coordinates; here it is where it is painted.
        let offset = page
            .offsets
            .get(&page.doc.root())
            .copied()
            .unwrap_or_default();
        let band = crate::display::band(view, offset);
        let painted = Rect {
            x: band.x - offset.0,
            y: band.y - offset.1,
            ..band
        };
        // Only the lines that may meet the band are measured (fragments
        // are in the document's coordinates): a span moves text 250 px at
        // most, so a line kept that far off holds a fragment as far again.
        // In a transform nothing is left out.
        let transformed = |node: NodeId| {
            let mut at = Some(node);
            while let Some(id) = at {
                if page
                    .styles
                    .computed(id)
                    .is_some_and(|style| crate::transform::transforms(&style))
                {
                    return true;
                }
                at = page.doc.node(id).and_then(|node| node.parent());
            }
            false
        };
        let (_, fragments) = list_in(page, resources, Some(view));
        let far: Vec<_> = fragments
            .iter()
            .filter(|f| !transformed(f.node))
            .filter(|f| f.y + f.height < band.y - 510.0 || f.y > band.y + band.height + 510.0)
            .collect();
        assert!(far.is_empty(), "scrolled to {at}: {far:?}");
        let mut transforms = 0;
        for item in &list.items {
            match item {
                DisplayItem::PushTransform(_) => transforms += 1,
                DisplayItem::PopTransform => transforms -= 1,
                DisplayItem::Glyphs(run) if transforms == 0 => assert!(
                    run.glyphs.iter().any(|glyph| {
                        glyph.y + 2.0 * run.size >= painted.y
                            && glyph.y - 3.0 * run.size <= painted.y + painted.height
                    }),
                    "scrolled to {at}: {run:?}"
                ),
                item if transforms == 0 => assert!(
                    crate::display::ink(item).is_none_or(|ink| crate::display::meets(painted, ink)),
                    "scrolled to {at}: {item:?}"
                ),
                _ => {}
            }
        }
        list.items.len() < all.items.len()
    }

    #[test]
    fn what_is_left_out_of_the_viewport_would_not_have_shown() {
        // Things that paint, or take the pointer, past their box: a
        // blurred shadow, a shadow moved far, glyphs taller than their
        // line, text moved by a relatively positioned span or raised by
        // `vertical-align`, an inline background padded past its line, text
        // moved in an anonymous paragraph, lines pushed down by a tall
        // inline box, a transformed box and what is painted after it, one
        // lifted far from the box that holds it, a scroll container, fixed
        // boxes on their own and inside a box.
        let lines: String = (0..12)
            .map(|i| format!("<p>satır {i} <span style='background: #fd8'>vurgu</span> devam</p>"))
            .collect();
        let html = format!(
            "<body style='margin: 0; font: 14px Noto Sans'>{lines}\
             <div id=blur style='height: 30px; margin: 0 20px; background: #fff; box-shadow: 0 0 40px 10px #345'></div>\
             {lines}\
             <p id=big style='font-size: 60px; line-height: 10px'>Büyük</p>\
             {lines}\
             <div id=far style='height: 20px; width: 50px; box-shadow: 0 300px 0 #c33'></div>\
             {lines}\
             <div id=spread style='height: 10px; width: 50px; margin-left: 60px; box-shadow: 0 0 0 40px #a5c'></div>\
             <p id=moved><span style='position: relative; top: 250px; background: #9cf'>aşağı kayan</span></p>\
             {lines}\
             <p id=raised>x <span style='vertical-align: 80px'>yukarı</span></p>\
             {lines}\
             <p id=padded>a <span style='padding: 40px 0; background: #fc9; border-bottom: 3px solid #333'>dolgulu</span> b</p>\
             {lines}\
             <div id=anonymous>önce <span style='position: relative; top: 250px'>anonim kayan</span><p>blok</p></div>\
             {lines}\
             <div id=nested style='height: 10px'><div style='position: fixed; left: 100px; top: 100px; width: 20px; height: 20px; background: #f0f'></div></div>\
             {lines}\
             <div id=lifted style='height: 10px'><div style='transform: translateY(-500px); height: 20px; background: #0cc'>yukarı dönüşen</div></div>\
             {lines}\
             <p id=tall>önce <span style='display: inline-block; width: 10px; height: 300px; background: #888'></span> sonra<br>alt satır</p>\
             {lines}\
             <div id=turned style='transform: translateY(400px); background: #6a6; height: 20px'>dönüşen</div>\
             <div style='position: relative; background: #39c; height: 10px'>sonra</div>\
             <div style='height: 120px; overflow: auto'><div style='height: 600px; background: linear-gradient(#fff, #000)'>kap</div></div>\
             <div style='position: fixed; bottom: 0; left: 0; width: 30px; height: 10px; background: #e33'></div>\
             {lines}{lines}"
        );
        let mut page = Page::parse(&html);
        let mut resources = Resources::default();
        let mut tables = Tables::default();
        page.prepare(200, 150, 1.0, &mut resources, &mut |_| {});
        // Where each of them is in the document, top and bottom.
        let place = |page: &Page, selector: &str| {
            let id = page.query(None, selector).unwrap().unwrap();
            let model = page.node_box(id.to_bits()).unwrap().unwrap();
            (model.y, model.y + model.height)
        };
        // Just past each edge, and as far past as the thing reaches.
        let mut at: Vec<f32> = Vec::new();
        for (selector, reach) in [
            ("#blur", 10.0 + 60.0),
            ("#big", 60.0),
            ("#far", 320.0),
            ("#spread", 40.0),
            ("#moved", 270.0),
            ("#raised", 100.0),
            ("#padded", 50.0),
            ("#anonymous", 270.0),
            ("#lifted", 520.0),
            ("#tall", 40.0),
            ("#turned", 420.0),
        ] {
            let (top, bottom) = place(&page, selector);
            for d in [0.5, 3.0, 0.2 * reach, 0.5 * reach, 0.8 * reach, reach] {
                // The viewport just below it, then just above it.
                at.push(top - 150.0 - d);
                at.push(bottom + d);
            }
        }
        // And down the whole page, starting between pixels.
        let root = page.doc.root();
        let end = page
            .scrollers
            .iter()
            .find(|s| s.node == root)
            .unwrap()
            .max
            .1;
        at.extend(
            (0..)
                .map(|step| 12.5 + 90.0 * step as f32)
                .take_while(|y| *y < end + 90.0),
        );
        let mut left_out = false;
        for y in at {
            page.offsets.insert(page.doc.root(), (0.0, y.max(0.0)));
            left_out |=
                leaves_out_only_what_would_not_show(&mut page, &mut resources, &mut tables, y);
        }
        assert!(left_out, "nothing was left out");
    }

    #[test]
    fn a_scrolled_document_paints_as_the_document_moved_up() {
        // Every kind of item that moves with the document, and a fixed box
        // and a scroll container in one that do not: scrolled by 300 px,
        // the page paints as it does unscrolled with its body 300 px higher.
        let page = |margin: i32| {
            let lines: String = (0..20).map(|i| format!("<p>satır {i}</p>")).collect();
            format!(
                "<body style='margin: {margin}px 0 0; font: 14px Noto Sans'>\
                 <div style='height: 320px; background: linear-gradient(#fff, #36c)'></div>\
                 <p style='background: #fd8; border-radius: 6px; border: 2px solid #333; box-shadow: 3px 3px 6px #000; margin: 8px'>gölge ve kenarlık</p>\
                 <div style='height: 40px; background: radial-gradient(#f00, #00f)'></div>\
                 <div style='transform: rotate(5deg); background: #6a6; height: 20px; margin: 10px'>dönen</div>\
                 <div style='height: 50px; overflow: hidden; background: #eee'><div style='height: 200px; background: linear-gradient(#000, #fff)'>kırpılan</div></div>\
                 <div style='position: fixed; left: 150px; top: 20px; width: 30px; height: 30px; background: #e33'></div>\
                 <div style='position: fixed; left: 150px; top: 60px; width: 40px; height: 40px; overflow: auto'>\
                 <div style='height: 80px; background: linear-gradient(#0a0, #fff)'></div></div>\
                 {lines}"
            )
        };
        let paint = |html: &str, scroll: f32| {
            let mut page = Page::parse(html);
            let (mut resources, mut tables) = (Resources::default(), Tables::default());
            page.prepare(200, 150, 1.0, &mut resources, &mut |_| {});
            if scroll > 0.0 {
                assert!(page.wheel((0.0, scroll), (1.0, 1.0)));
            }
            page.render(200, 150, 1.0, &mut resources, &mut tables).0
        };
        let (scrolled, moved) = (paint(&page(0), 300.0), paint(&page(-300), 0.0));
        let far = scrolled
            .rgba()
            .iter()
            .zip(moved.rgba())
            .filter(|(a, b)| a.abs_diff(**b) > 2)
            .count();
        assert_eq!(
            far,
            0,
            "{}\n{}",
            scrolled.display_list(),
            moved.display_list()
        );
    }

    #[test]
    fn a_frame_painted_again_only_where_it_changed_is_the_whole_frame() {
        // The M5.6 guard: each frame painted from the last one where its
        // tiles differ equals the same list painted whole, through text,
        // colours, a blinking caret, a dragged box, an opacity group and
        // its opacity, boxes trading places in paint order, a transform
        // that moves what it holds, a clipped scroller, shadows, a gradient
        // and scrolls.
        let lines: String = (0..30)
            .map(|i| format!("<p id=p{i}>satır {i} <span>vurgu</span></p>"))
            .collect();
        let html = format!(
            "<body style='margin: 0; font: 14px Noto Sans'>\
             <div id=shadow style='margin: 8px; height: 30px; background: #fff; box-shadow: 0 4px 12px #345'>gölge</div>\
             <div id=grad style='height: 40px; background: linear-gradient(#fd8, #36c)'></div>\
             <div id=faded style='opacity: 0.5; background: #c33; height: 20px'>yarı saydam</div>\
             <div id=turned style='transform: translate(60px, 10px) rotate(3deg); background: #6a6; height: 20px; width: 80px'>dönen</div>\
             <div id=under style='position: absolute; left: 120px; top: 60px; width: 40px; height: 30px; background: #f80; z-index: 1'></div>\
             <div id=over style='position: absolute; left: 140px; top: 70px; width: 40px; height: 30px; background: #08f; z-index: 2'></div>\
             <div id=clip style='height: 40px; overflow: auto'><div style='height: 200px; background: linear-gradient(#000, #fff)'>kap</div></div>\
             <p>renk <span id=coloured>vurgu</span> sonra</p>\
             <span id=caret style='display: inline-block; width: 1px; height: 16px; background: #111'></span>\
             <div id=drag style='position: absolute; left: 10px; top: 10px; width: 30px; height: 30px; background: #2563eb'></div>\
             {lines}"
        );
        let mut page = Page::parse(&html);
        let mut resources = Resources::default();
        let mut tables = Tables::default();
        let node =
            |page: &Page, selector: &str| page.query(None, selector).unwrap().unwrap().to_bits();
        let mut kept: Option<(crate::damage::Tiles, Vec<u8>)> = None;
        // The glyph outlines kept from frame to frame, as the raster keeps
        // them; the whole frame is painted without.
        let mut glyphs = vello_cpu::Resources::new();
        let (mut partial, mut steps) = (0, 0);
        let mut frame = |page: &mut Page, resources: &mut Resources, tables: &mut Tables| {
            let (list, _) = page.prepare(200, 150, 1.0, resources, &mut |_| {});
            tables.apply(resources.table_updates(&list));
            let tiles = crate::damage::Tiles::of(&list, 200, 150, 1.0);
            let whole = paint::paint(&list, tables, 200, 150, 1.0)
                .data_as_u8_slice()
                .to_vec();
            let pixels = match kept.take().and_then(|(before, pixels)| {
                tiles.damage_to_paint(&before).map(|areas| (areas, pixels))
            }) {
                Some((areas, mut pixels)) => {
                    partial += 1;
                    let size = (200, 150, 1.0);
                    paint::paint_damage(&list, tables, size, &areas, &mut pixels, &mut glyphs);
                    pixels
                }
                None => paint::paint_with(&list, tables, 200, 150, 1.0, &mut glyphs)
                    .data_as_u8_slice()
                    .to_vec(),
            };
            steps += 1;
            assert!(pixels == whole, "step {steps}: {}", list.dump());
            kept = Some((tiles, pixels));
        };
        frame(&mut page, &mut resources, &mut tables);
        for step in 0..12 {
            let p = node(&page, &format!("#p{}", step % 5));
            page.set_text(p, &format!("değişen {step}")).unwrap();
            frame(&mut page, &mut resources, &mut tables);
            let span = node(&page, "#coloured");
            let color = ["#c00", "#0a0", "#00c"][step % 3];
            page.set_style_property(span, "color", color).unwrap();
            frame(&mut page, &mut resources, &mut tables);
            let caret = node(&page, "#caret");
            let visibility = if step % 2 == 0 { "hidden" } else { "visible" };
            page.set_style_property(caret, "visibility", visibility)
                .unwrap();
            frame(&mut page, &mut resources, &mut tables);
            let drag = node(&page, "#drag");
            page.set_style_property(drag, "left", &format!("{}.5px", 10 + step * 7))
                .unwrap();
            page.set_style_property(drag, "top", &format!("{}px", 10 + step * 5))
                .unwrap();
            frame(&mut page, &mut resources, &mut tables);
            for selector in ["#faded", "#turned", "#shadow"] {
                let at = node(&page, selector);
                page.set_style_property(at, "color", color).unwrap();
                frame(&mut page, &mut resources, &mut tables);
            }
            // A group's opacity, and two boxes trading places in paint
            // order with nothing else about them changed.
            let faded = node(&page, "#faded");
            let opacity = ["0.5", "0.3", "0.8"][step % 3];
            page.set_style_property(faded, "opacity", opacity).unwrap();
            frame(&mut page, &mut resources, &mut tables);
            // The canvas, an inline background, text moved inside its
            // tiles, a shadow's blur, a gradient's colours.
            let body = node(&page, "body");
            let canvas = ["#fff", "#f4f4f4", "#eef"][step % 3];
            page.set_style_property(body, "background", canvas).unwrap();
            let coloured = node(&page, "#coloured");
            page.set_style_property(coloured, "background", color)
                .unwrap();
            let moved = node(&page, "#p10");
            let padding = ["0px", "3px", "1px"][step % 3];
            page.set_style_property(moved, "padding-left", padding)
                .unwrap();
            let shadow = node(&page, "#shadow");
            let blur = ["0 4px 12px #345", "0 4px 6px #345", "0 4px 9px #345"][step % 3];
            page.set_style_property(shadow, "box-shadow", blur).unwrap();
            let grad = node(&page, "#grad");
            let colours = [
                "linear-gradient(#fd8, #36c)",
                "linear-gradient(#fd8, #c36)",
                "linear-gradient(#8df, #36c)",
            ][step % 3];
            page.set_style_property(grad, "background", colours)
                .unwrap();
            frame(&mut page, &mut resources, &mut tables);
            let (under, over) = (node(&page, "#under"), node(&page, "#over"));
            let (low, high) = if step % 2 == 0 {
                ("3", "2")
            } else {
                ("1", "2")
            };
            page.set_style_property(under, "z-index", low).unwrap();
            page.set_style_property(over, "z-index", high).unwrap();
            frame(&mut page, &mut resources, &mut tables);
            if step % 4 == 3 {
                page.wheel((0.0, 30.0), (100.0, 100.0));
                frame(&mut page, &mut resources, &mut tables);
            }
        }
        assert!(
            partial > steps / 2,
            "{partial} of {steps} frames painted in part"
        );
    }

    #[test]
    fn the_keyboard_shows_the_focus_and_a_press_does_not() {
        // `:focus-visible` when the keyboard moved the focus, or the element
        // takes typing; `:focus` whichever moved it.
        let mut page = Page::parse(
            "<style>:focus { background: rgb(0, 0, 255) } :focus-visible { color: rgb(255, 0, 0) }</style>\
             <body style='margin: 0'><button id=b style='display: block; height: 20px'>b</button>\
             <input id=i style='display: block; height: 20px'>",
        );
        let mut resources = Resources::default();
        let mut frame = |page: &mut Page| {
            page.prepare(200, 100, 1.0, &mut resources, &mut |_| {});
        };
        frame(&mut page);
        let (b, i) = (
            page.query(None, "#b").unwrap().unwrap(),
            page.query(None, "#i").unwrap().unwrap(),
        );
        let shown = |page: &Page, node: NodeId| {
            let style = page.styles.computed(node).unwrap();
            (
                crate::color::srgb_bytes(style.clone_color()) == [255, 0, 0, 255],
                crate::color::srgb_bytes(
                    style.resolve_color(&style.get_background().background_color),
                ) == [0, 0, 255, 255],
            )
        };
        let tab = KeyInput {
            key: Key::Tab,
            state: KeyState::Down,
            modifiers: Modifiers::default(),
        };
        let press = |page: &mut Page, node: NodeId| {
            let model = page.node_box(node.to_bits()).unwrap().unwrap();
            page.pointer(&PointerInput {
                kind: PointerKind::Down,
                x: model.x + 2.0,
                y: model.y + 2.0,
                button: PointerButton::Primary,
                modifiers: Modifiers::default(),
            });
            page.pointer(&PointerInput {
                kind: PointerKind::Up,
                x: model.x + 2.0,
                y: model.y + 2.0,
                button: PointerButton::Primary,
                modifiers: Modifiers::default(),
            });
        };
        page.key_default(&tab);
        frame(&mut page);
        assert_eq!(shown(&page, b), (true, true), "Tab to the button");
        press(&mut page, i);
        frame(&mut page);
        assert_eq!(shown(&page, i), (true, true), "a press on a text field");
        assert_eq!(shown(&page, b), (false, false));
        press(&mut page, b);
        frame(&mut page);
        assert_eq!(shown(&page, b), (false, true), "a press on the button");
        page.key_default(&tab);
        frame(&mut page);
        assert_eq!(shown(&page, i), (true, true), "Tab again");
    }

    #[test]
    fn a_page_paints_every_frame_as_a_fresh_parse_would() {
        let mut page = Page::parse(HTML);
        let mut resources = Resources::default();
        let mut tables = Tables::default();
        for (width, height, scale) in [
            (200, 100, 1.0),
            (120, 80, 1.0),
            (240, 160, 2.0),
            (200, 100, 1.0),
        ] {
            let (frame, _) = page.render(width, height, scale, &mut resources, &mut tables);
            let (fresh, _) = Page::parse(HTML).render(
                width,
                height,
                scale,
                &mut Resources::default(),
                &mut Tables::default(),
            );
            assert_eq!(
                frame.display_list(),
                fresh.display_list(),
                "{width}x{height}@{scale}"
            );
            assert!(frame.rgba() == fresh.rgba(), "{width}x{height}@{scale}");
        }
    }

    /// A page of a narrow text field holding `value` before fifty rows,
    /// as B20's, framed once, and the field.
    fn field_before_rows(value: &str) -> (Page, Resources, u64) {
        let rows = r#"<div style="display: flex"><span>satır</span></div>"#.repeat(50);
        let mut page = Page::parse(&format!(
            r#"<body style="margin: 0"><input id=f style="width: 60px" value="{value}">{rows}"#
        ));
        let mut resources = Resources::default();
        page.prepare(200, 150, 1.0, &mut resources, &mut |_| {});
        let field = page.query(None, "#f").unwrap().unwrap().to_bits();
        (page, resources, field)
    }

    /// Frame `page` and check it against the oracle: where its tables came
    /// from. Debug builds check a patch against a walk as well.
    fn tables_of_a_frame(page: &mut Page, resources: &mut Resources) -> TablesFrom {
        let (list, _) = page.prepare(200, 150, 1.0, resources, &mut |_| {});
        assert_eq!(list, page.oracle(200, 150, 1.0, resources));
        page.list.as_ref().expect("a frame keeps its list").tables
    }

    #[test]
    fn a_value_set_in_a_field_patches_the_tables_a_walk_would_make() {
        let (mut page, mut resources, field) = field_before_rows("ab");
        page.set_value(field, "abcdefghijklmnopqrstuvwxyz").unwrap();
        assert_eq!(
            tables_of_a_frame(&mut page, &mut resources),
            TablesFrom::Patched
        );
        let scrolling = &page.list.as_ref().unwrap().scrolling;
        let scope = scrolling.scopes.iter().find(|s| s.node.to_bits() == field);
        assert!(
            scope.is_some_and(|scope| scope.max.0 > 0.0),
            "the longer text scrolls"
        );
    }

    /// A value set in a field writes only the boxes it placed again in the
    /// last frame's layout: B20's keystroke made all 10 000 boxes again,
    /// and freed the last frame's (M5.14).
    #[test]
    fn a_value_set_in_a_field_writes_its_boxes_in_the_last_layout() {
        let (mut page, mut resources, field) = field_before_rows("ab");
        let boxes = page.layout.as_ref().unwrap().layouts.written();
        page.set_value(field, "abc").unwrap();
        assert_eq!(
            tables_of_a_frame(&mut page, &mut resources),
            TablesFrom::Patched
        );
        let written = page.layout.as_ref().unwrap().layouts.written();
        assert_eq!(
            (written, boxes),
            (4, 104),
            "four boxes written of the page's 104"
        );
    }

    #[test]
    fn a_field_scrolled_past_its_shortened_text_scrolls_back() {
        let long = "abcdefghijklmnopqrstuvwxyz".repeat(2);
        let (mut page, mut resources, field) = field_before_rows(&long);
        let node = page.node(field).unwrap();
        page.offsets.insert(node, (1000.0, 0.0));
        page.prepare(200, 150, 1.0, &mut resources, &mut |_| {});
        let scrolled = page.offsets.get(&node).copied().unwrap_or_default();
        assert!(scrolled.0 > 0.0, "{scrolled:?}");
        page.set_value(field, "ab").unwrap();
        assert_eq!(
            tables_of_a_frame(&mut page, &mut resources),
            TablesFrom::Patched
        );
        assert_eq!(page.offsets.get(&node), None, "at the start again");
    }

    #[test]
    fn a_value_that_moves_a_box_walks_the_boxes() {
        // A select is as wide as its label: the option selected moves
        // what follows it on the line.
        let mut resources = Resources::default();
        let select = r#"<select id=s><option>a</option><option>uzun bir seçenek</option></select><span>yanı</span>"#;
        let mut page = Page::parse(select);
        page.prepare(200, 150, 1.0, &mut resources, &mut |_| {});
        let long = page.query(None, "option:last-child").unwrap().unwrap();
        page.set_checked(long.to_bits(), true).unwrap();
        assert_eq!(
            tables_of_a_frame(&mut page, &mut resources),
            TablesFrom::Walked
        );
    }

    #[test]
    fn a_text_area_given_more_lines_patches_where_its_text_reaches() {
        // A block: an inline one's baseline moves with its last line.
        let mut page = Page::parse(
            r#"<body style="margin: 0"><textarea id=t rows=2 style="display: block">bir</textarea><p>altı</p>"#,
        );
        let mut resources = Resources::default();
        page.prepare(200, 150, 1.0, &mut resources, &mut |_| {});
        let area = page.query(None, "#t").unwrap().unwrap().to_bits();
        page.set_value(area, "bir\niki\nüç\ndört\nbeş\naltı\nyedi")
            .unwrap();
        assert_eq!(
            tables_of_a_frame(&mut page, &mut resources),
            TablesFrom::Patched
        );
    }

    #[test]
    fn a_container_scrolled_in_the_frame_a_value_changes_walks_the_boxes() {
        let mut page = Page::parse(
            r#"<body style="margin: 0"><input id=f><div id=s style="height: 40px; overflow: auto"><div style="height: 400px; background: linear-gradient(red, blue)"></div><p>sonu</p></div>"#,
        );
        let mut resources = Resources::default();
        page.prepare(200, 150, 1.0, &mut resources, &mut |_| {});
        let field = page.query(None, "#f").unwrap().unwrap().to_bits();
        let scroller = page.query(None, "#s").unwrap().unwrap();
        page.set_value(field, "yazı").unwrap();
        page.offsets.insert(scroller, (0.0, 100.0));
        assert_eq!(
            tables_of_a_frame(&mut page, &mut resources),
            TablesFrom::Walked
        );
    }

    #[test]
    fn a_field_restyled_in_the_frame_its_value_changes_walks_the_boxes() {
        // Its corners round its clip: the style changed what scrolls.
        let (mut page, mut resources, field) = field_before_rows("ab");
        page.set_value(field, "abcdefghijklmnopqrstuvwxyz").unwrap();
        page.set_style_property(field, "border-radius", "8px")
            .unwrap();
        assert_eq!(
            tables_of_a_frame(&mut page, &mut resources),
            TablesFrom::Walked
        );
    }

    /// Frame `page` and check it against the oracle: how many of its
    /// items were made from the document, and how many it kept.
    fn listed_of_a_frame(page: &mut Page, resources: &mut Resources) -> (usize, usize) {
        let (list, _) = page.prepare(200, 150, 1.0, resources, &mut |_| {});
        assert_eq!(list, page.oracle(200, 150, 1.0, resources));
        let content = page
            .list
            .as_ref()
            .expect("a frame keeps its list")
            .content
            .len();
        (page.stats.listed, content)
    }

    #[test]
    fn a_value_set_in_a_field_lists_only_its_own_items() {
        let (mut page, mut resources, field) = field_before_rows("ab");
        for value in ["abcdefghijklmnopqrstuvwxyz", "ba", "ab"] {
            page.set_value(field, value).unwrap();
            let (listed, all) = listed_of_a_frame(&mut page, &mut resources);
            assert!(
                0 < listed && listed < all / 10,
                "{value}: {listed} of {all}"
            );
        }
    }

    #[test]
    fn a_field_emptied_lists_the_band_again() {
        // Nothing of it is left to list: where its items went is gone.
        let (mut page, mut resources, field) = field_before_rows("ab");
        page.set_value(field, "").unwrap();
        let (listed, all) = listed_of_a_frame(&mut page, &mut resources);
        assert_eq!(listed, all);
    }

    #[test]
    fn a_value_set_with_a_box_checked_lists_the_band_again() {
        // The check mark is not the field's: kept, it would not show.
        let mut page = Page::parse(
            r#"<body style="margin: 0"><input id=f value=ab><input id=c type=checkbox>"#,
        );
        let mut resources = Resources::default();
        page.prepare(200, 150, 1.0, &mut resources, &mut |_| {});
        let field = page.query(None, "#f").unwrap().unwrap().to_bits();
        let check = page.query(None, "#c").unwrap().unwrap().to_bits();
        page.set_value(field, "abc").unwrap();
        page.set_checked(check, true).unwrap();
        let (listed, all) = listed_of_a_frame(&mut page, &mut resources);
        assert_eq!(listed, all);
    }

    #[test]
    fn a_field_in_a_transform_lists_the_band_again() {
        // Its lines past the band are moved into the viewport: a list for
        // the band would leave them out.
        let mut page = Page::parse(
            r#"<body style="margin: 0"><div style="margin-top: 250px; transform: translateY(-200px)"><textarea id=t rows=6 style="display: block">bir</textarea></div>"#,
        );
        let mut resources = Resources::default();
        page.prepare(200, 150, 1.0, &mut resources, &mut |_| {});
        let area = page.query(None, "#t").unwrap().unwrap().to_bits();
        page.set_value(area, "bir\niki\nüç\ndört\nbeş\naltı")
            .unwrap();
        let (listed, all) = listed_of_a_frame(&mut page, &mut resources);
        assert_eq!(listed, all);
    }

    #[test]
    fn a_button_given_another_value_lists_the_band_again() {
        // Its label is in the scope of what is around it.
        let mut page = Page::parse(r#"<body style="margin: 0"><input id=b type=button value=bir>"#);
        let mut resources = Resources::default();
        page.prepare(200, 150, 1.0, &mut resources, &mut |_| {});
        let button = page.query(None, "#b").unwrap().unwrap().to_bits();
        page.set_value(button, "iki").unwrap();
        let (listed, all) = listed_of_a_frame(&mut page, &mut resources);
        assert_eq!(listed, all);
    }

    /// `count` lines of text.
    fn lines(count: usize) -> String {
        (1..=count)
            .map(|n| format!("satır {n}"))
            .collect::<Vec<_>>()
            .join("\n")
    }

    #[test]
    fn two_fields_given_more_lines_list_each_where_it_now_is() {
        // The first one's items grow: the second one's are further on.
        let mut page = Page::parse(
            r#"<body style="margin: 0"><textarea id=a rows=2 style="display: block">bir</textarea><textarea id=b rows=2 style="display: block">iki</textarea>"#,
        );
        let mut resources = Resources::default();
        page.prepare(200, 150, 1.0, &mut resources, &mut |_| {});
        for (name, count) in [("#a", 4), ("#b", 3)] {
            let field = page.query(None, name).unwrap().unwrap().to_bits();
            page.set_value(field, &lines(count)).unwrap();
        }
        let (listed, all) = listed_of_a_frame(&mut page, &mut resources);
        assert!(0 < listed && listed < all, "{listed} of {all}");
        // And the frame after it finds them where they went.
        let field = page.query(None, "#b").unwrap().unwrap().to_bits();
        page.set_value(field, &lines(5)).unwrap();
        let (listed, all) = listed_of_a_frame(&mut page, &mut resources);
        assert!(0 < listed && listed < all, "{listed} of {all}");
    }

    #[test]
    fn a_field_under_the_pointer_lists_its_scroll_bar_again() {
        // Its thumb shortens as its text grows.
        let mut page = Page::parse(&format!(
            r#"<body style="margin: 0"><textarea id=t rows=2 style="display: block">{}</textarea>"#,
            lines(6)
        ));
        let mut resources = Resources::default();
        let area = page.query(None, "#t").unwrap().unwrap();
        page.hover = Some(area);
        page.prepare(200, 150, 1.0, &mut resources, &mut |_| {});
        assert_eq!(page.list.as_ref().unwrap().bars, [area], "its bar shows");
        page.set_value(area.to_bits(), &lines(12)).unwrap();
        let (listed, all) = listed_of_a_frame(&mut page, &mut resources);
        assert!(0 < listed && listed < all, "{listed} of {all}");
    }

    #[test]
    fn a_value_set_as_the_pointer_leaves_a_scroller_lists_the_band_again() {
        // The scroller's bar goes: it is not the field's to take away.
        let mut page = Page::parse(
            r#"<body style="margin: 0"><div id=s style="height: 40px; overflow: auto"><div style="height: 400px"></div></div><textarea id=t rows=2 style="display: block">bir</textarea>"#,
        );
        let mut resources = Resources::default();
        let scroller = page.query(None, "#s").unwrap().unwrap();
        let area = page.query(None, "#t").unwrap().unwrap();
        page.hover = Some(scroller);
        page.prepare(200, 150, 1.0, &mut resources, &mut |_| {});
        assert_eq!(
            page.list.as_ref().unwrap().bars,
            [scroller],
            "its bar shows"
        );
        page.hover = Some(area);
        page.set_value(area.to_bits(), "iki").unwrap();
        let (listed, all) = listed_of_a_frame(&mut page, &mut resources);
        assert_eq!(listed, all);
    }
}
