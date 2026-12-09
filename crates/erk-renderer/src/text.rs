//! Text shaping and line breaking with Parley.
//!
//! A paragraph is one run of text with styled ranges: each inline element's
//! text keeps its own size, weight, colour and line height. Text is drawn in
//! the embedded Noto Sans: system fonts are not loaded, so the same page
//! measures and paints the same on every machine. CSS `font-family` is not
//! consulted yet (M1.7).

use std::collections::HashMap;
use std::ops::Range;

use erk_dom::NodeId;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};

use erk_style::style::computed_values::text_wrap_mode::T as TextWrapModeCss;
use erk_style::style::computed_values::white_space_collapse::T as WhiteSpaceCollapse;
use erk_style::style::properties::style_structs::Font as FontStyle;
use erk_style::style::values::computed::font::LineHeight as CssLineHeight;
use erk_style::style::values::computed::font::{GenericFontFamily, QueryFontMetricsFlags};
use erk_style::style::values::computed::{CSSPixelLength, Length};
use erk_style::{ComputedValues, FontMetricsProvider, StyleFontMetrics};

use crate::case;
use crate::color::{Rgba, srgb_bytes};
use crate::fonts::{self, Family, HostFonts};
use crate::list::EmbeddedFace;
use crate::messages::FontCatalog;
use icu_locale_core::LanguageIdentifier;
use parley::fontique::{Blob, Collection, CollectionOptions, SourceCache};
use parley::fontique::{FallbackKey, FamilyId, Language, Script as FontScript};
use parley::{
    Alignment, AlignmentOptions, FontContext, FontWeight, Layout, LayoutContext, LineHeight,
    PositionedLayoutItem, StyleProperty,
};
use parley::{FontFamily, FontFamilyName, FontStyle as ParleyFontStyle};
use std::borrow::Cow;
use std::str::FromStr;
#[cfg(test)]
use taffy::{AvailableSpace, Size};
use thin_vec::ThinVec;

pub(crate) const NOTO_SANS_REGULAR: &[u8] = include_bytes!("../assets/fonts/NotoSans-Regular.ttf");
const NOTO_SANS_BOLD: &[u8] = include_bytes!("../assets/fonts/NotoSans-Bold.ttf");

/// The embedded faces as blobs, made once: a blob's id is the face's
/// identity for the raster's font table (list.rs), so every frame's
/// collection must hand out the same ones.
static EMBEDDED: std::sync::LazyLock<[Blob<u8>; 2]> = std::sync::LazyLock::new(|| {
    [
        Blob::new(Arc::new(NOTO_SANS_REGULAR)),
        Blob::new(Arc::new(NOTO_SANS_BOLD)),
    ]
});
const FAMILY: &str = "Noto Sans";

/// Which embedded face `data` is, if it is one: the raster is sent only
/// its name (list.rs).
pub(crate) fn embedded_face(data: &Blob<u8>) -> Option<EmbeddedFace> {
    let [regular, bold] = &*EMBEDDED;
    if data.id() == regular.id() {
        Some(EmbeddedFace::NotoSansRegular)
    } else if data.id() == bold.id() {
        Some(EmbeddedFace::NotoSansBold)
    } else {
        None
    }
}

/// An embedded face's bytes, from the binary.
pub(crate) fn embedded_blob(face: EmbeddedFace) -> Blob<u8> {
    let [regular, bold] = &*EMBEDDED;
    match face {
        EmbeddedFace::NotoSansRegular => regular.clone(),
        EmbeddedFace::NotoSansBold => bold.clone(),
    }
}

/// What Parley carries with each piece of text: its colour, as straight
/// (non-premultiplied) sRGB bytes, how far `vertical-align` raises it
/// above the line's baseline, and which relatively positioned inline
/// element moves it (an index into [`Paragraph::relative`] plus one; 0 for
/// none). Text whose raise or offset differs gets glyph runs of its own.
///
/// The colour splits glyph runs, and Parley picks fonts again where a run
/// starts, so it belongs to the layout; but the display list paints a run
/// in the frame's colour of its text's element (M5.4). A frame whose
/// colours split the text the same way keeps the layout
/// ([`crate::layout::Layouts::colours_split_alike`]).
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub(crate) struct TextBrush {
    pub(crate) color: [u8; 4],
    pub(crate) raise: f32,
    pub(crate) relative: u16,
}

/// How far a relatively positioned inline element, and those around it,
/// move what it holds: fixed lengths, and fractions of the block's content
/// box (`left: 50%` is half its width), resolved once the block is laid
/// out. Moving it changes no line (CSS 2 §9.4.3).
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub(crate) struct RelativeOffset {
    px: (f32, f32),
    percent: (f32, f32),
}

impl RelativeOffset {
    /// The offset of an inline element styled `style`, if it is relatively
    /// positioned: `left` over `right`, `top` over `bottom`.
    fn of(style: &ComputedValues) -> Option<Self> {
        use erk_style::style::computed_values::position::T as Position;
        use erk_style::style::values::generics::position::GenericInset;
        if style.clone_position() != Position::Relative {
            return None;
        }
        let side = |inset: &GenericInset<_, _>| match inset {
            GenericInset::LengthPercentage(length) => {
                let length: &erk_style::style::values::computed::LengthPercentage = length;
                Some(match length.to_percentage() {
                    Some(percent) => (0.0, percent.0),
                    None => (fixed(length), 0.0),
                })
            }
            _ => None,
        };
        let position = style.get_position();
        let flip = |(px, percent): (f32, f32)| (-px, -percent);
        let x = side(&position.left)
            .or_else(|| side(&position.right).map(flip))
            .unwrap_or_default();
        let y = side(&position.top)
            .or_else(|| side(&position.bottom).map(flip))
            .unwrap_or_default();
        Some(Self {
            px: (x.0, y.0),
            percent: (x.1, y.1),
        })
    }

    /// The offset in a content box `width` × `height`.
    pub(crate) fn resolve(&self, width: f32, height: f32) -> (f32, f32) {
        (
            self.px.0 + self.percent.0 * width,
            self.px.1 + self.percent.1 * height,
        )
    }

    fn plus(self, other: Self) -> Self {
        Self {
            px: (self.px.0 + other.px.0, self.px.1 + other.px.1),
            percent: (
                self.percent.0 + other.percent.0,
                self.percent.1 + other.percent.1,
            ),
        }
    }
}

/// The text properties of one styled range.
#[derive(Clone, Debug, PartialEq)]
struct TextStyle {
    font_size: f32,
    line_height: LineHeight,
    weight: f32,
    italic: bool,
    /// The `font-family` list; the embedded font comes after it.
    families: Arc<[Family]>,
    /// The text's language, for language-specific fallback fonts.
    language: Option<Language>,
    brush: TextBrush,
    /// Whether lines may break between words (`text-wrap-mode`).
    wrap: bool,
}

impl TextStyle {
    fn of(style: &ComputedValues) -> Self {
        let font_size = style.get_font().clone_font_size().computed_size().px();
        let weight = style.clone_font_weight().value();
        let line_height = match style.clone_line_height() {
            CssLineHeight::Normal => LineHeight::Absolute(normal_line_height(font_size, weight)),
            CssLineHeight::Number(number) => LineHeight::FontSizeRelative(number.0),
            CssLineHeight::Length(length) => LineHeight::Absolute(length.0.px()),
        };
        Self {
            font_size,
            line_height,
            weight,
            italic: fonts::is_italic(style),
            families: fonts::families(style),
            language: None,
            brush: TextBrush {
                color: srgb_bytes(style.clone_color()),
                raise: 0.0,
                relative: 0,
            },
            wrap: style.get_inherited_text().clone_text_wrap_mode() != TextWrapModeCss::Nowrap,
        }
    }

    /// This style for text in `lang` (none when it is unknown).
    fn in_language(mut self, lang: &LanguageIdentifier) -> Self {
        if *lang != LanguageIdentifier::UNKNOWN {
            self.language = fonts::language(&lang.to_string());
        }
        self
    }

    /// The used line height in pixels.
    fn line_height_px(&self) -> f32 {
        match self.line_height {
            LineHeight::Absolute(px) => px,
            LineHeight::FontSizeRelative(factor) => factor * self.font_size,
            LineHeight::MetricsRelative(factor) => {
                let (ascent, descent) = font_extents(self.font_size, self.weight);
                factor * (ascent + descent)
            }
        }
    }

    /// The space this style's inline box takes above and below its baseline:
    /// the font's ascent and descent and the half-leading of its line height,
    /// split as Chrome splits it (CSS 2 §10.8.1).
    fn extents(&self) -> (f32, f32) {
        let (ascent, descent) = font_extents(self.font_size, self.weight);
        let leading = self.line_height_px() - (ascent + descent);
        let above = (leading * 0.5).floor();
        let below = leading.round() - above;
        (ascent + above, descent + below)
    }
}

/// What `vertical-align` measures against: the parent inline box's font and
/// how far its own baseline is raised.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct ParentBox {
    raise: f32,
    font_size: f32,
    ascent: f32,
    descent: f32,
    x_height: f32,
}

impl ParentBox {
    fn of(style: &TextStyle, raise: f32) -> Self {
        let (ascent, descent) = font_extents(style.font_size, style.weight);
        Self {
            raise,
            font_size: style.font_size,
            ascent,
            descent,
            x_height: x_height(style.font_size, style.weight),
        }
    }
}

/// Where `vertical-align` puts a box (CSS 2 §10.8.1; in Stylo, the
/// `alignment-baseline` and `baseline-shift` longhands of CSS Inline 3).
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) enum VerticalAlign {
    /// Relative to the parent's baseline: an anchor, then raised by `shift`
    /// (`sub`, `super`, a length or a percentage of the line height).
    Parent { anchor: Anchor, shift: f32 },
    /// Relative to the line box: `top`, `center`, `bottom`.
    Line(LineAnchor),
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) enum Anchor {
    Baseline,
    Middle,
    TextTop,
    TextBottom,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) enum LineAnchor {
    Top,
    Center,
    Bottom,
}

impl VerticalAlign {
    /// `style`'s `vertical-align`, with a percentage resolved against its own
    /// line height and `sub`/`super` against the parent's font size, by
    /// Blink's offsets (a fifth plus one pixel down, a third plus one up).
    /// Offsets are cut to Blink's 1/64 px layout unit: unrounded, a `<sup>`
    /// line came out 0.017 px taller than Chrome's, enough to round every
    /// later box the other way (found by the Chrome reference test).
    fn of(style: &ComputedValues, line_height: f32, parent: &ParentBox) -> Self {
        use erk_style::style::values::computed::length::Length;
        use erk_style::style::values::generics::box_::{BaselineShift, BaselineShiftKeyword};
        use erk_style::style::values::specified::box_::AlignmentBaseline;

        let shift = match style.clone_baseline_shift() {
            BaselineShift::Keyword(BaselineShiftKeyword::Top) => {
                return Self::Line(LineAnchor::Top);
            }
            BaselineShift::Keyword(BaselineShiftKeyword::Center) => {
                return Self::Line(LineAnchor::Center);
            }
            BaselineShift::Keyword(BaselineShiftKeyword::Bottom) => {
                return Self::Line(LineAnchor::Bottom);
            }
            BaselineShift::Keyword(BaselineShiftKeyword::Sub) => {
                -layout_unit(parent.font_size / 5.0 + 1.0)
            }
            BaselineShift::Keyword(BaselineShiftKeyword::Super) => {
                layout_unit(parent.font_size / 3.0 + 1.0)
            }
            BaselineShift::Length(length) => {
                layout_unit(length.resolve(Length::new(line_height)).px())
            }
        };
        let anchor = match style.clone_alignment_baseline() {
            AlignmentBaseline::Middle => Anchor::Middle,
            AlignmentBaseline::TextTop => Anchor::TextTop,
            AlignmentBaseline::TextBottom => Anchor::TextBottom,
            _ => Anchor::Baseline,
        };
        Self::Parent { anchor, shift }
    }

    /// How far a box that takes `above` and `below` around its own baseline
    /// is raised above the line's baseline. `None` for the line-relative
    /// values, which are placed once the line box is known.
    fn raise(self, parent: &ParentBox, above: f32, below: f32) -> Option<f32> {
        let Self::Parent { anchor, shift } = self else {
            return None;
        };
        let anchored = match anchor {
            Anchor::Baseline => 0.0,
            // The box's middle on the parent's baseline plus half its
            // x-height.
            Anchor::Middle => layout_unit(parent.x_height / 2.0 + (below - above) / 2.0),
            // The box's top with the top of the parent's content area.
            Anchor::TextTop => parent.ascent - above,
            // The box's bottom with the bottom of the parent's content area.
            Anchor::TextBottom => below - parent.descent,
        };
        Some(parent.raise + anchored + shift)
    }
}

