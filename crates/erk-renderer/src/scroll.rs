//! Clipping and scrolling (M2.3).
//!
//! A box whose `overflow` is not `visible` clips what it contains to its
//! padding box and, unless it is `clip`, is a scroll container: its content
//! moves by its scroll offset. The viewport is one too, for the document.
//! Each such box opens a *scope*; every box is painted in the innermost
//! scope that contains it. That is its nearest clipping ancestor, except
//! that an absolutely positioned box escapes the clipping ancestors its
//! containing block lies outside of, and a fixed box escapes them all, the
//! viewport included (CSS Overflow 3 §2.1, CSS Position 3 §3).
//!
//! The root element's `overflow`, or the body's when the root's is
//! `visible`, is the viewport's (CSS Overflow 3 §3.3): that element does not
//! clip, and `hidden` there keeps the user from scrolling the document.
//!
//! Positions here are the layout's, made absolute and then scrolled by
//! every scroll container but the document: what moves with the document
//! is placed in the document's coordinates, and the finished display list
//! is moved by the document's offset (`display::Content::scrolled`), so
//! that scrolling the document changes nothing else (p2-incremental
//! §3.7.1). How
//! far a scope can scroll comes from what it contains, measured from its
//! padding box: border boxes, and lines of text, which may reach past the
//! box they are in.

use std::collections::HashMap;
use std::num::NonZeroU32;

use erk_dom::{Document, NodeId};
use erk_style::Styles;
use erk_style::style::computed_values::position::T as Position;
use erk_style::style::values::computed::Overflow;

use crate::display::Frame;
use crate::layout::Layouts;

/// Scroll offsets the user has made, by the node that scrolls; the
/// document's is under the document node.
pub(crate) type Offsets = HashMap<NodeId, (f32, f32)>;

#[derive(PartialEq)]
pub(crate) struct Scope {
    /// The element that clips and scrolls, or the document node for the
    /// viewport.
    pub(crate) node: NodeId,
    pub(crate) parent: Option<usize>,
    /// The padding box everything in the scope is clipped to, where it is
    /// painted; `None` for the viewport, which the frame itself clips.
    pub(crate) clip: Option<Frame>,
    /// The clip's corner radii: the padding box's, inside a rounded border.
    pub(crate) radii: crate::display::Radii,
    /// The scroll offset, within `0..=max`.
    pub(crate) offset: (f32, f32),
    /// The furthest the content can scroll on each axis.
    pub(crate) max: (f32, f32),
    /// Whether the user scrolls it: `overflow: auto` or `scroll`, and the
    /// viewport. `hidden` clips and scrolls only from a script (none yet).
    pub(crate) user: bool,
    /// How far the scope's content moves: its offset and its ancestors'.
    shift: (f32, f32),
    /// The padding box, unscrolled.
    area: Frame,
    /// How far right and down the content reaches from the padding box's
    /// corner, unscrolled.
    reach: (f32, f32),
}

/// Where a box is: one for every arena slot, text nodes too, so it is
/// kept to 16 bytes, and to 16 in an `Option` as well.
#[derive(Clone, Copy, PartialEq)]
struct Placed {
    /// The border box's corner, unscrolled.
    x: f32,
    y: f32,
    /// The scope the box is painted in; none for a fixed box.
    scope: ScopeIn,
    /// The scope its content is painted in: its own, if it opens one.
    inner: ScopeIn,
}

/// A scope's index, or none, in four bytes that never hold zero, which
/// leaves `Option<Placed>` a value to mean "no box": the index plus two,
/// and one for none.
#[derive(Clone, Copy, PartialEq)]
struct ScopeIn(NonZeroU32);

impl ScopeIn {
    fn new(scope: Option<usize>) -> Self {
        let value = scope.map_or(1, |index| {
            u32::try_from(index)
                .ok()
                .and_then(|index| index.checked_add(2))
                .expect("fewer scopes than boxes, and fewer boxes than a u32 counts")
        });
        Self(NonZeroU32::new(value).expect("one or more"))
    }

    fn get(self) -> Option<usize> {
        (self.0.get() - 1)
            .checked_sub(1)
            .map(|index| index as usize)
    }
}

