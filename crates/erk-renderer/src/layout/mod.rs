//! Box layout with Taffy's low-level API.
//!
//! The DOM is the layout tree: Taffy walks Erk's nodes through the traits
//! below instead of a copy in a `TaffyTree`. Per-node layout state lives in a
//! side table indexed by `NodeId::index()`, like the style state in
//! erk-style. The trait implementations follow blitz-dom 0.3.0-beta.2,
//! src/layout/mod.rs (MIT OR Apache-2.0).
//!
//! A block whose children are only text and inline elements becomes a
//! paragraph: Parley shapes its text as one layout, each inline element's
//! text in its own style. An inline element's horizontal margin, border and
//! padding become inline boxes of that width at its two ends, and its
//! background is painted per line it spans. An atomic inline
//! (`inline-block`, `inline-flex`) is a Taffy child of the paragraph: it is
//! laid out first, then placed in the line as an inline box of its size,
//! its baseline on the line's (the approach of blitz-dom 0.3.0-beta.2,
//! src/layout/inline.rs, MIT OR Apache-2.0). In a block that mixes block
//! children with text, each run of inline content becomes an anonymous
//! paragraph box (CSS 2 §9.2.1.1). A block-level element inside an inline
//! element is one of those block children: the inline element is split
//! around it, its content before and after going into the anonymous boxes
//! on each side, every part with the element's style and the start and end
//! edges on the first and last part. Anonymous boxes live only in this side
//! table, at indices past the arena's slots: the DOM, and the NodeIds a host
//! sees, never contain them.
//!
//! An absolutely positioned element leaves the flow: it is not part of its
//! parent's inline content and does not split it. It becomes a Taffy child
//! of its containing block, the nearest positioned ancestor with a box, or
//! the viewport (CSS 2 §10.1); a fixed element's is always the viewport.
//! Where its insets are `auto` it sits at its static position, where it
//! would have been in the flow (CSS 2 §10.3.7): a zero-size placeholder
//! between blocks, or a zero-width anchor in a line, marks that place, and
//! after layout the box is moved there. In a flex or grid container the
//! static position is the container's content edge.
//! Floats are laid out as if `float: none` (css-support.md): Parley's lines
//! do not flow around them.
//!
//! The layout tree is therefore not the DOM: after layout every box's
//! position is made relative to its nearest DOM ancestor with a box, which
//! is what painting and the host walk.

mod cache;
mod calc;
pub(crate) mod picker;

#[cfg(test)]
mod tests;

use erk_dom::{Document, NodeData, NodeId};
use erk_style::style::Atom;
use erk_style::style::values::specified::box_::{DisplayInside, DisplayOutside};
use erk_style::{ComputedValues, Styles};
use icu_locale_core::LanguageIdentifier;
use taffy::{
    AvailableSpace, Baselines, BlockContext, CacheTree, Dimension, Display, Layout,
    LayoutBlockContainer, LayoutFlexboxContainer, LayoutGridContainer, LayoutInput, LayoutOutput,
    LayoutPartialTree, LengthPercentage, LengthPercentageAuto, Line, Overflow, Point,
    RequestedAxis, ResolveOrZero, RoundTree, RunMode, Size, SizingMode, Style, TraversePartialTree,
    TraverseTree, compute_block_layout, compute_cached_layout, compute_flexbox_layout,
    compute_grid_layout, compute_leaf_layout, compute_root_layout,
};

use std::collections::HashMap;

use cache::BoxCache;
use std::rc::Rc;
use std::sync::Arc;

use self::calc::CalcTable;
use crate::color::{Rgba, srgb_bytes};
use crate::resources::{Image, Resources};
use crate::text::{
    AtomBox, DecorationRect, InlineLayout, InlineToken, Paragraph, ShapeKey, TextEngine,
};

/// The result of laying out one document.
pub(crate) struct Layouts {
    /// Where each arena slot's box is in `boxes`, [`NO_BOX`] for a node
    /// that generates none. Most slots have none (text nodes, the white
    /// space between elements): B16's page of 10 000 cards has some 90 000
    /// slots and 30 000 boxes, and 11.7 MB went to slots before boxes alone
    /// were kept (M5.13).
    at: Vec<u32>,
    boxes: Vec<LaidOut>,
    /// How many paragraphs were shaped: those the shape cache did not hold.
    shaped: usize,
    /// How many boxes were laid out: those whose inputs or descendants
    /// changed since the layout before (M5.4).
    laid_out: usize,
    /// How many boxes were placed: those that moved since the layout
    /// before, or all of them (M5.14).
    #[cfg(test)]
    placed: usize,
    /// How many boxes were written: those placed again and those whose DOM
    /// ancestor moved, or all of them (M5.14).
    #[cfg(test)]
    written: usize,
}

/// What [`Layouts::at`] holds for a slot with no box.
const NO_BOX: u32 = u32::MAX;

/// Each box's final (pixel-rounded) layout, this frame's (M5.13). Taffy
/// rounds the whole tree again every frame from the unrounded layouts,
/// which a box keeps for its cache; the final layout held in each box as
/// well was 92 bytes in each of the card page's 30 000 boxes, held from
/// frame to frame for nothing. It is held here while the frame is laid
/// out, for the boxes written to alone, and [`Layouts`] keeps it. While
/// the tree keeps its shape it is kept for the next frame, which places
/// again only the boxes that moved (M5.14).
#[derive(Default)]
struct Placed {
    /// Each slot's place in `layouts`, or [`NO_BOX`] for a slot with no box.
    at: Vec<u32>,
    layouts: Vec<Layout>,
    /// Each box's unrounded absolute position, by its place in `layouts`.
    origin: Vec<Point<f32>>,
}

/// What a slot with no box reads: an empty box's layout.
const NO_LAYOUT: Layout = Layout::new();

impl Placed {
    fn new(nodes: &[LayoutNode]) -> Self {
        let mut at = Vec::with_capacity(nodes.len());
        let mut boxes = 0;
        for node in nodes {
            if node.0.is_some() {
                at.push(boxes);
                boxes += 1;
            } else {
                at.push(NO_BOX);
            }
        }
        Self {
            at,
            layouts: vec![Layout::new(); boxes as usize],
            origin: vec![Point::ZERO; boxes as usize],
        }
    }

    /// The final layout of the box in slot `index`, if it has one to write.
    fn get_mut(&mut self, index: usize) -> Option<&mut Layout> {
        let at = *self.at.get(index).filter(|at| **at != NO_BOX)?;
        self.layouts.get_mut(at as usize)
    }

    /// The final layout and the unrounded absolute position of the box in
    /// slot `index`, if it has one to write.
    fn place_at(&mut self, index: usize) -> Option<(&mut Layout, &mut Point<f32>)> {
        let at = *self.at.get(index).filter(|at| **at != NO_BOX)? as usize;
        self.layouts.get_mut(at).zip(self.origin.get_mut(at))
    }

    /// The final layout of the box in slot `index`, if it has one.
    fn get(&self, index: usize) -> Option<&Layout> {
        let at = *self.at.get(index).filter(|at| **at != NO_BOX)?;
        self.layouts.get(at as usize)
    }

    /// The slots of a tree of `slots` slots, the boxes `renamed` names
    /// (each old slot with its new one) in their new slots: a box made
    /// again in a block built again, an anonymous paragraph or a
    /// placeholder, is the box it was, in a slot made this frame.
    fn rename(&mut self, slots: usize, renamed: &[(usize, usize)]) {
        self.at.resize(slots, NO_BOX);
        for &(old, new) in renamed {
            self.at[new] = std::mem::replace(&mut self.at[old], NO_BOX);
        }
    }

    /// The unrounded absolute position of the box in slot `index`: zero
    /// for a slot with no box, or a box no walk reached.
    fn origin(&self, index: usize) -> Point<f32> {
        self.at
            .get(index)
            .and_then(|at| self.origin.get(*at as usize))
            .copied()
            .unwrap_or(Point::ZERO)
    }

    /// The final absolute position of the box in slot `index`: its
    /// parent's plus its rounded offset from it, which is its unrounded one
    /// rounded, the root's parent being at zero.
    fn absolute(&self, index: usize) -> Point<f32> {
        let origin = self.origin(index);
        Point {
            x: round_px(origin.x),
            y: round_px(origin.y),
        }
    }
}

impl std::ops::Index<usize> for Placed {
    type Output = Layout;

    fn index(&self, index: usize) -> &Layout {
        self.at
            .get(index)
            .and_then(|at| self.layouts.get(*at as usize))
            .unwrap_or(&NO_LAYOUT)
    }
}

/// A box as layout left it.
struct LaidOut {
    /// Its final (pixel-rounded) layout, relative to its parent box.
    layout: Layout,
    /// A paragraph box's text.
    text: Option<Arc<ShapedText>>,
    /// The anonymous paragraph boxes among its children, in tree order.
    anonymous: Vec<AnonymousText>,
    /// An `<img>`'s decoded image, once it has arrived.
    image: Option<Arc<Image>>,
}

/// An anonymous paragraph box: a run of inline content between the block
/// children of a block.
pub(crate) struct AnonymousText {
    /// Relative to the block's box, like a child's layout.
    pub(crate) layout: Layout,
    pub(crate) text: Arc<ShapedText>,
}

/// A paragraph's text, its shaped and line-broken layout, and the
/// backgrounds of its inline elements, all relative to the paragraph's
/// content box.
pub(crate) struct ShapedText {
    /// The paragraph laid out: its text, where each text node's went, the
    /// spaces `white-space` keeps, its disclosure marker. The box's own,
    /// not a copy: copies of the text and its sources were 72 bytes and
    /// two blocks more for each of the card page's 20 000 paragraphs
    /// (M5.13).
    paragraph: Arc<Paragraph>,
    /// Each text node's colour (its element's) when the text was laid out:
    /// where it changes, glyph runs split.
    pub(crate) colours: Vec<Rgba>,
    /// How far each relatively positioned inline element moves what it
    /// holds, as [`crate::text::TextBrush::relative`] counts them.
    pub(crate) relative: Vec<(f32, f32)>,
    /// The ids of the inline boxes that are atomic inlines, not edges.
    pub(crate) atom_boxes: Vec<u64>,
    /// The layout the box holds and the shape cache keeps: one per paragraph.
    pub(crate) layout: Arc<InlineLayout>,
    /// Where its text may paint or take the pointer, from the top of the
    /// content box down (`display::text_band`).
    pub(crate) band: (f32, f32),
}

impl ShapedText {
    pub(crate) fn new(
        paragraph: Arc<Paragraph>,
        colours: Vec<Rgba>,
        relative: Vec<(f32, f32)>,
        layout: Arc<InlineLayout>,
    ) -> Self {
        let atom_boxes = paragraph
            .items
            .iter()
            .enumerate()
            .filter(|(_, item)| matches!(item.kind, crate::text::InlineItemKind::Atom(..)))
            .map(|(id, _)| id as u64)
            .collect();
        Self {
            band: crate::display::text_band(&layout, &relative, layout.decorations()),
            paragraph,
            colours,
            relative,
            atom_boxes,
            layout,
        }
    }

    /// The backgrounds of its inline elements.
    pub(crate) fn decorations(&self) -> &[DecorationRect] {
        self.layout.decorations()
    }

    /// Its lines, which a test expects awake.
    #[cfg(test)]
    pub(crate) fn lines(&self) -> Arc<crate::text::Lines> {
        self.layout.awake().expect("the paragraph is awake")
    }

    /// The paragraph's text.
    pub(crate) fn text(&self) -> &str {
        &self.paragraph.text
    }

    /// Each text node and its range of the text.
    pub(crate) fn sources(&self) -> &[(NodeId, std::ops::Range<usize>)] {
        &self.paragraph.sources
    }

    /// The spaces `white-space` keeps.
    pub(crate) fn preserved(&self) -> &[std::ops::Range<usize>] {
        &self.paragraph.preserved
    }

    /// A disclosure marker at the start of the text, and whether it is
    /// open (see [`crate::text::Paragraph::marker`]).
    pub(crate) fn marker(&self) -> Option<bool> {
        self.paragraph.marker
    }
}

impl Layouts {
    /// How many boxes were laid out and how many paragraphs shaped, the
    /// anonymous paragraphs counted as both: what layout cost (M5.0's
    /// counters).
    pub(crate) fn counts(&self) -> (usize, usize) {
        (self.laid_out, self.shaped)
    }

    /// How many boxes the layout wrote: in the last frame's boxes, only
    /// those it placed again and those whose DOM ancestor moved.
    #[cfg(test)]
    pub(crate) fn written(&self) -> usize {
        self.written
    }

    /// How many boxes the layout placed: only those that moved, when it
    /// kept the last frame's placing.
    #[cfg(test)]
    pub(crate) fn placed(&self) -> usize {
        self.placed
    }

    /// The final (pixel-rounded) layout of a box, relative to its parent box.
    /// `None` for nodes that generate no box. An atomic inline's parent box
    /// is the block it sits in, whichever inline elements are between.
    pub(crate) fn get(&self, id: NodeId) -> Option<&Layout> {
        self.laid_out(id).map(|laid_out| &laid_out.layout)
    }

    /// `id`'s box, if it generates one.
    fn laid_out(&self, id: NodeId) -> Option<&LaidOut> {
        let at = *self.at.get(id.index() as usize)?;
        self.boxes.get(at as usize)
    }

    /// The shaped, line-broken text of a paragraph, positioned relative to
    /// its content box.
    pub(crate) fn text(&self, id: NodeId) -> Option<&ShapedText> {
        self.laid_out(id)?.text.as_deref()
    }

    /// The anonymous paragraph boxes among `id`'s children, in tree order.
    pub(crate) fn anonymous(&self, id: NodeId) -> &[AnonymousText] {
        self.laid_out(id)
            .map_or(&[], |laid_out| laid_out.anonymous.as_slice())
    }

    /// The arena slots whose box's text, its own or an anonymous
    /// paragraph's, measures otherwise than in `before`: width, height or
    /// band. `None` unless every box is the one it was there, laid out
    /// alike: the same slots with boxes, each with the same layout and
    /// anonymous paragraphs. What the scrolling and extent tables read of
    /// the boxes is then the same but for those texts (M5.14).
    pub(crate) fn text_changed_since(&self, before: &Layouts) -> Option<Vec<usize>> {
        if self.at != before.at {
            return None;
        }
        let mut changed = Vec::new();
        for (slot, &at) in self.at.iter().enumerate() {
            let (Some(now), Some(then)) =
                (self.boxes.get(at as usize), before.boxes.get(at as usize))
            else {
                continue;
            };
            if text_changed(now, then)? {
                changed.push(slot);
            }
        }
        Some(changed)
    }

    /// A copy of these layouts, their texts and images shared (debug builds
    /// check what a patch says changed against them).
    #[cfg(debug_assertions)]
    fn snapshot(&self) -> Layouts {
        Layouts {
            at: self.at.clone(),
            boxes: self
                .boxes
                .iter()
                .map(|laid_out| LaidOut {
                    layout: laid_out.layout,
                    text: laid_out.text.clone(),
                    anonymous: laid_out
                        .anonymous
                        .iter()
                        .map(|anonymous| AnonymousText {
                            layout: anonymous.layout,
                            text: anonymous.text.clone(),
                        })
                        .collect(),
                    image: laid_out.image.clone(),
                })
                .collect(),
            shaped: self.shaped,
            laid_out: self.laid_out,
            #[cfg(test)]
            placed: self.placed,
            #[cfg(test)]
            written: self.written,
        }
    }

    /// The heap the result holds for its slots and boxes, their texts and
    /// images shared and not counted.
    #[cfg(test)]
    pub(crate) fn held_bytes(&self) -> usize {
        self.at.capacity() * size_of::<u32>()
            + self.boxes.capacity() * size_of::<LaidOut>()
            + self
                .boxes
                .iter()
                .map(|laid_out| laid_out.anonymous.capacity() * size_of::<AnonymousText>())
                .sum::<usize>()
    }

    /// Whether `styles` split every paragraph's text into the same runs of
    /// one colour as the styles it was laid out with: wherever two text
    /// nodes next to each other had the same colour they still have, and
    /// wherever they had not they still have not. Then a fresh layout would
    /// split the glyph runs where these are split (M5.4).
    pub(crate) fn colours_split_alike(&self, doc: &Document, styles: &Styles) -> bool {
        let own = self
            .boxes
            .iter()
            .filter_map(|laid_out| laid_out.text.as_ref());
        let anonymous = self
            .boxes
            .iter()
            .flat_map(|laid_out| &laid_out.anonymous)
            .map(|text| &text.text);
        own.chain(anonymous).all(|shaped| {
            let now = source_colours(doc, styles, shaped.sources());
            now.len() == shaped.colours.len()
                && now
                    .windows(2)
                    .zip(shaped.colours.windows(2))
                    .all(|(now, then)| (now[0] == now[1]) == (then[0] == then[1]))
        })
    }

    /// The image an `<img>` shows, if it has arrived.
    pub(crate) fn image(&self, id: NodeId) -> Option<&Arc<Image>> {
        self.laid_out(id)?.image.as_ref()
    }
}