/// One item of a block's inline content, in tree order.
pub(crate) enum InlineToken<S> {
    /// The text of a text node, with the style of its element, the
    /// language it is written in (for `text-transform`) and the text node;
    /// no node for text Erk writes itself (a text field's value), which
    /// paints and is hit as its block.
    Text(String, S, LanguageIdentifier, Option<NodeId>),
    /// An inline element starts; its style gives its padding, border,
    /// margin and background. The flag says whether its start edge is
    /// here: not where a block-level element inside it split it and its
    /// content goes on (CSS 2 §9.2.1.1).
    Open(S, NodeId, bool),
    /// The innermost open inline element ends; the flag says whether its
    /// end edge is here, as for [`InlineToken::Open`].
    Close(bool),
    /// An atomic inline (`inline-block`, `inline-flex`): laid out as a box
    /// of its own and placed in the line like a glyph. The arena index and
    /// its style.
    Atom(usize, S),
    /// An absolutely positioned element that left the flow here: a point
    /// that takes no room, marking its static position (CSS 2 §10.3.7).
    /// The arena index.
    Anchor(usize),
    /// A forced line break (`<br>`).
    Break,
}

/// An inline box in a paragraph's text, in text order.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct InlineItem {
    /// The byte offset in the text the box sits at.
    index: usize,
    pub(crate) kind: InlineItemKind,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) enum InlineItemKind {
    /// Horizontal space an inline element takes at its start or end: its
    /// margin, border and padding on that side. An opening one goes with
    /// the element's first character: no line breaks between them.
    Spacer { width: f32, opening: bool },
    /// An atomic inline, by arena index, with its `vertical-align` and the
    /// inline box it is aligned in.
    Atom(usize, VerticalAlign, ParentBox),
    /// Where an absolutely positioned element would have been, by arena
    /// index; no width.
    Anchor(usize),
}

/// The size an atomic inline takes in its line, measured by layout.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub(crate) struct AtomBox {
    /// Margin box width.
    pub(crate) width: f32,
    /// From the top of the margin box to the box's own baseline.
    pub(crate) above: f32,
    /// From the baseline to the bottom of the margin box.
    pub(crate) below: f32,
}

/// An inline element whose background is painted, one rectangle per line
/// it spans.
#[derive(Clone, Debug, PartialEq)]
struct Decoration {
    /// The element's text.
    text: Range<usize>,
    /// The inline boxes inside the element, its own spacers included.
    boxes: Range<usize>,
    /// The element's own start and end spacers, and the margin on each,
    /// which lies outside the background.
    open: Option<(usize, f32)>,
    close: Option<(usize, f32)>,
    /// From the baseline up and down to the edges of the background: the
    /// font's ascent and descent, then padding and border.
    above: f32,
    below: f32,
    /// The relatively positioned element that moves it, as in [`TextBrush`].
    relative: u16,
    /// How far `vertical-align` raises the element.
    raise: f32,
    /// The element's `NodeId` bits, for its colours.
    element: u64,
    /// Border widths (top, right, bottom, left); the left and right sides
    /// belong to the element's first and last line only.
    border: [f32; 4],
}

/// How an inline element is decorated: what `Decoration` holds besides
/// where it is. Its colours are read from the frame's styles when it is
/// painted.
#[derive(Clone, Copy, Debug)]
struct InlineLook {
    above: f32,
    below: f32,
    border: [f32; 4],
}

/// Text raised or lowered by `vertical-align`: its inline box takes
/// `above` and `below` around a baseline `raise` above the line's.
#[derive(Clone, Debug, PartialEq)]
struct Raised {
    text: Range<usize>,
    raise: f32,
    above: f32,
    below: f32,
}

/// A painted background of an inline element on one line, relative to the
/// paragraph's content box.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct DecorationRect {
    /// The relatively positioned element that moves it, as in [`TextBrush`].
    pub(crate) relative: u16,
    pub(crate) x: f32,
    pub(crate) y: f32,
    pub(crate) width: f32,
    pub(crate) height: f32,
    /// The element (its `NodeId` bits), whose style gives the background
    /// and border colours.
    pub(crate) element: u64,
    /// The border on this line (top, right, bottom, left).
    pub(crate) border: [f32; 4],
}

/// Everything needed to shape one paragraph.
/// A paragraph's lists are `ThinVec`s: eight bytes each, nothing allocated
/// while empty. On the card page seven of the eight stay empty, and as
/// `Vec`s they made a paragraph 288 bytes, 20 000 of them (M5.13).
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct Paragraph {
    pub(crate) text: String,
    /// The block's own style, for text outside any styled range.
    base: TextStyle,
    /// Ranges of `text` styled differently from `base`, in order.
    spans: ThinVec<(Range<usize>, TextStyle)>,
    /// The block's `text-align`.
    align: Alignment,
    /// Inline boxes in text order; a box's position here is its Parley id.
    pub(crate) items: ThinVec<InlineItem>,
    decorations: ThinVec<Decoration>,
    raised: ThinVec<Raised>,
    /// Where each text node's text went: the node and its range of
    /// `text`, in text order.
    pub(crate) sources: ThinVec<(NodeId, Range<usize>)>,
    /// A forced line break (`<br>`) not yet written: it becomes a newline
    /// only before more content, so that one ending the block adds no line.
    pending_break: bool,
    /// The spaces `white-space` keeps (`pre`, `pre-wrap`): at the end of a
    /// line they hang, but they are text all the same.
    pub(crate) preserved: ThinVec<Range<usize>>,
    /// Whether the last character written may not wrap (`nowrap`, `pre`),
    /// and whether the pending space may: see `flush`.
    last_nowrap: bool,
    space_wraps: bool,
    /// The offsets of the relatively positioned inline elements, each with
    /// those of the ones around it added.
    pub(crate) relative: ThinVec<RelativeOffset>,
    /// The atoms such an element moves: arena index, and the element.
    pub(crate) moved_atoms: ThinVec<(usize, u16)>,
    /// A disclosure marker at the start of the text (a summary's, M5.9),
    /// and whether it is open: Erk writes [`MARKER`] there and draws the
    /// triangle over it.
    pub(crate) marker: Option<bool>,
}

/// An inline element being read, until its `Close`.
struct OpenElement {
    /// The relatively positioned element that moves what it holds, itself
    /// or one around it, as in [`TextBrush`].
    relative: u16,
    first_box: usize,
    text_start: usize,
    open: Option<(usize, f32)>,
    end_spacer: f32,
    end_margin: f32,
    decoration: Option<InlineLook>,
    /// Its `NodeId` bits, for the colours of its decoration.
    element: u64,
    /// How many decorations there were when it opened: its own goes there,
    /// before those of the elements inside it, which are painted over it.
    decorations_before: usize,
    /// Its text style and how far it is raised: the parent box of what it
    /// contains.
    style: TextStyle,
    raise: f32,
    extents: (f32, f32),
}

impl Paragraph {
    /// The room each list but the sources holds: styled ranges, inline
    /// boxes, decorations, raised elements, kept spaces, relative offsets
    /// and moved atoms.
    #[cfg(test)]
    pub(crate) fn list_rooms(&self) -> [usize; 7] {
        [
            self.spans.capacity(),
            self.items.capacity(),
            self.decorations.capacity(),
            self.raised.capacity(),
            self.preserved.capacity(),
            self.relative.capacity(),
            self.moved_atoms.capacity(),
        ]
    }

    /// The base style's language, and each styled range's text and
    /// language.
    #[cfg(test)]
    pub(crate) fn languages(&self) -> (Option<Language>, Vec<(&str, Option<Language>)>) {
        (
            self.base.language,
            self.spans
                .iter()
                .map(|(range, style)| (&self.text[range.clone()], style.language))
                .collect(),
        )
    }

    /// A paragraph of `tokens` in a block styled like `block`. Whitespace is
    /// collapsed across the tokens as `white-space: normal` does. A collapsed
    /// space stays inside the element it was written in: `a <b>b</b>` puts
    /// the space before the `<b>`, `<b>a </b>b` inside it.
    ///
    /// `lang` is the block's language: its root inline box's, which text in
    /// the same language shares without a styled range of its own.
    pub(crate) fn new<S: AsRef<ComputedValues>>(
        tokens: &[InlineToken<S>],
        block: &ComputedValues,
        lang: &LanguageIdentifier,
    ) -> Self {
        let base = TextStyle::of(block).in_language(lang);
        let mut paragraph = Self {
            text: String::new(),
            base,
            spans: ThinVec::new(),
            align: alignment(block),
            items: ThinVec::new(),
            decorations: ThinVec::new(),
            raised: ThinVec::new(),
            sources: ThinVec::new(),
            pending_break: false,
            preserved: ThinVec::new(),
            last_nowrap: false,
            space_wraps: true,
            relative: ThinVec::new(),
            moved_atoms: ThinVec::new(),
            marker: match tokens.first() {
                Some(InlineToken::Text(text, style, _, None)) if text == MARKER => {
                    disclosure(style.as_ref())
                }
                _ => None,
            },
        };
        let mut open: Vec<OpenElement> = Vec::new();
        // The box an element or atom is aligned in: the innermost open
        // element, or the block's own (root) inline box.
        let parent_of = |open: &[OpenElement], base: &TextStyle| match open.last() {
            Some(element) => ParentBox::of(&element.style, element.raise),
            None => ParentBox::of(base, 0.0),
        };
        // Whether content (text or an atom) has been seen, whether the last
        // character was a space, and whether a space is due before the next
        // content.
        let (mut has_content, mut last_was_space, mut pending_space) = (false, false, false);
        // The last character of the text so far, white space included, for
        // `text-transform: capitalize`: a word it ends continues in the next
        // text node.
        let mut previous: Option<char> = None;
        // The text node a pending space was written in: the space is its
        // text, though it is emitted only before the next content.
        let mut space_owner: Option<NodeId> = None;
        // Element ends seen since the last content: whether each came after
        // the pending space (the space is then inside the element).
        let mut closes: Vec<(OpenElement, bool)> = Vec::new();

        for token in tokens {
            match token {
                InlineToken::Text(raw, style, lang, node) => {
                    // Case mapping never makes or removes white space, so
                    // it can come before the collapsing below.
                    let case = style
                        .as_ref()
                        .get_inherited_text()
                        .clone_text_transform()
                        .case();
                    let raw = case::transform(raw, case, lang, previous);
                    let mut style = TextStyle::of(style.as_ref()).in_language(lang);
                    style.brush.raise = open.last().map_or(0.0, |element| element.raise);
                    style.brush.relative = open.last().map_or(0, |element| element.relative);
                    // `white-space`: `pre-line` keeps newlines, `pre` and
                    // `pre-wrap` keep every space too (`break-spaces` is
                    // laid out as `pre-wrap`).
                    let collapse = match token_collapse(token) {
                        Some(collapse) => collapse,
                        None => WhiteSpaceCollapse::Collapse,
                    };
                    let keeps_spaces = !matches!(
                        collapse,
                        WhiteSpaceCollapse::Collapse | WhiteSpaceCollapse::PreserveBreaks
                    );
                    let keeps_breaks = collapse != WhiteSpaceCollapse::Collapse;
                    let mut start = None;
                    for c in raw.chars() {
                        previous = Some(c);
                        if c == '\n' && keeps_breaks {
                            // A forced break, as a `<br>`: white space
                            // around it that collapses goes.
                            pending_space = false;
                            space_owner = None;
                            paragraph.flush(
                                &mut closes,
                                &mut pending_space,
                                &mut last_was_space,
                                &mut space_owner,
                            );
                            paragraph.pending_break = true;
                            has_content = true;
                            last_was_space = true;
                            continue;
                        }
                        // A kept space or tab is text (a tab is one space
                        // wide: tab stops come with `tab-size`, M5).
                        let c = if keeps_spaces && is_document_whitespace(c) {
                            ' '
                        } else {
                            c
                        };
                        if is_document_whitespace(c) && !keeps_spaces {
                            if has_content && !last_was_space && !pending_space {
                                pending_space = true;
                                space_owner = *node;
                                paragraph.space_wraps = style.wrap;
                            }
                            continue;
                        }
                        // A space this node wrote is in its own range: from
                        // the space on if the node starts with it.
                        let own_space = pending_space && node.is_some() && space_owner == *node;
                        if own_space {
                            space_owner = None;
                            if start.is_none() {
                                // Element ends add no text: the space is
                                // the next character.
                                start = Some(paragraph.text.len());
                            }
                        }
                        paragraph.flush(
                            &mut closes,
                            &mut pending_space,
                            &mut last_was_space,
                            &mut space_owner,
                        );
                        // A mark right after a forced break would join the
                        // break's cluster when shaped, which Parley does not
                        // allow; a zero-width space before it takes the mark.
                        if paragraph.text.ends_with('\n') && continues_cluster(c) {
                            paragraph.text.push('\u{200B}');
                        }
                        start.get_or_insert(paragraph.text.len());
                        let at = paragraph.text.len();
                        paragraph.text.push(c);
                        paragraph.last_nowrap = !style.wrap;
                        if keeps_spaces && c == ' ' {
                            match paragraph.preserved.last_mut() {
                                Some(last) if last.end == at => last.end = at + 1,
                                _ => paragraph.preserved.push(at..at + 1),
                            }
                        }
                        has_content = true;
                        // A kept space is not one that collapses: a
                        // collapsible space after it stays.
                        last_was_space = false;
                    }
                    if let Some(start) = start {
                        let end = paragraph.text.len();
                        if let Some(node) = node {
                            paragraph.attribute(*node, start..end);
                        }
                        if style != paragraph.base {
                            paragraph.spans.push((start..end, style));
                        }
                    }
                }
                InlineToken::Open(style, element, start_edge) => {
                    paragraph.flush(
                        &mut closes,
                        &mut pending_space,
                        &mut last_was_space,
                        &mut space_owner,
                    );
                    let style = style.as_ref();
                    let text_style = TextStyle::of(style);
                    let parent = parent_of(&open, &paragraph.base);
                    let extents = text_style.extents();
                    // A line-relative value on an inline element is laid out
                    // as `baseline` (not supported yet).
                    let raise = VerticalAlign::of(style, text_style.line_height_px(), &parent)
                        .raise(&parent, extents.0, extents.1)
                        .unwrap_or(parent.raise);
                    let sides = InlineSides::of(style);
                    let open_box = (*start_edge && sides.start > 0.0).then(|| {
                        paragraph.push_item(InlineItemKind::Spacer {
                            width: sides.start,
                            opening: true,
                        });
                        (paragraph.items.len() - 1, sides.margin_start)
                    });
                    // A relatively positioned element moves what it holds by
                    // its offset and those of the elements around it.
                    let around = open.last().map_or(0, |element| element.relative);
                    let relative = match RelativeOffset::of(style) {
                        Some(offset) => {
                            let outer = around
                                .checked_sub(1)
                                .map_or_else(RelativeOffset::default, |at| {
                                    paragraph.relative[usize::from(at)]
                                });
                            paragraph.relative.push(offset.plus(outer));
                            u16::try_from(paragraph.relative.len()).unwrap_or(around)
                        }
                        None => around,
                    };
                    open.push(OpenElement {
                        relative,
                        first_box: open_box.map_or(paragraph.items.len(), |(index, _)| index),
                        text_start: paragraph.text.len(),
                        open: open_box,
                        end_spacer: sides.end,
                        end_margin: sides.margin_end,
                        decoration: decoration_of(style),
                        element: element.to_bits(),
                        decorations_before: paragraph.decorations.len(),
                        style: text_style,
                        raise,
                        extents,
                    });
                }
                InlineToken::Anchor(index) => {
                    // Not content: it neither emits nor swallows a space.
                    paragraph.push_item(InlineItemKind::Anchor(*index));
                }
                InlineToken::Break => {
                    // White space before a forced break is removed, and
                    // after it collapses away at the start of the next line
                    // (CSS Text 3 §4.1.2).
                    pending_space = false;
                    space_owner = None;
                    paragraph.flush(
                        &mut closes,
                        &mut pending_space,
                        &mut last_was_space,
                        &mut space_owner,
                    );
                    paragraph.pending_break = true;
                    has_content = true;
                    last_was_space = true;
                }
                InlineToken::Close(end_edge) => {
                    if let Some(mut element) = open.pop() {
                        if !end_edge {
                            element.end_spacer = 0.0;
                        }
                        closes.push((element, pending_space));
                    }
                }
                InlineToken::Atom(index, style) => {
                    paragraph.flush(
                        &mut closes,
                        &mut pending_space,
                        &mut last_was_space,
                        &mut space_owner,
                    );
                    let parent = parent_of(&open, &paragraph.base);
                    let line_height = TextStyle::of(style.as_ref()).line_height_px();
                    let align = VerticalAlign::of(style.as_ref(), line_height, &parent);
                    paragraph.push_item(InlineItemKind::Atom(*index, align, parent));
                    // An atom inside a relatively positioned element moves
                    // with it, and so does its own position.
                    let relative = open.last().map_or(0, |element| element.relative);
                    if relative != 0 {
                        paragraph.moved_atoms.push((*index, relative));
                    }
                    has_content = true;
                    last_was_space = false;
                }
            }
        }
        // Unclosed elements end with the paragraph; a trailing space is
        // dropped.
        while let Some(element) = open.pop() {
            closes.push((element, false));
        }
        pending_space = false;
        // A break that ends the block ends its last line; alone, it makes
        // the block one empty line, which a zero-width space holds.
        if std::mem::take(&mut paragraph.pending_break) && paragraph.text.is_empty() {
            paragraph.text.push('\u{200B}');
        }
        paragraph.flush(
            &mut closes,
            &mut pending_space,
            &mut last_was_space,
            &mut space_owner,
        );
        // Written a character and a node at a time, the text and its
        // sources grew past what they hold: 71 and 96 bytes for a card's
        // line and its one node. The paragraph is kept from frame to frame
        // as it is now (M5.13).
        paragraph.text.shrink_to_fit();
        paragraph.sources.shrink_to_fit();
        paragraph
    }

