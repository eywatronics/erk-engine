//! What DevTools' panels read back (M7 plan, decision 3): fixed-size
//! rings of the last frames' timings, the log, the events sent to the
//! host, the resource requests and why nodes became dirty. Kept only while
//! someone observes ([`crate::Context::observe`]); without an observer
//! nothing is recorded and nothing is allocated for it.

use std::collections::VecDeque;
use std::time::Instant;

use erk_renderer::{InvalidationCause, ResourceKind};

use crate::{EventKind, FrameTimings, LogLevel, Node};

/// The last entries of one kind, oldest first. When it is full a new
/// entry drops the oldest.
#[derive(Clone, Debug)]
pub struct Ring<T> {
    entries: VecDeque<T>,
    capacity: usize,
    dropped: u64,
}

impl<T> Ring<T> {
    fn new(capacity: usize) -> Self {
        Self {
            entries: VecDeque::with_capacity(capacity),
            capacity,
            dropped: 0,
        }
    }

    fn push(&mut self, entry: T) {
        if self.capacity == 0 {
            self.dropped += 1;
            return;
        }
        if self.entries.len() == self.capacity {
            self.entries.pop_front();
            self.dropped += 1;
        }
        self.entries.push_back(entry);
    }

    /// The entries, oldest first.
    pub fn iter(&self) -> impl DoubleEndedIterator<Item = &T> + ExactSizeIterator {
        self.entries.iter()
    }

    pub fn len(&self) -> usize {
        self.entries.len()
    }

    pub fn is_empty(&self) -> bool {
        self.entries.is_empty()
    }

    /// How many entries it keeps.
    pub fn capacity(&self) -> usize {
        self.capacity
    }

    /// How many entries were dropped to make room since observing began.
    pub fn dropped(&self) -> u64 {
        self.dropped
    }
}

/// How many entries each ring keeps.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Capacities {
    pub frames: usize,
    pub log: usize,
    pub events: usize,
    pub resources: usize,
    pub causes: usize,
}

impl Default for Capacities {
    /// The M7 plan's 600 frames (ten seconds at 60 Hz), and room for a
    /// busy page's other records.
    fn default() -> Self {
        Self {
            frames: 600,
            log: 1000,
            events: 1000,
            resources: 500,
            causes: 4096,
        }
    }
}

/// A line of the log: the host's own ([`crate::App::log`]) and Erk's
/// warnings.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct LogRecord {
    pub level: LogLevel,
    pub message: String,
}

/// An event sent to the host's subscriptions.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct EventRecord {
    pub kind: EventKind,
    pub target: Node,
    /// Whether a subscription prevented its default.
    pub prevented: bool,
    /// The host's clock (`now_ns`) at the turn that handled it: input
    /// between two turns is the next one's, whose frame shows what it did.
    /// `None` until that turn.
    pub time_ns: Option<u64>,
}

/// Where a resource request stands.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ResourceStatus {
    /// Asked for, not answered yet.
    Pending,
    /// Answered with `size` bytes.
    Loaded { size: usize },
    /// The host had nothing for it.
    Missing,
}

/// A resource Erk asked the host for.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ResourceRecord {
    pub url: String,
    pub kind: ResourceKind,
    pub status: ResourceStatus,
    /// From the request to the answer; `None` while pending.
    pub duration_ns: Option<u64>,
    id: u64,
    asked: Instant,
}

/// Why a node became dirty (p2-incremental §3.3).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Cause {
    /// Its text changed: a text node.
    Text,
    /// An attribute other than `class` and `style` changed.
    Attribute,
    Class,
    InlineStyle,
    /// A text field's value changed.
    Value,
    /// A control was checked or unchecked, or an option selected.
    State,
    /// A child was added, removed or moved.
    Children,
    /// Its computed style changed.
    Style,
    /// It joined or left the top layer.
    TopLayer,
    /// Its layout is done again because this child's is.
    ChildLayout(Node),
    /// The viewport changed: the document node.
    Viewport,
    /// A resource arrived: the document node, since any element may use it.
    Resource,
}