#[derive(PartialEq)]
pub(crate) struct Scrolling {
    boxes: Vec<Option<Placed>>,
    pub(crate) scopes: Vec<Scope>,
}

/// The viewport's scope: the first.
pub(crate) const VIEWPORT: usize = 0;

impl Scrolling {
    /// Where every box of `doc` is with the scroll offsets `offsets`, in a
    /// viewport of `viewport` CSS pixels. Offsets beyond what a scope can
    /// scroll are clamped.
    pub(crate) fn new(
        doc: &Document,
        styles: &Styles,
        layouts: &Layouts,
        viewport: (f32, f32),
        offsets: &Offsets,
    ) -> Self {
        let area = Frame {
            x: 0.0,
            y: 0.0,
            width: viewport.0,
            height: viewport.1,
        };
        let (propagated, overflow) = viewport_overflow(doc, styles);
        let mut scrolling = Self {
            boxes: Vec::new(),
            scopes: vec![Scope {
                node: doc.root(),
                parent: None,
                clip: None,
                radii: [(0.0, 0.0); 4],
                offset: (0.0, 0.0),
                max: (0.0, 0.0),
                user: !overflow
                    .iter()
                    .any(|o| matches!(o, Overflow::Hidden | Overflow::Clip)),
                shift: (0.0, 0.0),
                area,
                reach: (0.0, 0.0),
            }],
        };
        scrolling.boxes.resize(doc.capacity_hint(), None);
        let mut walk = Walk {
            doc,
            styles,
            layouts,
            propagated,
            scrolling: &mut scrolling,
        };
        let mut active = vec![VIEWPORT];
        for child in doc.children(doc.root()) {
            walk.visit(child, (0.0, 0.0), doc.root(), &mut active);
        }
        scrolling.settle(offsets);
        scrolling
    }

    /// These boxes, kept from the last frame, after a layout that left
    /// every box as it was but measured the text of the boxes at arena
    /// slots `changed` otherwise ([`Layouts::text_changed_since`]), with
    /// the scroll offsets `offsets`. Each such box must clip its text in a
    /// scroll container of its own and hold no box, as a text field does:
    /// what its container reaches is its text alone, and only it is
    /// measured again. Returns the boxes and the ids of those boxes, or
    /// `None` where that does not hold or another container scrolled:
    /// what it holds moved, and a walk places it. Walking every box took
    /// B20's keystroke 1.5 ms for the one field it changed (M5.14).
    pub(crate) fn with_text_changed(
        mut self,
        doc: &Document,
        layouts: &Layouts,
        changed: &[usize],
        offsets: &Offsets,
    ) -> Option<(Self, Vec<NodeId>)> {
        let mut ids = Vec::with_capacity(changed.len());
        for &slot in changed {
            let placed = (*self.boxes.get(slot)?)?;
            // The scope its content is in must be its own: one another box
            // opened holds this box as well.
            let inner = placed.inner.get()?;
            let id = self.scopes[inner].node;
            if holds_a_box(doc, layouts, id) {
                return None;
            }
            debug_assert_eq!(id.index() as usize, slot, "a scope of its own");
            let layout = layouts.get(id)?;
            let scope = &mut self.scopes[inner];
            scope.reach = (0.0, 0.0);
            text_reach(
                doc,
                layouts,
                id,
                (placed.x, placed.y),
                layout,
                |right, bottom| {
                    scope.reach.0 = scope.reach.0.max(right - scope.area.x);
                    scope.reach.1 = scope.reach.1.max(bottom - scope.area.y);
                },
            );
            ids.push(id);
        }
        let before: Vec<(f32, f32)> = self.scopes.iter().map(|scope| scope.offset).collect();
        self.settle(offsets);
        // The document's offset moves the finished list, not the boxes.
        let moved = self
            .scopes
            .iter()
            .zip(&before)
            .skip(VIEWPORT + 1)
            .any(|(scope, before)| scope.offset != *before && !ids.contains(&scope.node));
        (!moved).then_some((self, ids))
    }

