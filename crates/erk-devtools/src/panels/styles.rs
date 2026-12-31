//! Styles (M7.3): the rules of the selected element's cascade, the one
//! that wins first, each with where it came from (the matched rules,
//! p1-contract §8.1); a declaration a stronger one beats is struck
//! through. The states of Chrome's `:hov` are forced from its bar.
//!
//! A rule of a `<style>` element or the `style` attribute shows its
//! declarations as its text writes them, disabled ones too, and edits that
//! text (M7 plan, decision 4): a value, a declaration disabled (commented
//! out, as Chrome does) or added. Nothing but the declaration's range
//! changes, and the page restyles as for any change of its text. Which
//! longhands a written declaration sets ([`Context::longhands`]) maps it to
//! the matched rule's declarations, and so says whether it is beaten.
//! The user agent's rules, presentational hints and animations show what
//! the matched rule lists, and are not edited.

use std::cell::RefCell;
use std::ops::Range;
use std::rc::Rc;

use erk::{
    App, Context, EventKind, ForcedState, Key, MatchedDeclaration, Node, NodeKind, RuleOrigin,
    Status,
};

use super::elements::TOOLBAR;
use super::lines::{self, Lines, span};
use super::source;
use super::{Panel, Shared};
use crate::Tool;

pub(crate) const TITLE: &str = "Styles";

/// The states' bar above the rules, its border included (`.states`).
const STATES_BAR: f32 = 25.0;

/// Where a declaration's name starts in its line, in CSS pixels: the
/// line's padding, then `.check` with its border and margin
/// (`styles.css`). A new declaration's field starts there.
const DECLARATION_INDENT: f32 = 30.0;

/// Where the field waits while nothing is edited.
const OFF_SCREEN: (f32, f32) = (-10000.0, 0.0);

/// The states the bar forces, in the order of Chrome's `:hov`.
const STATES: [(ForcedState, &str); 5] = [
    (ForcedState::Active, ":active"),
    (ForcedState::Hover, ":hover"),
    (ForcedState::Focus, ":focus"),
    (ForcedState::FocusVisible, ":focus-visible"),
    (ForcedState::FocusWithin, ":focus-within"),
];

/// The Styles panel.
#[derive(Default)]
pub(crate) struct Styles {
    view: Option<View>,
    /// The node the rules are of: the selection, as last read.
    node: Option<Node>,
    rules: Vec<Rule>,
    /// Why there are no rules to show.
    message: Option<&'static str>,
    /// The states forced on the node.
    forced: Vec<ForcedState>,
    /// The rules are to be read again from the page.
    stale: bool,
    editing: Option<Editing>,
    /// What the field was last made to edit.
    shown_editing: Option<Editing>,
    /// Where the field was put last: writing its place again, though the
    /// same, would paint DevTools' window every turn.
    shown_place: Option<(f32, f32)>,
    /// The rules' height before a frame shows them.
    guess: f32,
    /// The declaration Computed jumped to (rule, declaration), and whether
    /// to scroll to it at the next showing.
    target: Option<(usize, usize)>,
    reveal: bool,
}

/// The panel's nodes in DevTools' document.
struct View {
    states: Vec<Node>,
    list: Lines,
    /// The editor's field. It is made with the panel and kept, off screen
    /// while nothing is edited, and laid over what it edits: a field made
    /// at a click could take the focus only after a frame styled it.
    field: Node,
    /// What each row of the list shows, and its parts a click acts on.
    slots: Vec<Slot>,
    shown_forced: Option<Vec<ForcedState>>,
}

#[derive(Default)]
struct Slot {
    shown: Option<Line>,
    /// A declaration's checkbox, which disables and enables it.
    check: Option<Node>,
    /// A declaration's value, which a click edits.
    value: Option<Node>,
}

