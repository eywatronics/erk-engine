//! Events (M7.4): the events Erk sent to the host's subscriptions, oldest
//! first, each with the turn's time on the host's clock, its kind, its
//! target and whether a subscription prevented its default. A click on a
//! target selects it in Elements. The roadmap's panel; Chrome has none of
//! this name.

use erk::{App, Context, Node, Status};

use super::list::{Entry, List, ROW, element};
use super::monitors::{describe, event_name, seconds};
use super::{Panel, Shared};

pub(crate) struct Events {
    pub(crate) list: List,
    height: f32,
}

impl Events {
    pub(crate) fn new(window: (u32, u32)) -> Self {
        Self {
            list: List::new(true),
            height: window.1 as f32,
        }
    }
}

impl Panel for Events {
    fn title(&self) -> &'static str {
        "Events"
    }

    fn mount(&mut self, own: &mut Context, root: Node) -> Result<(), Status> {
        let table = element(own, root, "table")?;
        let head = element(own, table, "columns")?;
        for (class, text) in [("time", "Time"), ("kind", "Type"), ("target", "Target")] {
            let column = own.create_element("span")?;
            own.set_attr(column, "class", class)?;
            let label = own.create_text(text);
            own.append(column, label)?;
            own.append(head, column)?;
        }
        let body = element(own, table, "grow")?;
        self.list.mount(own, body, self.height - 2.0 * ROW)
    }

    fn follow(&mut self, page: &mut Context, _: &mut Shared, _: bool) {
        let Some(records) = page.records() else {
            self.list.read(0, |_| Entry::default());
            return;
        };
        let events = &records.events;
        let page = &*page;
        self.list.read(events.len(), |at| {
            let Some(event) = events.iter().nth(at) else {
                return Entry::default();
            };
            // Timed by the page's turn, before DevTools follows it.
            let time = event.time_ns.map(seconds).unwrap_or_default();
            let entry = Entry::new(if event.prevented { "prevented" } else { "" })
                .span("time", time)
                .span("kind", event_name(event.kind))
                .link(describe(page, event.target), event.target);
            if event.prevented {
                entry.span("note", "default prevented")
            } else {
                entry
            }
        });
    }

    fn show(&mut self, own: &mut App) {
        self.list.show(own);
    }

    fn reset(&mut self) {}
}
