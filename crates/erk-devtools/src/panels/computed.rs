//! Computed (M7.3): the selected element's computed style, the longhands
//! Erk uses (p1-contract §8.1), a line each in the order of their names. A
//! click on a line goes to Styles and to the declaration that gives the
//! element that value, the strongest one.

use std::cell::RefCell;
use std::rc::Rc;

use erk::{App, Context, EventKind, Node, Status};

use super::lines::{Lines, span};
use super::{Panel, Shared, styles};
use crate::Tool;

/// The Computed panel.
#[derive(Default)]
pub(crate) struct Computed {
    view: Option<View>,
    /// The node the style is of: the selection, as last read.
    node: Option<Node>,
    lines: Vec<Line>,
    /// The style is to be read again from the page.
    stale: bool,
}

struct View {
    list: Lines,
    shown: Vec<Option<Line>>,
}

/// What a row shows.
#[derive(Clone, Debug, PartialEq, Eq)]
enum Line {
    Message(&'static str),
    Property { name: String, value: String },
}

impl Panel for Computed {
    fn title(&self) -> &'static str {
        "Computed"
    }

    fn mount(&mut self, own: &mut Context, root: Node) -> Result<(), Status> {
        self.view = Some(View {
            list: Lines::mount(own, root, "computed", 0.0)?,
            shown: Vec::new(),
        });
        self.stale = true;
        Ok(())
    }

    fn follow(&mut self, page: &mut Context, shared: &mut Shared, _changed: bool) {
        if shared.selected != self.node {
            self.node = shared.selected;
            self.stale = true;
            if let Some(view) = &mut self.view {
                view.list.rewind();
            }
        }
        self.stale |= shared.page_changed;
        if !self.stale || shared.active != self.title() {
            return;
        }
        self.stale = false;
        self.lines = match self.node.map(|node| page.computed_style(node)) {
            None => vec![Line::Message(
                "Select an element to see its computed style.",
            )],
            Some(Err(_)) => vec![Line::Message("This node has no computed style.")],
            Some(Ok(style)) => style
                .lines()
                .filter_map(|line| {
                    let (name, value) = line.split_once(':')?;
                    Some(Line::Property {
                        name: name.trim().to_owned(),
                        value: value.trim().trim_end_matches(';').to_owned(),
                    })
                })
                .collect(),
        };
    }

    fn show(&mut self, own: &mut App) {
        let _ = self.paint(own);
    }

    fn reset(&mut self) {
        self.node = None;
        self.lines.clear();
        self.stale = true;
    }
}

impl Computed {
    fn paint(&mut self, own: &mut App) -> Result<(), Status> {
        let Some(view) = &mut self.view else {
            return Ok(());
        };
        view.list.resize(own, self.lines.len())?;
        view.shown.resize(self.lines.len(), None);
        for ((row, shown), line) in view.list.rows.iter().zip(&mut view.shown).zip(&self.lines) {
            if shown.as_ref() == Some(line) {
                continue;
            }
            own.set_text(*row, "")?;
            match line {
                Line::Message(message) => {
                    own.set_attr(*row, "class", "line message")?;
                    own.set_text(*row, message)?;
                }
                Line::Property { name, value } => {
                    own.set_attr(*row, "class", "line property")?;
                    span(own, *row, "name", name)?;
                    let colon = own.create_text(": ");
                    own.append(*row, colon)?;
                    span(own, *row, "value", value)?;
                }
            }
            *shown = Some(line.clone());
        }
        view.list.show(own)
    }

    /// The property of the line at DevTools' `target`, if it is on one.
    fn property_at(&self, own: &Context, target: Node) -> Option<String> {
        let view = self.view.as_ref()?;
        let mut at = Some(target);
        while let Some(node) = at {
            if let Some(index) = view.list.rows.iter().position(|row| *row == node) {
                return match self.lines.get(index)? {
                    Line::Property { name, .. } => Some(name.clone()),
                    Line::Message(_) => None,
                };
            }
            at = own.parent(node).ok().flatten();
        }
        None
    }

    /// The wheel at `x`, `y` turned by `dy`: whether it was over the
    /// lines, which scroll by it then.
    pub(crate) fn wheel(&mut self, own: &App, x: f32, y: f32, dy: f32) -> bool {
        self.view
            .as_mut()
            .is_some_and(|view| view.list.wheel(own, x, y, dy))
    }
}

/// Listen to the panel: a click on a property goes to its declaration in
/// Styles.
pub(crate) fn listen(own: &mut App, root: Node, tool: &Rc<RefCell<Tool>>) -> Result<(), Status> {
    let clicked = Rc::clone(tool);
    own.on_with_owner(root, EventKind::Click, move |own, _, event| {
        let mut borrowed = clicked.borrow_mut();
        let Some(session) = borrowed.session() else {
            return;
        };
        if let Some(property) = session.computed.property_at(own, event.target) {
            session.shared.reveal = Some(property);
            session.activate(own, styles::TITLE);
        }
    })?;
    Ok(())
}