/// A rule of the cascade as Styles shows it.
#[derive(Clone, Debug, PartialEq)]
struct Rule {
    selector: String,
    /// Where it came from, as its header says.
    source: String,
    /// Where its text is, when DevTools may edit it.
    place: Option<Place>,
    declarations: Vec<Declaration>,
}

/// Where a rule's text is written.
#[derive(Clone, Debug, PartialEq)]
enum Place {
    /// The rule that starts at `line`, `column` of `<style>` element
    /// `element`'s text.
    Sheet {
        element: Node,
        line: u32,
        column: u32,
    },
    /// The element's `style` attribute.
    Attribute,
}

#[derive(Clone, Debug, PartialEq)]
struct Declaration {
    name: String,
    value: String,
    important: bool,
    state: State,
    /// Its place among the declarations its rule's text writes; `None`
    /// for a rule DevTools does not edit.
    written: Option<usize>,
    /// The longhands it gives the element.
    gives: Vec<String>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum State {
    /// It gives the element a value.
    Active,
    /// Stronger declarations set all it sets.
    Overridden,
    /// Commented out in its text.
    Disabled,
    /// Erk does not take it: a property it does not know, or a value the
    /// property refuses.
    Invalid,
}

/// What the editor's field edits.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Editing {
    Value { rule: usize, at: usize },
    Add { rule: usize },
}

/// What a row shows.
#[derive(Clone, Debug, PartialEq)]
enum Line {
    Message(&'static str),
    Header {
        selector: String,
        source: String,
    },
    Declaration {
        rule: usize,
        at: usize,
        declaration: Declaration,
        target: bool,
    },
    Close {
        rule: usize,
    },
}

impl Panel for Styles {
    fn title(&self) -> &'static str {
        TITLE
    }

    fn mount(&mut self, own: &mut Context, root: Node) -> Result<(), Status> {
        let bar = lines::element(own, root, "states")?;
        let mut states = Vec::with_capacity(STATES.len());
        for (_, label) in STATES {
            states.push(span(own, bar, "state", label)?);
        }
        let list = Lines::mount(own, root, "rules", self.guess)?;
        let field = own.create_element("input")?;
        own.set_attr(field, "class", "edit")?;
        own.append(root, field)?;
        self.view = Some(View {
            states,
            list,
            field,
            slots: Vec::new(),
            shown_forced: None,
        });
        self.stale = true;
        Ok(())
    }

    fn follow(&mut self, page: &mut Context, shared: &mut Shared, _changed: bool) {
        if shared.selected != self.node {
            self.node = shared.selected;
            self.stale = true;
            self.editing = None;
            self.target = None;
            if let Some(view) = &mut self.view {
                view.list.rewind();
            }
        }
        self.stale |= shared.page_changed;
        // Hidden, it reads nothing: the page goes to the frame thread for
        // its rules (M7.1). It reads them when it shows.
        if shared.active != TITLE {
            return;
        }
        let reveal = shared.reveal.take();
        if self.stale || reveal.is_some() {
            self.read(page);
            self.stale = false;
        }
        if let Some(property) = reveal {
            self.target = self.giving(&property);
            self.reveal = self.target.is_some();
        }
    }

    fn show(&mut self, own: &mut App) {
        // A failure here is DevTools' own document, which it never takes
        // apart: there is nothing to do but try again at the next turn.
        let _ = self.paint(own);
    }

    fn reset(&mut self) {
        self.node = None;
        self.rules.clear();
        self.editing = None;
        self.target = None;
        self.stale = true;
    }
}

impl Styles {
    /// Styles for a DevTools window `height` tall: the rules fill it below
    /// the toolbar and the states' bar.
    pub(crate) fn new(height: u32) -> Self {
        Self {
            guess: height as f32 - TOOLBAR - STATES_BAR,
            ..Self::default()
        }
    }