    /// Before the next content: emit the pending space and the ends of the
    /// elements closed since the last content, each on its side of the
    /// space.
    fn flush(
        &mut self,
        closes: &mut Vec<(OpenElement, bool)>,
        pending_space: &mut bool,
        last_was_space: &mut bool,
        space_owner: &mut Option<NodeId>,
    ) {
        if std::mem::take(&mut self.pending_break) {
            self.text.push('\n');
        }
        let (after, before): (Vec<_>, Vec<_>) =
            closes.drain(..).partition(|(_, after_space)| *after_space);
        for (element, _) in before {
            self.close(element);
        }
        if std::mem::take(pending_space) {
            // Parley decides whether a space may hang at a line's end by
            // the character before it: after text that may not wrap, a
            // space that may would stay on the line and push what is before
            // the no-wrap text down. A zero-width space between them, which
            // adds no break opportunity of its own (UAX #14 LB8), lends the
            // space its wrapping.
            if self.last_nowrap && self.space_wraps {
                self.text.push('\u{200B}');
            }
            let at = self.text.len();
            self.text.push(' ');
            *last_was_space = true;
            if let Some(node) = space_owner.take() {
                self.attribute(node, at..at + 1);
            }
        }
        for (element, _) in after {
            self.close(element);
        }
    }

    /// Text node `node`'s text went to `range`: added to its last range when
    /// the two meet (a collapsed space and the characters around it).
    fn attribute(&mut self, node: NodeId, range: Range<usize>) {
        if let Some((last, so_far)) = self.sources.last_mut()
            && *last == node
            && so_far.end == range.start
        {
            so_far.end = range.end;
        } else {
            self.sources.push((node, range));
        }
    }

    fn close(&mut self, element: OpenElement) {
        let close = (element.end_spacer > 0.0).then(|| {
            self.push_item(InlineItemKind::Spacer {
                width: element.end_spacer,
                opening: false,
            });
            (self.items.len() - 1, element.end_margin)
        });
        let text = element.text_start..self.text.len();
        if element.raise != 0.0 && !text.is_empty() {
            self.raised.push(Raised {
                text: text.clone(),
                raise: element.raise,
                above: element.extents.0,
                below: element.extents.1,
            });
        }
        if let Some(look) = element.decoration {
            self.decorations.insert(
                element.decorations_before,
                Decoration {
                    text,
                    boxes: element.first_box..self.items.len(),
                    open: element.open,
                    close,
                    relative: element.relative,
                    above: look.above,
                    below: look.below,
                    raise: element.raise,
                    element: element.element,
                    border: look.border,
                },
            );
        }
    }

    fn push_item(&mut self, kind: InlineItemKind) {
        self.items.push(InlineItem {
            index: self.text.len(),
            kind,
        });
    }

    /// Whether the paragraph has nothing to lay out.
    pub(crate) fn is_empty(&self) -> bool {
        self.text.is_empty() && self.items.is_empty()
    }

    /// The arena indices of the absolutely positioned elements anchored in
    /// the paragraph, in order.
    pub(crate) fn anchors(&self) -> Vec<usize> {
        self.items
            .iter()
            .filter_map(|item| match item.kind {
                InlineItemKind::Anchor(index) => Some(index),
                _ => None,
            })
            .collect()
    }

    /// The arena indices of the atomic inlines, in order.
    pub(crate) fn atoms(&self) -> impl Iterator<Item = usize> + '_ {
        self.items.iter().filter_map(|item| match item.kind {
            InlineItemKind::Atom(index, ..) => Some(index),
            InlineItemKind::Spacer { .. } | InlineItemKind::Anchor(_) => None,
        })
    }

    /// The strut: the space above and below the baseline that the block's
    /// own font and line height give every line (CSS 2 §10.8.1).
    fn strut(&self) -> (f32, f32) {
        self.base.extents()
    }
}

/// An inline element's horizontal margin, border and padding.
struct InlineSides {
    start: f32,
    end: f32,
    margin_start: f32,
    margin_end: f32,
}

impl InlineSides {
    /// Percentages resolve to zero: they would need the containing block's
    /// width, which line breaking does not have yet.
    fn of(style: &ComputedValues) -> Self {
        use erk_style::style::values::generics::length::GenericMargin;
        let margin = |value: &GenericMargin<_>| match value {
            GenericMargin::LengthPercentage(length) => fixed(length),
            _ => 0.0,
        };
        let margins = style.get_margin();
        let (margin_start, margin_end) =
            (margin(&margins.margin_left), margin(&margins.margin_right));
        let padding = style.get_padding();
        let border = style.get_border();
        let border_width =
            |width: &erk_style::style::values::computed::BorderSideWidth,
             line: erk_style::style::values::computed::BorderStyle| {
                if line.none_or_hidden() {
                    0.0
                } else {
                    width.0.to_f32_px()
                }
            };
        Self {
            start: margin_start
                + border_width(&border.border_left_width, border.border_left_style)
                + fixed(&padding.padding_left.0),
            end: margin_end
                + border_width(&border.border_right_width, border.border_right_style)
                + fixed(&padding.padding_right.0),
            margin_start,
            margin_end,
        }
    }
}

fn fixed(length: &erk_style::style::values::computed::LengthPercentage) -> f32 {
    length.to_length().map_or(0.0, |length| length.px())
}

/// An inline element's background colour and border colours (top, right,
/// bottom, left), and whether it paints either: shown, and a background
/// or a border side that is not transparent.
pub(crate) fn decoration_colors(style: &ComputedValues) -> (Rgba, [Rgba; 4], bool) {
    use erk_style::style::computed_values::visibility::T as Visibility;
    let color = srgb_bytes(style.resolve_color(&style.get_background().background_color));
    let border = style.get_border();
    let border_colors = [
        &border.border_top_color,
        &border.border_right_color,
        &border.border_bottom_color,
        &border.border_left_color,
    ]
    .map(|color| srgb_bytes(style.resolve_color(color)));
    let has_border = border_widths(style)
        .iter()
        .zip(&border_colors)
        .any(|(width, color)| *width > 0.0 && color[3] != 0);
    let paints = style.clone_visibility() == Visibility::Visible && (color[3] != 0 || has_border);
    (color, border_colors, paints)
}

/// The used border widths (top, right, bottom, left): 0 where the style
/// is `none` or `hidden`.
fn border_widths(style: &ComputedValues) -> [f32; 4] {
    let border = style.get_border();
    let border_width =
        |width: &erk_style::style::values::computed::BorderSideWidth,
         line: erk_style::style::values::computed::BorderStyle| {
            if line.none_or_hidden() {
                0.0
            } else {
                width.0.to_f32_px()
            }
        };
    [
        border_width(&border.border_top_width, border.border_top_style),
        border_width(&border.border_right_width, border.border_right_style),
        border_width(&border.border_bottom_width, border.border_bottom_style),
        border_width(&border.border_left_width, border.border_left_style),
    ]
}

/// How an inline element is painted: the extent of its background and
/// border around the baseline; `None` if it paints neither. Whether it
/// paints is all this takes from colours: a frame that only changes
/// colours keeps the paragraph unless that changes (M5.4).
fn decoration_of(style: &ComputedValues) -> Option<InlineLook> {
    if !decoration_colors(style).2 {
        return None;
    }
    let font = TextStyle::of(style);
    let (ascent, descent) = font_extents(font.font_size, font.weight);
    let padding = style.get_padding();
    let widths = border_widths(style);
    Some(InlineLook {
        above: ascent + fixed(&padding.padding_top.0) + widths[0],
        below: descent + fixed(&padding.padding_bottom.0) + widths[2],
        border: widths,
    })
}

/// A paragraph's lines while it is awake (M5.13): Parley's layout, shaped
/// and broken, and how far each line moved down from where Parley put it
/// (atomic inlines and raised text can make a line box taller than its
/// text).
pub(crate) struct Lines {
    pub(crate) layout: Layout<TextBrush>,
    pub(crate) shifts: Vec<f32>,
    /// A justified paragraph's layout before any line breaking. Parley
    /// widens a justified line's spaces and narrows them back before
    /// breaking again, and the sum is not exact: the lines would drift from
    /// a fresh layout's. Other alignments only move whole lines. Shared
    /// with the layouts broken from it.
    unbroken: Option<Arc<Layout<TextBrush>>>,
}

impl Lines {
    /// The baseline of line `index`, from the top of the content box.
    pub(crate) fn baseline(&self, index: usize) -> Option<f32> {
        let line = self.layout.get(index)?;
        Some(line.metrics().baseline + self.shifts.get(index).copied().unwrap_or(0.0))
    }
}

/// Where the text one relatively positioned inline element moves may
/// paint: `(its index in Paragraph::relative plus one, top, bottom)`.
pub(crate) type Moved = (u16, f32, f32);

