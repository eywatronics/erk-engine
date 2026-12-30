//! A list of one-line entries for the panels that read the page's records
//! (M7.4): it holds a row element only for each line on screen, as
//! Elements does (M7 plan, decision 9), and scrolls itself, since Erk has
//! no scroll offset to read or set (p1-contract §7). A list that follows
//! its end keeps the newest entry in view as entries arrive, until the
//! wheel scrolls it up.

use erk::{App, Context, Node, Status};

/// An entry's height in CSS pixels: `.entry` in `monitors.css`.
pub(crate) const ROW: f32 = 18.0;
/// A row's padding at the left, and the indentation of a level, in CSS
/// pixels.
const PADDING: u32 = 6;
const INDENT: u32 = 14;

/// What a row shows.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(crate) struct Entry {
    /// The row's class beside `entry`: `error`, `head`, `selected`, ...
    pub(crate) class: &'static str,
    /// How many levels it is indented.
    pub(crate) indent: u32,
    pub(crate) spans: Vec<Span>,
    /// The page's node a click on the row selects.
    pub(crate) node: Option<Node>,
}

/// A run of text in a row, of a class (none for "").
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Span {
    pub(crate) class: &'static str,
    pub(crate) text: String,
    /// The page's node a click on this run selects, rather than the row's.
    pub(crate) node: Option<Node>,
}

impl Entry {
    pub(crate) fn new(class: &'static str) -> Self {
        Self {
            class,
            ..Self::default()
        }
    }

    /// The entry with a run of `text` of class `class`.
    pub(crate) fn span(mut self, class: &'static str, text: impl Into<String>) -> Self {
        self.spans.push(Span {
            class,
            text: text.into(),
            node: None,
        });
        self
    }

    /// The entry with a run of `text` that stands for the page's `node`.
    pub(crate) fn link(mut self, text: impl Into<String>, node: Node) -> Self {
        self.spans.push(Span {
            class: "node",
            text: text.into(),
            node: Some(node),
        });
        self
    }

    pub(crate) fn indent(mut self, levels: u32) -> Self {
        self.indent = levels;
        self
    }

    pub(crate) fn node(mut self, node: Node) -> Self {
        self.node = Some(node);
        self
    }
}

/// The list.
pub(crate) struct List {
    /// Whether it follows its end as entries arrive.
    follows_end: bool,
    view: Option<View>,
    /// How far it is scrolled, in CSS pixels.
    scroll: f32,
    /// Its height on screen, as DevTools' last frame laid it out.
    viewport: f32,
    /// Scrolled to the end: it stays there as entries arrive.
    at_end: bool,
    /// The wheel scrolled it since the lines were read.
    moved: bool,
    /// The lines on screen, a line per row element; past the last entry,
    /// none.
    lines: Vec<Option<Entry>>,
    /// The index of the first line's entry.
    first: usize,
    /// What is scrolled past the first line.
    offset: f32,
}

/// The list's nodes in DevTools' document.
struct View {
    /// The viewport, which clips.
    list: Node,
    /// What holds the row elements, moved up by `offset`.
    holder: Node,
    slots: Vec<Slot>,
    shown_offset: Option<f32>,
}

/// A row element and the entry it shows.
struct Slot {
    node: Node,
    shown: Option<Entry>,
}

impl List {
    /// A list scrolled to its start; one that `follows_end` starts at its
    /// end and stays there.
    pub(crate) fn new(follows_end: bool) -> Self {
        Self {
            follows_end,
            view: None,
            scroll: 0.0,
            viewport: 0.0,
            at_end: follows_end,
            moved: false,
            lines: Vec::new(),
            first: 0,
            offset: 0.0,
        }
    }

    /// Build the list inside `parent`, which places it; `height` is a guess
    /// of its height before DevTools' first frame says it.
    pub(crate) fn mount(
        &mut self,
        own: &mut Context,
        parent: Node,
        height: f32,
    ) -> Result<(), Status> {
        let list = element(own, parent, "list")?;
        let holder = element(own, list, "entries")?;
        self.view = Some(View {
            list,
            holder,
            slots: Vec::new(),
            shown_offset: None,
        });
        self.viewport = height.max(ROW);
        Ok(())
    }

    /// The list's viewport in DevTools' document, which a click lands in.
    pub(crate) fn node(&self) -> Option<Node> {
        self.view.as_ref().map(|view| view.list)
    }