    /// Read the node's rules and forced states from the page.
    fn read(&mut self, page: &mut Context) {
        self.rules.clear();
        self.forced.clear();
        self.message = None;
        let Some(node) = self.node else {
            self.message = Some("Select an element to see its styles.");
            return;
        };
        match page.kind(node) {
            Ok(NodeKind::Element) => {}
            Ok(_) => {
                self.message = Some("Only an element has styles.");
                return;
            }
            Err(_) => {
                self.message = Some("The element is gone.");
                return;
            }
        }
        self.forced = page.forced_states(node).unwrap_or_default();
        match rules(page, node) {
            Ok(rules) => self.rules = rules,
            Err(_) => self.message = Some("The element is not displayed: it has no style."),
        }
    }

    /// The declaration that gives the element `property`, the strongest:
    /// its rule and place.
    fn giving(&self, property: &str) -> Option<(usize, usize)> {
        self.rules.iter().enumerate().find_map(|(at, rule)| {
            let found = rule
                .declarations
                .iter()
                .position(|d| d.gives.iter().any(|name| physical(name) == property))?;
            Some((at, found))
        })
    }

    /// The rows the rules make, with the editor and the target.
    fn lines(&self) -> Vec<Line> {
        if let Some(message) = self.message {
            return vec![Line::Message(message)];
        }
        let mut lines = Vec::new();
        for (r, rule) in self.rules.iter().enumerate() {
            lines.push(Line::Header {
                selector: rule.selector.clone(),
                source: rule.source.clone(),
            });
            for (at, declaration) in rule.declarations.iter().enumerate() {
                lines.push(Line::Declaration {
                    rule: r,
                    at,
                    declaration: declaration.clone(),
                    target: self.target == Some((r, at)),
                });
            }
            lines.push(Line::Close { rule: r });
        }
        lines
    }

    fn paint(&mut self, own: &mut App) -> Result<(), Status> {
        let lines = self.lines();
        let Some(view) = &mut self.view else {
            return Ok(());
        };
        if view.shown_forced.as_ref() != Some(&self.forced) {
            for ((state, _), node) in STATES.iter().zip(&view.states) {
                let class = if self.forced.contains(state) {
                    "state on"
                } else {
                    "state"
                };
                own.set_attr(*node, "class", class)?;
            }
            view.shown_forced = Some(self.forced.clone());
        }
        view.list.resize(own, lines.len())?;
        view.slots.resize_with(lines.len(), Slot::default);
        for ((row, slot), line) in view.list.rows.iter().zip(&mut view.slots).zip(&lines) {
            if slot.shown.as_ref() != Some(line) {
                paint(own, *row, slot, line, &self.rules)?;
                slot.shown = Some(line.clone());
            }
        }
        if std::mem::take(&mut self.reveal)
            && let Some(at) = lines
                .iter()
                .position(|line| matches!(line, Line::Declaration { target: true, .. }))
        {
            view.list.reveal(at);
        }
        view.list.show(own)?;
        self.place_field(own, &lines)
    }

    /// Lay the field over what is edited, as the last frame placed it: a
    /// value, or the closing line of a rule that takes a new declaration.
    /// It takes the focus and what it edits when the editing starts.
    fn place_field(&mut self, own: &mut App, lines: &[Line]) -> Result<(), Status> {
        let Some(view) = &self.view else {
            return Ok(());
        };
        let over = self.editing.and_then(|editing| {
            let at = lines.iter().position(|line| match (editing, line) {
                (Editing::Value { rule, at }, Line::Declaration { rule: r, at: a, .. }) => {
                    rule == *r && at == *a
                }
                (Editing::Add { rule }, Line::Close { rule: r }) => rule == *r,
                _ => false,
            })?;
            let part = match editing {
                Editing::Value { .. } => view.slots[at].value?,
                Editing::Add { .. } => view.list.rows[at],
            };
            Some((editing, own.node_box(part).ok()?))
        });
        let Some((editing, part)) = over else {
            if self.shown_place != Some(OFF_SCREEN) {
                own.set_style_property(view.field, "left", &format!("{}px", OFF_SCREEN.0))?;
                self.shown_place = Some(OFF_SCREEN);
            }
            self.shown_editing = None;
            self.editing = None;
            return Ok(());
        };
        // A new declaration goes where the declarations start.
        let left = match editing {
            Editing::Value { .. } => part.x,
            Editing::Add { .. } => part.x + DECLARATION_INDENT,
        };
        if self.shown_place != Some((left, part.y)) {
            own.set_style_property(view.field, "left", &format!("{left}px"))?;
            own.set_style_property(view.field, "top", &format!("{}px", part.y))?;
            self.shown_place = Some((left, part.y));
        }
        if self.shown_editing != Some(editing) {
            let value = match editing {
                Editing::Value { rule, at } => {
                    let d = &self.rules[rule].declarations[at];
                    if d.important {
                        format!("{} !important", d.value)
                    } else {
                        d.value.clone()
                    }
                }
                Editing::Add { .. } => String::new(),
            };
            own.set_value(view.field, &value)?;
            own.focus(view.field)?;
            self.shown_editing = Some(editing);
        }
        Ok(())
    }