/// A shaped, line-broken paragraph, with the line boxes adjusted for
/// atomic inlines and raised text: what layout, scrolling and leaving it
/// out of the list read of it, and its lines while it is awake.
///
/// A paragraph far from the viewport sleeps (M5.13): its lines are
/// dropped, Parley's clusters, glyphs and runs with them (~1.4 KB and
/// seven blocks a paragraph on the page of 10 000 cards), and everything
/// else stays. Painting it wakes it: its paragraph is shaped and broken
/// again at the same width, which gives the same lines, as a fresh layout
/// of the frame would. Every holder (the box, the shape cache) shares one
/// `InlineLayout`, so it sleeps and wakes for all of them at once.
pub(crate) struct InlineLayout {
    lines: Mutex<Option<Arc<Lines>>>,
    width: f32,
    pub(crate) height: f32,
    line_count: u32,
    /// The first and the last line's baselines.
    baselines: Option<(f32, f32)>,
    /// The width the lines were broken at.
    max_advance: Option<f32>,
    /// Where text no relatively positioned element moves may paint, from
    /// the top of the content box down: see `display::text_band`.
    reach: (f32, f32),
    /// The same for the text each relatively positioned inline element
    /// moves: `(its index in Paragraph::relative plus one, top, bottom)`.
    moved: ThinVec<Moved>,
    /// The backgrounds of the paragraph's inline elements, one rectangle
    /// per line each element spans, in tree order: an element under those
    /// inside it, as browsers paint them.
    decorations: ThinVec<DecorationRect>,
    /// Where each atomic inline sits: `(arena index, x, top of its margin
    /// box)`, relative to the content box.
    atoms: ThinVec<(usize, f32, f32)>,
    /// Where each anchor sits: `(arena index, x, top of its line, bottom of
    /// its line)`, relative to the content box.
    anchors: ThinVec<(usize, f32, f32, f32)>,
    /// What waking it takes: its paragraph and the sizes of its atomic
    /// inlines. `None`: it never sleeps (a text field's text, whose caret
    /// and selection read its lines; text whose box does not last; a page
    /// that does not put text to sleep).
    source: Option<Arc<Paragraph>>,
    sizes: ThinVec<AtomBox>,
    /// Whether it was in the band of the last list made: a layout made
    /// again in its place stays awake, the band about to paint it.
    banded: AtomicBool,
}

impl InlineLayout {
    pub(crate) fn width(&self) -> f32 {
        self.width
    }

    /// Whether the lines were broken at `max_advance`.
    pub(crate) fn broken_at(&self, max_advance: Option<f32>) -> bool {
        self.max_advance == max_advance
    }

    /// The baseline of line `index`, from the top of the content box: the
    /// first and the last line's even while it sleeps.
    pub(crate) fn baseline(&self, index: usize) -> Option<f32> {
        let (first, last) = self.baselines?;
        if index == 0 {
            Some(first)
        } else if index + 1 == self.line_count() {
            Some(last)
        } else {
            self.awake()?.baseline(index)
        }
    }

    pub(crate) fn line_count(&self) -> usize {
        self.line_count as usize
    }

    /// Its lines, unless it sleeps.
    pub(crate) fn awake(&self) -> Option<Arc<Lines>> {
        self.lines
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .clone()
    }

    /// Drop its lines, unless it never sleeps.
    pub(crate) fn sleep(&self) {
        if self.source.is_some() {
            *self
                .lines
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner) = None;
        }
    }

    fn wake_with(&self, lines: Lines) {
        *self
            .lines
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner) = Some(Arc::new(lines));
    }

    pub(crate) fn banded(&self) -> bool {
        self.banded.load(Ordering::Relaxed)
    }

    /// See [`display::text_band`](crate::display::text_band).
    pub(crate) fn reach(&self) -> ((f32, f32), &[Moved]) {
        (self.reach, &self.moved)
    }

    pub(crate) fn decorations(&self) -> &[DecorationRect] {
        &self.decorations
    }

    /// Where each atomic inline sits: `(arena index, x, top of its margin
    /// box)`, relative to the content box.
    pub(crate) fn atom_positions(&self) -> &[(usize, f32, f32)] {
        &self.atoms
    }

    /// Where each absolutely positioned element of the paragraph would have
    /// been: `(arena index, x, top of its line, bottom of its line)`,
    /// relative to the content box.
    pub(crate) fn anchor_positions(&self) -> &[(usize, f32, f32, f32)] {
        &self.anchors
    }
}

/// The backgrounds of `paragraph`'s inline elements in `layout`, whose
/// lines moved down by `shifts`, one rectangle per line each element
/// spans, in tree order: an element under those inside it, as browsers
/// paint them.
fn decorations(
    layout: &Layout<TextBrush>,
    shifts: &[f32],
    paragraph: &Paragraph,
) -> ThinVec<DecorationRect> {
    let mut rects = ThinVec::new();
    if paragraph.decorations.is_empty() {
        return rects;
    }
    for (index, line) in layout.lines().enumerate() {
        let segments = line_segments(&line);
        // Trailing whitespace hangs past the line's end and has no
        // background.
        let content_end = segments
            .iter()
            .filter(|segment| !matches!(segment.kind, SegmentKind::Cluster { space: true, .. }))
            .map(|segment| segment.x1)
            .fold(f32::NEG_INFINITY, f32::max);
        let baseline = line.metrics().baseline + shifts.get(index).copied().unwrap_or(0.0);
        for decoration in &paragraph.decorations {
            let mut extent: Option<(f32, f32)> = None;
            let (mut starts, mut ends) = (false, false);
            for segment in &segments {
                let (mut x0, mut x1) = (segment.x0, segment.x1);
                let inside = match segment.kind {
                    SegmentKind::Cluster { start, .. } => decoration.text.contains(&start),
                    SegmentKind::Box(id) => {
                        if decoration.open.is_some_and(|(open, _)| open == id) {
                            x0 += decoration.open.map_or(0.0, |(_, margin)| margin);
                            starts = true;
                        }
                        if decoration.close.is_some_and(|(close, _)| close == id) {
                            x1 -= decoration.close.map_or(0.0, |(_, margin)| margin);
                            ends = true;
                        }
                        decoration.boxes.contains(&id)
                    }
                };
                if inside {
                    x1 = x1.min(content_end.max(x0));
                    extent = Some(extent.map_or((x0, x1), |(a, b)| (a.min(x0), b.max(x1))));
                }
            }
            if let Some((x0, x1)) = extent
                && x1 > x0
            {
                // The left and right borders close the element's first
                // and last line only (box-decoration-break: slice).
                let [top, right, bottom, left] = decoration.border;
                rects.push(DecorationRect {
                    relative: decoration.relative,
                    x: x0,
                    y: baseline - decoration.raise - decoration.above,
                    width: x1 - x0,
                    height: decoration.above + decoration.below,
                    element: decoration.element,
                    border: [
                        top,
                        if ends { right } else { 0.0 },
                        bottom,
                        if starts { left } else { 0.0 },
                    ],
                });
            }
        }
    }
    rects
}

/// Where the glyphs of `layout`, whose lines moved down by `shifts`, may
/// paint, from the top of the content box down: no font rises 3 em or
/// falls 2. The text no relatively positioned element moves, then that of
/// each one that does, by its `TextBrush::relative`.
fn reach(layout: &Layout<TextBrush>, shifts: &[f32]) -> ((f32, f32), ThinVec<Moved>) {
    let mut unmoved = (f32::INFINITY, f32::NEG_INFINITY);
    let mut moved: ThinVec<Moved> = ThinVec::new();
    for (index, line) in layout.lines().enumerate() {
        let shift = shifts.get(index).copied().unwrap_or(0.0);
        for item in line.items() {
            let PositionedLayoutItem::GlyphRun(run) = item else {
                continue;
            };
            let size = run.run().font_size();
            let brush = &run.style().brush;
            let baseline = shift + run.baseline() - brush.raise;
            let (top, bottom) = (baseline - 3.0 * size, baseline + 2.0 * size);
            if brush.relative == 0 {
                unmoved = (unmoved.0.min(top), unmoved.1.max(bottom));
            } else if let Some(entry) = moved.iter_mut().find(|entry| entry.0 == brush.relative) {
                *entry = (entry.0, entry.1.min(top), entry.2.max(bottom));
            } else {
                moved.push((brush.relative, top, bottom));
            }
        }
    }
    (unmoved, moved)
}

/// A piece of a line, left to right: a cluster of text or an inline box.
struct Segment {
    x0: f32,
    x1: f32,
    kind: SegmentKind,
}

enum SegmentKind {
    /// A cluster, by the start of its text, and whether it is a space.
    Cluster { start: usize, space: bool },
    /// An inline box, by its Parley id.
    Box(usize),
}

/// The clusters and inline boxes of `line` with their horizontal extents.
/// The glyph runs of one run come one after another, so each takes the
/// run's next clusters until it has its glyphs (as in `glyph_run_ranges`).
fn line_segments(line: &parley::Line<'_, TextBrush>) -> Vec<Segment> {
    let mut segments = Vec::new();
    let mut cursor: Option<(usize, usize)> = None;
    for item in line.items() {
        match item {
            PositionedLayoutItem::GlyphRun(glyph_run) => {
                let run = glyph_run.run();
                let skip = match cursor {
                    Some((index, used)) if index == run.index() => used,
                    _ => 0,
                };
                let wanted = glyph_run.glyphs().count();
                let (mut glyphs, mut taken) = (0, 0);
                let mut x = glyph_run.offset();
                for cluster in run.visual_clusters().skip(skip) {
                    if glyphs >= wanted {
                        break;
                    }
                    glyphs += cluster.glyphs().count();
                    taken += 1;
                    let advance = cluster.advance();
                    segments.push(Segment {
                        x0: x,
                        x1: x + advance,
                        kind: SegmentKind::Cluster {
                            start: cluster.text_range().start,
                            space: cluster.is_space_or_nbsp(),
                        },
                    });
                    x += advance;
                }
                cursor = Some((run.index(), skip + taken));
            }
            PositionedLayoutItem::InlineBox(inline_box) => segments.push(Segment {
                x0: inline_box.x,
                x1: inline_box.x + inline_box.width,
                kind: SegmentKind::Box(inline_box.id as usize),
            }),
        }
    }
    segments
}

/// The text range of each glyph run on `line`, in the order `line.items()`
/// yields them. Parley splits a run into glyph runs where the style changes
/// (a colour change does not split the shaping run) but gives the text range
/// only of the whole run; the glyph runs of one run come one after another,
/// so each takes the next clusters until it has its glyphs.
pub(crate) fn glyph_run_ranges(line: &parley::Line<'_, TextBrush>) -> Vec<Range<usize>> {
    let mut ranges = Vec::new();
    // The run the previous glyph run came from, and how many of its visual
    // clusters are used up.
    let mut cursor: Option<(usize, usize)> = None;
    for item in line.items() {
        let PositionedLayoutItem::GlyphRun(glyph_run) = item else {
            continue;
        };
        let run = glyph_run.run();
        let skip = match cursor {
            Some((index, used)) if index == run.index() => used,
            _ => 0,
        };
        let wanted = glyph_run.glyphs().count();
        let (mut glyphs, mut taken) = (0, 0);
        let mut range: Option<Range<usize>> = None;
        for cluster in run.visual_clusters().skip(skip) {
            if glyphs >= wanted {
                break;
            }
            glyphs += cluster.glyphs().count();
            taken += 1;
            let r = cluster.text_range();
            range = Some(match range {
                None => r,
                Some(so_far) => so_far.start.min(r.start)..so_far.end.max(r.end),
            });
        }
        cursor = Some((run.index(), skip + taken));
        let start = run.text_range().start;
        ranges.push(range.unwrap_or(start..start));
    }
    ranges
}

fn wrap_mode(style: &TextStyle) -> parley::TextWrapMode {
    if style.wrap {
        parley::TextWrapMode::Wrap
    } else {
        parley::TextWrapMode::NoWrap
    }
}

/// The `white-space-collapse` of a text token. Text Erk writes itself, a
/// field's value, keeps its spaces and line breaks whatever the field's
/// `white-space` says, which only wraps it (as browsers keep a field's
/// value as typed).
fn token_collapse<S: AsRef<ComputedValues>>(token: &InlineToken<S>) -> Option<WhiteSpaceCollapse> {
    match token {
        InlineToken::Text(_, _, _, None) => Some(WhiteSpaceCollapse::Preserve),
        InlineToken::Text(_, style, ..) => Some(
            style
                .as_ref()
                .get_inherited_text()
                .clone_white_space_collapse(),
        ),
        _ => None,
    }
}

/// The width of each of `paragraph`'s inline boxes, which Parley takes when
/// it shapes: an edge's spacer, nothing for an anchor, an atom's from
/// `atoms`, in order.
fn inline_box_widths(paragraph: &Paragraph, atoms: &[AtomBox]) -> Vec<f32> {
    let mut atom_widths = atoms.iter();
    paragraph
        .items
        .iter()
        .map(|item| match item.kind {
            InlineItemKind::Spacer { width, .. } => width,
            InlineItemKind::Anchor(_) => 0.0,
            InlineItemKind::Atom(..) => atom_widths.next().map_or(0.0, |atom| atom.width),
        })
        .collect()
}

