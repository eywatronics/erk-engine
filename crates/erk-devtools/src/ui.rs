//! DevTools' document: its frame (the toolbar with the pick button, the
//! tabs, a panel under each), compiled into the crate.

use std::cell::RefCell;
use std::rc::Rc;

use erk::{App, Context, EventKind, Node, Status};

use crate::Tool;

/// The frame's markup; the style goes where it says `/*STYLE*/`.
const PAGE: &str = include_str!("ui/devtools.html");

/// The frame's style, then each panel's.
const STYLES: [&str; 6] = [
    include_str!("ui/devtools.css"),
    include_str!("ui/elements.css"),
    include_str!("ui/styles.css"),
    include_str!("ui/computed.css"),
    include_str!("ui/layout.css"),
    include_str!("ui/monitors.css"),
];

/// DevTools' document as its app loads it.
pub(crate) fn document() -> String {
    PAGE.replace("/*STYLE*/", &STYLES.concat())
}

/// The nodes of DevTools' frame.
pub(crate) struct Frame {
    /// The pick button.
    pub(crate) pick: Node,
    /// A tab, and a panel under it, for each panel; the active one shows.
    pub(crate) titles: Vec<&'static str>,
    pub(crate) tabs: Vec<Node>,
    pub(crate) panels: Vec<Node>,
    /// Whether the pick button shows the pick mode on.
    shown_picking: bool,
}

impl Frame {
    /// Load DevTools' document into `own`, with a tab and a panel for each
    /// of `titles`; the first is active.
    pub(crate) fn mount(own: &mut Context, titles: &[&'static str]) -> Result<Self, Status> {
        own.load_html(&document());
        let find = |own: &Context, selector| own.query(None, selector)?.ok_or(Status::NotFound);
        let pick = find(own, "#pick")?;
        let tab_bar = find(own, "#tabs")?;
        let panel_area = find(own, "#panels")?;
        let mut tabs = Vec::with_capacity(titles.len());
        let mut panels = Vec::with_capacity(titles.len());
        for title in titles {
            let tab = own.create_element("div")?;
            let label = own.create_text(title);
            own.append(tab, label)?;
            own.append(tab_bar, tab)?;
            tabs.push(tab);
            let panel = own.create_element("div")?;
            own.append(panel_area, panel)?;
            panels.push(panel);
        }
        let mut frame = Self {
            pick,
            titles: titles.to_vec(),
            tabs,
            panels,
            shown_picking: false,
        };
        frame.activate(own, 0)?;
        Ok(frame)
    }

    /// Show panel `index` and mark its tab.
    pub(crate) fn activate(&mut self, own: &mut Context, index: usize) -> Result<(), Status> {
        for (at, (tab, panel)) in self.tabs.iter().zip(&self.panels).enumerate() {
            let active = if at == index { " active" } else { "" };
            own.set_attr(*tab, "class", &format!("tab{active}"))?;
            own.set_attr(*panel, "class", &format!("panel{active}"))?;
        }
        Ok(())
    }

    /// Light the pick button while the pick mode DevTools started is on.
    pub(crate) fn show_picking(&mut self, own: &mut Context, picking: bool) {
        if picking != self.shown_picking {
            let class = if picking { "pick on" } else { "pick" };
            if own.set_attr(self.pick, "class", class).is_ok() {
                self.shown_picking = picking;
            }
        }
    }
}

/// Listen to the frame: the pick button starts or ends the pick mode on
/// the page (M7.1).
pub(crate) fn listen(own: &mut App, frame: &Frame, tool: &Rc<RefCell<Tool>>) -> Result<(), Status> {
    let picking = Rc::clone(tool);
    own.on_with_owner(frame.pick, EventKind::Click, move |_, page, _| {
        let mut borrowed = picking.borrow_mut();
        let Some(session) = borrowed.session() else {
            return;
        };
        if session.shared.picking && page.picking() {
            page.cancel_pick();
            session.shared.picking = false;
            return;
        }
        let picked = Rc::clone(&picking);
        page.pick(move |_, node| {
            if let Some(session) = picked.borrow_mut().session() {
                session.shared.picked = Some(node);
                // The pick mode leaves its node highlighted.
                session.shared.highlighted = true;
            }
        });
        session.shared.picking = true;
    })?;
    // A tab's click shows its panel.
    for (tab, title) in frame.tabs.iter().zip(&frame.titles) {
        let switched = Rc::clone(tool);
        let title = *title;
        own.on_with_owner(*tab, EventKind::Click, move |own, _, _| {
            if let Some(session) = switched.borrow_mut().session() {
                session.activate(own, title);
            }
        })?;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use erk::{App, Config};

    use super::Frame;

    fn own() -> App {
        App::headless(Config {
            width: 300,
            height: 200,
            system_fonts: false,
            ..Config::default()
        })
        .unwrap()
    }

    fn classes(own: &App, nodes: &[erk::Node]) -> Vec<String> {
        nodes
            .iter()
            .map(|node| own.attr(*node, "class").unwrap().unwrap())
            .collect()
    }

    #[test]
    fn a_tab_shows_its_panel_and_only_it() {
        let mut own = own();
        let mut frame = Frame::mount(&mut own, &["Elements", "Second"]).unwrap();
        assert_eq!(classes(&own, &frame.tabs), ["tab active", "tab"]);
        assert_eq!(classes(&own, &frame.panels), ["panel active", "panel"]);
        let titles: Vec<String> = frame
            .tabs
            .iter()
            .map(|tab| own.text(*tab).unwrap())
            .collect();
        assert_eq!(titles, ["Elements", "Second"]);

        frame.activate(&mut own, 1).unwrap();
        assert_eq!(classes(&own, &frame.tabs), ["tab", "tab active"]);
        assert_eq!(classes(&own, &frame.panels), ["panel", "panel active"]);
        own.tick(0);
        assert!(
            own.node_box(frame.panels[0]).is_err(),
            "a hidden panel has no box"
        );
        assert!(own.node_box(frame.panels[1]).is_ok());
    }

    #[test]
    fn the_pick_button_is_lit_only_while_picking() {
        let mut own = own();
        let mut frame = Frame::mount(&mut own, &["Elements"]).unwrap();
        assert_eq!(own.attr(frame.pick, "class").unwrap().unwrap(), "pick");
        frame.show_picking(&mut own, true);
        assert_eq!(own.attr(frame.pick, "class").unwrap().unwrap(), "pick on");
        frame.show_picking(&mut own, false);
        assert_eq!(own.attr(frame.pick, "class").unwrap().unwrap(), "pick");
    }
}