    /// A click in the panel at `target`, a node of DevTools' document.
    fn click(&mut self, own: &Context, page: &mut Context, shared: &mut Shared, target: Node) {
        let Some(view) = &self.view else {
            return;
        };
        let mut at = Some(target);
        while let Some(node) = at {
            if let Some(index) = view.states.iter().position(|state| *state == node) {
                self.force(page, shared, STATES[index].0);
                return;
            }
            if let Some(index) = view.list.rows.iter().position(|row| *row == node) {
                let slot = &view.slots[index];
                let on = |part: Option<Node>| {
                    let mut up = Some(target);
                    while let Some(n) = up {
                        if Some(n) == part {
                            return true;
                        }
                        if n == node {
                            return false;
                        }
                        up = own.parent(n).ok().flatten();
                    }
                    false
                };
                match slot.shown.clone() {
                    Some(Line::Declaration { rule, at, .. }) if on(slot.check) => {
                        self.toggle(page, rule, at);
                    }
                    Some(Line::Declaration { rule, at, .. }) if on(slot.value) => {
                        self.editing = Some(Editing::Value { rule, at });
                    }
                    Some(Line::Close { rule }) if self.rules[rule].place.is_some() => {
                        self.editing = Some(Editing::Add { rule });
                    }
                    _ => {}
                }
                return;
            }
            at = own.parent(node).ok().flatten();
        }
    }

    /// Force `state` on the node, or let it go.
    fn force(&mut self, page: &mut Context, shared: &mut Shared, state: ForcedState) {
        let Some(node) = self.node else {
            return;
        };
        let on = !self.forced.contains(&state);
        if page.force_state(node, state, on).is_err() {
            return;
        }
        if on {
            shared.forced.push((node, state));
            self.forced.push(state);
        } else {
            shared.forced.retain(|forced| *forced != (node, state));
            self.forced.retain(|forced| *forced != state);
        }
        self.stale = true;
    }

    /// Disable declaration `at` of rule `rule`, or enable it again.
    fn toggle(&mut self, page: &mut Context, rule: usize, at: usize) {
        self.change(page, rule, at, |text, written| {
            if written.disabled {
                source::enable(text, written)
            } else {
                source::disable(text, written)
            }
        });
    }

    /// Edit the text of declaration `at` of rule `rule` with `edit`.
    fn change(
        &mut self,
        page: &mut Context,
        rule: usize,
        at: usize,
        edit: impl FnOnce(&str, &source::Written) -> String,
    ) {
        let (Some(node), Some(rule)) = (self.node, self.rules.get(rule)) else {
            return;
        };
        let (Some(place), Some(declaration)) = (&rule.place, rule.declarations.get(at)) else {
            return;
        };
        let Some(index) = declaration.written else {
            return;
        };
        let Some((text, block)) = text_of(page, node, place) else {
            return;
        };
        if let Some(found) = source::declarations(&text, block).get(index) {
            let _ = write(page, node, place, &edit(&text, found));
            self.stale = true;
        }
    }

