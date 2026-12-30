//! Performance (M7.4): the page's painted frames on a timeline, a bar each
//! whose height is the frame's time and whose colours are its stages
//! (style, layout, display list, raster; measured by `erk`, the core reads
//! no clock); under it the chosen frame's stages and why its nodes became
//! dirty (p2-incremental §3.3). When a node selected in Elements is among
//! them, the chain from it down to the change it started from comes first:
//! "why did node 742 lay out again? Because its child 743 did, because its
//! text changed". The newest frame is chosen until a bar is clicked, or a
//! node of the list, whose highlight paints a frame of its own; a click
//! on the newest bar follows the newest again.

use erk::{App, Cause, CauseRecord, Context, FrameTimings, Node, Status};

use super::list::{Entry, List, element};
use super::monitors::{describe, millis, seconds};
use super::{Panel, Shared};

/// The timeline's height in CSS pixels: `.timeline` in `monitors.css`.
const TIMELINE: f32 = 80.0;
/// A bar's width and the gap after it, in CSS pixels.
const BAR: f32 = 6.0;
const STEP: f32 = 7.0;
/// A frame at 60 Hz: the timeline's least scale, marked by a line.
const BUDGET_NS: u64 = 16_666_667;
/// The stages, bottom to top, as the bars and the rows colour them.
const STAGES: [(&str, &str, &str); 4] = [
    ("style", "Style", "#9a7fe0"),
    ("layout", "Layout", "#6b4fc8"),
    ("paint", "Display list", "#61b764"),
    ("raster", "Raster", "#5b9bd5"),
];

pub(crate) struct Performance {
    pub(crate) list: List,
    height: f32,
    /// The timeline's width, as DevTools' last frame laid it out.
    width: f32,
    view: Option<View>,
    /// The frame the user chose; `None` follows the newest.
    pinned: Option<u64>,
    /// The frame shown, chosen or the newest.
    chosen: Option<u64>,
    /// The bars, oldest first, and where the budget's line is.
    bars: Vec<Bar>,
    budget: f32,
    /// What the list says, and what it was read at: the chosen frame, the
    /// selection and how many causes the page had recorded.
    lines: Vec<Line>,
    read_at: Option<(Option<u64>, Option<Node>, u64)>,
}

/// The timeline's nodes in DevTools' document.
struct View {
    timeline: Node,
    budget: Node,
    slots: Vec<(Node, Option<Bar>)>,
    shown_budget: Option<f32>,
}

/// What a bar shows.
#[derive(Clone, Debug, PartialEq)]
struct Bar {
    frame: u64,
    height: f32,
    /// The stages' colours, stacked.
    background: String,
    selected: bool,
}

/// A line of the list, made an entry only when it is on screen.
#[derive(Clone, Debug, PartialEq)]
enum Line {
    Head(String),
    Stage(&'static str, &'static str, u64),
    Cause(CauseRecord, u32),
    Note(&'static str),
}

impl Performance {
    pub(crate) fn new(window: (u32, u32)) -> Self {
        Self {
            list: List::new(false),
            height: window.1 as f32,
            width: window.0 as f32,
            view: None,
            pinned: None,
            chosen: None,
            bars: Vec::new(),
            budget: 0.0,
            lines: Vec::new(),
            read_at: None,
        }
    }

    /// The timeline in DevTools' document, which a click on a bar lands
    /// in.
    pub(crate) fn timeline(&self) -> Option<Node> {
        self.view.as_ref().map(|view| view.timeline)
    }

    /// Stay on the frame shown, as a click on its bar would.
    pub(crate) fn pin(&mut self) {
        self.pinned = self.chosen;
    }

    /// A click at `target` in the timeline: a bar chooses its frame, the
    /// newest follows the newest.
    pub(crate) fn click(&mut self, own: &Context, target: Node) {
        let Some(view) = &self.view else {
            return;
        };
        let mut at = Some(target);
        while let Some(node) = at {
            if let Some(Some(bar)) = view
                .slots
                .iter()
                .find(|(slot, _)| *slot == node)
                .map(|(_, bar)| bar)
            {
                let newest = self.bars.last().map(|bar| bar.frame);
                self.pinned = (newest != Some(bar.frame)).then_some(bar.frame);
                return;
            }
            at = own.parent(node).ok().flatten();
        }
    }