    /// Each scope's furthest scroll from what it reaches, its offset from
    /// `offsets` as far as it goes, how far its content moves, and its
    /// clip where its ancestors' scroll puts it. Parents come before their
    /// children.
    fn settle(&mut self, offsets: &Offsets) {
        for index in 0..self.scopes.len() {
            let parent_shift = self.scopes[index]
                .parent
                .map_or((0.0, 0.0), |parent| self.scopes[parent].shift);
            let scope = &mut self.scopes[index];
            scope.max = (
                (scope.reach.0 - scope.area.width).max(0.0),
                (scope.reach.1 - scope.area.height).max(0.0),
            );
            let wanted = offsets.get(&scope.node).copied().unwrap_or_default();
            scope.offset = (
                wanted.0.clamp(0.0, scope.max.0),
                wanted.1.clamp(0.0, scope.max.1),
            );
            // The document's own offset moves the finished list instead.
            scope.shift = if index == VIEWPORT {
                (0.0, 0.0)
            } else {
                (
                    parent_shift.0 + scope.offset.0,
                    parent_shift.1 + scope.offset.1,
                )
            };
            let area = scope.area;
            if let Some(clip) = &mut scope.clip {
                *clip = Frame {
                    x: area.x - parent_shift.0,
                    y: area.y - parent_shift.1,
                    ..area
                };
            }
        }
    }

    /// How far the document is scrolled: not in the positions here.
    pub(crate) fn document_offset(&self) -> (f32, f32) {
        self.scopes[VIEWPORT].offset
    }

    /// The document scrolled to `offset`, as far as it can go; nothing
    /// else here changes.
    pub(crate) fn scroll_document(&mut self, offset: (f32, f32)) {
        let scope = &mut self.scopes[VIEWPORT];
        scope.offset = (
            offset.0.clamp(0.0, scope.max.0),
            offset.1.clamp(0.0, scope.max.1),
        );
    }

    /// Whether what is painted in `scope` moves with the document: the
    /// viewport's scope and those inside it do, a fixed box's do not.
    pub(crate) fn moves(&self, scope: Option<usize>) -> bool {
        let mut current = scope;
        while let Some(index) = current {
            if index == VIEWPORT {
                return true;
            }
            current = self.scopes[index].parent;
        }
        false
    }

    /// The position of `id`'s border box, scrolled by every scroll
    /// container but the document.
    pub(crate) fn position(&self, id: NodeId) -> Option<(f32, f32)> {
        let placed = self.placed(id)?;
        let shift = self.shift(placed.scope.get());
        Some((placed.x - shift.0, placed.y - shift.1))
    }

    /// Where `id`'s content is measured from: its border box's corner,
    /// moved by its own scroll offset when it scrolls.
    pub(crate) fn content_origin(&self, id: NodeId) -> Option<(f32, f32)> {
        let placed = self.placed(id)?;
        let shift = self.shift(placed.inner.get());
        Some((placed.x - shift.0, placed.y - shift.1))
    }

    /// The scope `id`'s box is painted in.
    pub(crate) fn scope(&self, id: NodeId) -> Option<usize> {
        self.placed(id)?.scope.get()
    }

    /// The scope `id`'s content is painted in.
    pub(crate) fn inner_scope(&self, id: NodeId) -> Option<usize> {
        self.placed(id)?.inner.get()
    }

    /// The viewport, in CSS pixels.
    pub(crate) fn viewport(&self) -> Frame {
        self.scopes[VIEWPORT].area
    }

    fn placed(&self, id: NodeId) -> Option<Placed> {
        *self.boxes.get(id.index() as usize)?
    }

    fn shift(&self, scope: Option<usize>) -> (f32, f32) {
        scope.map_or((0.0, 0.0), |scope| self.scopes[scope].shift)
    }
}

struct Walk<'a> {
    doc: &'a Document,
    styles: &'a Styles,
    layouts: &'a Layouts,
    /// The element whose `overflow` is the viewport's.
    propagated: Option<NodeId>,
    scrolling: &'a mut Scrolling,
}