    /// A key at DevTools' `target`: in the editor's field, Enter writes
    /// what it holds and Escape leaves it.
    fn key(&mut self, own: &Context, page: &mut Context, target: Node, key: &Key) {
        if self.view.as_ref().map(|view| view.field) != Some(target) {
            return;
        }
        match key {
            Key::Escape => self.editing = None,
            Key::Enter => {
                let typed = own.value(target).ok().flatten().unwrap_or_default();
                let typed = typed.trim();
                match self.editing.take() {
                    Some(Editing::Value { rule, at }) => {
                        self.change(page, rule, at, |text, written| {
                            if typed.is_empty() {
                                // Chrome's way to remove one.
                                source::replace(text, written.span.clone(), "")
                            } else {
                                source::replace(text, written.value_span.clone(), typed)
                            }
                        });
                    }
                    Some(Editing::Add { rule }) => self.add(page, rule, typed),
                    None => {}
                }
            }
            _ => {}
        }
    }

    /// Add `typed`, a `name: value` declaration, at the end of rule `rule`.
    fn add(&mut self, page: &mut Context, rule: usize, typed: &str) {
        let (Some(node), Some(rule)) = (self.node, self.rules.get(rule)) else {
            return;
        };
        let Some(place) = &rule.place else {
            return;
        };
        if source::declarations(typed, 0..typed.len()).is_empty() {
            return;
        }
        if let Some((text, block)) = text_of(page, node, place) {
            let _ = write(page, node, place, &source::add(&text, block, typed));
            self.stale = true;
        }
    }

    /// The wheel at `x`, `y` turned by `dy`: whether it was over the
    /// rules, which scroll by it then.
    pub(crate) fn wheel(&mut self, own: &App, x: f32, y: f32, dy: f32) -> bool {
        self.view
            .as_mut()
            .is_some_and(|view| view.list.wheel(own, x, y, dy))
    }
}

/// Listen to the panel: clicks on its bar and rules, keys in its editor.
pub(crate) fn listen(own: &mut App, root: Node, tool: &Rc<RefCell<Tool>>) -> Result<(), Status> {
    let clicked = Rc::clone(tool);
    own.on_with_owner(root, EventKind::Click, move |own, page, event| {
        if let Some(session) = clicked.borrow_mut().session() {
            session
                .styles
                .click(own, page, &mut session.shared, event.target);
        }
    })?;
    let typed = Rc::clone(tool);
    own.on_with_owner(root, EventKind::KeyDown, move |own, page, event| {
        if let (Some(session), Some(key)) = (typed.borrow_mut().session(), &event.key) {
            session.styles.key(own, page, event.target, key);
        }
    })?;
    Ok(())
}

/// `node`'s rules as Styles shows them, the strongest first; the `style`
/// attribute's rule always, as Chrome shows `element.style`, empty when
/// the element has no attribute.
fn rules(page: &mut Context, node: Node) -> Result<Vec<Rule>, Status> {
    let matched = page.matched_rules(node)?;
    let sheets = page.query_all(None, "style").unwrap_or_default();
    let mut rules = Vec::with_capacity(matched.len() + 1);
    if !matched
        .iter()
        .any(|rule| matches!(rule.origin, RuleOrigin::StyleAttribute))
    {
        rules.push(Rule {
            selector: "element.style".to_owned(),
            source: String::new(),
            place: Some(Place::Attribute),
            declarations: Vec::new(),
        });
    }
    for rule in &matched {
        let (header, source, place) = origin(&rule.origin, &sheets);
        let declarations = match &place {
            Some(place) => written(page, node, place, &rule.declarations),
            None => listed(&rule.declarations),
        };
        rules.push(Rule {
            selector: rule.selector.clone().unwrap_or_else(|| header.to_owned()),
            source,
            place,
            declarations,
        });
    }
    Ok(rules)
}