    /// The bars for `frames`, the newest that fit, and the chosen frame.
    fn read_bars(&mut self, frames: &[FrameTimings], chosen: u64) {
        let fit = ((self.width / STEP).floor() as usize).max(1);
        let shown = &frames[frames.len().saturating_sub(fit)..];
        let scale = shown.iter().map(total).max().unwrap_or(0).max(BUDGET_NS) as f32;
        self.budget = (TIMELINE * (1.0 - BUDGET_NS as f32 / scale)).round();
        self.bars = shown
            .iter()
            .map(|timings| {
                let height = (total(timings) as f32 / scale * TIMELINE).round().max(1.0);
                Bar {
                    frame: timings.frame,
                    height,
                    background: gradient(timings),
                    selected: timings.frame == chosen,
                }
            })
            .collect();
    }

    /// The list's lines for frame `timings`, whose causes are among
    /// `causes`, with the chain of `selected` first when it has one.
    fn read_lines(
        &mut self,
        timings: &FrameTimings,
        causes: &[CauseRecord],
        selected: Option<Node>,
    ) {
        let mut lines = vec![Line::Head(format!(
            "Frame {} at {}",
            timings.frame,
            seconds(timings.time_ns)
        ))];
        let stages = [
            timings.style_ns,
            timings.layout_ns,
            timings.display_list_ns,
            timings.raster_ns,
        ];
        for ((class, name, _), ns) in STAGES.iter().zip(stages) {
            lines.push(Line::Stage(class, name, ns));
        }
        lines.push(Line::Stage("", "Total", total(timings)));
        let own: Vec<CauseRecord> = causes
            .iter()
            .filter(|record| record.frame == timings.frame)
            .copied()
            .collect();
        if let Some(selected) = selected
            && own.iter().any(|record| record.node == selected)
        {
            lines.push(Line::Note("why"));
            lines.extend(chain(&own, selected));
        }
        if own.is_empty() {
            lines.push(Line::Note("none"));
        } else {
            lines.push(Line::Head(format!("{} changes", own.len())));
            lines.extend(own.iter().map(|record| Line::Cause(*record, 1)));
        }
        self.lines = lines;
    }
}

/// A frame's whole time.
fn total(timings: &FrameTimings) -> u64 {
    timings.style_ns + timings.layout_ns + timings.display_list_ns + timings.raster_ns
}

/// A bar's background: its stages stacked from the bottom, each as tall
/// as its share of the frame.
fn gradient(timings: &FrameTimings) -> String {
    let all = total(timings).max(1) as f64;
    let stages = [
        timings.style_ns,
        timings.layout_ns,
        timings.display_list_ns,
        timings.raster_ns,
    ];
    let mut from = 0.0;
    let mut stops = Vec::with_capacity(4);
    for ((_, _, colour), ns) in STAGES.iter().zip(stages) {
        let to = from + ns as f64 / all * 100.0;
        stops.push(format!("{colour} {from:.1}% {to:.1}%"));
        from = to;
    }
    format!("linear-gradient(to top, {})", stops.join(", "))
}

/// Why `node` became dirty in a frame of `causes`: its records, then its
/// child's when it laid out again because of a child, down to the change
/// it started from. A step deeper each.
fn chain(causes: &[CauseRecord], node: Node) -> Vec<Line> {
    let mut lines = Vec::new();
    let mut at = Some(node);
    let mut depth = 1;
    while let Some(node) = at.take() {
        for record in causes.iter().filter(|record| record.node == node) {
            lines.push(Line::Cause(*record, depth));
            if let Cause::ChildLayout(child) = record.cause {
                at = Some(child);
            }
        }
        depth += 1;
        // A frame explains each node once: the chain ends.
        if lines.len() > causes.len() {
            break;
        }
    }
    lines
}

/// What a cause says after the node.
fn cause_text(cause: Cause) -> &'static str {
    match cause {
        Cause::Text => "text changed",
        Cause::Attribute => "attribute changed",
        Cause::Class => "class changed",
        Cause::InlineStyle => "inline style changed",
        Cause::Value => "value changed",
        Cause::State => "checked or selected",
        Cause::Children => "children changed",
        Cause::Style => "computed style changed",
        Cause::TopLayer => "joined or left the top layer",
        Cause::ChildLayout(_) => "laid out again because of",
        Cause::Viewport => "viewport changed",
        Cause::Resource => "a resource arrived",
    }
}