/// Break `layout`'s lines at `max_advance`, keeping each inline element's
/// edges with its text, as browsers do. Erk's element edges (border,
/// padding, margin) are inline boxes, and Parley breaks next to an inline
/// box: after it, so that a line can end with an opening edge whose text
/// starts the next line, leaving the edge behind as a sliver; and before
/// it when it does not fit, so that a closing edge can start a line alone.
/// Such a line is broken again, narrower: before the opening edge, or
/// before the last word the closing edge belongs to. It keeps its full
/// width for alignment.
fn break_lines(layout: &mut Layout<TextBrush>, paragraph: &Paragraph, max_advance: Option<f32>) {
    // Parley asserts that a line is no wider than the layout, which no
    // comparison satisfies for a width that overflowed to NaN (infinite
    // padding taken from an infinite box) or minus infinity (padding wider
    // than f32 inside a narrow box). Both become the narrowest finite width;
    // `max` ignores NaN.
    let Some(max) = max_advance.map(|max| max.max(f32::MIN)) else {
        // Nothing wraps.
        layout.break_all_lines(None);
        return;
    };
    // Narrower limits for the lines found to end with an edge.
    let mut limits: Vec<Option<f32>> = Vec::new();
    loop {
        let mut breaker = layout.break_lines();
        breaker.state_mut().set_layout_max_advance(max);
        let mut line = 0;
        loop {
            let limit = limits.get(line).copied().flatten();
            breaker
                .state_mut()
                .set_line_max_advance(limit.unwrap_or(max));
            if breaker.break_next().is_none() {
                break;
            }
            if limit.is_some() {
                breaker.set_prior_line_width(max);
            }
            line += 1;
        }
        breaker.finish();
        match dangling_edge(layout, paragraph, max) {
            Some((line, x)) if limits.get(line).copied().flatten().is_none() => {
                if limits.len() <= line {
                    limits.resize(line + 1, None);
                }
                limits[line] = Some(x);
            }
            _ => return,
        }
    }
}

/// The first line that an element's edge is cut off from its text at, and
/// the width to break it at instead: a line (not the last) ending with
/// opening edges breaks before the first of them; the line before one that
/// starts with closing edges breaks before its content's end, which puts
/// its last word on the next line. White space does not count as text. A
/// line that begins with the opening edges, or holds nothing before the
/// closing ones, is left: no earlier break would help.
fn dangling_edge(
    layout: &Layout<TextBrush>,
    paragraph: &Paragraph,
    max: f32,
) -> Option<(usize, f32)> {
    let edge_of = |id: u64| match paragraph.items.get(id as usize).map(|item| &item.kind) {
        Some(InlineItemKind::Spacer { opening, .. }) => Some(*opening),
        _ => None,
    };
    let is_text = |run: &parley::GlyphRun<'_, TextBrush>| {
        !paragraph
            .text
            .get(run.run().text_range())
            .unwrap_or_default()
            .trim()
            .is_empty()
    };
    let lines: Vec<_> = layout.lines().collect();
    for (index, line) in lines.iter().enumerate() {
        // Opening edges at the end, and where the content before them ends.
        let mut opening: Option<f32> = None;
        let mut content_end = 0.0_f32;
        for item in line.items() {
            match item {
                PositionedLayoutItem::InlineBox(inline_box) => {
                    if edge_of(inline_box.id) == Some(true) {
                        opening.get_or_insert(inline_box.x);
                    } else {
                        opening = None;
                    }
                    content_end = content_end.max(inline_box.x + inline_box.width);
                }
                PositionedLayoutItem::GlyphRun(run) => {
                    if is_text(&run) {
                        opening = None;
                        content_end = content_end.max(run.offset() + run.advance());
                    }
                }
            }
        }
        let Some(next) = lines.get(index + 1) else {
            break;
        };
        // A narrower width helps only if it is narrower than the line's.
        let useful = |x: &f32| *x > 0.0 && *x < max;
        if let Some(x) = opening.filter(useful) {
            return Some((index, x));
        }
        // Closing edges before any text on the next line.
        let mut starts_closed = false;
        for item in next.items() {
            match item {
                PositionedLayoutItem::InlineBox(inline_box) => {
                    if edge_of(inline_box.id) == Some(false) {
                        starts_closed = true;
                    } else {
                        break;
                    }
                }
                PositionedLayoutItem::GlyphRun(run) => {
                    if is_text(&run) {
                        break;
                    }
                }
            }
        }
        if starts_closed && useful(&(content_end - 0.5)) {
            return Some((index, content_end - 0.5));
        }
    }
    None
}

/// One cluster of a line as it was placed: its range of the paragraph's
/// text, its left and right edges and the top and bottom of its font's box
/// (ascent and descent around its baseline, raised by `vertical-align`), in
/// the layout's coordinates; and whether it is white space.
pub(crate) struct PlacedCluster {
    pub(crate) text: Range<usize>,
    /// The relatively positioned element that moves it, as in [`TextBrush`].
    pub(crate) relative: u16,
    pub(crate) left: f32,
    pub(crate) right: f32,
    pub(crate) top: f32,
    pub(crate) bottom: f32,
    pub(crate) space: bool,
}

/// The clusters of `line` in visual order, each where its glyph run put it,
/// and whether an inline box that takes room follows the last of them. A
/// glyph run takes its clusters from its run the way [`glyph_run_ranges`]
/// counts them.
pub(crate) fn placed_clusters(line: &parley::Line<'_, TextBrush>) -> (Vec<PlacedCluster>, bool) {
    let mut placed = Vec::new();
    let mut cursor: Option<(usize, usize)> = None;
    let mut then_a_box = false;
    for item in line.items() {
        let glyph_run = match item {
            PositionedLayoutItem::GlyphRun(glyph_run) => {
                then_a_box = false;
                glyph_run
            }
            PositionedLayoutItem::InlineBox(inline_box) => {
                then_a_box |= inline_box.width > 0.0;
                continue;
            }
        };
        let run = glyph_run.run();
        let skip = match cursor {
            Some((index, used)) if index == run.index() => used,
            _ => 0,
        };
        let wanted = glyph_run.glyphs().count();
        let metrics = run.metrics();
        let baseline = glyph_run.baseline() - glyph_run.style().brush.raise;
        let (mut glyphs, mut taken) = (0, 0);
        let mut x = glyph_run.offset();
        for cluster in run.visual_clusters().skip(skip) {
            if glyphs >= wanted {
                break;
            }
            glyphs += cluster.glyphs().count();
            taken += 1;
            let advance = cluster.advance();
            placed.push(PlacedCluster {
                text: cluster.text_range(),
                relative: glyph_run.style().brush.relative,
                left: x,
                right: x + advance,
                top: baseline - metrics.ascent,
                bottom: baseline + metrics.descent,
                space: cluster.is_space_or_nbsp(),
            });
            x += advance;
        }
        cursor = Some((run.index(), skip + taken));
    }
    (placed, then_a_box)
}

/// The block's `text-align` as Parley's alignment. The legacy `-moz-` values
/// come from the `align` presentational attribute.
fn alignment(block: &ComputedValues) -> Alignment {
    use erk_style::style::values::computed::TextAlign;
    match block.get_inherited_text().clone_text_align() {
        TextAlign::End => Alignment::End,
        TextAlign::Left | TextAlign::MozLeft => Alignment::Left,
        TextAlign::Right | TextAlign::MozRight => Alignment::Right,
        TextAlign::Center | TextAlign::MozCenter => Alignment::Center,
        TextAlign::Justify => Alignment::Justify,
        _ => Alignment::Start,
    }
}

/// Whether `c` belongs to the grapheme cluster before it (a combining
/// mark, a joiner, a spacing mark), as shaping clusters it.
fn continues_cluster(c: char) -> bool {
    use icu_properties::CodePointMapData;
    use icu_properties::props::GraphemeClusterBreak;
    matches!(
        CodePointMapData::<GraphemeClusterBreak>::new().get(c),
        GraphemeClusterBreak::Extend
            | GraphemeClusterBreak::ZWJ
            | GraphemeClusterBreak::SpacingMark
    )
}

fn is_document_whitespace(c: char) -> bool {
    matches!(c, ' ' | '\t' | '\n' | '\r' | '\u{c}')
}

/// Whether a shaped run uses the embedded bold face.
#[cfg(test)]
pub(crate) fn is_bold_face(font: &parley::FontData) -> bool {
    font.data.as_ref() == NOTO_SANS_BOLD
}

/// `line-height: normal`: the font's ascent, descent and line gap, each
/// rounded to whole pixels before they are added. The rounding is what
/// Chrome does, and it matters: unrounded, a 16px Noto Sans line is 21.79px
/// instead of 22, and the shortfall accumulates down the page (found by the
/// Chrome reference test).
fn normal_line_height(font_size: f32, weight: f32) -> f32 {
    use skrifa::instance::{LocationRef, Size as FontSize};
    use skrifa::{FontRef, MetadataProvider};

    let font = FontRef::new(face_for(weight)).expect("embedded font parses");
    let metrics = font.metrics(FontSize::new(font_size), LocationRef::default());
    metrics.ascent.round() + (-metrics.descent).round() + metrics.leading.round()
}

/// `value` cut toward zero to Blink's layout unit, 1/64 px.
fn layout_unit(value: f32) -> f32 {
    (value * 64.0).trunc() / 64.0
}

/// The font's x-height, for `vertical-align: middle`.
pub(crate) fn x_height(font_size: f32, weight: f32) -> f32 {
    use skrifa::instance::{LocationRef, Size as FontSize};
    use skrifa::{FontRef, MetadataProvider};

    let font = FontRef::new(face_for(weight)).expect("embedded font parses");
    let metrics = font.metrics(FontSize::new(font_size), LocationRef::default());
    metrics.x_height.unwrap_or(font_size / 2.0)
}

/// The font's ascent and descent, each rounded to whole pixels as Chrome
/// rounds them: the height of an inline box's content area.
fn font_extents(font_size: f32, weight: f32) -> (f32, f32) {
    use skrifa::instance::{LocationRef, Size as FontSize};
    use skrifa::{FontRef, MetadataProvider};

    let font = FontRef::new(face_for(weight)).expect("embedded font parses");
    let metrics = font.metrics(FontSize::new(font_size), LocationRef::default());
    (metrics.ascent.round(), (-metrics.descent).round())
}

fn face_for(weight: f32) -> &'static [u8] {
    if weight >= 600.0 {
        NOTO_SANS_BOLD
    } else {
        NOTO_SANS_REGULAR
    }
}

/// Collapse runs of document whitespace to one space and trim both ends.
#[cfg(test)]
fn collapse_whitespace(text: &str) -> String {
    text.split(is_document_whitespace)
        .filter(|word| !word.is_empty())
        .collect::<Vec<_>>()
        .join(" ")
}

/// What Erk writes at the start of a summary's first line for its
/// disclosure marker (HTML §15.5.4), over which the triangle is drawn: an
/// en space and a figure space, [`MARKER_EMS`] wide in the embedded Noto
/// Sans, as wide as the triangle and space Chrome writes (1.06em measured
/// at 15 and 20 pixels). The embedded fonts have no triangles.
pub(crate) const MARKER: &str = "\u{2002}\u{2007}";

/// How many ems [`MARKER`] is wide: 0.5 and 0.572 in the embedded font.
pub(crate) const MARKER_EMS: f32 = 1.072;

/// Whether a box styled `style` shows a disclosure marker inside its first
/// line, and whether it is open: a list item whose `list-style-type` is
/// `disclosure-open` or `disclosure-closed`, its marker inside. Other
/// markers (bullets, numbers) are not drawn yet.
pub(crate) fn disclosure(style: &ComputedValues) -> Option<bool> {
    use erk_style::style::computed_values::list_style_position::T as Position;
    use erk_style::style::counter_style::CounterStyle;
    if !style.get_box().clone_display().is_list_item() {
        return None;
    }
    let list = style.get_list();
    if list.clone_list_style_position() != Position::Inside {
        return None;
    }
    match &list.clone_list_style_type().0 {
        CounterStyle::Name(name) if &*name.0 == "disclosure-open" => Some(true),
        CounterStyle::Name(name) if &*name.0 == "disclosure-closed" => Some(false),
        _ => None,
    }
}

/// The height of a line of text styled `style`: its `line-height`, and
/// for `normal` the embedded font's, as lines are laid out.
pub(crate) fn line_height_of(style: &ComputedValues) -> f32 {
    TextStyle::of(style).line_height_px()
}

/// Answers Stylo's font metric queries (for `ex`, `ch`, `cap`) from the
/// embedded Noto Sans, so font-relative units agree with the text that is
/// actually drawn.
#[derive(Debug)]
pub(crate) struct EmbeddedFontMetrics;