/// The colour of each text node in `sources`: its element's in `styles`.
pub(crate) fn source_colours(
    doc: &Document,
    styles: &Styles,
    sources: &[(NodeId, std::ops::Range<usize>)],
) -> Vec<Rgba> {
    sources
        .iter()
        .map(|(node, _)| {
            doc.node(*node)
                .and_then(|node| node.parent())
                .and_then(|element| styles.computed(element))
                .map_or([0, 0, 0, 255], |style| srgb_bytes(style.clone_color()))
        })
        .collect()
}

/// A paragraph box's key in the shape cache: `owner`, the element whose box
/// it is or the block an anonymous box is in, and its first text node,
/// which tells an anonymous box from the others in the same block.
fn shape_key(owner: NodeId, paragraph: &Paragraph) -> ShapeKey {
    let first = paragraph
        .sources
        .first()
        .map_or(0, |(node, _)| node.to_bits());
    (owner.to_bits(), first)
}

/// Lay out `doc` in a viewport of `width` × `height` CSS pixels.
/// `previous` is the tree the last layout left: its unchanged boxes are not
/// laid out again (M5.4). The tree this layout leaves comes back with the
/// result.
pub(crate) fn layout(
    doc: &Document,
    styles: &Styles,
    resources: &Resources,
    text: &mut TextEngine,
    size: (f32, f32),
    previous: Option<(LayoutState, &Touched)>,
) -> (Layouts, LayoutState) {
    let (layouts, state, _) = layout_over(doc, styles, resources, text, size, previous, None);
    (layouts, state)
}

/// [`layout`], given the last frame's layouts, `last`, made with the tree in
/// `previous`: where this frame placed again only some boxes, it writes
/// those again in them (M5.14). What it made of them comes back too.
pub(crate) fn layout_over(
    doc: &Document,
    styles: &Styles,
    resources: &Resources,
    text: &mut TextEngine,
    (width, height): (f32, f32),
    previous: Option<(LayoutState, &Touched)>,
    last: Option<Layouts>,
) -> (Layouts, LayoutState, Since) {
    let slots = doc.capacity_hint();
    let (previous, kept) = match previous {
        Some((mut state, touched)) => {
            let kept = state.placing.take();
            (Some((state, touched)), kept)
        }
        None => (None, None),
    };
    let builder = match previous {
        // The same arena, and not too many boxes left behind by the
        // anonymous boxes made again: build what changed.
        Some((state, touched)) if state.nodes.len() <= 2 * state.slots + 1024 => {
            Builder::incremental(doc, styles, (width, height), state, touched)
        }
        _ => Builder::full(doc, styles, (width, height)),
    };
    let (nodes, calcs, reserved, shape) = builder.run(resources);
    // The last frame's placing, if the tree kept its shape: the boxes
    // built again are placed again, and those Taffy moves.
    let mut kept = kept.zip(shape);
    let placed = match &mut kept {
        Some((placing, shape)) => {
            let mut placed = std::mem::take(&mut placing.placed);
            placed.rename(nodes.len(), &shape.renamed);
            placed
        }
        None => Placed::new(&nodes),
    };
    let computed = vec![false; nodes.len()];
    let mut tree = LayoutTree {
        nodes,
        placed,
        calcs: &calcs,
        text,
        computed,
        changed: Vec::new(),
    };
    let root = taffy_id(doc.root());
    compute_root_layout(
        &mut tree,
        root,
        Size {
            width: AvailableSpace::Definite(width),
            height: AvailableSpace::Definite(height),
        },
    );

    let shaped_count = tree.text.shaped();
    let laid_out_count = tree.computed.iter().filter(|computed| **computed).count();
    let LayoutTree {
        mut nodes,
        placed,
        changed,
        ..
    } = tree;
    let root = usize::from(root);
    let (mut placing, again, _placed_count) = match kept {
        Some((mut placing, shape)) => {
            placing.placed = placed;
            let mut moved = shape.rebuilt;
            moved.extend(changed);
            let again = place_again(&nodes, &mut placing.placed, &moved, root);
            debug_assert!(
                placing.places_as(
                    &place(doc, &nodes, Placed::new(&nodes), reserved, root).0,
                    &nodes
                ),
                "placing the boxes that moved differs from placing every box"
            );
            let count = again.len();
            (placing, Some(again), count)
        }
        None => {
            let (placing, count) = place(doc, &nodes, placed, reserved, root);
            (placing, None, count)
        }
    };
    let moved = place_at_static_positions(&nodes, &mut placing)
        | move_relative_atoms(&nodes, &mut placing.placed, &placing.paragraphs);
    // The last frame's boxes, if this one placed again only some: those
    // are written again, and the boxes below DOM ancestors among them.
    let patched = match (again.filter(|_| !moved), last) {
        (Some(again), Some(mut last)) => {
            #[cfg(debug_assertions)]
            let before = last.snapshot();
            let (changed, _written) = patch_boxes(
                &mut last,
                (doc, styles),
                &mut nodes,
                &placing,
                &again,
                (slots, reserved),
            );
            // A patch is the boxes laid out whole, and what it says changed
            // is what a comparison finds: every test and fuzzed frame
            // checks it.
            #[cfg(debug_assertions)]
            {
                let (at, boxes) =
                    lay_boxes((doc, styles), &mut nodes, &placing, false, slots, reserved);
                debug_assert!(
                    last.at == at && boxes_alike(&last.boxes, &boxes),
                    "the patched boxes are not those laid out whole"
                );
                debug_assert_eq!(
                    changed,
                    last.text_changed_since(&before),
                    "the patch tells another change than a comparison"
                );
            }
            last.laid_out = laid_out_count;
            last.shaped = shaped_count;
            #[cfg(test)]
            {
                last.placed = _placed_count;
                last.written = _written;
            }
            Ok((last, Since::Patched(changed)))
        }
        (_, last) => Err(last),
    };
    let (layouts, since) = patched.unwrap_or_else(|last| {
        let (at, boxes) = lay_boxes((doc, styles), &mut nodes, &placing, moved, slots, reserved);
        let layouts = Layouts {
            laid_out: laid_out_count,
            shaped: shaped_count,
            #[cfg(test)]
            placed: _placed_count,
            #[cfg(test)]
            written: boxes.len(),
            at,
            boxes,
        };
        (layouts, Since::Fresh(last))
    });
    (
        layouts,
        LayoutState {
            nodes,
            calcs,
            slots: reserved,
            // A box moved to its static position, or an atom by a relative
            // offset, is no longer where placing put it.
            placing: (!moved).then_some(placing),
        },
        since,
    )
}

/// What [`layout_over`] made of the last frame's [`Layouts`] it was given.
pub(crate) enum Since {
    /// It patched them, for a frame that placed again only some boxes: B20's
    /// keystroke made 10 000 boxes again, for five, and freed the last
    /// frame's (M5.14). With the slots whose text measures otherwise than
    /// before, as [`Layouts::text_changed_since`] finds them; `None` if a
    /// box is laid out otherwise.
    Patched(Option<Vec<usize>>),
    /// It laid the boxes out whole: the last frame's layouts, if given, to
    /// compare with and to free after the frame.
    Fresh(Option<Layouts>),
}

impl Since {
    /// The slots whose text measures otherwise in `layouts` than in the
    /// last frame's, as [`Layouts::text_changed_since`] finds them.
    pub(crate) fn text_changed(&self, layouts: &Layouts) -> Option<Vec<usize>> {
        match self {
            Since::Patched(changed) => changed.clone(),
            Since::Fresh(last) => layouts.text_changed_since(last.as_ref()?),
        }
    }

    /// The last frame's layouts, unless they were patched.
    pub(crate) fn into_last(self) -> Option<Layouts> {
        match self {
            Since::Patched(_) => None,
            Since::Fresh(last) => last,
        }
    }
}

/// A paragraph box's text, laid out at its final `layout`: the text it had,
/// if its paragraph and inputs are unchanged and its content box the size
/// it was.
fn paragraph_text(
    (doc, styles): (&Document, &Styles),
    node: &mut LayoutNode,
    layout: &Layout,
) -> Option<Arc<ShapedText>> {
    let paragraph = node.paragraph.as_ref().filter(|_| node.in_tree)?;
    // A box whose paragraph and inputs are unchanged breaks its lines as
    // before; only where it lands can round its size otherwise, and a
    // relative offset in percent follows the size.
    let content = content_size(layout);
    if let Some((at, kept)) = &node.result
        && *at == content
    {
        return Some(kept.clone());
    }
    let layout = node.shaped.clone()?;
    let shaped = Arc::new(ShapedText::new(
        paragraph.clone(),
        source_colours(doc, styles, &paragraph.sources),
        relative_offsets(paragraph, content),
        layout,
    ));
    node.result = Some((content, shaped.clone()));
    Some(shaped)
}

/// The boxes of a layout placed as `placing` says: each slot's place in
/// them, and each box with its text, anonymous paragraphs and image. With
/// `moved`, some box moved after placing (to its static position, or an
/// atom by a relative offset) and absolute positions are found again.
fn lay_boxes(
    (doc, styles): (&Document, &Styles),
    nodes: &mut [LayoutNode],
    placing: &Placing,
    moved: bool,
    slots: usize,
    reserved: usize,
) -> (Vec<u32>, Vec<LaidOut>) {
    let moved_absolute = moved.then(|| absolute_positions(doc, nodes, &placing.placed));
    let absolute = |index: usize| match &moved_absolute {
        Some(absolute) => absolute.get(index).copied().unwrap_or(Point::ZERO),
        None => placing.placed.absolute(index),
    };
    let mut text: Vec<Option<Arc<ShapedText>>> = nodes
        .iter_mut()
        .enumerate()
        .map(|(index, node)| paragraph_text((doc, styles), node, &placing.placed[index]))
        .collect();
    let mut at = vec![NO_BOX; slots.min(nodes.len())];
    let mut boxes =
        Vec::with_capacity(nodes.iter().take(slots).filter(|node| node.in_tree).count());
    for (index, node) in nodes.iter().enumerate().take(slots) {
        if !node.in_tree {
            continue;
        }
        at[index] = boxes.len() as u32;
        boxes.push(LaidOut {
            layout: placing.placed[index],
            text: text[index].take(),
            anonymous: Vec::new(),
            image: node.replaced().and_then(|replaced| replaced.image.clone()),
        });
    }
    for (index, node) in nodes.iter().enumerate().skip(reserved) {
        let block = node
            .anonymous_parent
            .and_then(|parent| at.get(parent as usize));
        if let (Some(&block), Some(shaped)) = (block, text[index].take())
            && let Some(block) = boxes.get_mut(block as usize)
        {
            block.anonymous.push(AnonymousText {
                layout: placing.placed[index],
                text: shaped,
            });
        }
    }
    for &(index, above) in &placing.elements {
        place_in_dom(&at, &mut boxes, (index, above), absolute);
    }
    (at, boxes)
}

/// Make the box in slot `index` relative to its nearest DOM ancestor with a
/// box, `above`, from their absolute positions. Layout places a box
/// relative to its parent in the layout tree, which differs from the DOM
/// for atomic inlines inside inline elements or anonymous boxes, and for
/// absolutely positioned elements, whose parent is their containing block.
/// Anonymous boxes stay relative to their block. This walked the DOM; the
/// elements are those the layout walk reached, and no test, the robustness
/// corpus and the fuzzed host calls among them, makes a box that walk does
/// not reach. Written to the boxes, not to the placing, which the next
/// frame keeps.
fn place_in_dom(
    at: &[u32],
    boxes: &mut [LaidOut],
    (index, above): (u32, u32),
    absolute: impl Fn(usize) -> Point<f32>,
) {
    let (here, above) = (absolute(index as usize), absolute(above as usize));
    if let Some(laid_out) = at
        .get(index as usize)
        .and_then(|at| boxes.get_mut(*at as usize))
    {
        laid_out.layout.location = Point {
            x: here.x - above.x,
            y: here.y - above.y,
        };
    }
}

/// Write again in the last frame's `layouts` the boxes of a frame that
/// placed again only the boxes `again`, in a tree that kept its shape: each
/// of those, each block whose anonymous paragraph is one, and each element
/// whose DOM ancestor is one that moved. The rest are as a layout of every
/// box makes them: placed where they were, with the text they had. Not
/// every element under one placed again: B20's body is built again with
/// its field's paragraph, and holds its 10 000 elements (M5.14).
///
/// Returns the slots whose text measures otherwise than before, as
/// [`Layouts::text_changed_since`] finds them, `None` if a box is laid out
/// otherwise, and how many boxes it wrote. The arena may have grown by
/// slots with no box, a text node added to a paragraph: the slots are then
/// not those they were, and what changed is `None`, as a comparison finds
/// it. A box made or gone changes the children of a box built, and with
/// them the tree's shape: a slot has a box here if it had one there.
fn patch_boxes(
    layouts: &mut Layouts,
    (doc, styles): (&Document, &Styles),
    nodes: &mut [LayoutNode],
    placing: &Placing,
    again: &[(usize, bool)],
    (slots, reserved): (usize, usize),
) -> (Option<Vec<usize>>, usize) {
    let boxed = slots.min(nodes.len());
    debug_assert!(
        layouts.at.len() <= boxed
            && nodes[layouts.at.len()..boxed]
                .iter()
                .all(|node| !node.in_tree),
        "a slot the arena gained has a box in a tree that kept its shape"
    );
    let mut moved = vec![false; nodes.len()];
    for &(index, moves) in again {
        moved[index] = moves;
    }
    let mut redo = vec![false; boxed];
    let mut written = Vec::new();
    let mut add = |slot: usize| {
        if slot < boxed && !redo[slot] {
            redo[slot] = true;
            written.push(slot);
        }
    };
    for &(index, _) in again {
        add(index);
        // An anonymous paragraph made again is made by its block, built
        // again, and so placed again; one Taffy moves without its block
        // would need this, though no page found makes one.
        if index >= reserved
            && let Some(block) = nodes[index].anonymous_parent
        {
            add(block as usize);
        }
    }
    for &(index, above) in &placing.elements {
        if moved.get(above as usize).is_some_and(|moved| *moved) {
            add(index as usize);
        }
    }
    let grown = layouts.at.len() < boxed;
    layouts.at.resize(boxed, NO_BOX);
    let mut before = Vec::with_capacity(written.len());
    for &slot in &written {
        let Some(laid_out) = layouts.boxes.get_mut(layouts.at[slot] as usize) else {
            continue;
        };
        let layout = placing.placed[slot];
        let node = &mut nodes[slot];
        let now = LaidOut {
            layout,
            text: paragraph_text((doc, styles), node, &layout),
            anonymous: Vec::new(),
            image: node.replaced().and_then(|replaced| replaced.image.clone()),
        };
        before.push((slot, std::mem::replace(laid_out, now)));
    }
    for (index, node) in nodes.iter_mut().enumerate().skip(reserved) {
        let Some(block) = node
            .anonymous_parent
            .map(|block| block as usize)
            .filter(|block| redo.get(*block).is_some_and(|redo| *redo))
        else {
            continue;
        };
        let layout = placing.placed[index];
        if let Some(text) = paragraph_text((doc, styles), node, &layout)
            && let Some(block) = layouts.boxes.get_mut(layouts.at[block] as usize)
        {
            block.anonymous.push(AnonymousText { layout, text });
        }
    }
    for &(index, above) in &placing.elements {
        if redo.get(index as usize).is_some_and(|redo| *redo) {
            place_in_dom(&layouts.at, &mut layouts.boxes, (index, above), |index| {
                placing.placed.absolute(index)
            });
        }
    }
    if grown {
        return (None, before.len());
    }
    let mut changed = Vec::new();
    for (slot, then) in &before {
        let now = &layouts.boxes[layouts.at[*slot] as usize];
        match text_changed(now, then) {
            None => return (None, before.len()),
            Some(true) => changed.push(*slot),
            Some(false) => {}
        }
    }
    changed.sort_unstable();
    (Some(changed), before.len())
}

/// Whether box `now` measures its text otherwise than `then`, its own or an
/// anonymous paragraph's: width, height or band. `None` if it is laid out
/// otherwise: its layout, or its anonymous paragraphs'.
fn text_changed(now: &LaidOut, then: &LaidOut) -> Option<bool> {
    let measures = |shaped: &ShapedText| (shaped.layout.width(), shaped.layout.height, shaped.band);
    let alike = |a: Option<&Arc<ShapedText>>, b: Option<&Arc<ShapedText>>| match (a, b) {
        (Some(a), Some(b)) => Arc::ptr_eq(a, b) || measures(a) == measures(b),
        (a, b) => a.is_none() && b.is_none(),
    };
    if now.layout != then.layout || now.anonymous.len() != then.anonymous.len() {
        return None;
    }
    let mut text = !alike(now.text.as_ref(), then.text.as_ref());
    for (now, then) in now.anonymous.iter().zip(&then.anonymous) {
        if now.layout != then.layout {
            return None;
        }
        text |= !alike(Some(&now.text), Some(&then.text));
    }
    Some(text)
}

