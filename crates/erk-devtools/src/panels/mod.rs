//! DevTools' panels, one module each, a tab each (M7 plan, decision 8:
//! Chrome's names). M7.2 brings Elements; Styles, Computed and Layout
//! (M7.3), and Events, Performance, Console, Resources and Accessibility
//! (M7.4) come as modules of their own beside it.

use erk::{App, Context, ForcedState, Node, Status};

pub(crate) mod accessibility;
pub(crate) mod computed;
pub(crate) mod console;
pub(crate) mod elements;
pub(crate) mod events;
pub(crate) mod layout;
pub(crate) mod lines;
pub(crate) mod list;
pub(crate) mod monitors;
pub(crate) mod performance;
pub(crate) mod resources;
mod source;
pub(crate) mod styles;

/// What every panel does, turn after turn: follow the page, then show it.
pub(crate) trait Panel {
    /// Its tab's title.
    fn title(&self) -> &'static str;

    /// Build its part of DevTools' document inside `root`, its panel.
    fn mount(&mut self, own: &mut Context, root: Node) -> Result<(), Status>;

    /// After the page's turn, read what it shows of the page. `changed`:
    /// the page changed what DevTools shows of it (its tree, a text, an
    /// attribute) since the last turn, or it is a new document.
    fn follow(&mut self, page: &mut Context, shared: &mut Shared, changed: bool);

    /// Show what it followed in DevTools' document, before DevTools' turn
    /// paints it.
    fn show(&mut self, own: &mut App);

    /// The page has a new document: nothing it showed is left.
    fn reset(&mut self);
}

/// What the panels share: the selection, and what DevTools did to the
/// page, so that closing takes it back.
#[derive(Debug, Default)]
pub(crate) struct Shared {
    /// The node selected: in the tree, or picked on the page.
    pub(crate) selected: Option<Node>,
    /// Picked on the page, or selected in another panel, since the last
    /// turn: Elements goes to it.
    pub(crate) picked: Option<Node>,
    /// DevTools started the pick mode, and it has not ended.
    pub(crate) picking: bool,
    /// DevTools highlighted a node on the page.
    pub(crate) highlighted: bool,
    /// A panel asks for the panel of this title to show (Events sends the
    /// user to Elements).
    pub(crate) show: Option<&'static str>,
    /// The title of the panel shown.
    pub(crate) active: &'static str,
    /// The page recorded a change of any kind since the last turn, or it
    /// keeps no records: what a panel read of it may be out of date.
    pub(crate) page_changed: bool,
    /// The states DevTools forced on the page's elements, to let go of
    /// when it closes.
    pub(crate) forced: Vec<(Node, ForcedState)>,
    /// A property whose declaration Styles shows next: Computed jumps to
    /// the rule that gives its value.
    pub(crate) reveal: Option<String>,
}