impl FontMetricsProvider for EmbeddedFontMetrics {
    fn query_font_metrics(
        &self,
        _vertical: bool,
        font: &FontStyle,
        font_size: CSSPixelLength,
        _flags: QueryFontMetricsFlags,
    ) -> StyleFontMetrics {
        use skrifa::instance::{LocationRef, Size as FontSize};
        use skrifa::{FontRef, MetadataProvider};

        let font_ref =
            FontRef::new(face_for(font.font_weight.value())).expect("embedded font parses");
        let size = FontSize::new(font_size.px());
        let metrics = font_ref.metrics(size, LocationRef::default());
        let zero_advance = font_ref.charmap().map('0').and_then(|glyph| {
            font_ref
                .glyph_metrics(size, LocationRef::default())
                .advance_width(glyph)
        });
        StyleFontMetrics {
            ascent: CSSPixelLength::new(metrics.ascent),
            x_height: metrics.x_height.map(CSSPixelLength::new),
            cap_height: metrics.cap_height.map(CSSPixelLength::new),
            zero_advance_measure: zero_advance.map(CSSPixelLength::new),
            // Noto Sans has no CJK water ideograph, which `ic` is defined by.
            ic_width: None,
            script_percent_scale_down: None,
            script_script_percent_scale_down: None,
        }
    }

    fn base_size_for_generic(&self, generic: GenericFontFamily) -> Length {
        let px = match generic {
            GenericFontFamily::Monospace => 13.0,
            _ => 16.0,
        };
        Length::new(px)
    }
}

/// Parley's font and layout contexts, with the embedded fonts registered,
/// and the host's fonts that have arrived.
pub(crate) struct TextEngine {
    fonts: FontContext,
    layouts: LayoutContext<TextBrush>,
    catalogue: Option<FontCatalog>,
    cache: ShapeCache,
}

/// Where a paragraph's box is, from frame to frame: the element whose box
/// it is (or, for an anonymous box, the block it is in) and the first text
/// node it holds, as `NodeId` bits.
pub(crate) type ShapeKey = (u64, u64);

/// Paragraphs as Parley shaped them, from frame to frame (M5.4, M5.5): a
/// paragraph whose content did not change is not shaped again, only broken
/// into lines again, at whatever width it now has. Fonts that arrive make
/// every entry stale; the page empties the cache then.
///
/// A page's cache puts text to sleep ([`ShapeCache::sleeping`]): a
/// paragraph sleeps once its final layout of the frame is made, unless the
/// band of the last list met it, and the next list wakes what its band
/// meets.
#[derive(Default)]
pub(crate) struct ShapeCache {
    entries: HashMap<ShapeKey, ShapedEntry>,
    /// How many paragraphs were shaped since the frame started.
    shaped: usize,
    /// Whether its text sleeps away from the band.
    sleeps: bool,
    /// The paragraphs awake for the band of the last list, and those made
    /// again in their place since.
    awake: Vec<Arc<InlineLayout>>,
    /// How many paragraphs the last list woke.
    woken: usize,
    /// How many paragraphs laid out this frame wait for the list awake.
    waiting: usize,
    /// What the band of the last list met, and what the last warming kept
    /// around it.
    met: Vec<Arc<InlineLayout>>,
    near: Vec<Arc<InlineLayout>>,
}

/// How many paragraphs laid out in a frame, none of them in the band of
/// the last list, stay awake for the next list to meet: on a page that
/// fits in the viewport, or a page just opened at the top, what is laid
/// out is painted next, and putting it to sleep would shape it twice.
/// Text sleeps beyond that, so the peak stays low (~1.4 KB each).
const WAITING: usize = 512;

struct ShapedEntry {
    /// The paragraph its box holds, not a copy.
    paragraph: Arc<Paragraph>,
    /// The width of each inline box, which Parley takes when it shapes.
    boxes: Vec<f32>,
    /// The sizes of the atomic inlines it was last laid out with.
    atoms: Vec<AtomBox>,
    /// As last laid out (M5.13): the layout the paragraph's box holds and
    /// draws, not a copy. The same lines again cost nothing; other lines
    /// break a copy of its lines again, which Parley allows, or shape it
    /// again if it sleeps.
    shaped: Arc<InlineLayout>,
    used: bool,
}

impl ShapeCache {
    /// A page's cache: its text sleeps away from the band.
    pub(crate) fn sleeping() -> Self {
        Self {
            sleeps: true,
            ..Self::default()
        }
    }

    /// A new frame: nothing shaped or used yet.
    pub(crate) fn start_frame(&mut self) {
        self.shaped = 0;
        self.waiting = 0;
        for entry in self.entries.values_mut() {
            entry.used = false;
        }
    }

    /// The list for a band is made: `met` are the paragraphs its band met,
    /// all awake now, `woken` of them woken for it. The others go to sleep,
    /// unless the last warming kept them.
    fn keep_awake(&mut self, met: Vec<Arc<InlineLayout>>, woken: usize) {
        self.met = met;
        self.woken = woken;
        self.sleep_the_rest();
    }

    /// Between frames (M5.13): `near` are the paragraphs within the limit
    /// around the band, each with its distance from the band. Those no
    /// farther than `warm` wake, at most `budget` of them, nearest first;
    /// the awake ones beyond the limit go to sleep. Returns how many woke.
    pub(crate) fn warm(
        &mut self,
        fonts: &HostFonts,
        near: Vec<(Arc<InlineLayout>, f32)>,
        warm: f32,
        budget: usize,
    ) -> usize {
        let mut asleep: Vec<&(Arc<InlineLayout>, f32)> = near
            .iter()
            .filter(|(layout, distance)| {
                *distance <= warm && layout.source.is_some() && layout.awake().is_none()
            })
            .collect();
        asleep.sort_by(|a, b| a.1.total_cmp(&b.1));
        let mut woken = 0;
        if !asleep.is_empty() && budget > 0 {
            let mut engine = TextEngine::with_fonts(fonts);
            for (layout, _) in asleep.into_iter().take(budget) {
                engine.wake(layout);
                woken += 1;
            }
        }
        self.near = near
            .into_iter()
            .map(|(layout, _)| layout)
            .filter(|layout| layout.source.is_some() && layout.awake().is_some())
            .collect();
        self.sleep_the_rest();
        woken
    }

    /// What the last list met and the last warming kept stays awake, and
    /// stays awake when laid out again; the others sleep.
    fn sleep_the_rest(&mut self) {
        let mut kept: std::collections::HashSet<*const InlineLayout> =
            std::collections::HashSet::new();
        let mut awake = Vec::new();
        for layout in self.met.iter().chain(&self.near) {
            if kept.insert(Arc::as_ptr(layout)) {
                layout.banded.store(true, Ordering::Relaxed);
                awake.push(layout.clone());
            }
        }
        for layout in self.awake.drain(..) {
            if !kept.contains(&Arc::as_ptr(&layout)) {
                layout.banded.store(false, Ordering::Relaxed);
                layout.sleep();
            }
        }
        self.awake = awake;
    }

    /// How many paragraphs the last list woke.
    pub(crate) fn woken(&self) -> usize {
        self.woken
    }

    /// How many paragraphs are awake, those that never sleep left out.
    #[cfg(test)]
    pub(crate) fn awake_count(&self) -> usize {
        self.entries
            .values()
            .filter(|entry| entry.shaped.source.is_some() && entry.shaped.awake().is_some())
            .count()
    }

    /// How many paragraphs it holds.
    #[cfg(test)]
    pub(crate) fn len(&self) -> usize {
        self.entries.len()
    }
}

/// What a list wakes as its band meets sleeping paragraphs (M5.13): an
/// engine with the frame's fonts, made at the first one.
pub(crate) struct Waker<'a> {
    fonts: &'a HostFonts,
    engine: Option<TextEngine>,
    met: Vec<Arc<InlineLayout>>,
    woken: usize,
}

impl<'a> Waker<'a> {
    pub(crate) fn new(fonts: &'a HostFonts) -> Self {
        Self {
            fonts,
            engine: None,
            met: Vec::new(),
            woken: 0,
        }
    }

    /// The band meets `layout`: it is awake after this.
    pub(crate) fn wake(&mut self, layout: &Arc<InlineLayout>) {
        if layout.source.is_none() {
            return;
        }
        if layout.awake().is_none() {
            let fonts = self.fonts;
            self.engine
                .get_or_insert_with(|| TextEngine::with_fonts(fonts))
                .wake(layout);
            self.woken += 1;
        }
        self.met.push(layout.clone());
    }

    /// The list is made: what it did not meet goes to sleep in `cache`.
    pub(crate) fn finish(self, cache: &mut ShapeCache) {
        cache.keep_awake(self.met, self.woken);
    }
}

impl ShapeCache {
    /// The frame is laid out: paragraphs it did not use are gone, and
    /// those only measured, never laid out for good, go to sleep.
    pub(crate) fn end_frame(&mut self) {
        let sleeps = self.sleeps;
        let awake: std::collections::HashSet<*const InlineLayout> =
            self.awake.iter().map(Arc::as_ptr).collect();
        self.entries.retain(|_, entry| {
            if sleeps && entry.used && !awake.contains(&Arc::as_ptr(&entry.shaped)) {
                entry.shaped.sleep();
            }
            entry.used
        });
    }

    /// How many paragraphs this frame shaped.
    pub(crate) fn shaped(&self) -> usize {
        self.shaped
    }
}

impl TextEngine {
    /// The embedded fonts only.
    #[cfg(test)]
    pub(crate) fn new() -> Self {
        Self::with_fonts(&HostFonts::default())
    }

    /// The embedded fonts, the host's faces that have arrived, and what its
    /// catalogue says the generic families and the fallback lists are.
    pub(crate) fn with_fonts(host: &HostFonts) -> Self {
        let mut fonts = FontContext {
            collection: Collection::new(CollectionOptions {
                shared: false,
                system_fonts: false,
            }),
            source_cache: SourceCache::default(),
        };
        for blob in EMBEDDED.iter() {
            fonts.collection.register_fonts(blob.clone(), None);
        }
        for blob in host.loaded() {
            fonts.collection.register_fonts(blob.clone(), None);
        }
        if let Some(catalogue) = host.catalogue() {
            let collection = &mut fonts.collection;
            let mut ids = |names: &[String]| -> Vec<FamilyId> {
                names
                    .iter()
                    .filter_map(|name| collection.family_id(name))
                    .collect()
            };
            let generics: Vec<_> = catalogue
                .generic
                .iter()
                .filter_map(|entry| {
                    Some((fonts::generic_named(&entry.generic)?, ids(&entry.families)))
                })
                .collect();
            let fallbacks: Vec<_> = catalogue
                .fallback
                .iter()
                .filter_map(|entry| {
                    let script = FontScript::from_str(&entry.script).ok()?;
                    let key = FallbackKey::new(script, fonts::language(&entry.language).as_ref());
                    Some((key, ids(&entry.families)))
                })
                .collect();
            for (generic, families) in generics {
                fonts
                    .collection
                    .set_generic_families(generic, families.into_iter());
            }
            for (key, families) in fallbacks {
                fonts.collection.set_fallbacks(key, families.into_iter());
            }
        }
        Self {
            fonts,
            layouts: LayoutContext::new(),
            catalogue: host.catalogue().cloned(),
            cache: ShapeCache::default(),
        }
    }

