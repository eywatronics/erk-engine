//! Console (M7.4): the host's log lines ([`erk::App::log`]) and Erk's own
//! warnings (a refused resource, a missing one), whatever the host's log
//! level, oldest first, filtered by level as Chrome's "Default levels"
//! filter them: errors, warnings and info shown, verbose hidden. Not a
//! JavaScript console: Erk runs no script (roadmap).

use erk::{App, Context, LogLevel, Node, Status};

use super::elements::shown;
use super::list::{Entry, List, ROW, element};
use super::{Panel, Shared};

/// The levels, as the filter's buttons name them, in `LogLevel`'s order.
const LEVELS: [(LogLevel, &str, &str); 4] = [
    (LogLevel::Error, "Errors", "error"),
    (LogLevel::Warning, "Warnings", "warning"),
    (LogLevel::Info, "Info", "info"),
    (LogLevel::Debug, "Verbose", "verbose"),
];

pub(crate) struct Console {
    pub(crate) list: List,
    height: f32,
    /// Whether each level of `LEVELS` shows.
    shows: [bool; 4],
    /// The filter's buttons, and whether each shows its level as on.
    buttons: Vec<(Node, Option<bool>)>,
    /// The log's lines that pass the filter, as indices into its ring,
    /// and how many lines the ring had seen (dropped ones too) then.
    passing: Vec<usize>,
    seen: Option<u64>,
}

impl Console {
    pub(crate) fn new(window: (u32, u32)) -> Self {
        Self {
            list: List::new(true),
            height: window.1 as f32,
            shows: [true, true, true, false],
            buttons: Vec::new(),
            passing: Vec::new(),
            seen: None,
        }
    }

    /// The filter's buttons and the level each toggles.
    pub(crate) fn buttons(&self) -> Vec<(LogLevel, Node)> {
        LEVELS
            .iter()
            .zip(&self.buttons)
            .map(|((level, ..), (button, _))| (*level, *button))
            .collect()
    }

    /// Show or hide the lines of `level`.
    pub(crate) fn toggle(&mut self, level: LogLevel) {
        let at = index(level);
        self.shows[at] = !self.shows[at];
        self.seen = None;
    }
}

/// Where `level` is in `LEVELS`.
fn index(level: LogLevel) -> usize {
    match level {
        LogLevel::Error => 0,
        LogLevel::Warning => 1,
        LogLevel::Info => 2,
        LogLevel::Debug => 3,
    }
}

impl Panel for Console {
    fn title(&self) -> &'static str {
        "Console"
    }

    fn mount(&mut self, own: &mut Context, root: Node) -> Result<(), Status> {
        let table = element(own, root, "table")?;
        let bar = element(own, table, "filters")?;
        for (_, name, _) in LEVELS {
            let button = element(own, bar, "filter")?;
            let label = own.create_text(name);
            own.append(button, label)?;
            self.buttons.push((button, None));
        }
        let body = element(own, table, "grow")?;
        self.list.mount(own, body, self.height - 2.0 * ROW)
    }

    fn follow(&mut self, page: &mut Context, _: &mut Shared, _: bool) {
        let Some(records) = page.records() else {
            self.passing.clear();
            self.seen = None;
            self.list.read(0, |_| Entry::default());
            return;
        };
        let log = &records.log;
        let total = log.dropped() + log.len() as u64;
        if self.seen != Some(total) {
            // The ring moved, or the filter changed: which lines pass.
            self.passing = log
                .iter()
                .enumerate()
                .filter(|(_, line)| self.shows[index(line.level)])
                .map(|(at, _)| at)
                .collect();
            self.seen = Some(total);
        }
        let passing = &self.passing;
        self.list.read(passing.len(), |at| {
            let Some(line) = passing.get(at).and_then(|at| log.iter().nth(*at)) else {
                return Entry::default();
            };
            let (_, _, class) = LEVELS[index(line.level)];
            Entry::new(class)
                .span("level", class)
                .span("message", shown(&line.message))
        });
    }

    fn show(&mut self, own: &mut App) {
        for ((button, shown_on), on) in self.buttons.iter_mut().zip(self.shows) {
            if *shown_on != Some(on) {
                let class = if on { "filter on" } else { "filter" };
                if own.set_attr(*button, "class", class).is_ok() {
                    *shown_on = Some(on);
                }
            }
        }
        self.list.show(own);
    }

    fn reset(&mut self) {}
}
