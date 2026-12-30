//! Elements (M7.2): the page's tree, a row a line, with its attributes;
//! an element opens and closes, a row selects its node and highlights it
//! on the page, and a node picked on the page opens the tree down to its
//! row and scrolls there.
//!
//! The tree is virtual (M7 plan, decision 9): DevTools' document holds a
//! row element only for each line on screen, and they show whichever rows
//! the scroll reaches. The rows themselves are only nodes and depths, built
//! again when the page records a change the tree shows. Erk has no scroll
//! offset to read or set, so the tree scrolls itself: the wheel over it
//! reaches DevTools' hook before its page (p1-contract §7).
//!
//! A node the page removed is a state, not an error (p1-contract §8.1):
//! every query here takes `StaleNode` as "gone", and the selection empties
//! with its node.

use std::cell::RefCell;
use std::collections::HashSet;
use std::rc::Rc;

use erk::{App, Cause, Context, EventKind, Node, NodeKind, Status};

use super::{Panel, Shared};
use crate::Tool;

/// A row's height in CSS pixels: `.row` in `elements.css`.
pub(crate) const ROW: f32 = 18.0;
/// The indentation of a level, in CSS pixels.
const INDENT: u32 = 14;
/// The most characters a line shows of a text or an attribute's value.
const LONGEST: usize = 200;
/// An element whose content is one text this short shows on one line.
const INLINE: usize = 80;
/// The toolbar above the tree, its border included (`#toolbar`): the
/// tree's height before DevTools' first frame says it.
pub(crate) const TOOLBAR: f32 = 27.0;
/// Elements HTML gives no end tag.
const VOID: [&str; 14] = [
    "area", "base", "br", "col", "embed", "hr", "img", "input", "link", "meta", "param", "source",
    "track", "wbr",
];

/// Whether a change for `cause` shows in the tree: its shape, a text, an
/// attribute. A style or a value does not.
pub(crate) fn shows(cause: Cause) -> bool {
    matches!(
        cause,
        Cause::Children | Cause::Text | Cause::Attribute | Cause::Class | Cause::InlineStyle
    )
}

/// The Elements panel.
#[derive(Default)]
pub(crate) struct Elements {
    view: Option<View>,
    /// The elements open in the tree.
    expanded: HashSet<Node>,
    /// The page's `html` and `body` have been opened, as Chrome opens them
    /// at first.
    opened: bool,
    rows: Vec<Row>,
    /// The rows are to be built again from the page.
    stale: bool,
    /// The lines on screen are to be read again.
    dirty: bool,
    /// How far the tree is scrolled, in CSS pixels.
    scroll: f32,
    /// The tree's height on screen, as DevTools' last frame laid it out.
    viewport: f32,
    /// Scroll to this node's row once the rows are built.
    reveal: Option<Node>,
    /// The lines on screen, a line per row element: the node it shows and
    /// what it says. Past the last row, none.
    lines: Vec<Option<(Node, Line)>>,
    /// What is scrolled past the first line on screen.
    offset: f32,
}

/// The panel's nodes in DevTools' document.
struct View {
    /// The tree's viewport, which clips.
    tree: Node,
    /// What holds the row elements, moved up by `offset`.
    holder: Node,
    /// The scroll bar's thumb.
    thumb: Node,
    slots: Vec<Slot>,
    shown_offset: Option<f32>,
    shown_thumb: Option<Option<(f32, f32)>>,
}

/// A row element: the line it shows, and the page's node of that line.
struct Slot {
    node: Node,
    shown: Option<Line>,
    row: Option<Node>,
}

/// A row of the tree: a node at a depth, and how it shows.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Row {
    node: Node,
    depth: u32,
    kind: Kind,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Kind {
    /// An element with nothing to show inside: `<br>`, `<div></div>`.
    Leaf,
    /// An element whose content is a short text, on one line.
    Inline,
    /// An element with content, closed.
    Closed,
    /// An element with content, open: its content follows, then `Close`.
    Open,
    /// An open element's end tag.
    Close,
    Text,
    Comment,
    /// A doctype, or another node that is not an element.
    Doctype,
}