/// Whether boxes `a` and `b` are the same: each laid out alike, with the
/// same text and image (debug builds check each patch against the boxes
/// laid out whole).
#[cfg(debug_assertions)]
fn boxes_alike(a: &[LaidOut], b: &[LaidOut]) -> bool {
    let same = |a: Option<&Arc<ShapedText>>, b: Option<&Arc<ShapedText>>| match (a, b) {
        (Some(a), Some(b)) => Arc::ptr_eq(a, b),
        (a, b) => a.is_none() && b.is_none(),
    };
    a.len() == b.len()
        && a.iter().zip(b).all(|(a, b)| {
            a.layout == b.layout
                && same(a.text.as_ref(), b.text.as_ref())
                && match (&a.image, &b.image) {
                    (Some(a), Some(b)) => Arc::ptr_eq(a, b),
                    (a, b) => a.is_none() && b.is_none(),
                }
                && a.anonymous.len() == b.anonymous.len()
                && a.anonymous
                    .iter()
                    .zip(&b.anonymous)
                    .all(|(a, b)| a.layout == b.layout && same(Some(&a.text), Some(&b.text)))
        })
}

/// What [`place`] found on its walk down the layout tree. While the tree
/// keeps its shape the next frame keeps it, and [`place_again`] places
/// only the boxes that moved (M5.14).
struct Placing {
    /// Each box's final layout, relative to its parent in the layout tree,
    /// and its absolute position.
    placed: Placed,
    /// The element boxes it reached, each with the slot of its nearest DOM
    /// ancestor with a box ([`NO_BOX`] for none), to be placed relative to
    /// that one.
    elements: Vec<(u32, u32)>,
    /// The boxes with a static position to take.
    statics: Vec<usize>,
    /// The paragraphs that move atomic inlines by a relative offset.
    paragraphs: Vec<usize>,
}

/// Round each box's layout as Taffy rounds it, snap its position as Chrome
/// does, and find each box's absolute position, in one walk down the
/// layout tree. Taffy's rounding, the snapping and the absolute positions
/// were a walk over every box each, and the static positions and the move
/// to DOM parents another: on B20's page of 10 000 elements and boxes, a
/// keystroke that lays out five boxes walked all of them six times
/// (M5.14).
///
/// Taffy rounds each box's position relative to its parent's, so a
/// parent's fraction of a pixel is lost and a box can land a pixel away from
/// where Chrome draws it. Chrome snaps absolute positions: each box's
/// rounded offset here is its rounded absolute position minus its parent's
/// (found by the Chrome reference test: a `<sup>` line's fraction moved a
/// `vertical-align: middle` box further down the page). Sizes, borders and
/// padding are rounded as Taffy rounds them, from the absolute position.
///
/// Returns how many boxes it placed: every box it reached.
fn place(
    doc: &Document,
    nodes: &[LayoutNode],
    placed: Placed,
    slots: usize,
    root: usize,
) -> (Placing, usize) {
    let mut walked = Placing {
        placed,
        elements: Vec::new(),
        statics: Vec::new(),
        paragraphs: Vec::new(),
    };
    let mut count = 0;
    // A box, its parent's unrounded absolute position and its parent's slot.
    let mut stack = vec![(root, Point::ZERO, None::<usize>)];
    while let Some((index, parent_x, parent)) = stack.pop() {
        let node = &nodes[index];
        let here = place_box(node, &mut walked.placed, index, parent_x);
        count += 1;
        if index < slots
            && node.in_tree
            && let Some(id) = node.element
        {
            let dom_parent = doc.node(id).and_then(|node| node.parent());
            let above = match (dom_parent, parent) {
                (Some(dom), Some(parent)) if dom.index() as usize == parent => Some(parent),
                _ => box_above(doc, nodes, id),
            };
            walked
                .elements
                .push((index as u32, above.map_or(NO_BOX, |above| above as u32)));
        }
        if node.static_position().is_some() {
            walked.statics.push(index);
        }
        if node.in_tree
            && node
                .paragraph
                .as_ref()
                .is_some_and(|paragraph| !paragraph.moved_atoms.is_empty())
        {
            walked.paragraphs.push(index);
        }
        for child in &node.children {
            stack.push((usize::from(*child), here, Some(index)));
        }
    }
    (walked, count)
}

impl Placing {
    /// Whether this placing puts each box in the tree where `other` does,
    /// and collected the same on its way: the boxes' entries may be in
    /// another order, one renamed keeping its twin's (debug builds check
    /// each frame placed again against one placed whole).
    fn places_as(&self, other: &Placing, nodes: &[LayoutNode]) -> bool {
        (0..nodes.len())
            .filter(|index| nodes[*index].in_tree)
            .all(|index| {
                self.placed.get(index) == other.placed.get(index)
                    && self.placed.origin(index) == other.placed.origin(index)
            })
            && self.elements == other.elements
            && self.statics == other.statics
            && self.paragraphs == other.paragraphs
    }
}

/// Place the box in slot `index`, its parent's unrounded absolute position
/// `parent`: round its layout, and its offset from its parent as their
/// absolute positions round. Returns its unrounded absolute position.
fn place_box(
    node: &LayoutNode,
    placed: &mut Placed,
    index: usize,
    parent: Point<f32>,
) -> Point<f32> {
    let unrounded = node.unrounded;
    let here = Point {
        x: parent.x + unrounded.location.x,
        y: parent.y + unrounded.location.y,
    };
    if let Some((layout, origin)) = placed.place_at(index) {
        *layout = rounded(&unrounded, here.x, here.y);
        layout.location.x = round_px(here.x) - round_px(parent.x);
        layout.location.y = round_px(here.y) - round_px(parent.y);
        *origin = here;
    }
    here
}

/// Place again the boxes of a tree that kept its shape since `placed` was
/// placed: those in `moved` (built again, or given another unrounded
/// layout by Taffy), and every box below one whose unrounded absolute
/// position changed. A box's final layout reads only its own unrounded
/// one and its parent's unrounded absolute position, so the rest keep
/// theirs, and the walk goes down only to these: on B20's page a
/// keystroke placed all 10 000 boxes (M5.14). Returns the boxes it placed,
/// each with whether its absolute position changed.
fn place_again(
    nodes: &[LayoutNode],
    placed: &mut Placed,
    moved: &[usize],
    root: usize,
) -> Vec<(usize, bool)> {
    const ABOVE: u8 = 1;
    const MOVED: u8 = 2;
    let mut marks = vec![0_u8; nodes.len()];
    for &index in moved {
        marks[index] |= MOVED;
        let mut up = nodes[index].parent;
        while let Some(parent) = up.map(|parent| parent as usize) {
            if marks[parent] & ABOVE != 0 {
                break;
            }
            marks[parent] |= ABOVE;
            up = nodes[parent].parent;
        }
    }
    let mut again = Vec::new();
    // A box, its parent's unrounded absolute position, and whether that
    // changed.
    let mut stack = vec![(root, Point::ZERO, false)];
    while let Some((index, parent, parent_moved)) = stack.pop() {
        let node = &nodes[index];
        let (here, moves) = if parent_moved || marks[index] & MOVED != 0 {
            let before = placed.origin(index);
            let here = place_box(node, placed, index, parent);
            again.push((index, here != before));
            (here, here != before)
        } else {
            (placed.origin(index), false)
        };
        for child in &node.children {
            let child = usize::from(*child);
            if moves || marks[child] != 0 {
                stack.push((child, here, moves));
            }
        }
    }
    again
}

/// The slot of the nearest DOM ancestor of `id` with a box, if any has.
fn box_above(doc: &Document, nodes: &[LayoutNode], id: NodeId) -> Option<usize> {
    let mut at = doc.node(id).and_then(|node| node.parent());
    while let Some(ancestor) = at {
        let index = ancestor.index() as usize;
        if nodes.get(index).is_some_and(|node| node.in_tree) {
            return Some(index);
        }
        at = doc.node(ancestor).and_then(|node| node.parent());
    }
    None
}

/// `value` rounded to a whole pixel as Taffy rounds: halves up.
fn round_px(value: f32) -> f32 {
    (value + 0.5).floor()
}

/// `unrounded` rounded as Taffy's `round_layout` rounds it, its parent's
/// absolute position plus its own at `(x, y)`: each edge at a whole pixel
/// of the page. The position is the caller's.
fn rounded(unrounded: &Unrounded, x: f32, y: f32) -> Layout {
    let round = round_px;
    let mut layout = unrounded.layout();
    let (size, border, padding) = (unrounded.size, unrounded.border, unrounded.padding);
    layout.size.width = round(x + size.width) - round(x);
    layout.size.height = round(y + size.height) - round(y);
    layout.border.left = round(x + border.left) - round(x);
    layout.border.right = round(x + size.width) - round(x + size.width - border.right);
    layout.border.top = round(y + border.top) - round(y);
    layout.border.bottom = round(y + size.height) - round(y + size.height - border.bottom);
    layout.padding.left = round(x + padding.left) - round(x);
    layout.padding.right = round(x + size.width) - round(x + size.width - padding.right);
    layout.padding.top = round(y + padding.top) - round(y);
    layout.padding.bottom = round(y + size.height) - round(y + size.height - padding.bottom);
    layout
}

/// Each box's absolute position, down the layout tree.
fn absolute_positions(doc: &Document, nodes: &[LayoutNode], placed: &Placed) -> Vec<Point<f32>> {
    let mut absolute = vec![Point::ZERO; nodes.len()];
    let mut stack = vec![(doc.root().index() as usize, Point::ZERO)];
    while let Some((index, parent)) = stack.pop() {
        let location = placed[index].location;
        let here = Point {
            x: parent.x + location.x,
            y: parent.y + location.y,
        };
        absolute[index] = here;
        for child in &nodes[index].children {
            stack.push((usize::from(*child), here));
        }
    }
    absolute
}

/// Move each absolutely positioned element whose insets are `auto` along an
/// axis to its static position on that axis. Taffy has placed it in its
/// containing block already, at that block's content edge; it has no
/// boxes in flow after it, so moving it changes nothing else. An element
/// whose static position is inside another such element sees that one's
/// position before the move (rare; not handled).
///
/// Returns whether it moved any.
fn place_at_static_positions(nodes: &[LayoutNode], placing: &mut Placing) -> bool {
    let Placing {
        placed, statics, ..
    } = placing;
    let round = round_px;
    let mut moved = false;
    for &index in statics.iter() {
        let Some(source) = nodes[index].static_position() else {
            continue;
        };
        let inset = nodes[index].style.inset;
        let (auto_x, auto_y) = (
            inset.left.is_auto() && inset.right.is_auto(),
            inset.top.is_auto() && inset.bottom.is_auto(),
        );
        if !auto_x && !auto_y {
            continue;
        }
        let content = |box_index: usize| {
            let layout = &placed[box_index];
            Point {
                x: placed.absolute(box_index).x + layout.border.left + layout.padding.left,
                y: placed.absolute(box_index).y + layout.border.top + layout.padding.top,
            }
        };
        let static_point = match source {
            StaticPosition::Placeholder(placeholder) => placed.absolute(placeholder),
            StaticPosition::ContentStart(container) => {
                let mut point = content(container);
                let (dx, dy) = sole_flex_item_offset(
                    &nodes[container],
                    &placed[container],
                    &nodes[index],
                    &placed[index],
                );
                point.x += round(dx);
                point.y += round(dy);
                point
            }
            StaticPosition::Line(paragraph) => {
                let origin = content(paragraph);
                let anchor = nodes[paragraph].shaped.as_ref().and_then(|shaped| {
                    shaped
                        .anchor_positions()
                        .iter()
                        .find(|(element, ..)| *element == index)
                        .copied()
                });
                let Some((_, x, top, bottom)) = anchor else {
                    continue;
                };
                if nodes[index].block_level {
                    Point {
                        x: origin.x,
                        y: origin.y + round(bottom),
                    }
                } else {
                    Point {
                        x: origin.x + round(x),
                        y: origin.y + round(top),
                    }
                }
            }
        };
        let here = placed.absolute(index);
        let Some(layout) = placed.get_mut(index) else {
            continue;
        };
        let parent = Point {
            x: here.x - layout.location.x,
            y: here.y - layout.location.y,
        };
        if auto_x {
            layout.location.x = static_point.x + layout.margin.left - parent.x;
        }
        if auto_y {
            layout.location.y = static_point.y + layout.margin.top - parent.y;
        }
        moved = true;
    }
    moved
}

/// The size of the content box of a box laid out as `layout`.
fn content_size(layout: &Layout) -> Size<f32> {
    Size {
        width: layout.size.width
            - layout.border.left
            - layout.border.right
            - layout.padding.left
            - layout.padding.right,
        height: layout.size.height
            - layout.border.top
            - layout.border.bottom
            - layout.padding.top
            - layout.padding.bottom,
    }
}

/// The offsets of `paragraph`'s relatively positioned inline elements, in
/// a content box of size `content`.
fn relative_offsets(paragraph: &Paragraph, content: Size<f32>) -> Vec<(f32, f32)> {
    paragraph
        .relative
        .iter()
        .map(|offset| offset.resolve(content.width.max(0.0), content.height.max(0.0)))
        .collect()
}

/// Move each atomic inline that a relatively positioned inline element
/// holds by the element's offset: after line breaking, which it changes
/// nothing of. `paragraphs` are those with any to move. Returns whether it
/// moved any.
fn move_relative_atoms(nodes: &[LayoutNode], placed: &mut Placed, paragraphs: &[usize]) -> bool {
    let mut moved = false;
    for &index in paragraphs {
        let Some(paragraph) = nodes[index].paragraph.as_ref() else {
            continue;
        };
        let offsets = relative_offsets(paragraph, content_size(&placed[index]));
        for &(atom, relative) in &paragraph.moved_atoms {
            let Some(&(dx, dy)) = usize::from(relative)
                .checked_sub(1)
                .and_then(|at| offsets.get(at))
            else {
                continue;
            };
            if let Some(layout) = placed.get_mut(atom) {
                layout.location.x += dx;
                layout.location.y += dy;
                moved = true;
            }
        }
    }
    moved
}

/// Where an absolutely positioned child's static position lies in its flex
/// container, from the content edge: where it would be as the container's
/// only flex item (CSS Flexbox §4.1), by `justify-content` along the main
/// axis and `align-self` (or the container's `align-items`) across it.
/// Nothing for a grid container.
fn sole_flex_item_offset(
    container: &LayoutNode,
    outer: &Layout,
    item: &LayoutNode,
    inner: &Layout,
) -> (f32, f32) {
    use taffy::style::{AlignContentKeyword as Main, AlignItemsKeyword as Cross};
    let style = &container.style;
    if style.display != Display::Flex {
        return (0.0, 0.0);
    }
    use taffy::FlexDirection;
    let (row, reverse) = match style.flex_direction {
        FlexDirection::Row => (true, false),
        FlexDirection::RowReverse => (true, true),
        FlexDirection::Column => (false, false),
        FlexDirection::ColumnReverse => (false, true),
    };
    // The flex-relative start and end swap with a reversed direction.
    let main = match style.justify_content.map(|justify| justify.keyword) {
        Some(Main::Center | Main::SpaceAround | Main::SpaceEvenly) => 0.5,
        Some(Main::End) => 1.0,
        Some(Main::Start) => 0.0,
        Some(Main::FlexEnd) => {
            if reverse {
                0.0
            } else {
                1.0
            }
        }
        None | Some(Main::FlexStart | Main::Stretch | Main::SpaceBetween) => {
            if reverse {
                1.0
            } else {
                0.0
            }
        }
    };
    let cross = match item
        .style
        .align_self
        .or(style.align_items)
        .map(|align| align.keyword)
    {
        Some(Cross::Center) => 0.5,
        Some(Cross::End | Cross::FlexEnd | Cross::SelfEnd) => 1.0,
        _ => 0.0,
    };
    let free_x = outer.size.width
        - outer.border.left
        - outer.border.right
        - outer.padding.left
        - outer.padding.right
        - (inner.size.width + inner.margin.left + inner.margin.right);
    let free_y = outer.size.height
        - outer.border.top
        - outer.border.bottom
        - outer.padding.top
        - outer.padding.bottom
        - (inner.size.height + inner.margin.top + inner.margin.bottom);
    if row {
        (free_x * main, free_y * cross)
    } else {
        (free_x * cross, free_y * main)
    }
}

/// An arena slot's box in the layout tree, or nothing (M5.13). Most slots
/// make no box: text and white space, elements inside `display: none`,
/// the room kept for the arena to grow. B16 found a full node for each of
/// them, 2064 bytes, half the heap on a page of 10 000 cards; a slot
/// without a box now holds a pointer. Reading it gives an empty box's
/// fields; writing to it makes one.
#[derive(Default)]
struct LayoutNode(Option<Box<BoxData>>);

thread_local! {
    /// The fields of a box no one has written: what an empty slot reads.
    /// One a thread, made once and kept for the thread's life: Taffy's
    /// `calc()` lengths are pointers, so a box is not shared between
    /// threads, and layout runs on the frame thread.
    static EMPTY: &'static BoxData = Box::leak(Box::default());
}

impl LayoutNode {
    fn new(data: BoxData) -> Self {
        Self(Some(Box::new(data)))
    }

    /// The box, if anything was written to this slot.
    fn written(&mut self) -> Option<&mut BoxData> {
        self.0.as_deref_mut()
    }
}

impl std::ops::Deref for LayoutNode {
    type Target = BoxData;

    fn deref(&self) -> &BoxData {
        self.0
            .as_deref()
            .unwrap_or_else(|| EMPTY.with(|empty| *empty))
    }
}

impl std::ops::DerefMut for LayoutNode {
    fn deref_mut(&mut self) -> &mut BoxData {
        self.0.get_or_insert_with(Box::default)
    }
}