/// A node and why it became dirty. Following [`Cause::ChildLayout`] down
/// leads to the change it started from.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct CauseRecord {
    pub node: Node,
    pub cause: Cause,
    /// The number of the frame that shows the change
    /// ([`FrameTimings::frame`]).
    pub frame: u64,
}

/// Every ring, while someone observes.
#[derive(Clone, Debug)]
pub struct Records {
    /// The painted frames' stage timings.
    pub frames: Ring<FrameTimings>,
    pub log: Ring<LogRecord>,
    pub events: Ring<EventRecord>,
    pub resources: Ring<ResourceRecord>,
    /// Why nodes became dirty, frame after frame. A record of a node gone
    /// by the end of its frame is not kept.
    pub causes: Ring<CauseRecord>,
}

impl Records {
    pub(crate) fn new(capacities: Capacities) -> Self {
        Self {
            frames: Ring::new(capacities.frames),
            log: Ring::new(capacities.log),
            events: Ring::new(capacities.events),
            resources: Ring::new(capacities.resources),
            causes: Ring::new(capacities.causes),
        }
    }

    pub(crate) fn frame(&mut self, timings: FrameTimings) {
        self.frames.push(timings);
    }

    pub(crate) fn log(&mut self, level: LogLevel, message: &str) {
        self.log.push(LogRecord {
            level,
            message: message.to_owned(),
        });
    }

    pub(crate) fn event(&mut self, record: EventRecord) {
        self.events.push(record);
    }

    /// The turn at `now_ns` has handled the events not yet timed: the
    /// newest ones, since each turn times all it finds.
    pub(crate) fn stamp(&mut self, now_ns: u64) {
        let untimed = self.events.entries.iter_mut().rev();
        for record in untimed.take_while(|record| record.time_ns.is_none()) {
            record.time_ns = Some(now_ns);
        }
    }

    pub(crate) fn asked(&mut self, id: u64, url: &str, kind: ResourceKind) {
        self.resources.push(ResourceRecord {
            url: url.to_owned(),
            kind,
            status: ResourceStatus::Pending,
            duration_ns: None,
            id,
            asked: Instant::now(),
        });
    }

    /// Request `id` was answered: `status`. One dropped from the ring
    /// meanwhile is not recorded again.
    pub(crate) fn answered(&mut self, id: u64, status: ResourceStatus) {
        let found = self
            .resources
            .entries
            .iter_mut()
            .rev()
            .find(|record| record.id == id && record.status == ResourceStatus::Pending);
        if let Some(record) = found {
            record.status = status;
            let took = record.asked.elapsed().as_nanos();
            record.duration_ns = Some(u64::try_from(took).unwrap_or(u64::MAX));
        }
    }

    pub(crate) fn cause(&mut self, node: Node, cause: Cause, frame: u64) {
        self.causes.push(CauseRecord { node, cause, frame });
    }
}

/// The renderer's cause, its child named by `node`; `None` when the child
/// is gone.
pub(crate) fn cause(cause: InvalidationCause, node: impl Fn(u64) -> Option<Node>) -> Option<Cause> {
    Some(match cause {
        InvalidationCause::Text => Cause::Text,
        InvalidationCause::Attribute => Cause::Attribute,
        InvalidationCause::Class => Cause::Class,
        InvalidationCause::InlineStyle => Cause::InlineStyle,
        InvalidationCause::Value => Cause::Value,
        InvalidationCause::State => Cause::State,
        InvalidationCause::Children => Cause::Children,
        InvalidationCause::Style => Cause::Style,
        InvalidationCause::TopLayer => Cause::TopLayer,
        InvalidationCause::ChildLayout(child) => Cause::ChildLayout(node(child)?),
        InvalidationCause::Viewport => Cause::Viewport,
        InvalidationCause::Resource => Cause::Resource,
    })
}