/// What a row element shows.
#[derive(Clone, Debug, PartialEq, Eq)]
struct Line {
    depth: u32,
    /// The toggle: `Some(open)` for an element with content.
    arrow: Option<bool>,
    selected: bool,
    /// Runs of text and their class (`tag`, `attr`, ...; none for "").
    spans: Vec<(&'static str, String)>,
}

impl Panel for Elements {
    fn title(&self) -> &'static str {
        "Elements"
    }

    fn mount(&mut self, own: &mut Context, root: Node) -> Result<(), Status> {
        let tree = element(own, root, "tree")?;
        let holder = element(own, tree, "rows")?;
        let thumb = element(own, tree, "thumb gone")?;
        self.view = Some(View {
            tree,
            holder,
            thumb,
            slots: Vec::new(),
            shown_offset: None,
            shown_thumb: None,
        });
        self.stale = true;
        Ok(())
    }

    fn follow(&mut self, page: &mut Context, shared: &mut Shared, changed: bool) {
        if changed {
            self.stale = true;
        }
        if let Some(node) = shared.picked.take() {
            self.go_to(page, shared, node);
        }
        if self.stale {
            self.build(page, shared);
        }
        if self.dirty {
            self.read_lines(page, shared.selected);
        }
    }

    fn show(&mut self, own: &mut App) {
        let Some(view) = &mut self.view else {
            return;
        };
        if let Ok(tree) = own.node_box(view.tree)
            && tree.height != self.viewport
        {
            // The window was resized: the next turn reads its lines.
            self.viewport = tree.height;
            self.dirty = true;
        }
        // A failure here is DevTools' own document, which it never takes
        // apart: there is nothing to do but try again at the next turn.
        let _ = view.show(own, &self.lines, self.offset);
        let total = self.rows.len() as f32 * ROW;
        let _ = view.show_thumb(own, self.scroll, total, self.viewport);
    }

    fn reset(&mut self) {
        self.expanded.clear();
        self.opened = false;
        self.rows.clear();
        self.stale = true;
        self.scroll = 0.0;
        self.reveal = None;
    }
}

impl Elements {
    /// The tree's height before DevTools' first frame: its window's, less
    /// the toolbar.
    pub(crate) fn guess_viewport(&mut self, window_height: u32) {
        self.viewport = (window_height as f32 - TOOLBAR).max(ROW);
    }

    /// Open the tree down to `node`, select it and scroll to its row. A
    /// node gone already has no parent to open; the build that follows
    /// drops it from the selection as any node gone.
    fn go_to(&mut self, page: &Context, shared: &mut Shared, node: Node) {
        let mut at = page.parent(node).ok().flatten();
        while let Some(parent) = at {
            if page.kind(parent) == Ok(NodeKind::Element) {
                self.expanded.insert(parent);
            }
            at = page.parent(parent).ok().flatten();
        }
        shared.selected = Some(node);
        self.reveal = Some(node);
        self.stale = true;
    }

    /// Build the rows again from the page; what is gone from it goes from
    /// the tree and the selection.
    fn build(&mut self, page: &Context, shared: &mut Shared) {
        self.expanded.retain(|node| page.kind(*node).is_ok());
        // A removed node's highlight shows nothing: the engine paints no
        // box for it.
        if shared.selected.is_some_and(|node| page.kind(node).is_err()) {
            shared.selected = None;
        }
        if !self.opened {
            for selector in ["html", "body"] {
                if let Ok(Some(node)) = page.query(None, selector) {
                    self.expanded.insert(node);
                }
            }
            self.opened = true;
        }
        self.rows = rows(page, &self.expanded);
        self.stale = false;
        self.dirty = true;
    }