/// A box's Taffy style, one for all the boxes built alike (M5.13): B16
/// found 488 bytes of style in each of the card page's 30 000 boxes, which
/// Stylo gives five computed styles. Reading is reading the style; writing
/// to a shared one makes this box's own copy first, so a change never
/// reaches another box. An `Rc`: a style is not `Send`, its `calc()`
/// values being pointers, and layout runs on the frame thread.
/// [`Builder::share_styles`] makes equal ones one.
#[derive(Clone)]
struct SharedStyle(Rc<Style<Atom>>);

thread_local! {
    /// The style of a box built with no style yet: one a thread, as
    /// [`EMPTY`].
    static DEFAULT_STYLE: SharedStyle = SharedStyle(Rc::new(Style::DEFAULT));
}

impl Default for SharedStyle {
    fn default() -> Self {
        DEFAULT_STYLE.with(SharedStyle::clone)
    }
}

impl From<Style<Atom>> for SharedStyle {
    fn from(style: Style<Atom>) -> Self {
        Self(Rc::new(style))
    }
}

impl PartialEq for SharedStyle {
    fn eq(&self, other: &Self) -> bool {
        Rc::ptr_eq(&self.0, &other.0) || *self.0 == *other.0
    }
}

impl std::ops::Deref for SharedStyle {
    type Target = Style<Atom>;

    fn deref(&self) -> &Style<Atom> {
        &self.0
    }
}

impl std::ops::DerefMut for SharedStyle {
    fn deref_mut(&mut self) -> &mut Style<Atom> {
        Rc::make_mut(&mut self.0)
    }
}

#[derive(Default)]
struct BoxData {
    /// Whether this arena slot generates a box in the layout tree.
    in_tree: bool,
    /// For a paragraph, its atomic inlines.
    children: Vec<taffy::NodeId>,
    style: SharedStyle,
    /// Set for paragraphs: blocks laid out as one run of inline content.
    /// Shared with the shape cache, which compares it with the next.
    paragraph: Option<Arc<Paragraph>>,
    /// A paragraph's lines as its final layout broke them.
    shaped: Option<Arc<InlineLayout>>,
    /// Where a paragraph's box is from frame to frame, for the shape cache.
    shape_key: Option<ShapeKey>,
    /// Whether an absolutely positioned element was block-level before it
    /// was taken out of the flow.
    block_level: bool,
    /// Whether the box, or one its build went on to and theirs in turn,
    /// gave a containing block an absolutely positioned element: a box
    /// taken as it is goes on to them only then, to give it again. Every
    /// ancestor of one has it: held in the rare fields, it gave each of
    /// them those.
    gives: bool,
    /// The CSS `order` of a flex or grid item.
    order: i32,
    /// What few boxes have: images, controls, absolutely positioned
    /// elements. `None` for the rest.
    rare: Option<Box<Rare>>,
    /// For an anonymous paragraph box, the arena index of its block. An
    /// index fits in four bytes: the arena's are `u32`s.
    anonymous_parent: Option<u32>,
    /// The element whose box this slot holds, when it was built.
    element: Option<NodeId>,
    /// The box that holds it in the layout tree.
    parent: Option<u32>,
    /// When its box was built: the blocks its build went on to, each with
    /// its containing block. A box taken as it is goes on to them again.
    /// A boxed slice: most boxes push none, and a slice is 16 bytes, a
    /// `Vec` 24 (M5.13).
    pushed: Box<[(NodeId, NodeId)]>,
    /// Which box this is from frame to frame (M5.4), without the shape
    /// key an anonymous box's holds, which `shape_key` has: [`Self::key`].
    kind: BoxKind,
    /// A paragraph's text as the result gives it, and the size of the
    /// content box it was made for: a box not laid out again whose content
    /// box has that size gives the same (M5.4). The text is placed from the
    /// content box's corner, and a relative offset in percent reads its
    /// size alone; a box that only moves keeps its text. The final layout
    /// held here instead was 92 bytes in each of the card page's 30 000
    /// boxes (M5.13).
    result: Option<(Size<f32>, Arc<ShapedText>)>,
    /// An element's computed style, held while the box is: Taffy's style
    /// names its `calc()` values by their address in it, and an address
    /// compared with the next frame's must not have been reused.
    style_source: Option<StyleArc>,
    cache: BoxCache,
    unrounded: Unrounded,
}

/// Of a box's unrounded layout, what is rounded into one Erk reads: where
/// it is, its size, border, padding and margin. Taffy writes the rest too
/// (its order, its scrollbars, the overflow `content_size` measures, which
/// `stylo_taffy` turns on), and only rounding reads them back; Erk reads
/// none. Held whole it was 92 bytes in each box, 64 like this (M5.13).
#[derive(Clone, Copy, PartialEq)]
struct Unrounded {
    location: Point<f32>,
    size: Size<f32>,
    border: taffy::Rect<f32>,
    padding: taffy::Rect<f32>,
    margin: taffy::Rect<f32>,
}

impl Unrounded {
    fn of(layout: &Layout) -> Self {
        Self {
            location: layout.location,
            size: layout.size,
            border: layout.border,
            padding: layout.padding,
            margin: layout.margin,
        }
    }

    /// The layout Taffy rounds: what it wrote and is kept, the rest empty.
    fn layout(&self) -> Layout {
        Layout {
            location: self.location,
            size: self.size,
            border: self.border,
            padding: self.padding,
            margin: self.margin,
            ..Layout::new()
        }
    }
}

impl Default for Unrounded {
    fn default() -> Self {
        Self::of(&Layout::new())
    }
}

/// The fields of a box few boxes have, held apart: on B16's page of
/// 10 000 cards no box has one, and held in each box they made it 944
/// bytes, 888 without (M5.13).
#[derive(Default)]
struct Rare {
    /// For a replaced element (`<img>`): its image, once it has arrived.
    replaced: Option<Replaced>,
    /// For an absolutely positioned element: where it would have been.
    static_position: Option<StaticPosition>,
    /// Whether the box is a text field's: its baseline is its text's, even
    /// where it clips what overflows (M5.8, as browsers lay fields out).
    field: bool,
    /// A textarea's content height when its own is auto: `rows` lines of
    /// its line height (HTML §15.5.16), whatever it holds.
    field_height: Option<f32>,
    /// Whether the box is a checkbox's or radio button's Erk draws: its
    /// baseline is its border box's bottom, as Chrome sets it (M5.10).
    check_control: bool,
    /// For the anonymous box that shows a drop-down `select`'s label: the
    /// label of each of its options and the room before it, which the box
    /// is as wide as the widest of, as Chrome sizes a select (M5.10).
    option_labels: Vec<(Paragraph, f32)>,
    /// When the box was built: the absolutely positioned elements it gave
    /// a containing block (box, block). A box taken as it is gives them
    /// again. On B16's page of 10 000 cards none does; held in each box
    /// the list was 24 bytes in each of its 30 000 (M5.13).
    found: Vec<(usize, usize)>,
}

impl BoxData {
    /// The box's rare fields, made when one is first written.
    fn rare_mut(&mut self) -> &mut Rare {
        self.rare.get_or_insert_with(Box::default)
    }

    /// The absolutely positioned elements the box's build gave a
    /// containing block.
    fn found(&self) -> &[(usize, usize)] {
        self.rare.as_ref().map_or(&[], |rare| &rare.found)
    }

    fn replaced(&self) -> Option<&Replaced> {
        self.rare.as_ref()?.replaced.as_ref()
    }

    fn static_position(&self) -> Option<StaticPosition> {
        self.rare.as_ref()?.static_position
    }

    fn field(&self) -> bool {
        self.rare.as_ref().is_some_and(|rare| rare.field)
    }

    fn field_height(&self) -> Option<f32> {
        self.rare.as_ref()?.field_height
    }

    fn check_control(&self) -> bool {
        self.rare.as_ref().is_some_and(|rare| rare.check_control)
    }

    fn option_labels(&self) -> &[(Paragraph, f32)] {
        self.rare
            .as_ref()
            .map_or(&[], |rare| rare.option_labels.as_slice())
    }
}

struct LayoutTree<'t> {
    nodes: Vec<LayoutNode>,
    /// The final layouts Taffy rounds this frame.
    placed: Placed,
    calcs: &'t CalcTable,
    text: &'t mut TextEngine,
    /// The boxes laid out this time, Taffy's cache not having them.
    computed: Vec<bool>,
    /// The boxes Taffy gave another unrounded layout this time.
    changed: Vec<usize>,
}

type StyleArc = erk_style::style::servo_arc::Arc<ComputedValues>;

type Token = InlineToken<StyleArc>;

/// The atomic inlines met while reading inline content.
type Atoms = Vec<(NodeId, StyleArc)>;

/// Absolutely positioned elements met while reading a block's children,
/// with their containing block.
type OutOfFlow = Vec<(NodeId, StyleArc, NodeId)>;

/// A child of a block, as layout sees it.
enum Entry {
    Block(NodeId, StyleArc),
    /// A text node, or an inline element with everything inside it.
    Inline(Vec<Token>, Atoms),
    /// An absolutely positioned child: where it would have been.
    OutOfFlow(NodeId),
}

/// Where an absolutely positioned element would have been in the flow.
#[derive(Clone, Copy, Debug, PartialEq)]
enum StaticPosition {
    /// A zero-size placeholder box between blocks, by index.
    Placeholder(usize),
    /// An anchor in the lines of a paragraph box, by index; a block-level
    /// element starts below the anchor's line, an inline one at the anchor.
    Line(usize),
    /// The content edge of a flex or grid container, by index.
    ContentStart(usize),
}

/// Which box a layout box is, from frame to frame: an element's (found at
/// its slot), an anonymous paragraph box (its block and its shape key), or
/// the placeholder of an absolutely positioned element.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
enum BoxKey {
    Element,
    Anonymous(u64, ShapeKey),
    Placeholder(u64),
}

/// What a box holds of its [`BoxKey`]: an anonymous box's shape key is its
/// `shape_key`, held once. The key held whole was 32 bytes in each box,
/// this 16 (M5.13).
#[derive(Clone, Copy, Default)]
enum BoxKind {
    /// No key yet: a box not in the tree, or not built this frame.
    #[default]
    Unkeyed,
    Element,
    /// An anonymous paragraph box, by its block.
    Anonymous(u64),
    /// An absolutely positioned element's placeholder, by the element.
    Placeholder(u64),
}

impl BoxData {
    /// Which box this is from frame to frame.
    fn key(&self) -> Option<BoxKey> {
        match self.kind {
            BoxKind::Unkeyed => None,
            BoxKind::Element => Some(BoxKey::Element),
            BoxKind::Anonymous(block) => {
                self.shape_key.map(|shape| BoxKey::Anonymous(block, shape))
            }
            BoxKind::Placeholder(element) => Some(BoxKey::Placeholder(element)),
        }
    }
}

/// The layout tree of the last frame that was laid out, kept for the next
/// (M5.4): the next frame builds again only the boxes its changes reach and
/// takes the others as they are, and a box whose inputs are what they
/// were, and all of whose descendants' are, keeps Taffy's cache and its
/// results, so Taffy lays out only what changed and the ancestors that hold
/// it.
pub(crate) struct LayoutState {
    nodes: Vec<LayoutNode>,
    calcs: CalcTable,
    /// The slots kept for element boxes, at their element's slot: the
    /// arena's size and room to grow. The anonymous boxes come after.
    slots: usize,
    /// How the last frame placed the boxes: the next places again only
    /// those that moved, if the tree keeps its shape (M5.14).
    placing: Option<Placing>,
}

/// The slots kept for the element boxes of an arena of `capacity`: room
/// for it to grow before the anonymous boxes have to move.
fn reserved(capacity: usize) -> usize {
    capacity + capacity / 4 + 64
}

impl LayoutState {
    /// Make room for element boxes up to `slots`: the anonymous boxes move
    /// up, and every index that names one with them. A box's parent is
    /// written again for every box built and read only from those, so it
    /// is left as it is.
    fn grow(&mut self, slots: usize) {
        let (old, delta) = (self.slots, slots - self.slots);
        let shift = |index: usize| if index >= old { index + delta } else { index };
        // Only the slots written to: the others hold nothing to shift, and
        // writing to them would make each a box.
        for node in self.nodes.iter_mut().filter_map(LayoutNode::written) {
            for child in &mut node.children {
                *child = taffy::NodeId::from(shift(usize::from(*child)));
            }
            if let Some(rare) = &mut node.rare {
                rare.static_position = rare.static_position.map(|position| match position {
                    StaticPosition::Placeholder(at) => StaticPosition::Placeholder(shift(at)),
                    StaticPosition::Line(at) => StaticPosition::Line(shift(at)),
                    other => other,
                });
            }
        }
        self.nodes
            .splice(old..old, (0..delta).map(|_| LayoutNode::default()));
        self.slots = slots;
    }
}

/// What changed in the document since the tree was built, as the build
/// reads it (M5.4).
#[derive(Default)]
pub(crate) struct Touched {
    /// Elements built again with everything in them: their style, an
    /// attribute or their parent changed, any of which can change how what
    /// they hold is built (a containing block, a language, a parent's
    /// display).
    pub(crate) deep: Vec<NodeId>,
    /// Nodes whose children or text changed: built again; what they hold
    /// is taken from the last tree where nothing reached it.
    pub(crate) shallow: Vec<NodeId>,
}

/// Which elements a frame's build reaches.
struct Reach {
    /// A touched node, or an ancestor of one: built again.
    on_path: Vec<bool>,
    /// Inside a deep node: built again.
    under_deep: Vec<bool>,
}

/// Builds the layout tree: which slots generate boxes, their Taffy styles
/// and the paragraphs. With the last tree, only the boxes the changes
/// reach are built; the others keep what they had, and what building them
/// did elsewhere (an absolutely positioned element given to a containing
/// block that is built again) is done again from what they recorded.
struct Builder<'a> {
    doc: &'a Document,
    styles: &'a Styles,
    viewport: (f32, f32),
    nodes: Vec<LayoutNode>,
    calcs: CalcTable,
    /// Blocks to build or to take as they are, each with the containing
    /// block of the absolutely positioned elements below it.
    stack: Vec<(NodeId, NodeId)>,
    /// `None`: every box is built.
    reach: Option<Reach>,
    slots: usize,
    /// The boxes built this frame, and each one's box before (when there
    /// was a last tree).
    built: Vec<bool>,
    before: HashMap<usize, LayoutNode>,
    /// The boxes a built box took as a child, or one taken as it was gave
    /// a built containing block, this frame.
    attached: Vec<bool>,
    /// Where the boxes made this frame start (anonymous paragraphs and
    /// placeholders).
    first_new: usize,
    /// Whether the tree may have changed shape: boxes made or gone, or
    /// moved in it, or what placing them collects otherwise.
    reshaped: bool,
    /// The boxes in the tree built this frame.
    rebuilt: Vec<usize>,
    /// The boxes made again this frame in a new slot, each with its old.
    renamed: Vec<(usize, usize)>,
}

/// A tree that kept its shape since the last frame: the boxes in it built
/// this frame, and those made again in a new slot, each old slot with its
/// new one.
struct Shape {
    rebuilt: Vec<usize>,
    renamed: Vec<(usize, usize)>,
}

impl<'a> Builder<'a> {
    fn full(doc: &'a Document, styles: &'a Styles, viewport: (f32, f32)) -> Self {
        let slots = reserved(doc.capacity_hint());
        Self {
            doc,
            styles,
            viewport,
            nodes: (0..slots).map(|_| LayoutNode::default()).collect(),
            calcs: CalcTable::default(),
            stack: Vec::new(),
            reach: None,
            slots,
            built: vec![false; slots],
            before: HashMap::new(),
            attached: vec![false; slots],
            first_new: slots,
            reshaped: true,
            rebuilt: Vec::new(),
            renamed: Vec::new(),
        }
    }

    fn incremental(
        doc: &'a Document,
        styles: &'a Styles,
        viewport: (f32, f32),
        mut state: LayoutState,
        touched: &Touched,
    ) -> Self {
        let capacity = doc.capacity_hint();
        let grown = capacity > state.slots;
        if grown {
            state.grow(reserved(capacity));
        }
        let slots = state.slots;
        let mut on_path = vec![false; slots];
        let mut under_deep = vec![false; slots];
        let in_document = |id: NodeId| erk_invalidation::journal::connected(doc, id);
        for &id in touched.deep.iter().chain(&touched.shallow) {
            if !in_document(id) {
                continue;
            }
            let mut at = Some(id);
            while let Some(node) = at {
                let index = node.index() as usize;
                if on_path[index] {
                    break;
                }
                on_path[index] = true;
                at = doc.node(node).and_then(|node| node.parent());
            }
        }
        for &id in &touched.deep {
            if !in_document(id) || under_deep[id.index() as usize] {
                continue;
            }
            let mut walk = vec![id];
            while let Some(node) = walk.pop() {
                under_deep[node.index() as usize] = true;
                walk.extend(doc.children(node));
            }
        }
        let first_new = state.nodes.len();
        Self {
            doc,
            styles,
            viewport,
            built: vec![false; first_new],
            attached: vec![false; first_new],
            nodes: state.nodes,
            calcs: state.calcs,
            stack: Vec::new(),
            reach: Some(Reach {
                on_path,
                under_deep,
            }),
            slots,
            before: HashMap::new(),
            first_new,
            reshaped: grown,
            rebuilt: Vec::new(),
            renamed: Vec::new(),
        }
    }

