//! A list of lines of one height that scrolls itself, for Styles and
//! Computed (M7.3). As Elements' tree (M7.2), it moves its rows by what is
//! scrolled, since Erk has no scroll offset to read or set: the wheel over
//! it reaches DevTools' hook before its page (p1-contract §7).

use erk::{App, Context, Node, Status};

/// A line's height in CSS pixels: `.line` in `styles.css`.
const LINE: f32 = 18.0;

pub(crate) struct Lines {
    /// The viewport, which clips.
    pub(crate) view: Node,
    /// What holds the rows, moved up by the scroll.
    holder: Node,
    /// A row element for each line.
    pub(crate) rows: Vec<Node>,
    /// How far the list is scrolled, in CSS pixels.
    scroll: f32,
    /// The viewport's height, as DevTools' last frame laid it out, or as
    /// guessed while no frame has shown it.
    viewport: f32,
    /// Scroll to show this line once the viewport is known.
    reveal: Option<usize>,
    shown_top: Option<f32>,
}

impl Lines {
    /// A list in a new `div` of class `class` in `parent`; `viewport` its
    /// height until a frame of DevTools shows it. A panel is hidden until
    /// its tab is clicked, and it shows its rows before the frame that
    /// lays it out: the first line it scrolls to (Styles' target, which
    /// Computed jumps to) is placed by the guess.
    pub(crate) fn mount(
        own: &mut Context,
        parent: Node,
        class: &str,
        viewport: f32,
    ) -> Result<Self, Status> {
        let view = element(own, parent, class)?;
        let holder = element(own, view, "holder")?;
        Ok(Self {
            view,
            holder,
            rows: Vec::new(),
            scroll: 0.0,
            viewport,
            reveal: None,
            shown_top: None,
        })
    }

    /// Make it `count` rows long; the rows added are empty `div`s.
    pub(crate) fn resize(&mut self, own: &mut Context, count: usize) -> Result<(), Status> {
        while self.rows.len() < count {
            let row = element(own, self.holder, "line")?;
            self.rows.push(row);
        }
        while self.rows.len() > count {
            if let Some(row) = self.rows.pop() {
                own.remove(row)?;
            }
        }
        Ok(())
    }

    /// Back to the top, for another node.
    pub(crate) fn rewind(&mut self) {
        self.scroll = 0.0;
        self.reveal = None;
    }

    /// Scroll line `at` into the middle of the view at the next showing,
    /// unless it is in view already.
    pub(crate) fn reveal(&mut self, at: usize) {
        self.reveal = Some(at);
    }

    /// The wheel at `x`, `y` in DevTools' window turned by `dy`: whether
    /// it was over the list, which scrolls by it then.
    pub(crate) fn wheel(&mut self, own: &App, x: f32, y: f32, dy: f32) -> bool {
        let Ok(view) = own.node_box(self.view) else {
            return false;
        };
        let inside =
            x >= view.x && x < view.x + view.width && y >= view.y && y < view.y + view.height;
        if inside {
            self.scroll += dy;
        }
        inside
    }

    /// Move the rows to where the list is scrolled, within its length.
    pub(crate) fn show(&mut self, own: &mut Context) -> Result<(), Status> {
        if let Ok(view) = own.node_box(self.view) {
            self.viewport = view.height;
        }
        let viewport = self.viewport.max(LINE);
        let total = self.rows.len() as f32 * LINE;
        if let Some(at) = self.reveal.take() {
            let top = at as f32 * LINE;
            if top < self.scroll || top + LINE > self.scroll + viewport {
                self.scroll = top - (viewport - LINE) / 2.0;
            }
        }
        self.scroll = self.scroll.clamp(0.0, (total - viewport).max(0.0));
        if self.shown_top != Some(self.scroll) {
            own.set_style_property(self.holder, "top", &format!("{}px", -self.scroll))?;
            self.shown_top = Some(self.scroll);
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

/// A new `span` of class `class` holding `text`, the last child of
/// `parent`.
pub(crate) fn span(
    own: &mut Context,
    parent: Node,
    class: &str,
    text: &str,
) -> Result<Node, Status> {
    let node = own.create_element("span")?;
    own.set_attr(node, "class", class)?;
    let text = own.create_text(text);
    own.append(node, text)?;
    own.append(parent, node)?;
    Ok(node)
}
