//! Accessibility (M7.4): what a screen reader is told about the node
//! selected in Elements (M5.11, p1-contract §6.1), its role, name, value
//! and states, and its place in the accessibility tree: the nodes above
//! it, then it, then what it holds. A node the tree leaves out (white
//! space, a node that is not shown) shows the nearest one above it that
//! the tree has. A click on a node of the tree selects it.

use erk::{AccessNode, AccessRole, App, Context, Node, Status};

use super::list::{Entry, List, element};
use super::monitors::describe;
use super::{Panel, Shared};

pub(crate) struct Accessibility {
    pub(crate) list: List,
    height: f32,
    /// What the lines say, read again when the selection or the page's
    /// frame changes: the tree is built anew on each call.
    entries: Vec<Entry>,
    /// The selection and how many frames the page had painted when the
    /// entries were read.
    read_at: Option<(Option<Node>, Option<u64>)>,
}

impl Accessibility {
    pub(crate) fn new(window: (u32, u32)) -> Self {
        Self {
            list: List::new(false),
            height: window.1 as f32,
            entries: Vec::new(),
            read_at: None,
        }
    }
}

/// A role as the ARIA specification and Chrome's Accessibility pane name
/// it.
pub(crate) fn role_name(role: AccessRole) -> &'static str {
    match role {
        AccessRole::Document => "RootWebArea",
        AccessRole::Generic => "generic",
        AccessRole::Text => "StaticText",
        AccessRole::Paragraph => "paragraph",
        AccessRole::Heading => "heading",
        AccessRole::Link => "link",
        AccessRole::Button => "button",
        AccessRole::CheckBox => "checkbox",
        AccessRole::RadioButton => "radio",
        AccessRole::TextInput => "textbox",
        AccessRole::MultilineTextInput => "textbox (multi-line)",
        AccessRole::PasswordInput => "textbox (password)",
        AccessRole::ComboBox => "combobox",
        AccessRole::Option => "option",
        AccessRole::Image => "image",
        AccessRole::List => "list",
        AccessRole::ListItem => "listitem",
        AccessRole::Dialog => "dialog",
        AccessRole::Group => "group",
        AccessRole::Form => "form",
        AccessRole::Label => "LabelText",
        AccessRole::Navigation => "navigation",
        AccessRole::Main => "main",
        AccessRole::Article => "article",
        AccessRole::Table => "table",
        AccessRole::TableRow => "row",
        AccessRole::TableCell => "cell",
    }
}

/// A node of the tree on one line: its role, and its name quoted.
fn tree_line(node: &AccessNode, depth: u32, selected: bool) -> Entry {
    let entry = Entry::new(if selected { "selected" } else { "" })
        .indent(depth)
        .span("role", role_name(node.role))
        .node(node.node);
    match &node.name {
        Some(name) => entry.span("name", format!(" \"{}\"", super::elements::shown(name))),
        None => entry,
    }
}

/// A property of the node: its name and value.
fn property(name: &'static str, value: impl Into<String>) -> Entry {
    Entry::new("")
        .indent(1)
        .span("property", name)
        .span("", value.into())
}

/// What the panel says about `selected` in `tree`.
fn entries(page: &Context, tree: &[AccessNode], selected: Option<Node>) -> Vec<Entry> {
    let Some(selected) = selected else {
        return vec![Entry::new("note").span("", "Select a node in Elements")];
    };
    // The node, or the nearest one above it that the tree has.
    let mut shown = None;
    let mut at = Some(selected);
    while let Some(node) = at {
        if let Some(found) = tree.iter().position(|access| access.node == node) {
            shown = Some(found);
            break;
        }
        at = page.parent(node).ok().flatten();
    }
    let mut lines = Vec::new();
    let Some(found) = shown else {
        lines.push(Entry::new("note").span("", "Not in the accessibility tree"));
        return lines;
    };
    let node = &tree[found];
    if node.node != selected {
        lines.push(
            Entry::new("note")
                .span(
                    "",
                    format!(
                        "{} is not in the accessibility tree; ",
                        describe(page, selected)
                    ),
                )
                .span("", "the nearest node above it is:"),
        );
    }
    lines.push(Entry::new("head").span("", "Computed Properties"));
    lines.push(property("Name", node.name.clone().unwrap_or_default()));
    lines.push(property("Role", role_name(node.role)));
    if let Some(value) = &node.value {
        lines.push(property("Value", value.clone()));
    }
    let flags = [
        ("Checked", node.checked),
        ("Selected", node.selected),
        ("Expanded", node.expanded),
    ];
    for (name, flag) in flags {
        if let Some(flag) = flag {
            lines.push(property(name, flag.to_string()));
        }
    }
    if let Some(level) = node.level {
        lines.push(property("Level", level.to_string()));
    }
    lines.push(property("Disabled", node.disabled.to_string()));
    lines.push(property("Focusable", node.focusable.to_string()));
    lines.push(property("Focused", node.focused.to_string()));

    lines.push(Entry::new("head").span("", "Accessibility Tree"));
    // The nodes above it, from the root: each is the parent of the next.
    let mut above = Vec::new();
    let mut child = node.node;
    while let Some(parent) = tree.iter().find(|access| access.children.contains(&child)) {
        above.push(parent);
        child = parent.node;
    }
    let depth = above.len() as u32;
    for (level, parent) in above.iter().rev().enumerate() {
        lines.push(tree_line(parent, level as u32, false));
    }
    lines.push(tree_line(node, depth, true));
    for child in &node.children {
        if let Some(child) = tree.iter().find(|access| access.node == *child) {
            lines.push(tree_line(child, depth + 1, false));
        }
    }
    lines
}

impl Panel for Accessibility {
    fn title(&self) -> &'static str {
        "Accessibility"
    }

    fn mount(&mut self, own: &mut Context, root: Node) -> Result<(), Status> {
        let table = element(own, root, "table")?;
        let body = element(own, table, "grow")?;
        self.list.mount(own, body, self.height)
    }

    fn follow(&mut self, page: &mut Context, shared: &mut Shared, _: bool) {
        // Without records (the host stopped observing) every turn may
        // have painted a frame.
        let frames = page
            .records()
            .map(|records| records.frames.dropped() + records.frames.len() as u64);
        let at = (shared.selected, frames);
        if frames.is_none() || self.read_at != Some(at) {
            self.entries = entries(page, &page.access_tree(), shared.selected);
            self.read_at = Some(at);
        }
        let entries = &self.entries;
        self.list.read(entries.len(), |at| {
            entries.get(at).cloned().unwrap_or_default()
        });
    }

    fn show(&mut self, own: &mut App) {
        self.list.show(own);
    }

    // A new document empties the selection, which reads the lines again.
    fn reset(&mut self) {}
}