    /// Whether `id`'s box is built this frame, rather than taken from the
    /// last tree as it is. A new element, or one that comes out of
    /// `display: none`, gets a style this frame: its style is touched, and
    /// a slot another element left is never taken for it.
    fn builds(&self, id: NodeId) -> bool {
        let Some(reach) = &self.reach else {
            return true;
        };
        let at = id.index() as usize;
        self.built[at] || reach.on_path[at] || reach.under_deep[at]
    }

    /// `id`'s box, built this frame from nothing: what it was is kept to
    /// compare the new one with.
    fn claim(&mut self, id: NodeId) -> &mut LayoutNode {
        let at = id.index() as usize;
        if !self.built[at] {
            self.built[at] = true;
            let old = std::mem::take(&mut self.nodes[at]);
            if self.reach.is_some() {
                self.before.insert(at, old);
            }
            self.nodes[at].element = Some(id);
        }
        &mut self.nodes[at]
    }

    /// `id`'s box, to write what its parent gives it: built this frame if
    /// it is to be, otherwise the box as it was.
    fn write(&mut self, id: NodeId) -> &mut LayoutNode {
        if self.builds(id) {
            self.claim(id)
        } else {
            &mut self.nodes[id.index() as usize]
        }
    }

    /// A box made this frame (an anonymous paragraph or a placeholder).
    fn push(&mut self, node: LayoutNode) -> usize {
        self.nodes.push(node);
        self.built.push(true);
        self.attached.push(false);
        self.nodes.len() - 1
    }

    fn set_children(&mut self, parent: usize, children: Vec<taffy::NodeId>) {
        for child in &children {
            let child = usize::from(*child);
            self.attached[child] = true;
            self.nodes[child].parent = Some(parent as u32);
        }
        self.nodes[parent].children = children;
    }

    /// Give absolutely positioned element `element` to `container`, last.
    /// The containing block is always built again here: it is an ancestor
    /// of the block that found the element, which is built only when the
    /// changes reach it, and then reach the ancestor too.
    fn give(&mut self, element: usize, container: usize) {
        self.nodes[container]
            .children
            .push(taffy::NodeId::from(element));
        self.nodes[element].parent = Some(container as u32);
        self.attached[element] = true;
    }

    /// Build, and return the tree, its calc() values and the slots kept for
    /// element boxes.
    /// The tree, its `calc()` table and the slots kept for element boxes;
    /// and, if the tree kept its shape, the boxes in it built this frame.
    fn run(mut self, resources: &Resources) -> (Vec<LayoutNode>, CalcTable, usize, Option<Shape>) {
        let root = self.doc.root();
        self.stack.push((root, root));
        let mut built = Vec::new();
        while let Some((parent, outer_container)) = self.stack.pop() {
            let at = parent.index() as usize;
            if self.builds(parent) {
                let before = self.stack.len();
                let found = self.build(parent, outer_container);
                let pushed = Box::from(&self.stack[before..]);
                self.stack.truncate(before);
                let node = &mut self.nodes[at];
                node.pushed = pushed;
                // Built from nothing above: a box finding none holds none.
                if !found.is_empty() {
                    node.rare_mut().found = found;
                }
                self.go_on(at);
                built.push(at);
            } else {
                // Taken as it was: what building it did elsewhere is done
                // again, and what it holds is visited the same way.
                for (element, container) in self.nodes[at].found().to_vec() {
                    if self.built[container] {
                        self.give(element, container);
                    }
                }
                self.go_on(at);
            }
        }
        // Whether each box built gives, from those it went on to: each was
        // built after the box that went on to it, or kept what it had.
        for &at in built.iter().rev() {
            let node = &self.nodes[at];
            let gives = !node.found().is_empty()
                || node
                    .pushed
                    .iter()
                    .any(|(id, _)| self.nodes[id.index() as usize].gives);
            self.nodes[at].gives = gives;
        }
        self.finish_built(resources);
        self.share_styles();
        if self.reach.is_some() {
            self.keep_unchanged();
            self.forget_orphans();
        }
        let shape = (!self.reshaped).then_some(Shape {
            rebuilt: self.rebuilt,
            renamed: self.renamed,
        });
        (self.nodes, self.calcs, self.slots, shape)
    }

    /// Go on from box `at` to the blocks its build went on to that need a
    /// visit: those built this frame, and those taken as they are that
    /// give an absolutely positioned element again. The rest, and all they
    /// hold, are taken as they are, and visiting them did nothing: on
    /// B20's page of 10 000 elements a keystroke visited every one (M5.14).
    /// A box taken as it is holds none built: a change inside it would
    /// have reached it.
    fn go_on(&mut self, at: usize) {
        for index in 0..self.nodes[at].pushed.len() {
            let (id, container) = self.nodes[at].pushed[index];
            if self.builds(id) || self.nodes[id.index() as usize].gives {
                self.stack.push((id, container));
            }
        }
    }

    /// Make the equal styles of the boxes built this frame one, a box
    /// keeping one it shares with boxes built before. Equal styles come
    /// from one computed style, which Stylo shares between elements styled
    /// alike: they are looked for among the boxes of the same one.
    fn share_styles(&mut self) {
        let mut shared: HashMap<usize, Vec<SharedStyle>> = HashMap::new();
        for (index, node) in self.nodes.iter_mut().enumerate() {
            if !self.built.get(index).copied().unwrap_or(false) {
                continue;
            }
            let Some(node) = node.written().filter(|node| node.in_tree) else {
                continue;
            };
            let source = node
                .style_source
                .as_ref()
                .map_or(0, |source| &**source as *const ComputedValues as usize);
            let alike = shared.entry(source).or_default();
            match alike.iter().find(|style| **style == node.style) {
                Some(style) => node.style = style.clone(),
                None => alike.push(node.style.clone()),
            }
        }
    }

    /// Build `parent`'s box: its children's boxes, or its paragraph. Returns
    /// the absolutely positioned elements it gave a containing block, each
    /// with that block.
    fn build(&mut self, parent: NodeId, outer_container: NodeId) -> Vec<(usize, usize)> {
        let doc = self.doc;
        let styles = self.styles;
        let parent_index = parent.index() as usize;
        let viewport = self.viewport;
        {
            let node = self.claim(parent);
            if parent == doc.root() {
                // The document node is the initial containing block's box,
                // the viewport (CSS 2 §10.1).
                node.in_tree = true;
                node.style = Style {
                    display: Display::Block,
                    size: Size {
                        width: Dimension::length(viewport.0),
                        height: Dimension::length(viewport.1),
                    },
                    ..Style::DEFAULT
                }
                .into();
            }
        }
        // A replaced element shows its image, never what it holds: a host
        // can append children to an `img`, but they get no box. Built, they
        // would keep the layout they had before they moved in, since Taffy
        // lays the `img` out as a leaf and never reaches them.
        if is_replaced(doc, parent) {
            return Vec::new();
        }
        // Nor does any other input that is not a text field or a button
        // show what it holds: a checkbox is a leaf Taffy never enters, so
        // children built in it would keep the layout they had elsewhere
        // (found by fuzzing, M5.10). Chrome draws none of them either.
        if is_html(doc, parent, &erk_dom::local_name!("input"))
            && text_field(doc, parent).is_none()
            && button_label(doc, parent).is_none()
        {
            return Vec::new();
        }
        let parent_style = styles.computed(parent);
        // A text field shows its value as its one line or paragraph, in
        // place of what it holds in the document (M5.8).
        if let (Some(field), Some(computed)) = (text_field(doc, parent), &parent_style) {
            let shown = field.shown(doc, parent);
            let lang = text_language(doc, parent);
            let tokens = [InlineToken::Text(
                shown,
                computed.clone(),
                lang.clone(),
                None,
            )];
            let paragraph = Paragraph::new(&tokens, computed, &lang);
            // A textarea is `rows` lines high, two by default; Stylo
            // cannot give `lh` for `line-height: normal`, so it is
            // measured here, as the text's lines are.
            let rows = (field == TextField::Area)
                .then(|| rows(doc, parent) as f32 * crate::text::line_height_of(computed));
            let node = &mut self.nodes[parent_index];
            let rare = node.rare_mut();
            rare.field = true;
            rare.field_height = rows;
            node.shape_key = Some(shape_key(parent, &paragraph));
            node.paragraph = Some(Arc::new(paragraph));
            return Vec::new();
        }
        let contains = parent_style
            .as_ref()
            .is_some_and(|style| contains_out_of_flow(style));
        let container = if contains { parent } else { outer_container };
        // Only a block container lays its inline content out as lines; in a
        // flex or grid container each run of text is an anonymous item.
        let block_container = parent_style.as_ref().is_none_or(|style| {
            matches!(
                style.get_box().clone_display().inside(),
                DisplayInside::Flow | DisplayInside::FlowRoot
            )
        });
        // The children in tree order: block-level elements, and everything
        // inline (text nodes, inline elements, atomic inlines). Absolutely
        // positioned elements are set aside for their containing block.
        let mut entries = Vec::new();
        let mut out_of_flow: OutOfFlow = Vec::new();
        // A summary's disclosure marker opens its first line: Erk writes
        // room for it, over which it is drawn (M5.9).
        if let Some(style) = parent_style
            .as_ref()
            .filter(|style| crate::text::disclosure(style).is_some())
        {
            entries.push(Entry::Inline(
                vec![InlineToken::Text(
                    crate::text::MARKER.to_owned(),
                    style.clone(),
                    text_language(doc, parent),
                    None,
                )],
                Vec::new(),
            ));
        }
        // An input button and a drop-down select show their label, never
        // what they hold (M5.10).
        let label = button_label(doc, parent).or_else(|| select_label(doc, parent));
        if let (Some(label), Some(style)) = (&label, &parent_style) {
            entries.push(Entry::Inline(
                vec![InlineToken::Text(
                    label.clone(),
                    style.clone(),
                    text_language(doc, parent),
                    None,
                )],
                Vec::new(),
            ));
        }
        // A closed `details` shows only its first `summary` (HTML §15.5.4):
        // the rest, bare text too, has no box.
        let shown_alone = closed_details(doc, parent);
        for child in doc.children(parent) {
            if label.is_some() {
                break;
            }
            if let Some(summary) = shown_alone
                && summary != Some(child)
            {
                continue;
            }
            match doc.node(child).map(|node| &node.data) {
                Some(NodeData::Text(text)) => {
                    if let Some(style) = styles.computed(parent) {
                        entries.push(Entry::Inline(
                            vec![InlineToken::Text(
                                text.clone(),
                                style.clone(),
                                text_language(doc, parent),
                                Some(child),
                            )],
                            Vec::new(),
                        ));
                    }
                }
                Some(NodeData::Element(_)) => {
                    // Elements inside display:none are not styled, so a
                    // missing style means no box.
                    let Some(computed) = styles.computed(child) else {
                        continue;
                    };
                    if is_out_of_flow(&computed) {
                        if has_no_box(&computed) {
                            continue;
                        }
                        out_of_flow.push((child, computed, container));
                        entries.push(Entry::OutOfFlow(child));
                    } else if is_atomic_inline(&computed)
                        || ((is_replaced(doc, child) || text_field(doc, child).is_some())
                            && is_inline_level(&computed))
                    {
                        entries.push(Entry::Inline(
                            vec![InlineToken::Atom(child.index() as usize, computed.clone())],
                            vec![(child, computed)],
                        ));
                    } else if is_inline_level(&computed) {
                        let mut run = InlineRun::new(&mut entries);
                        inline_tokens(
                            doc,
                            styles,
                            child,
                            &computed,
                            container,
                            &mut run,
                            &mut out_of_flow,
                        );
                        run.finish();
                    } else {
                        entries.push(Entry::Block(child, computed));
                    }
                }
                _ => {}
            }
        }
        // A block-level element inside an inline one is a block child too.
        let has_blocks = entries
            .iter()
            .any(|entry| matches!(entry, Entry::Block(..)));
        // A paragraph: only inline content, laid out as one run. A positioned
        // or transformed block keeps a block box with an anonymous paragraph
        // inside, so the absolutely positioned elements it contains are laid
        // out by Taffy; so does a button, whose content Taffy centres in it
        // (M5.10).
        let button = shows_label(doc, parent);
        if !has_blocks && !contains && !button && block_container && parent != doc.root() {
            let (mut tokens, mut atoms) = (Vec::new(), Vec::new());
            for entry in entries {
                match entry {
                    Entry::Inline(more_tokens, more_atoms) => {
                        tokens.extend(more_tokens);
                        atoms.extend(more_atoms);
                    }
                    Entry::OutOfFlow(child) => {
                        tokens.push(InlineToken::Anchor(child.index() as usize));
                    }
                    Entry::Block(..) => {}
                }
            }
            if let Some(computed) = parent_style {
                let paragraph = Paragraph::new(&tokens, &computed, &text_language(doc, parent));
                if !paragraph.is_empty() {
                    let children = self.add_atoms(atoms, container);
                    let node = &mut self.nodes[parent_index];
                    node.shape_key = Some(shape_key(parent, &paragraph));
                    node.paragraph = Some(Arc::new(paragraph));
                    self.set_children(parent_index, children);
                }
            }
            return self.add_out_of_flow(out_of_flow);
        }

        let mut children = Vec::new();
        let mut run = Run::default();
        for entry in entries {
            match entry {
                Entry::Inline(tokens, atoms) => {
                    run.tokens.extend(tokens);
                    run.atoms.extend(atoms);
                }
                Entry::OutOfFlow(child) => {
                    if !block_container {
                        // It ends the text run before it: the text on each
                        // side is an anonymous item of its own (CSS Flexbox
                        // §4: "contiguous" runs).
                        self.close(&mut run, &mut children, parent, &parent_style, container);
                        // A placeholder would be a flex or grid item of its
                        // own. When the container is also the containing
                        // block, Taffy places the element as if it were the
                        // sole item (CSS Flexbox §4.1); otherwise it starts at
                        // the container's content edge.
                        if container != parent {
                            self.write(child).rare_mut().static_position =
                                Some(StaticPosition::ContentStart(parent_index));
                        }
                    } else if run.has_content() {
                        // Inside a line: an anchor in the anonymous paragraph.
                        run.tokens.push(InlineToken::Anchor(child.index() as usize));
                    } else {
                        self.close(&mut run, &mut children, parent, &parent_style, container);
                        let placeholder = self.push(LayoutNode::new(BoxData {
                            in_tree: true,
                            style: Style {
                                display: Display::Block,
                                ..Style::DEFAULT
                            }
                            .into(),
                            kind: BoxKind::Placeholder(child.to_bits()),
                            ..BoxData::default()
                        }));
                        self.write(child).rare_mut().static_position =
                            Some(StaticPosition::Placeholder(placeholder));
                        children.push(taffy::NodeId::from(placeholder));
                    }
                }
                Entry::Block(child, computed) => {
                    // The display Taffy's style would have. The whole style
                    // only for a box built: B20's keystroke built the body
                    // and made a style for each of its 2000 rows (M5.14).
                    if stylo_taffy::convert::display(computed.clone_display()) == Display::None {
                        continue;
                    }
                    self.close(&mut run, &mut children, parent, &parent_style, container);
                    if self.builds(child) {
                        self.calcs.record(&computed);
                        let style = taffy_style(&computed);
                        let node = self.claim(child);
                        node.in_tree = true;
                        node.style = style.into();
                        node.order = computed.clone_order();
                    }
                    children.push(taffy_id(child));
                    self.stack.push((child, container));
                }
            }
        }
        self.close(&mut run, &mut children, parent, &parent_style, container);
        // A drop-down select's label box is as wide as its widest option.
        if let (true, Some(style), Some(label_box)) =
            (is_dropdown(doc, parent), &parent_style, children.last())
        {
            let labels = doc
                .options(parent)
                .into_iter()
                .map(|option| {
                    let lang = text_language(doc, parent);
                    let tokens = [InlineToken::Text(
                        doc.option_label(option),
                        style.clone(),
                        lang.clone(),
                        None,
                    )];
                    // An option in a group counts as indented, as Chrome's
                    // list draws it, whatever the group's own label.
                    let in_group = doc.node(option).and_then(|node| node.parent()) != Some(parent);
                    let indent = if in_group { OPTGROUP_INDENT } else { 0.0 };
                    (Paragraph::new(&tokens, style, &lang), indent)
                })
                .collect();
            let label_box = &mut self.nodes[usize::from(*label_box)];
            label_box.rare_mut().option_labels = labels;
            // Chrome's room around the label, which is not the select's
            // padding: a page's padding comes on top of it. A margin, as
            // anonymous boxes have no padding where they are painted. With
            // `appearance: none` Chrome leaves none, nor draws an arrow.
            let drawn = style.get_box().clone_appearance()
                != erk_style::style::values::computed::Appearance::None;
            if drawn {
                let px = LengthPercentageAuto::length;
                label_box.style.margin = taffy::Rect {
                    left: px(SELECT_ROOM[3]),
                    right: px(SELECT_ROOM[1]),
                    top: px(SELECT_ROOM[0]),
                    bottom: px(SELECT_ROOM[2]),
                };
            }
        }
        // Taffy lays out flex and grid items in child order and has no
        // `order` property: sort the items by it, keeping tree order between
        // equal values (CSS Flexbox §5.4). Anonymous items have order 0.
        if !block_container {
            children.sort_by_key(|child| self.nodes[usize::from(*child)].order);
        }
        self.set_children(parent_index, children);
        self.add_out_of_flow(out_of_flow)
    }