impl Walk<'_> {
    /// Place `id` and what it contains. `origin` is the unscrolled corner of
    /// the nearest box above, `containing` the containing block an
    /// absolutely positioned box in it would have, and `active` the scopes
    /// open around it, outermost first.
    fn visit(
        &mut self,
        id: NodeId,
        origin: (f32, f32),
        containing: NodeId,
        active: &mut Vec<usize>,
    ) {
        let style = self.styles.computed(id);
        let position = style.as_ref().map(|style| style.clone_position());
        // A positioned or transformed box is the containing block of the
        // absolutely positioned boxes in it.
        let is_container = position.is_some_and(|p| p != Position::Static)
            || style
                .as_ref()
                .is_some_and(|style| crate::transform::transforms(style));
        let containing_inside = if is_container { id } else { containing };
        let Some(layout) = self.layouts.get(id) else {
            // No box of its own (an inline element): what it holds is placed
            // relative to the box above.
            for child in self.doc.children(id) {
                self.visit(child, origin, containing_inside, active);
            }
            return;
        };
        let (x, y) = (origin.0 + layout.location.x, origin.1 + layout.location.y);

        // The scopes that contain this box, and with it what it holds.
        // An out-of-flow box keeps the scopes its containing block is in: a
        // fixed one's is its nearest transformed ancestor, or the viewport,
        // outside them all.
        let inside = |container: NodeId| {
            active
                .iter()
                .rposition(|scope| {
                    contains(self.doc, self.scrolling.scopes[*scope].node, container)
                })
                .map_or(0, |at| at + 1)
        };
        let keep = match position {
            Some(Position::Fixed) => {
                let container = crate::layout::fixed_container(self.doc, self.styles, id);
                if container == self.doc.root() {
                    0
                } else {
                    inside(container)
                }
            }
            Some(Position::Absolute) => inside(containing),
            _ => active.len(),
        };
        let escaped = active.split_off(keep);
        let scope = active.last().copied();
        self.reach(scope, x + layout.size.width, y + layout.size.height);

        let clips = Some(id) != self.propagated
            && style.as_ref().is_some_and(|style| {
                style.clone_overflow_x() != Overflow::Visible
                    || style.clone_overflow_y() != Overflow::Visible
            });
        let mut inner = scope;
        if let Some(style) = style.as_ref().filter(|_| clips) {
            let user = [style.clone_overflow_x(), style.clone_overflow_y()]
                .iter()
                .any(|overflow| matches!(overflow, Overflow::Auto | Overflow::Scroll));
            // A one-line text field keeps its text inside its content box,
            // as browsers draw it: the padding stays clear.
            let line_field = line_field(self.doc, id);
            let inset = |side: f32, padding: f32| side + if line_field { padding } else { 0.0 };
            let (left, right) = (
                inset(layout.border.left, layout.padding.left),
                inset(layout.border.right, layout.padding.right),
            );
            let (top, bottom) = (
                inset(layout.border.top, layout.padding.top),
                inset(layout.border.bottom, layout.padding.bottom),
            );
            let area = Frame {
                x: x + left,
                y: y + top,
                width: (layout.size.width - left - right).max(0.0),
                height: (layout.size.height - top - bottom).max(0.0),
            };
            let border_box = Frame {
                x,
                y,
                width: layout.size.width,
                height: layout.size.height,
            };
            let widths = [
                layout.border.top,
                layout.border.right,
                layout.border.bottom,
                layout.border.left,
            ];
            self.scrolling.scopes.push(Scope {
                node: id,
                parent: scope,
                clip: Some(area),
                radii: crate::display::padding_radii(style, border_box, widths),
                offset: (0.0, 0.0),
                max: (0.0, 0.0),
                user,
                shift: (0.0, 0.0),
                area,
                reach: (0.0, 0.0),
            });
            inner = Some(self.scrolling.scopes.len() - 1);
            active.extend(inner);
        }
        self.scrolling.boxes[id.index() as usize] = Some(Placed {
            x,
            y,
            scope: ScopeIn::new(scope),
            inner: ScopeIn::new(inner),
        });

        let (doc, layouts) = (self.doc, self.layouts);
        text_reach(doc, layouts, id, (x, y), layout, |right, bottom| {
            self.reach(inner, right, bottom);
        });
        for child in self.doc.children(id) {
            self.visit(child, (x, y), containing_inside, active);
        }
        if inner != scope {
            active.pop();
        }
        active.extend(escaped);
    }
}

