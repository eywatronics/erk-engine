//! Why nodes became dirty, frame by frame (p2-incremental §3.3), for
//! DevTools' invalidation ring (M7.1). Kept only while someone observes:
//! without an observer the page holds no [`CauseLog`] and records nothing.

use std::collections::HashSet;

use erk_dom::{Document, NodeId};
use erk_invalidation::Invalidation;
use erk_invalidation::journal::Changes;
use erk_style::Styles;

use crate::messages::{InvalidationCause, InvalidationRecord};

/// What makes an element's layout be done again when its style changes:
/// its ancestors' too.
const LAYOUT: Invalidation = Invalidation::from_bits(
    Invalidation::LAYOUT_SELF.bits()
        | Invalidation::LAYOUT_ANCESTOR.bits()
        | Invalidation::TEXT_SHAPE.bits(),
);

/// The causes recorded since the embedding last took them, and what the
/// last frame was prepared for.
#[derive(Default)]
pub(crate) struct CauseLog {
    pending: Vec<InvalidationRecord>,
    viewport: Option<(f32, f32, f32)>,
    revision: Option<u64>,
}

impl CauseLog {
    /// The records since the last call, oldest first.
    pub(crate) fn take(&mut self) -> Vec<InvalidationRecord> {
        std::mem::take(&mut self.pending)
    }

    /// Note why the frame prepared for `viewport` with the resources at
    /// `revision` had work to do: each change the journal coalesced, each
    /// element whose style changed, and up from each that changes layout,
    /// the ancestors whose layout is done again because of it.
    pub(crate) fn frame(
        &mut self,
        doc: &Document,
        changes: &Changes,
        styles: &Styles,
        viewport: (f32, f32, f32),
        revision: u64,
    ) {
        let mut push = |node: NodeId, cause| {
            self.pending.push(InvalidationRecord {
                node: node.to_bits(),
                cause,
            });
        };
        if self.viewport.is_some_and(|last| last != viewport) {
            push(doc.root(), InvalidationCause::Viewport);
        }
        if self.revision.is_some_and(|last| last != revision) {
            push(doc.root(), InvalidationCause::Resource);
        }
        self.viewport = Some(viewport);
        self.revision = Some(revision);

        // The nodes whose layout changed, from which the ancestors' does.
        let mut seeds = Vec::new();
        for text in &changes.text {
            push(*text, InvalidationCause::Text);
            seeds.push(*text);
        }
        for change in &changes.attrs {
            for name in &change.names {
                let cause = match name.as_str() {
                    "class" => InvalidationCause::Class,
                    "style" => InvalidationCause::InlineStyle,
                    _ => InvalidationCause::Attribute,
                };
                push(change.node, cause);
            }
            seeds.push(change.node);
        }
        for parent in &changes.children {
            push(*parent, InvalidationCause::Children);
            seeds.push(*parent);
        }
        for field in &changes.values {
            push(*field, InvalidationCause::Value);
            seeds.push(*field);
        }
        for control in &changes.checked {
            push(*control, InvalidationCause::State);
        }
        for element in &changes.layers {
            push(*element, InvalidationCause::TopLayer);
            seeds.push(*element);
        }
        for (element, damage) in styles.damage() {
            push(*element, InvalidationCause::Style);
            if damage.intersects(LAYOUT) {
                seeds.push(*element);
            }
        }
        // Up from each seed, once per ancestor: the first seed to reach
        // one explains it, and what is above it was explained with it.
        let mut explained: HashSet<NodeId> = HashSet::new();
        for seed in seeds {
            let mut child = seed;
            while let Some(parent) = doc.node(child).and_then(|node| node.parent()) {
                if !explained.insert(parent) {
                    break;
                }
                push(parent, InvalidationCause::ChildLayout(child.to_bits()));
                child = parent;
            }
        }
    }
}