    /// Close `run`: unless it is only whitespace, it becomes an anonymous
    /// paragraph box after `children`, styled like its block.
    fn close(
        &mut self,
        run: &mut Run,
        children: &mut Vec<taffy::NodeId>,
        parent: NodeId,
        parent_style: &Option<StyleArc>,
        container: NodeId,
    ) {
        let Run { tokens, atoms } = std::mem::take(run);
        // Nothing to close: a run is closed before each block child, and
        // making an empty paragraph found the block's language each time,
        // up its ancestors, 2000 times when B20's keystroke built the
        // body (M5.14). An atom is a token too.
        if tokens.is_empty() {
            return;
        }
        let Some(style) = parent_style else {
            return;
        };
        let paragraph = Paragraph::new(&tokens, style, &text_language(self.doc, parent));
        if paragraph.is_empty() {
            return;
        }
        let container = if contains_out_of_flow(style) {
            parent
        } else {
            container
        };
        let atoms = self.add_atoms(atoms, container);
        let anonymous = self.push(LayoutNode::new(BoxData {
            in_tree: true,
            style: Style {
                display: Display::Block,
                ..Style::DEFAULT
            }
            .into(),
            shape_key: Some(shape_key(parent, &paragraph)),
            kind: BoxKind::Anonymous(parent.to_bits()),
            paragraph: Some(Arc::new(paragraph)),
            anonymous_parent: Some(parent.index()),
            ..BoxData::default()
        }));
        self.set_children(anonymous, atoms);
        children.push(taffy::NodeId::from(anonymous));
    }

    /// Give each atomic inline a box of its own, laid out like a block of its
    /// display, and return them as the paragraph's children.
    fn add_atoms(&mut self, atoms: Atoms, container: NodeId) -> Vec<taffy::NodeId> {
        atoms
            .into_iter()
            .map(|(id, computed)| {
                if self.builds(id) {
                    self.calcs.record(&computed);
                    let node = self.claim(id);
                    node.in_tree = true;
                    node.style = taffy_style(&computed).into();
                }
                self.stack.push((id, container));
                taffy_id(id)
            })
            .collect()
    }

    /// Give each absolutely positioned element a box as the last child of
    /// its containing block. The containing block was built before it (it
    /// is an ancestor), and is never a paragraph: positioned and transformed
    /// blocks keep a block box. A fixed element goes to its nearest
    /// transformed ancestor, or else to the viewport, the document node's
    /// box.
    fn add_out_of_flow(&mut self, out_of_flow: OutOfFlow) -> Vec<(usize, usize)> {
        use erk_style::style::computed_values::position::T as CssPosition;
        let mut given = Vec::new();
        for (id, computed, container) in out_of_flow {
            let container = if computed.clone_position() == CssPosition::Fixed {
                fixed_container(self.doc, self.styles, id)
            } else {
                container
            };
            if self.builds(id) {
                self.calcs.record(&computed);
                let node = self.claim(id);
                node.in_tree = true;
                node.style = taffy_style(&computed).into();
                node.block_level =
                    computed.get_box().original_display.outside() == DisplayOutside::Block;
            }
            let (element, container) = (id.index() as usize, container.index() as usize);
            self.give(element, container);
            given.push((element, container));
            // A positioned element is the containing block of what it holds.
            self.stack.push((id, id));
        }
        given
    }

    /// What the boxes built this frame take from more than their parent:
    /// an image, the static position of an anchor in their lines, their
    /// key and style.
    fn finish_built(&mut self, resources: &Resources) {
        let doc = self.doc;
        let styles = self.styles;
        for index in 0..self.nodes.len() {
            if !self.built[index] || !self.nodes[index].in_tree {
                continue;
            }
            if let Some(id) = self.nodes[index].element.filter(|_| index < self.slots) {
                self.nodes[index].kind = BoxKind::Element;
                self.nodes[index].style_source = styles.computed(id);
                if is_replaced(doc, id) {
                    self.replace(id, resources);
                }
                // Written only where it is one, so that the other boxes
                // make no rare fields.
                if self.nodes[index]
                    .style_source
                    .as_ref()
                    .is_some_and(|style| is_check_control(doc, id, style))
                {
                    self.nodes[index].rare_mut().check_control = true;
                }
                // A button's content is centred in it, block by block, as
                // Chrome lays it out, unless the page aligns it (M5.10).
                if shows_label(doc, id) {
                    let style = &mut self.nodes[index].style;
                    if matches!(style.display, Display::Block | Display::FlowRoot)
                        && style.align_content.is_none()
                    {
                        style.align_content = Some(taffy::AlignContent::CENTER);
                    }
                }
                if self.nodes[index].check_control() && in_block_flow(doc, styles, id) {
                    // Taffy's block layout would stretch an auto width to
                    // the container; a drawn control keeps its natural one
                    // (CSS 2 §10.3.4, as an image).
                    let style = &mut self.nodes[index].style;
                    if style.size.width.is_auto() {
                        let inset = horizontal_length_inset(style);
                        style.size.width = Dimension::length(match style.box_sizing {
                            taffy::BoxSizing::BorderBox => CHECK_CONTROL_SIZE + inset,
                            taffy::BoxSizing::ContentBox => CHECK_CONTROL_SIZE,
                        });
                    }
                }
            }
            // Anchors in lines: their paragraph is the static position.
            let anchors: Vec<usize> = self.nodes[index]
                .paragraph
                .as_ref()
                .map(|paragraph| paragraph.anchors())
                .unwrap_or_default();
            for element in anchors {
                self.nodes[element].rare_mut().static_position = Some(StaticPosition::Line(index));
            }
        }
    }

    /// An `<img>` with a box shows its image, if it has arrived; its
    /// natural ratio, unless the style sets one, keeps a single given
    /// dimension in proportion.
    fn replace(&mut self, id: NodeId, resources: &Resources) {
        let (doc, styles) = (self.doc, self.styles);
        let index = id.index() as usize;
        let image = doc
            .node(id)
            .and_then(|node| node.as_element())
            .and_then(|element| element.attr(&erk_dom::local_name!("src")))
            .and_then(|src| resources.image(src.trim()))
            .cloned();
        let in_block_flow = in_block_flow(doc, styles, id);
        if let Some(image) = &image {
            let style = &mut self.nodes[index].style;
            if style.aspect_ratio.is_none() {
                style.aspect_ratio = Some(image.width() / image.height());
            }
            // An auto width is the natural width, or what the ratio makes
            // of a fixed height (CSS 2 §10.3.2, §10.3.4); Taffy's block
            // layout would stretch it to the container like a block.
            if in_block_flow && style.size.width.is_auto() {
                let ratio = style.aspect_ratio.unwrap_or(1.0);
                let height = style.size.height.into_raw();
                let width = if height.tag() == taffy::CompactLength::length(0.0).tag() {
                    height.value() * ratio
                } else if style.size.height.is_auto() {
                    image.width()
                } else {
                    // A percentage height: left to Taffy.
                    f32::NAN
                };
                if width.is_finite() {
                    style.size.width = Dimension::length(width);
                }
            }
        }
        self.nodes[index].rare_mut().replaced = Some(Replaced { image });
    }

    /// Give the boxes built this frame that are unchanged since the last
    /// tree what they had: Taffy's cache, the unrounded layout, a
    /// paragraph's lines and result. A box is unchanged when what Taffy
    /// lays it out from (its style, paragraph, image and children) equals
    /// the old box's and no descendant changed. Boxes taken as they were
    /// keep all of it: nothing below them changed.
    fn keep_unchanged(&mut self) {
        // The anonymous boxes and placeholders the built boxes had, by key;
        // they are still in the tree, no longer anyone's child.
        let mut by_key: HashMap<BoxKey, usize> = HashMap::new();
        for old in self.before.values() {
            for child in &old.children {
                let child = usize::from(*child);
                if child >= self.slots
                    && let Some(key) = self.nodes[child].key()
                {
                    by_key.insert(key, child);
                }
            }
        }
        // The box a box of this frame was in the last tree: an element's
        // at its slot, one made this frame by key, any other itself.
        let first_new = self.first_new;
        let old_index = |index: usize, nodes: &[LayoutNode]| -> Option<usize> {
            if index < first_new {
                Some(index)
            } else {
                nodes[index].key().and_then(|key| by_key.get(&key).copied())
            }
        };
        let rebuilt: Vec<usize> = (0..self.nodes.len())
            .filter(|index| self.built[*index] && self.nodes[*index].in_tree)
            .collect();
        // Whether the tree kept its shape: the boxes it has, where each is
        // in it, and what placing them collects on its way down. Then the
        // boxes built are placed again, with those Taffy moves, and no
        // others (M5.14).
        let moves_atoms = |node: &LayoutNode| {
            node.paragraph
                .as_ref()
                .is_some_and(|paragraph| !paragraph.moved_atoms.is_empty())
        };
        // A box made, gone, or moved in the tree changes the children of
        // a box built: its parent's, old or new. A box taking a static
        // position takes a placeholder's place, or a place under its
        // containing block. A box made again in a new slot, by its key the
        // one it was, is renamed. (A paragraph that moves atoms, renamed,
        // would be collected under its old slot; but a frame that moves
        // one keeps no placing, and one that starts to is reshaped here.)
        let mut renamed = Vec::new();
        let reshaped = self.built.iter().enumerate().any(|(index, built)| {
            if !*built {
                return false;
            }
            let node = &self.nodes[index];
            let then = if index < self.slots {
                self.before.get(&index)
            } else {
                match old_index(index, &self.nodes) {
                    Some(at) => {
                        renamed.push((at, index));
                        Some(&self.nodes[at])
                    }
                    _ => None,
                }
            };
            !then.is_some_and(|then| {
                moves_atoms(then) == moves_atoms(node)
                    && node.children.len() == then.children.len()
                    && node.children.iter().zip(&then.children).all(|(now, then)| {
                        old_index(usize::from(*now), &self.nodes) == Some(usize::from(*then))
                    })
            })
        });
        self.reshaped |= reshaped;
        self.rebuilt.clone_from(&rebuilt);
        self.renamed = renamed;
        let mut dirty = vec![false; self.nodes.len()];
        for &index in &rebuilt {
            let node = &self.nodes[index];
            let then = if index < self.slots {
                self.before.get(&index)
            } else {
                old_index(index, &self.nodes).map(|at| &self.nodes[at])
            };
            let same = then.is_some_and(|then| {
                // A box's place among its siblings, its display and its
                // static position are in its parent's children and its
                // style, or come after Taffy; what Taffy reads besides is
                // here.
                then.in_tree
                    && node.style == then.style
                    && node.paragraph == then.paragraph
                    && node.field_height() == then.field_height()
                    && node.check_control() == then.check_control()
                    && node.option_labels() == then.option_labels()
                    && match (node.replaced(), then.replaced()) {
                        (Some(now), Some(then)) => match (&now.image, &then.image) {
                            (Some(now), Some(then)) => Arc::ptr_eq(now, then),
                            (None, None) => true,
                            _ => false,
                        },
                        (None, None) => true,
                        _ => false,
                    }
                    && node.children.len() == then.children.len()
                    && node.children.iter().zip(&then.children).all(|(now, then)| {
                        old_index(usize::from(*now), &self.nodes) == Some(usize::from(*then))
                    })
            });
            dirty[index] = !same;
        }
        // What holds a changed box changes with it.
        for &index in &rebuilt {
            if !dirty[index] {
                continue;
            }
            let mut up = self.nodes[index].parent;
            // Its ancestors are built too (the changes reach them), and
            // their links up were written this frame.
            while let Some(parent) = up.map(|parent| parent as usize) {
                if dirty[parent] {
                    break;
                }
                dirty[parent] = true;
                up = self.nodes[parent].parent;
            }
        }
        for &index in &rebuilt {
            if dirty[index] {
                continue;
            }
            let then = if index < self.slots {
                self.before.get_mut(&index)
            } else {
                match old_index(index, &self.nodes) {
                    Some(at) if at != index => {
                        let (low, high) = self.nodes.split_at_mut(index);
                        // Made this frame, after the old one.
                        let node = &mut high[0];
                        let then = &mut low[at];
                        node.cache = std::mem::take(&mut then.cache);
                        node.unrounded = then.unrounded;
                        node.shaped = then.shaped.take();
                        node.result = then.result.take();
                        continue;
                    }
                    _ => None,
                }
            };
            if let Some(then) = then {
                let node = &mut self.nodes[index];
                node.cache = std::mem::take(&mut then.cache);
                node.unrounded = then.unrounded;
                node.shaped = then.shaped.take();
                node.result = then.result.take();
            }
        }
    }

    /// Empty the boxes a built box no longer holds, with what is in them,
    /// unless another took them this frame: a removed element, one gone to
    /// `display: none`, an anonymous paragraph made again.
    fn forget_orphans(&mut self) {
        let mut stack: Vec<usize> = self
            .before
            .values()
            .flat_map(|old| old.children.iter().map(|child| usize::from(*child)))
            .filter(|child| !self.attached[*child])
            .collect();
        while let Some(index) = stack.pop() {
            if self.attached[index] {
                continue;
            }
            let node = std::mem::take(&mut self.nodes[index]);
            stack.extend(
                node.children
                    .iter()
                    .map(|child| usize::from(*child))
                    .filter(|child| !self.attached[*child]),
            );
        }
    }
}

/// A replaced element: its content is an image, sized by the image's
/// natural size and ratio rather than by children (CSS 2 §10.3.2). Until
/// the image arrives, or if it never does, it has no natural size.
#[derive(Clone, Default)]
struct Replaced {
    image: Option<Arc<Image>>,
}

/// The border-box size of a replaced element with a natural size and ratio,
/// by CSS 2 §10.3.2, §10.6.2 and the constraint table of §10.4: an auto
/// dimension follows the other through the ratio, and when `min-*` or
/// `max-*` changes one, an auto other follows the changed one. Taffy
/// applies the ratio before the limits, so a `max-width` image kept its
/// unlimited height (found by WPT, inline-replaced-height-010). A size the
/// parent imposes (`known_dimensions`) wins.
fn replaced_size(
    style: &Style<Atom>,
    natural: Size<f32>,
    inputs: LayoutInput,
    calcs: &CalcTable,
) -> Size<Option<f32>> {
    use taffy::MaybeResolve;
    let resolve = |ptr, basis| calcs.resolve(ptr, basis);
    let parent = inputs.parent_size;
    let padding = style.padding.resolve_or_zero(parent.width, resolve);
    let border = style.border.resolve_or_zero(parent.width, resolve);
    let inset = Size {
        width: padding.left + padding.right + border.left + border.right,
        height: padding.top + padding.bottom + border.top + border.bottom,
    };
    // Content-box sizes from the style.
    let content = |value: Option<f32>, axis_inset: f32| {
        value.map(|v| match style.box_sizing {
            taffy::BoxSizing::BorderBox => (v - axis_inset).max(0.0),
            taffy::BoxSizing::ContentBox => v,
        })
    };
    let size = style.size.maybe_resolve(parent, resolve);
    let min = style.min_size.maybe_resolve(parent, resolve);
    let max = style.max_size.maybe_resolve(parent, resolve);
    let (width, height) = (
        content(size.width, inset.width),
        content(size.height, inset.height),
    );
    let (min_w, min_h) = (
        content(min.width, inset.width).unwrap_or(0.0),
        content(min.height, inset.height).unwrap_or(0.0),
    );
    let (max_w, max_h) = (
        content(max.width, inset.width).unwrap_or(f32::INFINITY),
        content(max.height, inset.height).unwrap_or(f32::INFINITY),
    );
    let ratio = style
        .aspect_ratio
        .unwrap_or(natural.width / natural.height.max(f32::EPSILON));
    let (mut w, mut h) = match (width, height) {
        (Some(w), Some(h)) => (w, h),
        (Some(w), None) => (w, w / ratio),
        (None, Some(h)) => (h * ratio, h),
        (None, None) => (natural.width, natural.height),
    };
    let width_auto = width.is_none();
    let height_auto = height.is_none();
    // The limits; an auto dimension follows a limited one through the ratio.
    let clamped_w = w.clamp(min_w, max_w.max(min_w));
    if clamped_w != w {
        w = clamped_w;
        if height_auto {
            h = w / ratio;
        }
    }
    let clamped_h = h.clamp(min_h, max_h.max(min_h));
    if clamped_h != h {
        h = clamped_h;
        if width_auto {
            w = (h * ratio).clamp(min_w, max_w.max(min_w));
        }
    }
    let known = inputs.known_dimensions;
    Size {
        width: known.width.or(Some(w + inset.width)),
        height: known.height.or(Some(h + inset.height)),
    }
}

/// A text field: what it shows is its value, not its children.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum TextField {
    /// An `input` whose value is one line of text.
    Line,
    /// An `input type=password`: its value hidden behind bullets.
    Password,
    /// A `textarea`.
    Area,
}