/// What a rule's origin makes of it: the header of a rule without a
/// selector, the source its header names, and where its text is if
/// DevTools edits it. Every kind of origin is named here, and only here.
fn origin(origin: &RuleOrigin, sheets: &[Node]) -> (&'static str, String, Option<Place>) {
    match origin {
        RuleOrigin::UserAgent { .. } => ("", "user agent stylesheet".to_owned(), None),
        RuleOrigin::Style {
            element,
            line,
            column,
        } => {
            let label = match sheets.iter().position(|sheet| sheet == element) {
                Some(at) if sheets.len() > 1 => format!("<style> {}:{line}", at + 1),
                _ => format!("<style>:{line}"),
            };
            let place = Place::Sheet {
                element: *element,
                line: *line,
                column: *column,
            };
            ("", label, Some(place))
        }
        // The sheet's text is the host's, not the page's: shown, not
        // edited. Chrome names the file by its last segment.
        RuleOrigin::Linked { href, line, .. } => {
            let href = href.split('#').next().unwrap_or_default();
            let file = href.rsplit('/').next().unwrap_or(href);
            ("", format!("{file}:{line}"), None)
        }
        RuleOrigin::StyleAttribute => ("element.style", String::new(), Some(Place::Attribute)),
        RuleOrigin::Presentational => ("presentational hints", String::new(), None),
        RuleOrigin::Animation => ("animation", String::new(), None),
    }
}

/// The declarations of a rule as its text at `place` writes them, each
/// mapped to the `matched` declarations it sets. The text is read from
/// its end: within a block a later declaration of a longhand takes it
/// from an earlier one, which the engine keeps only once.
fn written(
    page: &Context,
    node: Node,
    place: &Place,
    matched: &[MatchedDeclaration],
) -> Vec<Declaration> {
    let Some((text, block)) = text_of(page, node, place) else {
        return listed(matched);
    };
    let mut claimed = vec![false; matched.len()];
    let mut shown = Vec::new();
    for (index, written) in source::declarations(&text, block).iter().enumerate().rev() {
        let mut gives = Vec::new();
        let state = if written.disabled {
            State::Disabled
        } else if let Ok(longhands) = page.longhands(&written.name) {
            let mine: Vec<usize> = (0..matched.len())
                .filter(|at| {
                    !claimed[*at]
                        && matched[*at].important == written.important
                        && longhands.contains(&matched[*at].name)
                })
                .collect();
            for at in &mine {
                claimed[*at] = true;
            }
            gives = mine
                .iter()
                .filter(|at| !matched[**at].overridden)
                .map(|at| matched[*at].name.clone())
                .collect();
            if !gives.is_empty() {
                State::Active
            } else if mine.is_empty() && !matched.iter().any(|d| longhands.contains(&d.name)) {
                // Nothing of it reached the engine: a value it refuses.
                State::Invalid
            } else {
                State::Overridden
            }
        } else {
            State::Invalid
        };
        shown.push(Declaration {
            name: written.name.clone(),
            value: written.value.clone(),
            important: written.important,
            state,
            written: Some(index),
            gives,
        });
    }
    shown.reverse();
    shown
}

/// The declarations of a rule as the matched rule lists them: a rule
/// without text DevTools edits.
fn listed(matched: &[MatchedDeclaration]) -> Vec<Declaration> {
    matched
        .iter()
        .map(|d| Declaration {
            name: d.name.clone(),
            value: d.value.clone(),
            important: d.important,
            state: if d.overridden {
                State::Overridden
            } else {
                State::Active
            },
            written: None,
            gives: if d.overridden {
                Vec::new()
            } else {
                vec![d.name.clone()]
            },
        })
        .collect()
}

