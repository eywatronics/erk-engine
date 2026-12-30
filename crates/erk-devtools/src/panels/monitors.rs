//! The panels that watch the page rather than edit it (M7.4): Events,
//! Performance, Console, Resources and Accessibility. The first four read
//! the records DevTools keeps while it is open (p1-contract §8.1), the
//! last the accessibility tree of the page's last frame (M5.11). They
//! come as one group so that DevTools' frame registers them in one place;
//! each is a [`Panel`] of its own.

use std::cell::RefCell;
use std::rc::Rc;

use erk::{App, Context, EventKind, Node, NodeKind, Status};

use super::accessibility::Accessibility;
use super::console::Console;
use super::events::Events;
use super::performance::Performance;
use super::resources::Resources;
use super::{Panel, Shared};
use crate::{Session, Tool};

/// The group, in the order of their tabs.
pub(crate) struct Monitors {
    pub(crate) events: Events,
    pub(crate) performance: Performance,
    pub(crate) console: Console,
    pub(crate) resources: Resources,
    pub(crate) accessibility: Accessibility,
}

impl Monitors {
    /// The panels, their tab's height guessed from DevTools' window: the
    /// lists' height before its first frame says it.
    pub(crate) fn new(window: (u32, u32)) -> Self {
        Self {
            events: Events::new(window),
            performance: Performance::new(window),
            console: Console::new(window),
            resources: Resources::new(window),
            accessibility: Accessibility::new(window),
        }
    }

    fn panels(&mut self) -> [&mut dyn Panel; 5] {
        [
            &mut self.events,
            &mut self.performance,
            &mut self.console,
            &mut self.resources,
            &mut self.accessibility,
        ]
    }

    pub(crate) fn titles(&mut self) -> Vec<&'static str> {
        self.panels().iter().map(|panel| panel.title()).collect()
    }

    /// Build each panel in its own of `roots`, in order.
    pub(crate) fn mount(&mut self, own: &mut Context, roots: &[Node]) -> Result<(), Status> {
        for (panel, root) in self.panels().into_iter().zip(roots) {
            panel.mount(own, *root)?;
        }
        Ok(())
    }

    /// Only the panel on screen reads the page: the accessibility tree
    /// alone takes longer than a frame of a large page (B22). The records
    /// keep what the others miss, and they read it when they show.
    pub(crate) fn follow(&mut self, page: &mut Context, shared: &mut Shared, changed: bool) {
        for panel in self.panels() {
            if panel.title() == shared.active {
                panel.follow(page, shared, changed);
            }
        }
    }

    pub(crate) fn show(&mut self, own: &mut App) {
        for panel in self.panels() {
            panel.show(own);
        }
    }

    /// The wheel at `x`, `y` turned by `dy`: whether a list of the panel
    /// on screen was under it, which scrolls then. A hidden panel has no
    /// box, so only the one on screen can take it.
    pub(crate) fn wheel(&mut self, own: &App, x: f32, y: f32, dy: f32) -> bool {
        self.events.list.wheel(own, x, y, dy)
            || self.performance.list.wheel(own, x, y, dy)
            || self.console.list.wheel(own, x, y, dy)
            || self.resources.list.wheel(own, x, y, dy)
            || self.accessibility.list.wheel(own, x, y, dy)
    }
}