impl TextField {
    /// The text the field shows: its value with what an input method is
    /// composing in it, a password's as bullets (it never composes), or
    /// while it is empty its placeholder. An empty one still holds a line,
    /// as an empty paragraph does.
    fn shown(self, doc: &Document, id: NodeId) -> String {
        if let Some(placeholder) = placeholder(doc, id) {
            return placeholder;
        }
        let mut value = doc.value(id).ok().flatten().unwrap_or_default();
        match self {
            TextField::Password => "\u{2022}".repeat(value.chars().count()),
            TextField::Line | TextField::Area => {
                if let Some(composition) = doc.composition(id) {
                    value.insert_str(composed_at(&value, composition), &composition.text);
                }
                value
            }
        }
    }
}

/// The text element `id` shows in place of what it holds: a text field's
/// (its value, with what is composed in it, or its placeholder), an input
/// button's label or a drop-down select's. `None` for any other element.
pub(crate) fn shown_text(doc: &Document, id: NodeId) -> Option<String> {
    if let Some(field) = text_field(doc, id) {
        return Some(field.shown(doc, id));
    }
    button_label(doc, id).or_else(|| select_label(doc, id))
}

/// Where in `value` a composition is shown: at its byte, or the character
/// boundary before it, inside the value.
pub(crate) fn composed_at(value: &str, composition: &erk_dom::Composition) -> usize {
    let mut at = composition.at.min(value.len());
    while !value.is_char_boundary(at) {
        at -= 1;
    }
    at
}

/// The placeholder text field `id` shows while its value is empty: its
/// `placeholder` attribute, an input's without line breaks (HTML §4.10.5.3.10).
pub(crate) fn placeholder(doc: &Document, id: NodeId) -> Option<String> {
    let field = text_field(doc, id)?;
    if !doc.value(id).ok()??.is_empty() || doc.composition(id).is_some() {
        return None;
    }
    let text = doc
        .node(id)?
        .as_element()?
        .attr(&erk_dom::local_name!("placeholder"))?;
    let text: String = match field {
        TextField::Area => text.to_owned(),
        TextField::Line | TextField::Password => {
            text.chars().filter(|c| !matches!(c, '\r' | '\n')).collect()
        }
    };
    (!text.is_empty()).then_some(text)
}

/// Whether element `id` is an HTML element named `name`.
fn is_html(doc: &Document, id: NodeId, name: &erk_dom::LocalName) -> bool {
    doc.node(id)
        .and_then(|node| node.as_element())
        .is_some_and(|element| element.name.ns == erk_dom::ns!(html) && element.name.local == *name)
}

/// The summary of `details` element `id` (HTML §4.11.1): its first
/// `summary` child. `None` without one, or for any other element.
pub(crate) fn details_summary(doc: &Document, id: NodeId) -> Option<NodeId> {
    if !is_html(doc, id, &erk_dom::local_name!("details")) {
        return None;
    }
    doc.children(id)
        .find(|child| is_html(doc, *child, &erk_dom::local_name!("summary")))
}

/// Whether element `id` is a `details` element without `open`.
pub(crate) fn is_closed_details(doc: &Document, id: NodeId) -> bool {
    is_html(doc, id, &erk_dom::local_name!("details"))
        && doc
            .node(id)
            .and_then(|node| node.as_element())
            .is_some_and(|element| element.attr(&erk_dom::local_name!("open")).is_none())
}

/// For a `details` element without `open`, the one child it shows: its
/// summary, if it has one. `None` for any other element.
fn closed_details(doc: &Document, id: NodeId) -> Option<Option<NodeId>> {
    is_closed_details(doc, id).then(|| details_summary(doc, id))
}

/// Whether node `id` is inside a closed `details` and not its summary:
/// hidden, with no box, and not to be focused.
pub(crate) fn hidden_in_details(doc: &Document, id: NodeId) -> bool {
    let mut child = id;
    while let Some(parent) = doc.node(child).and_then(|node| node.parent()) {
        if let Some(summary) = closed_details(doc, parent)
            && summary != Some(child)
        {
            return true;
        }
        child = parent;
    }
    false
}

/// How many lines textarea `id` shows: its `rows` attribute if it is an
/// integer above zero, as HTML parses non-negative integers, else two.
fn rows(doc: &Document, id: NodeId) -> u32 {
    let value = doc
        .node(id)
        .and_then(|node| node.as_element())
        .and_then(|element| element.attr(&erk_dom::local_name!("rows")))
        .unwrap_or("")
        .trim_start_matches(|c: char| c.is_ascii_whitespace());
    let digits = value.strip_prefix('+').unwrap_or(value);
    let end = digits
        .find(|c: char| !c.is_ascii_digit())
        .unwrap_or(digits.len());
    digits[..end]
        .parse()
        .ok()
        .filter(|rows: &u32| *rows > 0)
        .unwrap_or(2)
}

/// Whether element `id` is a text field, and which: a `textarea`, or an
/// `input` that takes a line of text (not a checkbox, a button or the
/// like, which come with the other controls, M5.10).
pub(crate) fn text_field(doc: &Document, id: NodeId) -> Option<TextField> {
    let element = doc.node(id)?.as_element()?;
    if element.name.ns != erk_dom::ns!(html) {
        return None;
    }
    match element.name.local {
        erk_dom::local_name!("textarea") => Some(TextField::Area),
        erk_dom::local_name!("input") => match element
            .attr(&erk_dom::local_name!("type"))
            .map(str::to_ascii_lowercase)
            .as_deref()
        {
            Some("password") => Some(TextField::Password),
            Some(
                "checkbox" | "radio" | "hidden" | "submit" | "reset" | "button" | "image" | "file"
                | "range" | "color",
            ) => None,
            _ => Some(TextField::Line),
        },
        _ => None,
    }
}

/// Whether element `id` is a drop-down `select`: one that shows one option,
/// without `multiple` and with a `size` of at most 1 (HTML §4.10.7). A list
/// box, which shows several, is not one.
pub(crate) fn is_dropdown(doc: &Document, id: NodeId) -> bool {
    let Some(element) = doc.node(id).and_then(|node| node.as_element()) else {
        return false;
    };
    element.name.ns == erk_dom::ns!(html)
        && element.name.local == erk_dom::local_name!("select")
        && element.attr(&erk_dom::local_name!("multiple")).is_none()
        && element
            .attr(&erk_dom::local_name!("size"))
            .and_then(|size| size.trim().parse::<u32>().ok())
            .is_none_or(|size| size <= 1)
}

/// The room Chrome leaves around a drop-down select's label inside its
/// padding, top, right, bottom, left: the arrow's on the right (measured on
/// the select reference page, with and without the page's padding).
pub(crate) const SELECT_ROOM: [f32; 4] = [1.0, 16.0, 1.0, 4.0];

/// How much wider an option in an `optgroup` counts towards its select's
/// width than one outside: Chrome's list indents it (measured: 14px, the
/// group's own label not counting).
pub(crate) const OPTGROUP_INDENT: f32 = 14.0;

/// The label a drop-down select shows: its selected option's. With no
/// option, or one with no label, a zero-width space, so that the box keeps
/// a line's height, as Chrome's does. `None` for any other element.
pub(crate) fn select_label(doc: &Document, id: NodeId) -> Option<String> {
    if !is_dropdown(doc, id) {
        return None;
    }
    let label = doc
        .selected_options(id)
        .first()
        .map(|option| doc.option_label(*option))
        .unwrap_or_default();
    Some(if label.is_empty() {
        "\u{200b}".to_owned()
    } else {
        label
    })
}

/// Whether element `id` shows a label of its own in place of what it
/// holds, centred in it: a button or a drop-down select (M5.10).
fn shows_label(doc: &Document, id: NodeId) -> bool {
    is_button(doc, id) || is_dropdown(doc, id)
}

/// Whether element `id` is a button: a `button`, or an `input` of type
/// `submit`, `reset` or `button`.
pub(crate) fn is_button(doc: &Document, id: NodeId) -> bool {
    is_html(doc, id, &erk_dom::local_name!("button")) || button_label(doc, id).is_some()
}

/// The label input button `id` shows (HTML §4.10.5.1.18-20): its `value`,
/// or with none a submit or reset button's default label. HTML leaves that
/// label to the browser, localized; Chrome writes it in its own language.
/// Erk has none but the element's (`lang`): Turkish "Gönder" and
/// "Sıfırla", else Chrome's English "Submit" and "Reset". `None` for any
/// other element.
pub(crate) fn button_label(doc: &Document, id: NodeId) -> Option<String> {
    let element = doc.node(id)?.as_element()?;
    if element.name.ns != erk_dom::ns!(html) || element.name.local != erk_dom::local_name!("input")
    {
        return None;
    }
    let kind = element
        .attr(&erk_dom::local_name!("type"))?
        .to_ascii_lowercase();
    let turkish = crate::fonts::language_of(doc, id)
        .split(['-', '_'])
        .next()
        .is_some_and(|primary| primary.eq_ignore_ascii_case("tr"));
    let default = match (kind.as_str(), turkish) {
        ("submit", true) => "Gönder",
        ("submit", false) => "Submit",
        ("reset", true) => "Sıfırla",
        ("reset", false) => "Reset",
        ("button", _) => "",
        _ => return None,
    };
    Some(
        element
            .attr(&erk_dom::local_name!("value"))
            .unwrap_or(default)
            .to_owned(),
    )
}

/// Whether element `id`, styled `style`, is a checkbox or radio button
/// whose look Erk draws (`appearance` not `none`, M5.10).
pub(crate) fn is_check_control(doc: &Document, id: NodeId, style: &ComputedValues) -> bool {
    use erk_style::style::values::computed::Appearance;
    style.get_box().clone_appearance() != Appearance::None
        && doc
            .node(id)
            .and_then(|node| node.as_element())
            .filter(|element| {
                element.name.ns == erk_dom::ns!(html)
                    && element.name.local == erk_dom::local_name!("input")
            })
            .and_then(|element| element.attr(&erk_dom::local_name!("type")))
            .is_some_and(|kind| {
                kind.eq_ignore_ascii_case("checkbox") || kind.eq_ignore_ascii_case("radio")
            })
}

/// The content size of a checkbox or radio button Erk draws when the
/// style leaves it auto: Chrome's 13 px (M5.10). A natural size rather
/// than the user agent's `width` and `height`, so that a flex item
/// stretches (WPT stretch-flex-item-checkbox-input).
const CHECK_CONTROL_SIZE: f32 = 13.0;

/// The left and right padding and border of `style` that are lengths;
/// percentages resolve against a container not known yet, and are left
/// out.
fn horizontal_length_inset(style: &Style<Atom>) -> f32 {
    let length = |value: LengthPercentage| {
        let raw = value.into_raw();
        if raw.tag() == taffy::CompactLength::length(0.0).tag() {
            raw.value()
        } else {
            0.0
        }
    };
    length(style.padding.left)
        + length(style.padding.right)
        + length(style.border.left)
        + length(style.border.right)
}

/// Whether element `id` is laid out by Taffy's block layout: block-level,
/// in a block container (a flex or grid item sizes itself from its
/// content, and an inline-level one is measured in its line).
fn in_block_flow(doc: &Document, styles: &Styles, id: NodeId) -> bool {
    styles
        .computed(id)
        .is_some_and(|style| !is_inline_level(&style))
        && doc
            .node(id)
            .and_then(|node| node.parent())
            .and_then(|parent| styles.computed(parent))
            .is_some_and(|parent| {
                matches!(
                    parent.get_box().clone_display().inside(),
                    DisplayInside::Flow | DisplayInside::FlowRoot
                )
            })
}

/// Whether element `id` is a replaced element Erk lays out: `<img>`.
fn is_replaced(doc: &Document, id: NodeId) -> bool {
    doc.node(id)
        .and_then(|node| node.as_element())
        .is_some_and(|element| element.name.local == erk_dom::local_name!("img"))
}

/// Stylo's style as Taffy's, with what Erk lays out differently: floats as
/// `float: none`, and insets only where `position` applies them
/// (stylo_taffy maps `static` and `sticky` to Taffy's relative position,
/// which would apply `top` and `left` as offsets).
fn taffy_style(computed: &ComputedValues) -> Style<Atom> {
    use erk_style::style::computed_values::position::T as CssPosition;
    let mut style = stylo_taffy::to_taffy_style(computed);
    style.float = taffy::Float::None;
    if matches!(
        computed.clone_position(),
        CssPosition::Static | CssPosition::Sticky
    ) {
        style.inset = taffy::Rect {
            left: LengthPercentageAuto::auto(),
            right: LengthPercentageAuto::auto(),
            top: LengthPercentageAuto::auto(),
            bottom: LengthPercentageAuto::auto(),
        };
    }
    style
}

/// The containing block of a `position: fixed` element: its nearest
/// ancestor with a transform (CSS Transforms 1 §2), or the viewport. An
/// element in the top layer is laid out against the viewport whatever its
/// ancestors are (CSS Position 4 §3).
pub(crate) fn fixed_container(doc: &Document, styles: &Styles, id: NodeId) -> NodeId {
    if doc.in_top_layer(id) {
        return doc.root();
    }
    let mut at = doc.node(id).and_then(|node| node.parent());
    while let Some(ancestor) = at {
        if styles
            .computed(ancestor)
            .is_some_and(|style| crate::transform::transforms(&style) && !is_inline_box(&style))
        {
            return ancestor;
        }
        at = doc.node(ancestor).and_then(|node| node.parent());
    }
    doc.root()
}

/// A box that is the containing block of the absolutely positioned
/// elements in it: a positioned one (CSS 2 §10.1), or a transformed one
/// (CSS Transforms 1 §2).
fn contains_out_of_flow(style: &ComputedValues) -> bool {
    is_positioned(style) || crate::transform::transforms(style)
}

/// An inline box that is not atomic: transforms do not apply to it.
fn is_inline_box(style: &ComputedValues) -> bool {
    is_inline_level(style) && !is_atomic_inline(style)
}

/// `position` other than `static`: a containing block for absolutely
/// positioned descendants, and painted after the flow (CSS 2 Appendix E).
pub(crate) fn is_positioned(style: &ComputedValues) -> bool {
    use erk_style::style::computed_values::position::T as CssPosition;
    style.clone_position() != CssPosition::Static
}

/// `display: none`: no box, wherever it would have been (a closed
/// popover is `position: fixed` too).
fn has_no_box(style: &ComputedValues) -> bool {
    style.get_box().clone_display() == erk_style::style::values::computed::Display::None
}

/// `position: absolute` or `fixed`: out of the flow.
fn is_out_of_flow(style: &ComputedValues) -> bool {
    use erk_style::style::computed_values::position::T as CssPosition;
    matches!(
        style.clone_position(),
        CssPosition::Absolute | CssPosition::Fixed
    )
}

/// Inline content between the block children of a block.
#[derive(Default)]
struct Run {
    tokens: Vec<Token>,
    atoms: Atoms,
}

impl Run {
    /// Whether the run holds anything a line would be made of: visible
    /// text, an atomic inline or an anchor.
    fn has_content(&self) -> bool {
        self.tokens.iter().any(|token| match token {
            InlineToken::Text(text, ..) => text.chars().any(|c| !c.is_ascii_whitespace()),
            InlineToken::Atom(..) | InlineToken::Anchor(_) | InlineToken::Break => true,
            InlineToken::Open(..) | InlineToken::Close(_) => false,
        })
    }
}

fn is_inline_level(style: &ComputedValues) -> bool {
    style.get_box().clone_display().outside() == DisplayOutside::Inline
}

/// An inline-level box laid out as a whole: `inline-block`, `inline-flex`,
/// `inline-grid`.
fn is_atomic_inline(style: &ComputedValues) -> bool {
    let display = style.get_box().clone_display();
    display.outside() == DisplayOutside::Inline
        && matches!(
            display.inside(),
            DisplayInside::FlowRoot | DisplayInside::Flex | DisplayInside::Grid
        )
}

/// The language of the text in element `id`, for `text-transform` and the
/// choice of fallback fonts: its nearest `lang` attribute (HTML §3.2.6.2).
fn text_language(doc: &Document, id: NodeId) -> LanguageIdentifier {
    crate::case::language(&crate::fonts::language_of(doc, id))
}

/// The inline content of a block's children being read: the tokens and
/// atoms of the run so far, and the inline elements open around it.
struct InlineRun<'e> {
    tokens: Vec<Token>,
    atoms: Atoms,
    open: Vec<(StyleArc, NodeId)>,
    entries: &'e mut Vec<Entry>,
}

impl<'e> InlineRun<'e> {
    fn new(entries: &'e mut Vec<Entry>) -> Self {
        Self {
            tokens: Vec::new(),
            atoms: Vec::new(),
            open: Vec::new(),
            entries,
        }
    }

    /// A block-level element inside the open inline elements: they are
    /// split around it (CSS 2 §9.2.1.1). The run so far ends, its elements
    /// closed without their end edges, the block follows as a child of the
    /// block they are in, and the elements open again, without their start
    /// edges, for the content after it. Their backgrounds and borders are
    /// painted on each part that holds content; the start edge goes with
    /// the first, the end edge with the last (`box-decoration-break:
    /// slice`).
    fn split(&mut self, block: NodeId, style: StyleArc) {
        self.tokens
            .extend(self.open.iter().map(|_| InlineToken::Close(false)));
        let tokens = std::mem::take(&mut self.tokens);
        let atoms = std::mem::take(&mut self.atoms);
        self.entries.push(Entry::Inline(tokens, atoms));
        self.entries.push(Entry::Block(block, style));
        self.tokens.extend(
            self.open
                .iter()
                .map(|(style, id)| InlineToken::Open(style.clone(), *id, false)),
        );
    }