    /// Read the lines the scroll reaches, after scrolling to the row to
    /// reveal.
    fn read_lines(&mut self, page: &Context, selected: Option<Node>) {
        let viewport = self.viewport.max(ROW);
        let total = self.rows.len() as f32 * ROW;
        if let Some(node) = self.reveal.take()
            && let Some(at) = self
                .rows
                .iter()
                .position(|row| row.node == node && row.kind != Kind::Close)
        {
            let top = at as f32 * ROW;
            if top < self.scroll || top + ROW > self.scroll + viewport {
                // Into the middle of the view, as Chrome reveals a node.
                self.scroll = top - (viewport - ROW) / 2.0;
            }
        }
        self.scroll = self.scroll.clamp(0.0, (total - viewport).max(0.0));
        let first = (self.scroll / ROW).floor() as usize;
        self.offset = self.scroll - first as f32 * ROW;
        let count = (viewport / ROW).ceil() as usize + 1;
        self.lines = (first..first + count)
            .map(|at| {
                let row = self.rows.get(at)?;
                Some((row.node, line(page, row, selected)))
            })
            .collect();
        self.dirty = false;
    }

    /// A click in the tree at `target`, a node of DevTools' document: on a
    /// toggle it opens or closes the element, elsewhere on a row it
    /// selects the row's node and highlights it on the page.
    fn click(&mut self, own: &Context, page: &mut Context, shared: &mut Shared, target: Node) {
        let Some(view) = &self.view else {
            return;
        };
        let mut on_toggle = false;
        let mut at = Some(target);
        while let Some(node) = at {
            if let Some(slot) = view.slots.iter().find(|slot| slot.node == node) {
                let Some(row) = slot.row else {
                    return;
                };
                let toggles = slot.shown.as_ref().is_some_and(|line| line.arrow.is_some());
                if on_toggle && toggles {
                    if !self.expanded.remove(&row) {
                        self.expanded.insert(row);
                    }
                    self.stale = true;
                } else {
                    self.select(page, shared, row);
                }
                return;
            }
            if node == view.tree {
                return;
            }
            on_toggle |= own.has_class(node, "toggle").unwrap_or(false);
            at = own.parent(node).ok().flatten();
        }
    }

    /// Select `node` and highlight it on the page. One the page removed
    /// since the last frame changes nothing, the selection and its
    /// highlight stay: the next turn builds the tree without it.
    fn select(&mut self, page: &mut Context, shared: &mut Shared, node: Node) {
        match page.highlight(Some(node)) {
            Ok(()) => {
                shared.selected = Some(node);
                shared.highlighted = true;
            }
            Err(_) => self.stale = true,
        }
        self.dirty = true;
    }

    /// The wheel at `x`, `y` in DevTools' window turned by `dy`: whether
    /// it was over the tree, which scrolls by it then.
    pub(crate) fn wheel(&mut self, own: &App, x: f32, y: f32, dy: f32) -> bool {
        let Some(view) = &self.view else {
            return false;
        };
        let Ok(tree) = own.node_box(view.tree) else {
            return false;
        };
        let inside =
            x >= tree.x && x < tree.x + tree.width && y >= tree.y && y < tree.y + tree.height;
        if inside {
            self.scroll += dy;
            self.dirty = true;
        }
        inside
    }
}

impl View {
    /// Show `lines`, a row element each, moved up by `offset`.
    fn show(
        &mut self,
        own: &mut Context,
        lines: &[Option<(Node, Line)>],
        offset: f32,
    ) -> Result<(), Status> {
        while self.slots.len() < lines.len() {
            let node = element(own, self.holder, "row gone")?;
            self.slots.push(Slot {
                node,
                shown: None,
                row: None,
            });
        }
        while self.slots.len() > lines.len() {
            if let Some(slot) = self.slots.pop() {
                own.remove(slot.node)?;
            }
        }
        for (slot, line) in self.slots.iter_mut().zip(lines) {
            let (row, line) = match line {
                Some((row, line)) => (Some(*row), Some(line)),
                None => (None, None),
            };
            slot.row = row;
            if slot.shown.as_ref() != line {
                paint(own, slot.node, line)?;
                slot.shown = line.cloned();
            }
        }
        if self.shown_offset != Some(offset) {
            own.set_style_property(self.holder, "top", &format!("{}px", -offset))?;
            self.shown_offset = Some(offset);
        }
        Ok(())
    }