/// The element whose `overflow` goes to the viewport, and that overflow:
/// the root element's unless it is `visible`, then the body's.
fn viewport_overflow(doc: &Document, styles: &Styles) -> (Option<NodeId>, [Overflow; 2]) {
    let element = |parent: NodeId, name: erk_dom::LocalName| {
        doc.children(parent).find(|child| {
            doc.node(*child)
                .and_then(|node| node.as_element())
                .is_some_and(|element| element.name.local == name)
        })
    };
    let overflow = |id: NodeId| {
        styles.computed(id).map_or([Overflow::Visible; 2], |style| {
            [style.clone_overflow_x(), style.clone_overflow_y()]
        })
    };
    let visible = [Overflow::Visible; 2];
    let Some(html) = element(doc.root(), erk_dom::local_name!("html")) else {
        return (None, visible);
    };
    if overflow(html) != visible {
        return (Some(html), overflow(html));
    }
    match element(html, erk_dom::local_name!("body")) {
        Some(body) if overflow(body) != visible => (Some(body), overflow(body)),
        _ => (None, visible),
    }
}

impl Walk<'_> {
    /// `scope`'s content reaches at least `right`, `bottom`.
    fn reach(&mut self, scope: Option<usize>, right: f32, bottom: f32) {
        if let Some(scope) = scope {
            let scope = &mut self.scrolling.scopes[scope];
            scope.reach.0 = scope.reach.0.max(right - scope.area.x);
            scope.reach.1 = scope.reach.1.max(bottom - scope.area.y);
        }
    }
}

/// How far right and down the text of `id`'s box at `(x, y)`, unscrolled,
/// reaches, its own or in anonymous boxes: its content, as far as the
/// lines go. `reach` takes each corner.
fn text_reach(
    doc: &Document,
    layouts: &Layouts,
    id: NodeId,
    (x, y): (f32, f32),
    layout: &taffy::Layout,
    mut reach: impl FnMut(f32, f32),
) {
    if let Some(shaped) = layouts.text(id) {
        let left = x + layout.border.left + layout.padding.left;
        let top = y + layout.border.top + layout.padding.top;
        let text = &shaped.layout;
        // A one-line field's caret at its end is a pixel past its text: it
        // scrolls that far, as browsers let it.
        let caret = if line_field(doc, id) { 1.0 } else { 0.0 };
        reach(left + text.width() + caret, top + text.height);
    }
    for anonymous in layouts.anonymous(id) {
        let (left, top) = (
            x + anonymous.layout.location.x,
            y + anonymous.layout.location.y,
        );
        let text = &anonymous.text.layout;
        reach(
            left + anonymous.layout.size.width.max(text.width()),
            top + anonymous.layout.size.height.max(text.height),
        );
    }
}

/// Whether a node inside `id` has a box.
pub(crate) fn holds_a_box(doc: &Document, layouts: &Layouts, id: NodeId) -> bool {
    let mut stack: Vec<NodeId> = doc.children(id).collect();
    while let Some(node) = stack.pop() {
        if layouts.get(node).is_some() {
            return true;
        }
        stack.extend(doc.children(node));
    }
    false
}

/// Whether `node` is `ancestor` or inside it.
fn contains(doc: &Document, ancestor: NodeId, node: NodeId) -> bool {
    let mut current = Some(node);
    while let Some(id) = current {
        if id == ancestor {
            return true;
        }
        current = doc.node(id).and_then(|found| found.parent());
    }
    false
}

/// Whether element `id` is a one-line text field: an input, not a
/// textarea.
fn line_field(doc: &Document, id: NodeId) -> bool {
    !matches!(
        crate::layout::text_field(doc, id),
        None | Some(crate::layout::TextField::Area)
    )
}

#[cfg(test)]
mod tests {
    use std::sync::Arc;

    use erk_dom::local_name;
    use erk_style::StyleEngine;

    use super::*;
    use crate::resources::Resources;
    use crate::text::{EmbeddedFontMetrics, TextEngine};