    /// The run after the last block, if any, ends with the content.
    fn finish(self) {
        self.entries.push(Entry::Inline(self.tokens, self.atoms));
    }
}

/// The content of inline element `id`, in tree order: its start, the text
/// of each text node with the style of its element, nested inline elements,
/// atomic inlines, and its end. A block-level element inside splits it
/// (see [`InlineRun::split`]).
fn inline_tokens(
    doc: &Document,
    styles: &Styles,
    id: NodeId,
    style: &StyleArc,
    container: NodeId,
    run: &mut InlineRun<'_>,
    out_of_flow: &mut OutOfFlow,
) {
    // `<br>` is a forced line break, not an element with content.
    if doc
        .node(id)
        .and_then(|node| node.as_element())
        .is_some_and(|element| element.name.local == erk_dom::local_name!("br"))
    {
        run.tokens.push(InlineToken::Break);
        return;
    }
    run.tokens.push(InlineToken::Open(style.clone(), id, true));
    run.open.push((style.clone(), id));
    for child in doc.children(id) {
        match doc.node(child).map(|node| &node.data) {
            Some(NodeData::Text(content)) => {
                run.tokens.push(InlineToken::Text(
                    content.clone(),
                    style.clone(),
                    text_language(doc, id),
                    Some(child),
                ));
            }
            Some(NodeData::Element(_)) => {
                let Some(child_style) = styles.computed(child) else {
                    continue;
                };
                // No box, and nothing it holds has one.
                if has_no_box(&child_style) {
                    continue;
                }
                if is_out_of_flow(&child_style) {
                    run.tokens.push(InlineToken::Anchor(child.index() as usize));
                    out_of_flow.push((child, child_style, container));
                } else if is_atomic_inline(&child_style)
                    || ((is_replaced(doc, child) || text_field(doc, child).is_some())
                        && is_inline_level(&child_style))
                {
                    run.tokens.push(InlineToken::Atom(
                        child.index() as usize,
                        child_style.clone(),
                    ));
                    run.atoms.push((child, child_style));
                } else if child_style.get_box().clone_display().outside() == DisplayOutside::Block {
                    run.split(child, child_style);
                } else {
                    inline_tokens(
                        doc,
                        styles,
                        child,
                        &child_style,
                        container,
                        run,
                        out_of_flow,
                    );
                }
            }
            _ => {}
        }
    }
    run.open.pop();
    run.tokens.push(InlineToken::Close(true));
}

fn taffy_id(id: NodeId) -> taffy::NodeId {
    taffy::NodeId::from(id.index() as usize)
}

/// How an atomic inline is laid out inside a paragraph whose content box
/// offers `space`: as an independent formatting context, at its own size.
fn atom_input(space: AvailableSpace) -> LayoutInput {
    LayoutInput {
        run_mode: RunMode::PerformLayout,
        sizing_mode: SizingMode::InherentSize,
        axis: RequestedAxis::Both,
        known_dimensions: Size::NONE,
        known_dimensions_are_definite: Size {
            width: true,
            height: true,
        },
        parent_size: Size {
            width: space.into_option(),
            height: None,
        },
        available_space: Size {
            width: space,
            height: AvailableSpace::MaxContent,
        },
        vertical_margins_are_collapsible: Line::FALSE,
    }
}

impl<'t> LayoutTree<'t> {
    fn node(&self, id: taffy::NodeId) -> &LayoutNode {
        &self.nodes[usize::from(id)]
    }

    fn node_mut(&mut self, id: taffy::NodeId) -> &mut LayoutNode {
        &mut self.nodes[usize::from(id)]
    }

    fn compute_child_layout_internal(
        &mut self,
        id: taffy::NodeId,
        inputs: LayoutInput,
        block_ctx: Option<&mut BlockContext<'_>>,
    ) -> LayoutOutput {
        self.computed[usize::from(id)] = true;
        if let Some(replaced) = self.node(id).replaced() {
            // Sized by its style, else by its image's natural size; an image
            // that has not arrived has none.
            let natural = replaced.image.as_ref().map_or(Size::ZERO, |image| Size {
                width: image.width(),
                height: image.height(),
            });
            let mut style = self.node(id).style.clone();
            let calcs = self.calcs;
            let inputs =
                if replaced.image.is_some() && inputs.sizing_mode == SizingMode::InherentSize {
                    let known = replaced_size(&style, natural, inputs, calcs);
                    // The ratio is applied: Taffy's leaf layout would apply
                    // it again, keeping the box at least width / ratio high
                    // whatever its height says.
                    style.aspect_ratio = None;
                    LayoutInput {
                        known_dimensions: known,
                        ..inputs
                    }
                } else {
                    inputs
                };
            return compute_leaf_layout(
                inputs,
                &*style,
                |ptr, basis| calcs.resolve(ptr, basis),
                |known, _| Size {
                    width: known.width.unwrap_or(natural.width),
                    height: known.height.unwrap_or(natural.height),
                },
            );
        }
        if self.node(id).check_control() {
            // A drawn checkbox or radio button: a leaf whose natural size
            // is Chrome's. Taffy's leaf layout puts a size the style or
            // the parent gives (a stretched flex item) first, each axis
            // on its own.
            let calcs = self.calcs;
            return compute_leaf_layout(
                inputs,
                &*self.node(id).style,
                |ptr, basis| calcs.resolve(ptr, basis),
                |_, _| Size {
                    width: CHECK_CONTROL_SIZE,
                    height: CHECK_CONTROL_SIZE,
                },
            );
        }
        if self.node(id).paragraph.is_some() {
            return self.compute_paragraph_layout(id, inputs);
        }
        match self.node(id).style.display {
            Display::Block => compute_block_layout(self, id, inputs, block_ctx),
            // A flow root establishes a new block formatting context: floats
            // and margins do not cross it.
            Display::FlowRoot => compute_block_layout(self, id, inputs, None),
            Display::Flex => compute_flexbox_layout(self, id, inputs),
            Display::Grid => compute_grid_layout(self, id, inputs),
            Display::None => LayoutOutput::HIDDEN,
        }
    }

    /// A paragraph is sized like a leaf whose content is its lines. Its
    /// atomic inlines are laid out first, at the width the lines are broken
    /// at, so their sizes can go into the lines; in the final layout they
    /// are then placed where the lines put them.
    fn compute_paragraph_layout(&mut self, id: taffy::NodeId, inputs: LayoutInput) -> LayoutOutput {
        let index = usize::from(id);
        let Some(paragraph) = self.nodes[index].paragraph.take() else {
            return LayoutOutput::HIDDEN;
        };
        let style = self.nodes[index].style.clone();
        let key = self.nodes[index].shape_key;
        // A text field's caret and selection read its lines: they never
        // sleep.
        let sleeps = !self.nodes[index].field();
        let field_height = self.nodes[index].field_height();
        let option_labels = self.nodes[index]
            .rare
            .as_mut()
            .map(|rare| std::mem::take(&mut rare.option_labels))
            .unwrap_or_default();
        let calcs = self.calcs;
        let mut measured: Option<Arc<InlineLayout>> = None;
        let mut output = compute_leaf_layout(
            inputs,
            &*style,
            |ptr, basis| calcs.resolve(ptr, basis),
            |known, available| {
                let max_advance = known.width.or(match available.width {
                    AvailableSpace::Definite(width) => Some(width),
                    // Break at every opportunity: the result is as wide as
                    // the longest unbreakable run.
                    AvailableSpace::MinContent => Some(0.0),
                    AvailableSpace::MaxContent => None,
                });
                let space = known
                    .width
                    .map_or(available.width, AvailableSpace::Definite);
                let atoms = self.measure_atoms(&paragraph, space);
                let shaped = self.shape(&paragraph, key, max_advance, &atoms, sleeps);
                // A select's label box: as wide as its widest option.
                let widest = option_labels
                    .iter()
                    .map(|(label, indent)| indent + self.text.shape(label, None, &[]).width())
                    .fold(0.0_f32, f32::max);
                let size = Size {
                    width: known.width.unwrap_or_else(|| shaped.width().max(widest)),
                    height: known
                        .height
                        .unwrap_or(field_height.unwrap_or(shaped.height)),
                };
                measured = Some(shaped);
                size
            },
        );
        if inputs.run_mode == RunMode::PerformLayout {
            let resolve = |ptr, basis| calcs.resolve(ptr, basis);
            let padding = style
                .padding
                .resolve_or_zero(inputs.parent_size.width, resolve);
            let border = style
                .border
                .resolve_or_zero(inputs.parent_size.width, resolve);
            let content_width =
                output.size.width - padding.left - padding.right - border.left - border.right;
            let space = AvailableSpace::Definite(content_width);
            let atoms = self.measure_atoms(&paragraph, space);
            // A box sized from its own content (shrink-to-fit) is narrower
            // than the width it was measured at: break and align the lines
            // again at the final width.
            let shaped = match measured {
                Some(shaped) if shaped.broken_at(Some(content_width)) => shaped,
                _ => self.shape(&paragraph, key, Some(content_width), &atoms, sleeps),
            };
            let inset = Point {
                x: padding.left + border.left,
                y: padding.top + border.top,
            };
            let last_line = shaped.line_count().checked_sub(1);
            output.baselines = Baselines {
                first: shaped.baseline(0).map(|baseline| inset.y + baseline),
                last: last_line
                    .and_then(|line| shaped.baseline(line))
                    .map(|baseline| inset.y + baseline),
            };
            self.place_atoms(&shaped, inset, space);
            self.text.settle(&shaped);
            self.nodes[index].shaped = Some(shaped);
        }
        self.nodes[index].paragraph = Some(paragraph);
        if let Some(rare) = self.nodes[index].rare.as_mut() {
            rare.option_labels = option_labels;
        }
        output
    }

    /// `paragraph` shaped at `max_advance`: kept from frame to frame when
    /// its box lasts (`key`).
    fn shape(
        &mut self,
        paragraph: &Arc<Paragraph>,
        key: Option<ShapeKey>,
        max_advance: Option<f32>,
        atoms: &[AtomBox],
        sleeps: bool,
    ) -> Arc<InlineLayout> {
        match key {
            Some(key) => self
                .text
                .shape_kept(paragraph, key, max_advance, atoms, sleeps),
            None => self.text.shape(paragraph, max_advance, atoms),
        }
    }

    /// Lay out each atomic inline of `paragraph` in `space` and return the
    /// room it takes in a line.
    fn measure_atoms(&mut self, paragraph: &Paragraph, space: AvailableSpace) -> Vec<AtomBox> {
        let calcs = self.calcs;
        let mut sizes = Vec::new();
        for atom in paragraph.atoms() {
            let output = self.compute_child_layout(taffy::NodeId::from(atom), atom_input(space));
            let style = &self.nodes[atom].style;
            let margin = style
                .margin
                .resolve_or_zero(space.into_option(), |ptr, basis| calcs.resolve(ptr, basis));
            let outer_height = margin.top + output.size.height + margin.bottom;
            // An inline-block's baseline is its last line's; one without
            // lines, or that clips its content, sits on its bottom margin
            // edge (CSS 2 §10.8.1).
            let visible = (style.overflow.x == Overflow::Visible
                && style.overflow.y == Overflow::Visible)
                || self.nodes[atom].field();
            let baseline = visible
                .then(|| output.baselines.last.or(output.baselines.first))
                .flatten();
            let above = if self.nodes[atom].check_control() {
                margin.top + output.size.height
            } else {
                baseline.map_or(outer_height, |baseline| margin.top + baseline)
            };
            sizes.push(AtomBox {
                width: (margin.left + output.size.width + margin.right).max(0.0),
                above,
                below: outer_height - above,
            });
        }
        sizes
    }

    /// Give each atomic inline its final position: on its line's baseline,
    /// where the line put it.
    fn place_atoms(&mut self, shaped: &InlineLayout, inset: Point<f32>, space: AvailableSpace) {
        let calcs = self.calcs;
        let resolve = |ptr, basis| calcs.resolve(ptr, basis);
        for (order, &(atom, x, top)) in shaped.atom_positions().iter().enumerate() {
            let id = taffy::NodeId::from(atom);
            // The same input as when measuring: a cache hit.
            let output = self.compute_child_layout(id, atom_input(space));
            let style = &self.nodes[atom].style;
            let basis = space.into_option();
            let margin = style.margin.resolve_or_zero(basis, resolve);
            let layout = Layout {
                location: Point {
                    x: inset.x + x + margin.left,
                    y: inset.y + top + margin.top,
                },
                size: output.size,
                scrollable_overflow_rect: output.scrollable_overflow_rect,
                border: style.border.resolve_or_zero(basis, resolve),
                padding: style.padding.resolve_or_zero(basis, resolve),
                margin,
                ..Layout::with_order(order as u32)
            };
            self.set_unrounded_layout(id, &layout);
        }
    }
}

impl TraversePartialTree for LayoutTree<'_> {
    type ChildIter<'a>
        = std::iter::Copied<std::slice::Iter<'a, taffy::NodeId>>
    where
        Self: 'a;

    fn child_ids(&self, parent: taffy::NodeId) -> Self::ChildIter<'_> {
        self.node(parent).children.iter().copied()
    }

    fn child_count(&self, parent: taffy::NodeId) -> usize {
        self.node(parent).children.len()
    }

    fn get_child_id(&self, parent: taffy::NodeId, index: usize) -> taffy::NodeId {
        self.node(parent).children[index]
    }
}

impl TraverseTree for LayoutTree<'_> {}

impl LayoutPartialTree for LayoutTree<'_> {
    type CoreContainerStyle<'a>
        = &'a Style<Atom>
    where
        Self: 'a;
    type CustomIdent = Atom;

    fn get_core_container_style(&self, id: taffy::NodeId) -> &Style<Atom> {
        &self.node(id).style
    }

    fn resolve_calc_value(&self, ptr: *const (), basis: f32) -> f32 {
        self.calcs.resolve(ptr, basis)
    }

    fn set_unrounded_layout(&mut self, id: taffy::NodeId, layout: &Layout) {
        let unrounded = Unrounded::of(layout);
        if self.node(id).unrounded != unrounded {
            self.node_mut(id).unrounded = unrounded;
            self.changed.push(usize::from(id));
        }
    }

    fn compute_child_layout(&mut self, id: taffy::NodeId, inputs: LayoutInput) -> LayoutOutput {
        compute_cached_layout(self, id, inputs, |tree, id, inputs| {
            tree.compute_child_layout_internal(id, inputs, None)
        })
    }
}

impl CacheTree for LayoutTree<'_> {
    fn cache_get(&mut self, id: taffy::NodeId, inputs: &LayoutInput) -> Option<LayoutOutput> {
        self.node_mut(id).cache.get(inputs)
    }

    fn cache_store(&mut self, id: taffy::NodeId, inputs: &LayoutInput, output: LayoutOutput) {
        self.node_mut(id).cache.store(inputs, output);
    }

    fn cache_clear(&mut self, id: taffy::NodeId) {
        self.node_mut(id).cache.clear();
    }
}

impl LayoutBlockContainer for LayoutTree<'_> {
    type BlockContainerStyle<'a>
        = &'a Style<Atom>
    where
        Self: 'a;
    type BlockItemStyle<'a>
        = &'a Style<Atom>
    where
        Self: 'a;

    fn get_block_container_style(&self, id: taffy::NodeId) -> &Style<Atom> {
        &self.node(id).style
    }

    fn get_block_child_style(&self, id: taffy::NodeId) -> &Style<Atom> {
        &self.node(id).style
    }

    fn compute_block_child_layout(
        &mut self,
        id: taffy::NodeId,
        inputs: LayoutInput,
        block_ctx: Option<&mut BlockContext<'_>>,
    ) -> LayoutOutput {
        compute_cached_layout(self, id, inputs, |tree, id, inputs| {
            tree.compute_child_layout_internal(id, inputs, block_ctx)
        })
    }
}

impl LayoutFlexboxContainer for LayoutTree<'_> {
    type FlexboxContainerStyle<'a>
        = &'a Style<Atom>
    where
        Self: 'a;
    type FlexboxItemStyle<'a>
        = &'a Style<Atom>
    where
        Self: 'a;

    fn get_flexbox_container_style(&self, id: taffy::NodeId) -> &Style<Atom> {
        &self.node(id).style
    }

    fn get_flexbox_child_style(&self, id: taffy::NodeId) -> &Style<Atom> {
        &self.node(id).style
    }
}

impl LayoutGridContainer for LayoutTree<'_> {
    type GridContainerStyle<'a>
        = &'a Style<Atom>
    where
        Self: 'a;
    type GridItemStyle<'a>
        = &'a Style<Atom>
    where
        Self: 'a;

    fn get_grid_container_style(&self, id: taffy::NodeId) -> &Style<Atom> {
        &self.node(id).style
    }

    fn get_grid_child_style(&self, id: taffy::NodeId) -> &Style<Atom> {
        &self.node(id).style
    }
}

impl RoundTree for LayoutTree<'_> {
    fn get_unrounded_layout(&self, id: taffy::NodeId) -> Layout {
        self.node(id).unrounded.layout()
    }

    fn set_final_layout(&mut self, id: taffy::NodeId, layout: &Layout) {
        if let Some(placed) = self.placed.get_mut(usize::from(id)) {
            *placed = *layout;
        }
    }
}