    /// The thumb of the scroll bar: where the view is in `total`.
    fn show_thumb(
        &mut self,
        own: &mut Context,
        scroll: f32,
        total: f32,
        viewport: f32,
    ) -> Result<(), Status> {
        let thumb = (total > viewport).then(|| {
            let height = (viewport * viewport / total).max(16.0);
            let top = scroll / (total - viewport) * (viewport - height);
            (top.round(), height.round())
        });
        if self.shown_thumb == Some(thumb) {
            return Ok(());
        }
        match thumb {
            Some((top, height)) => {
                own.set_attr(self.thumb, "class", "thumb")?;
                own.set_style_property(self.thumb, "top", &format!("{top}px"))?;
                own.set_style_property(self.thumb, "height", &format!("{height}px"))?;
            }
            None => own.set_attr(self.thumb, "class", "thumb gone")?,
        }
        self.shown_thumb = Some(thumb);
        Ok(())
    }
}

/// Listen to the tree: a click selects a row, or opens or closes it.
pub(crate) fn listen(
    own: &mut App,
    elements: &Elements,
    tool: &Rc<RefCell<Tool>>,
) -> Result<(), Status> {
    let tree = elements.view.as_ref().ok_or(Status::NotFound)?.tree;
    let clicked = Rc::clone(tool);
    own.on_with_owner(tree, EventKind::Click, move |own, page, event| {
        if let Some(session) = clicked.borrow_mut().session() {
            session
                .elements
                .click(own, page, &mut session.shared, event.target);
        }
    })?;
    Ok(())
}

/// A new `div` of class `class`, the last child of `parent`.
fn element(own: &mut Context, parent: Node, class: &str) -> Result<Node, Status> {
    let node = own.create_element("div")?;
    own.set_attr(node, "class", class)?;
    own.append(parent, node)?;
    Ok(node)
}

/// The page's rows: its document's children, and what each open element
/// holds, in document order. A walk of its own rather than a recursion:
/// a page may nest thousands of levels deep.
fn rows(page: &Context, expanded: &HashSet<Node>) -> Vec<Row> {
    struct Level {
        children: std::vec::IntoIter<Node>,
        depth: u32,
        /// The open element whose content this is: its end tag follows.
        parent: Option<Node>,
    }
    let children = |node| page.children(node).unwrap_or_default().into_iter();
    let mut rows = Vec::new();
    let mut levels = vec![Level {
        children: children(page.root()),
        depth: 0,
        parent: None,
    }];
    while let Some(level) = levels.last_mut() {
        let depth = level.depth;
        let Some(node) = level.children.next() else {
            if let Some(parent) = level.parent {
                rows.push(Row {
                    node: parent,
                    depth: depth.saturating_sub(1),
                    kind: Kind::Close,
                });
            }
            levels.pop();
            continue;
        };
        let Some(kind) = kind_of(page, node) else {
            continue;
        };
        if kind == Kind::Closed && expanded.contains(&node) {
            rows.push(Row {
                node,
                depth,
                kind: Kind::Open,
            });
            levels.push(Level {
                children: children(node),
                depth: depth + 1,
                parent: Some(node),
            });
        } else {
            rows.push(Row { node, depth, kind });
        }
    }
    rows
}

/// How `node` shows in the tree, closed; `None` for nothing to show: white
/// space between elements, a node gone.
fn kind_of(page: &Context, node: Node) -> Option<Kind> {
    match page.kind(node).ok()? {
        NodeKind::Element => {
            let mut content = page
                .children(node)
                .unwrap_or_default()
                .into_iter()
                .filter(|child| match page.kind(*child) {
                    Ok(NodeKind::Text) => !blank(page, *child),
                    Ok(NodeKind::Document) | Err(_) => false,
                    Ok(_) => true,
                });
            Some(match (content.next(), content.next()) {
                (None, _) => Kind::Leaf,
                (Some(only), None)
                    if page.kind(only) == Ok(NodeKind::Text)
                        && shown(&page.text(only).unwrap_or_default()).chars().count()
                            <= INLINE =>
                {
                    Kind::Inline
                }
                _ => Kind::Closed,
            })
        }
        NodeKind::Text => (!blank(page, node)).then_some(Kind::Text),
        NodeKind::Comment => Some(Kind::Comment),
        NodeKind::Other => Some(Kind::Doctype),
        NodeKind::Document => None,
    }
}