/// The text a rule at `place` is written in, and the range of its block.
fn text_of(page: &Context, node: Node, place: &Place) -> Option<(String, Range<usize>)> {
    match place {
        Place::Sheet {
            element,
            line,
            column,
        } => {
            let text = page.text(*element).ok()?;
            let block = source::block(&text, source::offset(&text, *line, *column)?)?;
            Some((text, block))
        }
        Place::Attribute => {
            let text = page.attr(node, "style").ok()?.unwrap_or_default();
            let all = 0..text.len();
            Some((text, all))
        }
    }
}

/// Write `text` where the rule at `place` is: a change of the page like
/// any other (p1-contract §8.1).
fn write(page: &mut Context, node: Node, place: &Place, text: &str) -> Result<(), Status> {
    match place {
        Place::Sheet { element, .. } => page.set_text(*element, text),
        Place::Attribute => page.set_attr(node, "style", text),
    }
}

/// The physical property a logical longhand sets in a horizontal,
/// left-to-right writing mode, Erk's only one (`css-support.md`: vertical
/// writing modes are not planned, `direction` later): `margin-block-start`
/// sets `margin-top`.
fn physical(name: &str) -> String {
    let name = name
        .replace("block-start", "top")
        .replace("block-end", "bottom")
        .replace("inline-start", "left")
        .replace("inline-end", "right");
    match name.strip_prefix("inset-") {
        Some(side) => side.to_owned(),
        None => name,
    }
}

/// Make row `row` show `line`.
fn paint(
    own: &mut Context,
    row: Node,
    slot: &mut Slot,
    line: &Line,
    rules: &[Rule],
) -> Result<(), Status> {
    own.set_text(row, "")?;
    slot.check = None;
    slot.value = None;
    match line {
        Line::Message(message) => {
            own.set_attr(row, "class", "line message")?;
            own.set_text(row, message)?;
        }
        Line::Header { selector, source } => {
            own.set_attr(row, "class", "line header")?;
            span(own, row, "selector", selector)?;
            let brace = own.create_text(" {");
            own.append(row, brace)?;
            if !source.is_empty() {
                span(own, row, "source", source)?;
            }
        }
        Line::Declaration {
            rule,
            declaration: d,
            target,
            ..
        } => {
            let class = if *target {
                "line declaration target"
            } else {
                "line declaration"
            };
            own.set_attr(row, "class", class)?;
            let editable = rules[*rule].place.is_some();
            if editable {
                let class = if d.state == State::Disabled {
                    "check"
                } else {
                    "check on"
                };
                slot.check = Some(span(own, row, class, "")?);
            } else {
                span(own, row, "nocheck", "")?;
            }
            let body = own.create_element("span")?;
            let class = match d.state {
                State::Active => "body",
                State::Overridden => "body struck",
                State::Disabled => "body struck disabled",
                State::Invalid => "body struck invalid",
            };
            own.set_attr(body, "class", class)?;
            own.append(row, body)?;
            span(own, body, "name", &d.name)?;
            let colon = own.create_text(": ");
            own.append(body, colon)?;
            let value = if d.important {
                format!("{} !important", d.value)
            } else {
                d.value.clone()
            };
            let shown = span(own, body, "value", &value)?;
            if editable {
                slot.value = Some(shown);
            }
            let end = own.create_text(";");
            own.append(body, end)?;
            if d.state != State::Active {
                // A line through it: Erk draws no text-decoration yet.
                span(own, body, "strike", "")?;
            }
        }
        Line::Close { .. } => {
            own.set_attr(row, "class", "line close")?;
            own.set_text(row, "}")?;
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::physical;

    #[test]
    fn a_logical_longhand_sets_its_physical_side() {
        assert_eq!(physical("margin-block-start"), "margin-top");
        assert_eq!(physical("padding-inline-end"), "padding-right");
        assert_eq!(physical("border-block-end-width"), "border-bottom-width");
        assert_eq!(physical("inset-inline-start"), "left");
        assert_eq!(physical("color"), "color");
    }
}