    /// Read the lines the scroll reaches of `count` entries, the entry at
    /// an index from `entry`.
    pub(crate) fn read(&mut self, count: usize, mut entry: impl FnMut(usize) -> Entry) {
        let viewport = self.viewport.max(ROW);
        let end = (count as f32 * ROW - viewport).max(0.0);
        if self.at_end && !self.moved {
            self.scroll = end;
        }
        self.scroll = self.scroll.clamp(0.0, end);
        if std::mem::take(&mut self.moved) {
            // Up leaves the end; down to it follows it again.
            self.at_end = self.follows_end && self.scroll >= end;
        }
        self.first = (self.scroll / ROW).floor() as usize;
        self.offset = self.scroll - self.first as f32 * ROW;
        let shown = (viewport / ROW).ceil() as usize + 1;
        self.lines = (self.first..self.first + shown)
            .map(|at| (at < count).then(|| entry(at)))
            .collect();
    }

    /// Show the lines read in DevTools' document. A failure is DevTools'
    /// own document, which it never takes apart: the next turn tries
    /// again.
    pub(crate) fn show(&mut self, own: &mut App) {
        let Some(view) = &mut self.view else {
            return;
        };
        // A hidden panel has no box: it keeps the height it had.
        if let Ok(found) = own.node_box(view.list) {
            self.viewport = found.height;
        }
        let _ = view.show(own, &self.lines, self.offset);
    }

    /// The wheel at `x`, `y` in DevTools' window turned by `dy`: whether
    /// it was over the list, which scrolls by it then.
    pub(crate) fn wheel(&mut self, own: &App, x: f32, y: f32, dy: f32) -> bool {
        let Some(view) = &self.view else {
            return false;
        };
        let Ok(found) = own.node_box(view.list) else {
            return false;
        };
        let inside =
            x >= found.x && x < found.x + found.width && y >= found.y && y < found.y + found.height;
        if inside {
            self.scroll += dy;
            self.moved = true;
        }
        inside
    }

    /// The entry a click at `target`, a node of DevTools' document, landed
    /// on: its index, and the page's node it selects (the run's, or else
    /// the row's).
    pub(crate) fn hit(&self, own: &Context, target: Node) -> Option<(usize, Option<Node>)> {
        let view = self.view.as_ref()?;
        let mut run = None;
        let mut at = Some(target);
        while let Some(node) = at {
            if let Some(index) = view.slots.iter().position(|slot| slot.node == node) {
                let entry = view.slots[index].shown.as_ref()?;
                let spans = own.children(node).ok()?;
                let span = run.and_then(|run| spans.iter().position(|span| *span == run));
                let chosen = span
                    .and_then(|span| entry.spans.get(span))
                    .and_then(|span| span.node)
                    .or(entry.node);
                return Some((self.first + index, chosen));
            }
            if node == view.list {
                return None;
            }
            run = Some(node);
            at = own.parent(node).ok().flatten();
        }
        None
    }
}

impl View {
    /// Show `lines`, a row element each, moved up by `offset`.
    fn show(
        &mut self,
        own: &mut Context,
        lines: &[Option<Entry>],
        offset: f32,
    ) -> Result<(), Status> {
        while self.slots.len() < lines.len() {
            let node = element(own, self.holder, "entry gone")?;
            self.slots.push(Slot { node, shown: None });
        }
        while self.slots.len() > lines.len() {
            if let Some(slot) = self.slots.pop() {
                own.remove(slot.node)?;
            }
        }
        for (slot, line) in self.slots.iter_mut().zip(lines) {
            if slot.shown.as_ref() != line.as_ref() {
                paint(own, slot.node, line.as_ref())?;
                slot.shown = line.clone();
            }
        }
        if self.shown_offset != Some(offset) {
            own.set_style_property(self.holder, "top", &format!("{}px", -offset))?;
            self.shown_offset = Some(offset);
        }
        Ok(())
    }
}

/// A new `div` of class `class`, the last child of `parent`.
pub(crate) fn element(own: &mut Context, parent: Node, class: &str) -> Result<Node, Status> {
    let node = own.create_element("div")?;
    own.set_attr(node, "class", class)?;
    own.append(parent, node)?;
    Ok(node)
}

/// Make row element `slot` show `entry`, or nothing.
fn paint(own: &mut Context, slot: Node, entry: Option<&Entry>) -> Result<(), Status> {
    own.set_text(slot, "")?;
    let Some(entry) = entry else {
        return own.set_attr(slot, "class", "entry gone");
    };
    let class = match entry.class {
        "" => "entry".to_owned(),
        class => format!("entry {class}"),
    };
    own.set_attr(slot, "class", &class)?;
    let indent = PADDING.saturating_add(entry.indent.saturating_mul(INDENT));
    own.set_style_property(slot, "padding-left", &format!("{indent}px"))?;
    for span in &entry.spans {
        let node = own.create_element("span")?;
        if !span.class.is_empty() {
            own.set_attr(node, "class", span.class)?;
        }
        let text = own.create_text(&span.text);
        own.append(node, text)?;
        own.append(slot, node)?;
    }
    Ok(())
}