/// `line` as the list shows it.
fn entry(page: &Context, line: &Line, selected: Option<Node>) -> Entry {
    match line {
        Line::Head(text) => Entry::new("head").span("", text.clone()),
        Line::Note("why") => {
            let node = selected
                .map(|node| describe(page, node))
                .unwrap_or_default();
            Entry::new("head").span("", format!("Why {node} changed"))
        }
        Line::Note(_) => Entry::new("note").span("", "No node became dirty in this frame"),
        Line::Stage(class, name, ns) => {
            let swatch = match *class {
                "" => "swatch",
                "style" => "swatch stage-style",
                "layout" => "swatch stage-layout",
                "paint" => "swatch stage-paint",
                _ => "swatch stage-raster",
            };
            Entry::new("")
                .indent(1)
                .span(swatch, "")
                .span("stage", *name)
                .span("ms", millis(*ns))
        }
        Line::Cause(record, depth) => {
            let entry = Entry::new(if Some(record.node) == selected {
                "selected"
            } else {
                ""
            })
            .indent(*depth)
            .node(record.node)
            .link(describe(page, record.node), record.node)
            .span("cause", cause_text(record.cause));
            match record.cause {
                Cause::ChildLayout(child) => entry.link(describe(page, child), child),
                _ => entry,
            }
        }
    }
}

impl Panel for Performance {
    fn title(&self) -> &'static str {
        "Performance"
    }

    fn mount(&mut self, own: &mut Context, root: Node) -> Result<(), Status> {
        let table = element(own, root, "table")?;
        let timeline = element(own, table, "timeline")?;
        let budget = element(own, timeline, "budget")?;
        let body = element(own, table, "grow")?;
        self.view = Some(View {
            timeline,
            budget,
            slots: Vec::new(),
            shown_budget: None,
        });
        self.list.mount(own, body, self.height - TIMELINE)
    }

    fn follow(&mut self, page: &mut Context, shared: &mut Shared, _: bool) {
        let Some(records) = page.records() else {
            self.bars.clear();
            self.lines.clear();
            self.read_at = None;
            self.list.read(0, |_| Entry::default());
            return;
        };
        let frames: Vec<FrameTimings> = records.frames.iter().copied().collect();
        // A chosen frame the ring dropped: the newest again.
        if self
            .pinned
            .is_some_and(|pinned| !frames.iter().any(|timings| timings.frame == pinned))
        {
            self.pinned = None;
        }
        let chosen = self.pinned.or(frames.last().map(|timings| timings.frame));
        self.chosen = chosen;
        self.read_bars(&frames, chosen.unwrap_or(0));
        let causes = &records.causes;
        let at = (
            chosen,
            shared.selected,
            causes.dropped() + causes.len() as u64,
        );
        if self.read_at != Some(at) {
            match frames.iter().find(|timings| Some(timings.frame) == chosen) {
                Some(timings) => {
                    let causes: Vec<CauseRecord> = causes.iter().copied().collect();
                    self.read_lines(timings, &causes, shared.selected);
                }
                None => self.lines = vec![Line::Head("No frame painted yet".to_owned())],
            }
            self.read_at = Some(at);
        }
        let (lines, page) = (&self.lines, &*page);
        let selected = shared.selected;
        self.list.read(lines.len(), |at| {
            lines
                .get(at)
                .map(|line| entry(page, line, selected))
                .unwrap_or_default()
        });
    }

    fn show(&mut self, own: &mut App) {
        let Some(view) = &mut self.view else {
            return;
        };
        if let Ok(found) = own.node_box(view.timeline)
            && found.width != self.width
        {
            // The window was resized: the next turn fits the bars to it.
            self.width = found.width;
        }
        let _ = view.show(own, &self.bars, self.budget);
        self.list.show(own);
    }

    fn reset(&mut self) {}
}