    #[test]
    fn every_box_keeps_its_scopes_in_sixteen_bytes() {
        // A box in the viewport, a fixed box in none, a scroller that opens
        // the second scope and a nested one that opens the third, and the
        // text in them, which has no box.
        let html = "<body style='margin: 0'>\
             <p id=flow>akış</p>\
             <div id=fixed style='position: fixed; top: 0'>sabit</div>\
             <div id=outer style='overflow: auto; height: 50px'>\
               <div id=inner style='overflow: hidden; height: 20px'>\
                 <p id=deep>derin</p>\
               </div>\
             </div>";
        let doc = Document::parse_html(html);
        let styles =
            StyleEngine::with_font_metrics(400.0, 300.0, Arc::new(EmbeddedFontMetrics)).style(&doc);
        let resources = Resources::default();
        let layouts = crate::layout::layout(
            &doc,
            &styles,
            &resources,
            &mut TextEngine::with_fonts(resources.fonts()),
            (400.0, 300.0),
            None,
        )
        .0;
        let scrolling = Scrolling::new(&doc, &styles, &layouts, (400.0, 300.0), &Offsets::new());

        let mut found = HashMap::new();
        let mut texts = Vec::new();
        let mut stack = vec![doc.root()];
        while let Some(id) = stack.pop() {
            stack.extend(doc.children(id));
            let node = doc.node(id).expect("a node the walk reached");
            if node.as_text().is_some() {
                texts.push(id);
            }
            if let Some(name) = node.as_element().and_then(|e| e.attr(&local_name!("id"))) {
                found.insert(name.to_owned(), id);
            }
        }
        let scopes = |name: &str| {
            let id = found[name];
            (scrolling.scope(id), scrolling.inner_scope(id))
        };
        assert_eq!(scopes("flow"), (Some(VIEWPORT), Some(VIEWPORT)));
        assert_eq!(scopes("fixed"), (None, None));
        assert_eq!(scopes("outer"), (Some(VIEWPORT), Some(1)));
        assert_eq!(scopes("inner"), (Some(1), Some(2)));
        assert_eq!(scopes("deep"), (Some(2), Some(2)));
        assert_eq!(scrolling.scopes[2].parent, Some(1));
        assert!(!texts.is_empty());
        for text in texts {
            assert_eq!(scrolling.position(text), None, "text has no box");
        }
        assert!(scrolling.position(found["flow"]).is_some());
        assert!(size_of::<Option<Placed>>() <= 16);
    }

    #[test]
    fn a_patch_measures_only_a_scroller_whose_text_is_all_it_holds() {
        // A scroller of text alone, one that holds a box besides its text,
        // and a box that does not scroll.
        let html = "<body style='margin: 0'>\
             <div id=alone style='overflow: auto; height: 20px; width: 40px'>yalnız metin</div>\
             <div id=held style='overflow: auto; height: 20px; width: 40px'>metin \
               <span style='display: inline-block'>kutu</span></div>\
             <p id=open>açık</p>";
        let doc = Document::parse_html(html);
        let styles =
            StyleEngine::with_font_metrics(400.0, 300.0, Arc::new(EmbeddedFontMetrics)).style(&doc);
        let resources = Resources::default();
        let layouts = crate::layout::layout(
            &doc,
            &styles,
            &resources,
            &mut TextEngine::with_fonts(resources.fonts()),
            (400.0, 300.0),
            None,
        )
        .0;
        let mut found = HashMap::new();
        let mut stack = vec![doc.root()];
        while let Some(id) = stack.pop() {
            stack.extend(doc.children(id));
            let node = doc.node(id).expect("a node the walk reached");
            if let Some(name) = node.as_element().and_then(|e| e.attr(&local_name!("id"))) {
                found.insert(name.to_owned(), id);
            }
        }
        let patch = |name: &str| {
            let scrolling =
                Scrolling::new(&doc, &styles, &layouts, (400.0, 300.0), &Offsets::new());
            let slot = found[name].index() as usize;
            scrolling
                .with_text_changed(&doc, &layouts, &[slot], &Offsets::new())
                .map(|(_, ids)| ids)
        };
        assert_eq!(patch("alone"), Some(vec![found["alone"]]));
        assert_eq!(patch("held"), None, "what it holds reaches as well");
        assert_eq!(patch("open"), None, "its text reaches its parent's scope");
    }
}
