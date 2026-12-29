//! Layout (M7.3): the selected element's box model from the last frame
//! (`node_box`, p1-contract §8.1), margin, border, padding and content
//! nested as Chrome draws them, in the colours of the page's highlight
//! (`layout.css` holds each zone's highlight colour over white).

use erk::{App, BoxModel, Context, Node, Status};

use super::lines::{element, span};
use super::{Panel, Shared};

/// The zones around the content, outermost first, as the diagram labels
/// them.
const ZONES: [&str; 3] = ["margin", "border", "padding"];

/// The Layout panel.
pub(crate) struct Layout {
    view: Option<View>,
    /// The node the box is of: the selection, as last read.
    node: Option<Node>,
    /// Its box, or why there is none.
    model: Result<BoxModel, &'static str>,
    stale: bool,
    shown: Option<Result<BoxModel, &'static str>>,
}

impl Default for Layout {
    fn default() -> Self {
        Self {
            view: None,
            node: None,
            model: Err(""),
            stale: true,
            shown: None,
        }
    }
}

struct View {
    message: Node,
    diagram: Node,
    /// Each zone's sides: top, right, bottom, left.
    sides: [[Node; 4]; 3],
    content: Node,
}

impl Panel for Layout {
    fn title(&self) -> &'static str {
        "Layout"
    }

    fn mount(&mut self, own: &mut Context, root: Node) -> Result<(), Status> {
        let pane = element(own, root, "layout")?;
        let message = element(own, pane, "message")?;
        let diagram = element(own, pane, "diagram gone")?;
        let mut parent = diagram;
        let mut sides = Vec::with_capacity(ZONES.len());
        for zone in ZONES {
            let zone_box = element(own, parent, &format!("zone {zone}"))?;
            span(own, zone_box, "label", zone)?;
            let top = element(own, zone_box, "edge")?;
            let middle = element(own, zone_box, "middle")?;
            let left = element(own, middle, "side")?;
            let inner = element(own, middle, "inner")?;
            let right = element(own, middle, "side")?;
            let bottom = element(own, zone_box, "edge")?;
            sides.push([top, right, bottom, left]);
            parent = inner;
        }
        let content = element(own, parent, "zone content")?;
        let sides: [[Node; 4]; 3] = sides.try_into().map_err(|_| Status::InvalidArgument)?;
        self.view = Some(View {
            message,
            diagram,
            sides,
            content,
        });
        self.stale = true;
        Ok(())
    }

    fn follow(&mut self, page: &mut Context, shared: &mut Shared, _changed: bool) {
        if shared.selected != self.node {
            self.node = shared.selected;
            self.stale = true;
        }
        self.stale |= shared.page_changed;
        if !self.stale || shared.active != self.title() {
            return;
        }
        self.stale = false;
        self.model = match self.node {
            None => Err("Select an element to see its box model."),
            Some(node) => page
                .node_box(node)
                .map_err(|_| "This node has no box of its own."),
        };
    }

    fn show(&mut self, own: &mut App) {
        if self.shown.as_ref() != Some(&self.model) && self.paint(own).is_ok() {
            self.shown = Some(self.model.clone());
        }
    }

    fn reset(&mut self) {
        self.node = None;
        self.stale = true;
    }
}

impl Layout {
    fn paint(&self, own: &mut Context) -> Result<(), Status> {
        let Some(view) = &self.view else {
            return Ok(());
        };
        let model = match &self.model {
            Ok(model) => model,
            Err(message) => {
                own.set_attr(view.diagram, "class", "diagram gone")?;
                own.set_attr(view.message, "class", "message")?;
                return own.set_text(view.message, message);
            }
        };
        own.set_attr(view.diagram, "class", "diagram")?;
        own.set_attr(view.message, "class", "message gone")?;
        for (zone, nodes) in [model.margin, model.border, model.padding]
            .iter()
            .zip(&view.sides)
        {
            for (side, node) in zone.iter().zip(nodes) {
                own.set_text(*node, &number(*side))?;
            }
        }
        // The border box less its border and padding on two sides.
        let inset = |a: usize, b: usize| {
            model.border[a] + model.padding[a] + model.border[b] + model.padding[b]
        };
        let width = (model.width - inset(1, 3)).max(0.0);
        let height = (model.height - inset(0, 2)).max(0.0);
        own.set_text(
            view.content,
            &format!("{} × {}", number(width), number(height)),
        )
    }
}

/// A length as the diagram writes it: `-` for none, as Chrome does, else
/// at most two decimals.
fn number(value: f32) -> String {
    if value == 0.0 {
        return "-".to_owned();
    }
    let text = format!("{value:.2}");
    text.trim_end_matches('0').trim_end_matches('.').to_owned()
}

#[cfg(test)]
mod tests {
    use super::number;

    #[test]
    fn a_length_is_written_short() {
        assert_eq!(number(0.0), "-");
        assert_eq!(number(16.0), "16");
        assert_eq!(number(12.5), "12.5");
        assert_eq!(number(1.0 / 3.0), "0.33");
        assert_eq!(number(-4.0), "-4");
    }
}