/// Listen to what the user does in the panels: a click on a node selects
/// it, in Performance a bar shows its frame, in Console a level filters.
pub(crate) fn listen(
    own: &mut App,
    monitors: &Monitors,
    tool: &Rc<RefCell<Tool>>,
) -> Result<(), Status> {
    let lists = [
        monitors.events.list.node(),
        monitors.performance.list.node(),
        monitors.console.list.node(),
        monitors.resources.list.node(),
        monitors.accessibility.list.node(),
    ];
    for (at, list) in lists.into_iter().enumerate() {
        let list = list.ok_or(Status::NotFound)?;
        let clicked = Rc::clone(tool);
        own.on_with_owner(list, erk::EventKind::Click, move |own, page, event| {
            let mut borrowed = clicked.borrow_mut();
            let Some(Session {
                monitors, shared, ..
            }) = borrowed.session()
            else {
                return;
            };
            let list = match at {
                0 => &monitors.events.list,
                1 => &monitors.performance.list,
                2 => &monitors.console.list,
                3 => &monitors.resources.list,
                _ => &monitors.accessibility.list,
            };
            let Some((_, Some(node))) = list.hit(own, event.target) else {
                return;
            };
            if !select(page, shared, node) {
                return;
            }
            // Events sends the user to Elements (M7 plan, M7.4); the other
            // panels stay and show the node they selected. Performance
            // stays on the frame it was explaining, though the node's
            // highlight paints a newer one.
            match at {
                0 => shared.show = Some("Elements"),
                1 => monitors.performance.pin(),
                _ => {}
            }
        })?;
    }
    let timeline = monitors.performance.timeline().ok_or(Status::NotFound)?;
    let clicked = Rc::clone(tool);
    own.on(timeline, EventKind::Click, move |own, event| {
        if let Some(session) = clicked.borrow_mut().session() {
            session.monitors.performance.click(own, event.target);
        }
    })?;
    for (level, button) in monitors.console.buttons() {
        let clicked = Rc::clone(tool);
        own.on(button, EventKind::Click, move |_, _| {
            if let Some(session) = clicked.borrow_mut().session() {
                session.monitors.console.toggle(level);
            }
        })?;
    }
    Ok(())
}

/// Select the page's `node`, highlight it, and have Elements go to it, as
/// a pick on the page does; whether it is still on the page. One gone
/// since the last frame changes nothing (p1-contract §8.1).
pub(crate) fn select(page: &mut Context, shared: &mut Shared, node: Node) -> bool {
    if page.highlight(Some(node)).is_err() {
        return false;
    }
    shared.selected = Some(node);
    shared.highlighted = true;
    shared.picked = Some(node);
    true
}

/// How a row names the page's `node`, as Chrome's console does: an
/// element by its tag, id and classes (`div#list.x`), a text by what it
/// says, a node gone as gone.
pub(crate) fn describe(page: &Context, node: Node) -> String {
    match page.kind(node) {
        Ok(NodeKind::Element) => {
            let mut name = page.tag(node).ok().flatten().unwrap_or_default();
            if let Ok(Some(id)) = page.attr(node, "id")
                && !id.is_empty()
            {
                name.push('#');
                name.push_str(&id);
            }
            if let Ok(Some(classes)) = page.attr(node, "class") {
                for class in classes.split_whitespace() {
                    name.push('.');
                    name.push_str(class);
                }
            }
            name
        }
        Ok(NodeKind::Text) => {
            let text = super::elements::shown(&page.text(node).unwrap_or_default());
            let short: String = text.trim().chars().take(SHORT).collect();
            let cut = if text.trim().chars().count() > SHORT {
                "…"
            } else {
                ""
            };
            format!("\"{short}{cut}\"")
        }
        Ok(NodeKind::Comment) => "<!-- -->".to_owned(),
        Ok(NodeKind::Document) => "#document".to_owned(),
        Ok(NodeKind::Other) => "<!DOCTYPE>".to_owned(),
        Err(_) => "(removed)".to_owned(),
    }
}

/// The most characters a row quotes of a text node.
const SHORT: usize = 24;

/// A time on the host's clock, in seconds.
pub(crate) fn seconds(ns: u64) -> String {
    format!("{:.3} s", ns as f64 / 1e9)
}

/// A duration, in milliseconds.
pub(crate) fn millis(ns: u64) -> String {
    format!("{:.2} ms", ns as f64 / 1e6)
}

/// An event's kind as DOM names it.
pub(crate) fn event_name(kind: EventKind) -> &'static str {
    match kind {
        EventKind::Click => "click",
        EventKind::Input => "input",
        EventKind::Change => "change",
        EventKind::Submit => "submit",
        EventKind::KeyDown => "keydown",
        EventKind::KeyUp => "keyup",
        EventKind::Focus => "focus",
        EventKind::Blur => "blur",
        EventKind::Toggle => "toggle",
        EventKind::BeforeToggle => "beforetoggle",
        EventKind::Cancel => "cancel",
        EventKind::Close => "close",
        EventKind::Command => "command",
    }
}