/// Whether text node `node` is only white space.
fn blank(page: &Context, node: Node) -> bool {
    page.text(node).unwrap_or_default().trim().is_empty()
}

/// A text as a line shows it: its white space collapsed, at most
/// `LONGEST` characters.
pub(crate) fn shown(text: &str) -> String {
    // Each run of white space is one space, at the ends too: a comment
    // reads `<!-- note -->` as it was written.
    let mut collapsed = String::with_capacity(text.len());
    let mut space = false;
    for c in text.chars() {
        if c.is_whitespace() {
            space = true;
            continue;
        }
        if std::mem::take(&mut space) {
            collapsed.push(' ');
        }
        collapsed.push(c);
    }
    if space {
        collapsed.push(' ');
    }
    if collapsed.chars().count() <= LONGEST {
        return collapsed;
    }
    let mut cut: String = collapsed.chars().take(LONGEST).collect();
    cut.push('…');
    cut
}

/// What `row` says.
fn line(page: &Context, row: &Row, selected: Option<Node>) -> Line {
    let node = row.node;
    let mut spans = Vec::new();
    let mut arrow = None;
    let tag = || page.tag(node).ok().flatten().unwrap_or_default();
    match row.kind {
        Kind::Leaf | Kind::Inline | Kind::Closed | Kind::Open => {
            let tag = tag();
            spans.push(("tag", format!("<{tag}")));
            for (name, value) in page.attributes(node).unwrap_or_default() {
                spans.push(("attr", format!(" {name}")));
                spans.push(("", "=\"".to_owned()));
                spans.push(("value", shown(&value)));
                spans.push(("", "\"".to_owned()));
            }
            match row.kind {
                Kind::Leaf if VOID.contains(&tag.as_str()) => spans.push(("tag", ">".to_owned())),
                Kind::Leaf => spans.push(("tag", format!("></{tag}>"))),
                Kind::Inline => {
                    spans.push(("tag", ">".to_owned()));
                    spans.push(("", shown(&page.text(node).unwrap_or_default())));
                    spans.push(("tag", format!("</{tag}>")));
                }
                Kind::Closed => {
                    arrow = Some(false);
                    spans.push(("tag", ">".to_owned()));
                    spans.push(("", "…".to_owned()));
                    spans.push(("tag", format!("</{tag}>")));
                }
                _ => {
                    arrow = Some(true);
                    spans.push(("tag", ">".to_owned()));
                }
            }
        }
        Kind::Close => spans.push(("tag", format!("</{}>", tag()))),
        Kind::Text => spans.push(("", shown(&page.text(node).unwrap_or_default()))),
        Kind::Comment => {
            let text = shown(&page.text(node).unwrap_or_default());
            spans.push(("comment", format!("<!--{text}-->")));
        }
        Kind::Doctype => spans.push(("doctype", "<!DOCTYPE html>".to_owned())),
    }
    Line {
        depth: row.depth,
        arrow,
        selected: selected == Some(node) && row.kind != Kind::Close,
        spans,
    }
}

/// Make row element `slot` show `line`, or nothing.
fn paint(own: &mut Context, slot: Node, line: Option<&Line>) -> Result<(), Status> {
    own.set_text(slot, "")?;
    let Some(line) = line else {
        return own.set_attr(slot, "class", "row gone");
    };
    let class = if line.selected { "row selected" } else { "row" };
    own.set_attr(slot, "class", class)?;
    let indent = line.depth.saturating_mul(INDENT);
    own.set_style_property(slot, "padding-left", &format!("{indent}px"))?;
    let toggle = own.create_element("span")?;
    own.set_attr(toggle, "class", "toggle")?;
    own.append(slot, toggle)?;
    if let Some(open) = line.arrow {
        let tri = own.create_element("span")?;
        own.set_attr(tri, "class", if open { "tri open" } else { "tri" })?;
        own.append(toggle, tri)?;
    }
    for (class, text) in &line.spans {
        let text = own.create_text(text);
        if class.is_empty() {
            own.append(slot, text)?;
        } else {
            let span = own.create_element("span")?;
            own.set_attr(span, "class", class)?;
            own.append(span, text)?;
            own.append(slot, span)?;
        }
    }
    Ok(())
}