impl View {
    fn show(&mut self, own: &mut Context, bars: &[Bar], budget: f32) -> Result<(), Status> {
        while self.slots.len() < bars.len() {
            let node = element(own, self.timeline, "bar")?;
            let left = self.slots.len() as f32 * STEP;
            own.set_style_property(node, "left", &format!("{left}px"))?;
            own.set_style_property(node, "width", &format!("{BAR}px"))?;
            self.slots.push((node, None));
        }
        while self.slots.len() > bars.len() {
            if let Some((node, _)) = self.slots.pop() {
                own.remove(node)?;
            }
        }
        for ((node, shown), bar) in self.slots.iter_mut().zip(bars) {
            if shown.as_ref() == Some(bar) {
                continue;
            }
            let class = if bar.selected { "bar selected" } else { "bar" };
            own.set_attr(*node, "class", class)?;
            own.set_style_property(*node, "height", &format!("{}px", bar.height))?;
            own.set_style_property(*node, "background-image", &bar.background)?;
            *shown = Some(bar.clone());
        }
        if self.shown_budget != Some(budget) {
            own.set_style_property(self.budget, "top", &format!("{budget}px"))?;
            self.shown_budget = Some(budget);
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use erk::FrameTimings;

    use super::{BUDGET_NS, Performance, gradient};

    fn frame(frame: u64, stages: [u64; 4]) -> FrameTimings {
        FrameTimings {
            frame,
            time_ns: 0,
            style_ns: stages[0],
            layout_ns: stages[1],
            display_list_ns: stages[2],
            raster_ns: stages[3],
        }
    }

    #[test]
    fn a_bar_stacks_its_stages_by_their_share() {
        assert_eq!(
            gradient(&frame(1, [1, 1, 2, 4])),
            "linear-gradient(to top, #9a7fe0 0.0% 12.5%, #6b4fc8 12.5% 25.0%, \
             #61b764 25.0% 50.0%, #5b9bd5 50.0% 100.0%)"
        );
    }

    #[test]
    fn bars_are_as_tall_as_their_frames_and_the_budget_is_the_least_scale() {
        let mut performance = Performance::new((70, 400));
        // Under the budget: a frame of half of it is half the timeline.
        let half = BUDGET_NS / 2;
        performance.read_bars(&[frame(1, [half, 0, 0, 0])], 1);
        let heights: Vec<f32> = performance.bars.iter().map(|bar| bar.height).collect();
        assert_eq!(heights, [40.0]);
        assert_eq!(performance.budget, 0.0, "the line at the top");
        // Over it: the longest frame fills the timeline, the budget's
        // line comes down; each stage counts, raster too.
        let frames: Vec<FrameTimings> = (1..=12)
            .map(|at| frame(at, [BUDGET_NS, BUDGET_NS / 2, 0, BUDGET_NS / 2]))
            .chain([frame(13, [0, 0, 0, 1])])
            .collect();
        performance.read_bars(&frames, 12);
        let heights: Vec<f32> = performance.bars.iter().map(|bar| bar.height).collect();
        // 70 px of 7 px bars: the newest ten; the last at least a pixel.
        assert_eq!(
            heights,
            [80.0; 9].iter().copied().chain([1.0]).collect::<Vec<_>>()
        );
        assert_eq!(performance.budget, 40.0);
        let chosen: Vec<u64> = performance
            .bars
            .iter()
            .filter(|bar| bar.selected)
            .map(|bar| bar.frame)
            .collect();
        assert_eq!(chosen, [12]);
        assert_eq!(performance.bars[0].frame, 4);
    }
}