    /// The font family list Parley gets for `style`: the CSS list, then the
    /// embedded font.
    fn family_list(style: &TextStyle) -> FontFamily<'static> {
        let mut list: Vec<FontFamilyName<'static>> = style
            .families
            .iter()
            .map(|family| match family {
                Family::Named(name) => FontFamilyName::Named(Cow::Owned(name.clone())),
                Family::Generic(generic) => FontFamilyName::Generic(*generic),
            })
            .collect();
        list.push(FontFamilyName::Named(Cow::Borrowed(FAMILY)));
        FontFamily::List(Cow::Owned(list))
    }

    /// The language Parley is told for `style`: only one the catalogue has
    /// a fallback list for, so that every other text uses the lists for any
    /// language (fontique finds nothing for a language it keys but has no
    /// list for).
    fn locale(&self, style: &TextStyle) -> Option<Language> {
        let catalogue = self.catalogue.as_ref()?;
        style
            .language
            .filter(|language| fonts::has_language_fallback(catalogue, language))
    }

    /// Shape `paragraph` and break it into lines no wider than
    /// `max_advance` (no limit when `None`). `atoms` are the sizes of the
    /// paragraph's atomic inlines, in order.
    ///
    /// Inline boxes reach Parley with no height: Parley gives a line one
    /// line height and splits its leading around the tallest content, where
    /// CSS gives each inline box its own place around the baseline. Lines
    /// holding atoms or raised text are therefore sized here, from the
    /// strut, the text's own extent and each box's extent above and below
    /// the baseline (CSS 2 §10.8); the lines after them move down.
    ///
    /// Nothing is kept: for text whose box does not last (a select's
    /// labels, the picker's rows).
    pub(crate) fn shape(
        &mut self,
        paragraph: &Paragraph,
        max_advance: Option<f32>,
        atoms: &[AtomBox],
    ) -> Arc<InlineLayout> {
        self.cache.shaped += 1;
        let mut layout = self.build(paragraph, &inline_box_widths(paragraph, atoms));
        break_lines(&mut layout, paragraph, max_advance);
        Arc::new(Self::lines(layout, paragraph, max_advance, atoms))
    }

    /// [`Self::shape`] for the paragraph of the box at `key`, kept from
    /// frame to frame: a paragraph laid out alike before gets the layout it
    /// had back, and one whose text is the same is not shaped again unless
    /// it sleeps. The cache holds the box's paragraph and layout, not
    /// copies. A paragraph that `sleeps` (not a text field's) may sleep
    /// once the frame's layout of it is final ([`Self::settle`]).
    pub(crate) fn shape_kept(
        &mut self,
        paragraph: &Arc<Paragraph>,
        key: ShapeKey,
        max_advance: Option<f32>,
        atoms: &[AtomBox],
        sleeps: bool,
    ) -> Arc<InlineLayout> {
        let boxes = inline_box_widths(paragraph, atoms);
        let kept = self
            .cache
            .entries
            .get_mut(&key)
            .filter(|entry| entry.paragraph == *paragraph && entry.boxes == boxes);
        let hit = kept.is_some();
        // Whether the band of the last list met the layout this one
        // replaces: it stays awake for the band.
        let mut banded = false;
        let (mut layout, unbroken, built) = match kept {
            Some(entry) => {
                entry.used = true;
                // An equal paragraph built again: the box's, and the old
                // one goes.
                if !Arc::ptr_eq(&entry.paragraph, paragraph) {
                    entry.paragraph = paragraph.clone();
                }
                if entry.shaped.max_advance == max_advance && entry.atoms == atoms {
                    return entry.shaped.clone();
                }
                banded = entry.shaped.banded();
                match entry.shaped.awake() {
                    Some(lines) => match &lines.unbroken {
                        Some(unbroken) => ((**unbroken).clone(), Some(unbroken.clone()), false),
                        None => (lines.layout.clone(), None, false),
                    },
                    None => {
                        self.cache.shaped += 1;
                        let layout = self.build(paragraph, &boxes);
                        let unbroken = (paragraph.align == Alignment::Justify)
                            .then(|| Arc::new(layout.clone()));
                        (layout, unbroken, true)
                    }
                }
            }
            None => {
                self.cache.shaped += 1;
                let layout = self.build(paragraph, &boxes);
                let unbroken =
                    (paragraph.align == Alignment::Justify).then(|| Arc::new(layout.clone()));
                (layout, unbroken, true)
            }
        };
        break_lines(&mut layout, paragraph, max_advance);
        // Parley grows a new layout's clusters and glyphs as it shapes and
        // keeps the room it did not use; a clone holds what is there. On
        // the page of 10 000 cards Parley's share of the heap went from
        // 67.6 to 27.9 MB (B16, M5.13). A layout from the cache is a clone
        // already.
        let layout = if built { layout.clone() } else { layout };
        let mut shaped = Self::lines(layout, paragraph, max_advance, atoms);
        if let Some(lines) = shaped.lines.get_mut().ok().and_then(Option::as_mut)
            && let Some(lines) = Arc::get_mut(lines)
        {
            lines.unbroken = unbroken;
        }
        if sleeps && self.cache.sleeps {
            shaped.source = Some(paragraph.clone());
            shaped.sizes = atoms.iter().copied().collect();
            *shaped.banded.get_mut() = banded;
        }
        let shaped = Arc::new(shaped);
        if banded {
            self.cache.awake.push(shaped.clone());
        }
        match self.cache.entries.get_mut(&key) {
            Some(entry) if hit => {
                entry.atoms = atoms.to_vec();
                entry.shaped = shaped.clone();
            }
            _ => {
                self.cache.entries.insert(
                    key,
                    ShapedEntry {
                        paragraph: paragraph.clone(),
                        boxes,
                        atoms: atoms.to_vec(),
                        shaped: shaped.clone(),
                        used: true,
                    },
                );
            }
        }
        shaped
    }

    /// `layout` is the frame's final layout of its paragraph: it sleeps
    /// now, unless the band of the last list met the one it replaces or it
    /// is among the first [`WAITING`] of the frame. Not at the end of
    /// layout: the heap would hold every paragraph's lines at once, and a
    /// heap does not give such a peak back.
    pub(crate) fn settle(&mut self, layout: &Arc<InlineLayout>) {
        let cache = &mut self.cache;
        if !cache.sleeps || layout.source.is_none() || layout.banded() {
            return;
        }
        if cache.waiting < WAITING {
            cache.waiting += 1;
            cache.awake.push(layout.clone());
        } else {
            layout.sleep();
        }
    }

    /// Wake `layout`: shape its paragraph again and break it at the same
    /// width, as a fresh layout would.
    fn wake(&mut self, layout: &InlineLayout) {
        let Some(paragraph) = &layout.source else {
            return;
        };
        let sizes = &layout.sizes;
        let mut parley = self.build(paragraph, &inline_box_widths(paragraph, sizes));
        let unbroken = (paragraph.align == Alignment::Justify).then(|| Arc::new(parley.clone()));
        break_lines(&mut parley, paragraph, layout.max_advance);
        let fresh = Self::lines(parley.clone(), paragraph, layout.max_advance, sizes);
        if let Some(lines) = fresh
            .lines
            .into_inner()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .and_then(|lines| Arc::try_unwrap(lines).ok())
        {
            layout.wake_with(Lines { unbroken, ..lines });
        }
    }

    /// Whether the cache keeps `shaped` itself, not a copy.
    #[cfg(test)]
    pub(crate) fn keeps(&self, shaped: &Arc<InlineLayout>) -> bool {
        self.cache
            .entries
            .values()
            .any(|entry| Arc::ptr_eq(&entry.shaped, shaped))
    }

    /// Whether the cache keeps `paragraph` itself, not a copy.
    #[cfg(test)]
    pub(crate) fn keeps_paragraph(&self, paragraph: &Arc<Paragraph>) -> bool {
        self.cache
            .entries
            .values()
            .any(|entry| Arc::ptr_eq(&entry.paragraph, paragraph))
    }

    /// `layout`, already broken into lines at `max_advance`, aligned and
    /// with its line boxes sized for `paragraph`'s atomic inlines and raised
    /// text.
    fn lines(
        mut layout: Layout<TextBrush>,
        paragraph: &Paragraph,
        max_advance: Option<f32>,
        atoms: &[AtomBox],
    ) -> InlineLayout {
        layout.align(paragraph.align, AlignmentOptions::default());
        let mut shifts = vec![0.0; layout.len()];
        let mut height = layout.height();
        let mut placed = Vec::new();
        let has_atoms = paragraph.atoms().next().is_some();
        // Styled ranges too: Parley 0.11 gives a line the height of its last
        // run when that run is smaller than the rest, so a line ending in
        // small text came out short. The strut corrects it below. Text in a
        // language too: its fallback fonts can differ from the base's, as a
        // styled range's do. (Until M5.13 such text was always a styled
        // range, the base style having no language; WPT's
        // hyphens-shaping-001 sets a test with a range against a
        // reference without one.)
        let in_language = paragraph.base.language.is_some() && !paragraph.text.is_empty();
        if has_atoms || !paragraph.raised.is_empty() || !paragraph.spans.is_empty() || in_language {
            // Parley ids are positions in `items`; atoms are measured in order.
            let mut sizes = atoms.iter();
            let atom_of: Vec<Option<(usize, AtomBox, VerticalAlign, ParentBox)>> = paragraph
                .items
                .iter()
                .map(|item| match item.kind {
                    InlineItemKind::Atom(index, align, parent) => Some((
                        index,
                        sizes.next().copied().unwrap_or_default(),
                        align,
                        parent,
                    )),
                    InlineItemKind::Spacer { .. } | InlineItemKind::Anchor(_) => None,
                })
                .collect();
            let (strut_above, strut_below) = paragraph.strut();
            let mut y = 0.0_f32;
            for (index, line) in layout.lines().enumerate() {
                let metrics = line.metrics();
                let baseline = metrics.baseline;
                let mut above = baseline - metrics.block_min_coord;
                let mut below = metrics.block_max_coord - baseline;
                let mut special = false;
                let text = line.text_range();
                for raised in &paragraph.raised {
                    if raised.text.start < text.end && text.start < raised.text.end {
                        special = true;
                        above = above.max(raised.raise + raised.above);
                        below = below.max(raised.below - raised.raise);
                    }
                }
                // Atoms on this line: (index, x, size, raise or the line anchor).
                let mut on_line = Vec::new();
                for item in line.items() {
                    if let PositionedLayoutItem::InlineBox(inline_box) = item
                        && let Some(Some((atom, size, align, parent))) =
                            atom_of.get(inline_box.id as usize)
                    {
                        special = true;
                        let raise = align.raise(parent, size.above, size.below);
                        if let Some(raise) = raise {
                            above = above.max(size.above + raise);
                            below = below.max(size.below - raise);
                        }
                        on_line.push((*atom, inline_box.x, *size, raise, *align));
                    }
                }
                // Every line box starts with the strut (CSS 2 §10.8.1).
                if special || above < strut_above || below < strut_below {
                    special = true;
                    above = above.max(strut_above);
                    below = below.max(strut_below);
                }
                // Boxes aligned to the line box take part only in its height:
                // a taller one grows the line on the side away from its edge.
                for &(_, _, size, raise, align) in &on_line {
                    let total = size.above + size.below;
                    if raise.is_none() && total > above + below {
                        let grow = total - (above + below);
                        match align {
                            VerticalAlign::Line(LineAnchor::Bottom) => above += grow,
                            _ => below += grow,
                        }
                    }
                }
                let line_height = above + below;
                for (atom, x, size, raise, align) in on_line {
                    let total = size.above + size.below;
                    let top = match (raise, align) {
                        (Some(raise), _) => y + above - raise - size.above,
                        (None, VerticalAlign::Line(LineAnchor::Bottom)) => y + line_height - total,
                        (None, VerticalAlign::Line(LineAnchor::Center)) => {
                            y + (line_height - total) / 2.0
                        }
                        (None, _) => y,
                    };
                    placed.push((atom, x, top));
                }
                if !special {
                    above = baseline - metrics.block_min_coord;
                    below = metrics.block_max_coord - baseline;
                }
                // The line's top moves to `y`, its baseline `above` below that.
                shifts[index] = y + above - baseline;
                y += above + below;
            }
            height = y;
        }
        let mut anchors = ThinVec::new();
        for (index, line) in layout.lines().enumerate() {
            let metrics = line.metrics();
            let shift = shifts[index];
            for item in line.items() {
                if let PositionedLayoutItem::InlineBox(inline_box) = item
                    && let Some(InlineItemKind::Anchor(element)) = paragraph
                        .items
                        .get(inline_box.id as usize)
                        .map(|item| item.kind)
                {
                    anchors.push((
                        element,
                        inline_box.x,
                        metrics.block_min_coord + shift,
                        metrics.block_max_coord + shift,
                    ));
                }
            }
        }
        let baselines = layout.len().checked_sub(1).and_then(|last| {
            let baseline = |index: usize| {
                layout
                    .get(index)
                    .map(|line| line.metrics().baseline + shifts[index])
            };
            Some((baseline(0)?, baseline(last)?))
        });
        let (reach, moved) = reach(&layout, &shifts);
        InlineLayout {
            width: layout.width(),
            height,
            line_count: u32::try_from(layout.len()).unwrap_or(u32::MAX),
            baselines,
            max_advance,
            reach,
            moved,
            decorations: decorations(&layout, &shifts, paragraph),
            atoms: placed.into_iter().collect(),
            anchors,
            source: None,
            sizes: ThinVec::new(),
            banded: AtomicBool::new(false),
            lines: Mutex::new(Some(Arc::new(Lines {
                layout,
                shifts,
                unbroken: None,
            }))),
        }
    }

    /// How many paragraphs this engine shaped this frame.
    pub(crate) fn shaped(&self) -> usize {
        self.cache.shaped()
    }

    /// The cache this engine shapes with, given back for the next frame.
    pub(crate) fn into_cache(self) -> ShapeCache {
        self.cache
    }

    /// This engine, shaping with `cache`.
    pub(crate) fn with_cache(mut self, cache: ShapeCache) -> Self {
        self.cache = cache;
        self
    }

    /// Shape `paragraph` with its inline boxes `boxes` wide: Parley's
    /// layout before line breaking.
    fn build(&mut self, paragraph: &Paragraph, boxes: &[f32]) -> Layout<TextBrush> {
        let base_locale = self.locale(&paragraph.base);
        let locales: Vec<Option<Language>> = paragraph
            .spans
            .iter()
            .map(|(_, style)| self.locale(style))
            .collect();
        let mut builder = self
            .layouts
            .ranged_builder(&mut self.fonts, &paragraph.text, 1.0, true);
        let base = &paragraph.base;
        builder.push_default(StyleProperty::FontFamily(Self::family_list(base)));
        if base.italic {
            builder.push_default(StyleProperty::FontStyle(ParleyFontStyle::Italic));
        }
        builder.push_default(StyleProperty::Locale(base_locale));
        builder.push_default(StyleProperty::FontSize(base.font_size));
        builder.push_default(StyleProperty::LineHeight(base.line_height));
        builder.push_default(StyleProperty::FontWeight(FontWeight::new(base.weight)));
        builder.push_default(StyleProperty::Brush(base.brush));
        builder.push_default(StyleProperty::TextWrapMode(wrap_mode(base)));
        for ((range, style), locale) in paragraph.spans.iter().zip(locales) {
            builder.push(
                StyleProperty::FontFamily(Self::family_list(style)),
                range.clone(),
            );
            let font_style = if style.italic {
                ParleyFontStyle::Italic
            } else {
                ParleyFontStyle::Normal
            };
            builder.push(StyleProperty::FontStyle(font_style), range.clone());
            builder.push(StyleProperty::Locale(locale), range.clone());
            builder.push(StyleProperty::FontSize(style.font_size), range.clone());
            builder.push(StyleProperty::LineHeight(style.line_height), range.clone());
            builder.push(
                StyleProperty::FontWeight(FontWeight::new(style.weight)),
                range.clone(),
            );
            builder.push(StyleProperty::Brush(style.brush), range.clone());
            builder.push(StyleProperty::TextWrapMode(wrap_mode(style)), range.clone());
        }
        for (id, (item, width)) in paragraph.items.iter().zip(boxes).enumerate() {
            builder.push_inline_box(parley::InlineBox {
                id: id as u64,
                kind: parley::InlineBoxKind::InFlow,
                index: item.index,
                width: *width,
                height: 0.0,
            });
        }
        builder.build(&paragraph.text)
    }

    /// The size of an atom-free paragraph, as Taffy's measure function
    /// would report it.
    #[cfg(test)]
    pub(crate) fn measure(
        &mut self,
        paragraph: &Paragraph,
        known: Size<Option<f32>>,
        available: Size<AvailableSpace>,
    ) -> Size<f32> {
        let max_advance = known.width.or(match available.width {
            AvailableSpace::Definite(width) => Some(width),
            // Break at every opportunity: the result is as wide as the
            // longest unbreakable run.
            AvailableSpace::MinContent => Some(0.0),
            AvailableSpace::MaxContent => None,
        });
        let layout = self.shape(paragraph, max_advance, &[]);
        Size {
            width: known.width.unwrap_or_else(|| layout.width()),
            height: known.height.unwrap_or(layout.height),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn paragraph(text: &str, weight: f32) -> Paragraph {
        Paragraph {
            text: collapse_whitespace(text),
            base: TextStyle {
                font_size: 16.0,
                line_height: LineHeight::MetricsRelative(1.0),
                weight,
                italic: false,
                families: Arc::new([]),
                language: None,
                brush: TextBrush::default(),
                wrap: true,
            },
            spans: ThinVec::new(),
            align: Alignment::Start,
            items: ThinVec::new(),
            decorations: ThinVec::new(),
            raised: ThinVec::new(),
            pending_break: false,
            preserved: ThinVec::new(),
            last_nowrap: false,
            space_wraps: true,
            relative: ThinVec::new(),
            moved_atoms: ThinVec::new(),
            sources: ThinVec::new(),
            marker: None,
        }
    }

    #[test]
    fn whitespace_collapses_and_trims() {
        assert_eq!(
            collapse_whitespace("\n  Merhaba \t\n dünya  "),
            "Merhaba dünya"
        );
    }

    #[test]
    fn turkish_letters_all_have_glyphs() {
        let mut engine = TextEngine::new();
        let shaped = engine.shape(&paragraph("İstanbul Işık ğüşöç ĞÜŞÖÇ", 400.0), None, &[]);
        let lines = shaped.awake().expect("awake");
        let layout = &lines.layout;
        let mut glyphs = 0;
        for line in layout.lines() {
            for item in line.items() {
                if let PositionedLayoutItem::GlyphRun(run) = item {
                    for glyph in run.positioned_glyphs() {
                        assert_ne!(glyph.id, 0, "missing glyph (.notdef) in the embedded font");
                        glyphs += 1;
                    }
                }
            }
        }
        assert!(glyphs > 0);
    }

    #[test]
    fn narrow_width_breaks_into_more_lines() {
        let mut engine = TextEngine::new();
        let text = paragraph(
            "Erk sayfayı önce çizer, sonra izole eder, en son betik çalıştırır.",
            400.0,
        );
        let one_line = engine.shape(&text, None, &[]);
        let wrapped = engine.shape(&text, Some(120.0), &[]);
        let (one_line, wrapped) = (one_line.awake().unwrap(), wrapped.awake().unwrap());
        let (one_line, wrapped) = (&one_line.layout, &wrapped.layout);

        assert_eq!(one_line.len(), 1);
        assert!(
            wrapped.len() > 2,
            "expected several lines, got {}",
            wrapped.len()
        );
        assert!(wrapped.width() <= 120.0);
        let line = one_line.height();
        assert!((wrapped.height() - line * wrapped.len() as f32).abs() < 0.5);
    }

    /// What layout, scrolling and the list's band read of a paragraph.
    fn measures(layout: &InlineLayout) -> (f32, f32, usize, Option<f32>, Option<f32>, (f32, f32)) {
        let last = layout.line_count().saturating_sub(1);
        (
            layout.width(),
            layout.height,
            layout.line_count(),
            layout.baseline(0),
            layout.baseline(last),
            layout.reach().0,
        )
    }

    #[test]
    fn a_sleeping_paragraph_keeps_its_measures_and_wakes_to_the_same_lines() {
        let fonts = HostFonts::default();
        for align in [Alignment::Start, Alignment::Center, Alignment::Justify] {
            let mut text = paragraph(
                "Erk sayfayı önce çizer, sonra izole eder, en son betik çalıştırır.",
                400.0,
            );
            text.align = align;
            let shared = Arc::new(text.clone());
            let mut engine = TextEngine::new().with_cache(ShapeCache::sleeping());
            let kept = engine.shape_kept(&shared, (1, 1), Some(120.0), &[], true);
            assert!(kept.line_count() > 2, "{align:?}");
            // The summary is the lines'.
            let lines = kept.awake().expect("awake");
            let last = lines.layout.len() - 1;
            assert_eq!(kept.line_count(), lines.layout.len());
            assert_eq!(kept.width(), lines.layout.width());
            assert_eq!(kept.baseline(0), lines.baseline(0));
            assert_eq!(kept.baseline(last), lines.baseline(last));
            assert_ne!(lines.baseline(0), lines.baseline(last));
            drop(lines);
            let (awake, drawn) = (measures(&kept), glyphs(&kept));
            kept.sleep();
            assert!(kept.awake().is_none(), "{align:?}");
            assert_eq!(measures(&kept), awake, "{align:?}");
            let mut waker = Waker::new(&fonts);
            waker.wake(&kept);
            assert_eq!(glyphs(&kept), drawn, "{align:?}");
            // Broken again at another width from the lines it woke with:
            // a justified paragraph from its unbroken layout, as a fresh
            // layout breaks it.
            let again = engine.shape_kept(&shared, (1, 1), Some(200.0), &[], true);
            let fresh = TextEngine::new().shape(&text, Some(200.0), &[]);
            assert_eq!(glyphs(&again), glyphs(&fresh), "{align:?}");
            assert_eq!(measures(&again), measures(&fresh), "{align:?}");
        }
        // A text field's paragraph never sleeps: its caret reads its lines.
        let mut engine = TextEngine::new().with_cache(ShapeCache::sleeping());
        let field = Arc::new(paragraph("alan", 400.0));
        let field = engine.shape_kept(&field, (2, 2), Some(120.0), &[], false);
        field.sleep();
        assert!(field.awake().is_some());
    }

    #[test]
    fn text_laid_out_beyond_what_waits_for_the_list_sleeps_at_once() {
        let mut engine = TextEngine::new().with_cache(ShapeCache::sleeping());
        engine.cache.start_frame();
        for i in 0..WAITING as u64 + 100 {
            let text = Arc::new(paragraph(&format!("satır {i}"), 400.0));
            let layout = engine.shape_kept(&text, (i, i), Some(120.0), &[], true);
            engine.settle(&layout);
            // Beyond those that wait, asleep at once, not at the end of
            // the frame: the heap never holds them all.
            assert_eq!(layout.awake().is_some(), i < WAITING as u64, "{i}");
        }
        // Measured, never laid out for good: asleep once the frame is.
        let measured = Arc::new(paragraph("ölçülen", 400.0));
        engine.shape_kept(&measured, (u64::MAX, 0), None, &[], true);
        engine.cache.end_frame();
        assert_eq!(engine.cache.len(), WAITING + 101);
        assert_eq!(engine.cache.awake_count(), WAITING);
        // A list whose band meets none of them: they all sleep.
        Waker::new(&HostFonts::default()).finish(&mut engine.cache);
        assert_eq!(engine.cache.awake_count(), 0);
    }

    /// Where each glyph of `shaped` is drawn: its line, x, y with the line's
    /// shift, and the glyph.
    fn glyphs(shaped: &InlineLayout) -> Vec<(usize, f32, f32, u32)> {
        let mut glyphs = Vec::new();
        let shaped = shaped.awake().expect("awake");
        for (index, line) in shaped.layout.lines().enumerate() {
            for item in line.items() {
                if let PositionedLayoutItem::GlyphRun(run) = item {
                    for glyph in run.positioned_glyphs() {
                        glyphs.push((index, glyph.x, glyph.y + shaped.shifts[index], glyph.id));
                    }
                }
            }
        }
        glyphs
    }

    #[test]
    fn a_paragraph_laid_out_alike_again_is_the_layout_it_had() {
        let mut engine = TextEngine::new();
        let text = Arc::new(paragraph(
            "Erk sayfayı önce çizer, sonra izole eder.",
            400.0,
        ));
        let first = engine.shape_kept(&text, (1, 1), Some(120.0), &[], true);
        let again = engine.shape_kept(&text, (1, 1), Some(120.0), &[], true);
        // The box and the cache hold one layout, not a copy each.
        assert!(Arc::ptr_eq(&first, &again));
        assert!(engine.keeps(&first));
    }

    #[test]
    fn the_cache_holds_the_paragraph_its_box_holds() {
        let mut engine = TextEngine::new();
        let text = paragraph("Erk sayfayı önce çizer, sonra izole eder.", 400.0);
        let (first, built_again) = (Arc::new(text.clone()), Arc::new(text));
        engine.shape_kept(&first, (1, 1), Some(120.0), &[], true);
        assert!(engine.keeps_paragraph(&first), "not a copy");
        // The box built again holds an equal paragraph: the cache takes it
        // and lets the old one go, whether the lines are the same or not.
        engine.shape_kept(&built_again, (1, 1), Some(120.0), &[], true);
        assert!(engine.keeps_paragraph(&built_again));
        assert_eq!(Arc::strong_count(&first), 1);
        let third = Arc::new((*built_again).clone());
        engine.shape_kept(&third, (1, 1), Some(200.0), &[], true);
        assert!(engine.keeps_paragraph(&third));
        assert_eq!(engine.shaped(), 1, "shaped once");
    }

    /// The table holds a slot per paragraph and a quarter more or so: what
    /// a slot holds inline is paid 20 000 times over on the card page
    /// (M5.13: 632 bytes, 20 MB).
    #[test]
    fn a_shape_cache_entry_is_small() {
        assert!(
            std::mem::size_of::<ShapedEntry>() <= 96,
            "{}",
            std::mem::size_of::<ShapedEntry>()
        );
    }

    #[test]
    fn a_kept_paragraph_broken_at_another_width_is_broken_as_if_new() {
        let mut text = paragraph(
            "Erk sayfayı önce çizer, sonra izole eder, en son betik çalıştırır.",
            400.0,
        );
        // Justified lines widen their spaces, which breaking them again
        // undoes, not exactly: the oracle sees a hundred-thousandth of a
        // pixel.
        for align in [
            Alignment::Start,
            Alignment::Center,
            Alignment::End,
            Alignment::Justify,
        ] {
            text.align = align;
            let shared = Arc::new(text.clone());
            let mut engine = TextEngine::new();
            for width in [Some(120.0), Some(200.0), None, Some(90.0), Some(200.0)] {
                let kept = engine.shape_kept(&shared, (1, 1), width, &[], true);
                let fresh = TextEngine::new().shape(&text, width, &[]);
                assert!(kept.line_count() > 1 || width.is_none(), "{width:?}");
                assert_eq!(glyphs(&kept), glyphs(&fresh), "{align:?} {width:?}");
                assert_eq!(
                    (kept.width(), kept.height),
                    (fresh.width(), fresh.height),
                    "{align:?} {width:?}"
                );
            }
            assert_eq!(engine.shaped(), 1, "{align:?}: the text is shaped once");
        }
    }

    #[test]
    fn bold_uses_the_bold_face() {
        let mut engine = TextEngine::new();
        let regular = engine.shape(&paragraph("Merhaba dünya", 400.0), None, &[]);
        let bold = engine.shape(&paragraph("Merhaba dünya", 700.0), None, &[]);
        // Noto Sans Bold's advances are wider than Regular's; a synthesized
        // bold of the Regular face would keep Regular's advances.
        assert!(bold.width() > regular.width() + 1.0);
    }

    #[test]
    fn min_content_is_the_longest_word() {
        let mut engine = TextEngine::new();
        let text = paragraph("a bb uzunkelime", 400.0);
        let min = engine.measure(
            &text,
            Size::NONE,
            Size {
                width: AvailableSpace::MinContent,
                height: AvailableSpace::MaxContent,
            },
        );
        let word = engine
            .shape(&paragraph("uzunkelime", 400.0), None, &[])
            .width();
        assert!((min.width - word).abs() < 0.5);
    }
}
