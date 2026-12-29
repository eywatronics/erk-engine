//! The rules that match an element in a frame's cascade, as DevTools'
//! Styles panel shows them (M7.1, M7 plan decision 3).
//!
//! Stylo keeps an element's cascade as a path in its rule tree, from the
//! weakest declarations to the strongest. A node of that path holds only
//! a declaration block and its cascade level, not the rule the block came
//! from, so each block is found again among the sheets' style rules by
//! identity; the style attribute's block is the element's own. The
//! selector that matched is not kept either: each selector of the rule is
//! matched again, and the most specific one that matches gives the rule's
//! specificity.

use std::collections::{HashMap, HashSet};

use cssparser::ToCss as _;
use erk_dom::{Document, NodeId};
use selectors::context::{
    MatchingContext, MatchingForInvalidation, MatchingMode, NeedsSelectorFlags, SelectorCaches,
};
use selectors::parser::SelectorList;
use style::context::QuirksMode;
use style::properties::{Importance, PropertyDeclarationBlock};
use style::rule_tree::CascadeOrigin;
use style::selector_parser::SelectorImpl;
use style::servo_arc::Arc;
use style::shared_lock::{Locked, SharedRwLock, SharedRwLockReadGuard};
use style::stylesheets::{CssRule, DocumentStyleSheet, StylesheetInDocument, UrlExtraData};

use crate::node::ErkNode;
use crate::side::{Slot, StyledTree, fresh_slots};
use crate::{Interaction, states};

/// A rule of an element's cascade.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct MatchedRule {
    pub origin: RuleOrigin,
    /// The rule's selector list as Stylo serializes it; `None` for
    /// declarations without one (the style attribute, an animation).
    pub selector: Option<String>,
    /// The specificity (ids, classes, types) of the most specific selector
    /// of the list that matches the element now; `None` without a
    /// selector, or when none matches any more.
    pub specificity: Option<[u32; 3]>,
    /// Its declarations in the order they are written, shorthands as the
    /// longhands they set.
    pub declarations: Vec<MatchedDeclaration>,
}

/// Where a rule's declarations came from.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum RuleOrigin {
    /// Erk's user agent sheet, the rule starting at `line` (from 1) and
    /// `column` (from 1, in UTF-16 code units).
    UserAgent { line: u32, column: u32 },
    /// The sheet of the `<style>` element `element`, the rule starting at
    /// `line` and `column` in its text.
    Style {
        element: NodeId,
        line: u32,
        column: u32,
    },
    /// The linked sheet of the `<link>` element `element`, which names it
    /// `href`, the rule starting at `line` and `column` in its text.
    Linked {
        element: NodeId,
        href: String,
        line: u32,
        column: u32,
    },
    /// The element's `style` attribute.
    StyleAttribute,
    /// What an element's attributes say about its presentation.
    Presentational,
    /// A running transition's values.
    Animation,
}

/// A declaration of a matched rule.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct MatchedDeclaration {
    /// The longhand's name, or a custom property's.
    pub name: String,
    /// Its value as Stylo serializes it.
    pub value: String,
    pub important: bool,
    /// Whether a stronger declaration sets the same property: the value is
    /// not the element's. A logical property sets the physical one its
    /// writing mode maps it to.
    pub overridden: bool,
}

/// A style rule of a sheet, found again by its declaration block.
struct Found {
    origin: RuleOrigin,
    selectors: SelectorList<SelectorImpl>,
}

/// What [`matched_rules`] reads of a frame.
pub(crate) struct Frame<'a> {
    pub(crate) guard: &'a SharedRwLock,
    pub(crate) url: &'a UrlExtraData,
    pub(crate) user_agent: &'a DocumentStyleSheet,
    /// The author sheets, each with the `<style>` or `<link>` element it
    /// was read from and the URL a link names.
    pub(crate) sheets: &'a [DocumentStyleSheet],
    pub(crate) owners: &'a [(NodeId, Option<String>)],
    pub(crate) slots: &'a [Slot],
    pub(crate) style: &'a style::properties::ComputedValues,
}

/// The rules of `id`'s cascade in `frame`, the strongest first. Selectors
/// are matched against `doc` as it is now, with the pseudo-classes
/// `interaction` and the top layer give.
pub(crate) fn matched_rules(
    frame: &Frame,
    doc: &Document,
    id: NodeId,
    interaction: &Interaction,
) -> Vec<MatchedRule> {
    let read = frame.guard.read();
    let style_attribute = frame
        .slots
        .get(id.index() as usize)
        .and_then(Slot::style_attribute);
    let wm = frame.style.writing_mode;

    // The path from the strongest declarations to the weakest. An
    // important declaration's block is on it twice: at its normal level
    // and at an important one.
    let path: Vec<_> = frame
        .style
        .rules()
        .self_and_ancestors()
        .filter_map(|node| Some((node.style_source()?.get().clone(), node.cascade_level())))
        .collect();

    // Which declarations a stronger one beat, by block and index: the
    // path's order is the cascade's, and within a block a later
    // declaration beats an earlier one.
    let mut set = HashSet::new();
    let mut overridden = HashSet::new();
    for (block, level) in &path {
        let importance = level.importance();
        let declarations: Vec<_> = block
            .read_with(&read)
            .declaration_importance_iter()
            .collect();
        for (at, (declaration, declared)) in declarations.iter().enumerate().rev() {
            if *declared != importance {
                continue;
            }
            let property = declaration.id().to_physical(wm).name().into_owned();
            if !set.insert(property) {
                overridden.insert((key(block), at));
            }
        }
    }

    let found = find_rules(frame, &read, &path);
    let doc_slots = fresh_slots(doc, frame.url, frame.guard, &states(doc, interaction));
    let tree = StyledTree::new(doc, frame.guard, &doc_slots);
    tree.link();
    let element = ErkNode::new(&tree, id);
    let mut caches = SelectorCaches::default();
    let mut context = MatchingContext::new(
        MatchingMode::Normal,
        None,
        &mut caches,
        QuirksMode::NoQuirks,
        NeedsSelectorFlags::No,
        MatchingForInvalidation::No,
    );
    let matches_now = tree.node(id).id().is_some();

    // Stylo shares a sibling's style when their style attributes say the
    // same (`have_same_style_attribute`): the cascade then holds the
    // sibling's block, equal to the element's own but not it.
    let own_attribute = |block: &Arc<Locked<PropertyDeclarationBlock>>| {
        style_attribute.is_some_and(|own| {
            Arc::ptr_eq(own, block) || *own.read_with(&read) == *block.read_with(&read)
        })
    };

    // One rule per block, where its normal declarations stand.
    path.iter()
        .filter(|(_, level)| !level.is_important())
        .filter_map(|(block, level)| {
            let (origin, selector, specificity) =
                if style_attribute.is_some_and(|own| Arc::ptr_eq(own, block)) {
                    (RuleOrigin::StyleAttribute, None, None)
                } else if let Some(rule) = found.get(&key(block)) {
                    let specificity = matches_now
                        .then(|| {
                            rule.selectors
                                .slice()
                                .iter()
                                .filter(|selector| {
                                    selectors::matching::matches_selector(
                                        selector,
                                        0,
                                        None,
                                        &element,
                                        &mut context,
                                    )
                                })
                                .map(|selector| selector.specificity())
                                .max()
                        })
                        .flatten()
                        .map(|packed| [packed >> 20, (packed >> 10) & 0x3ff, packed & 0x3ff]);
                    (
                        rule.origin.clone(),
                        Some(rule.selectors.to_css_string()),
                        specificity,
                    )
                } else if own_attribute(block) {
                    // After the sheets: a rule that says the same as the
                    // attribute is the sheet's.
                    (RuleOrigin::StyleAttribute, None, None)
                } else {
                    let origin = match level.origin() {
                        CascadeOrigin::PresHints => RuleOrigin::Presentational,
                        CascadeOrigin::Animations
                        | CascadeOrigin::Transitions
                        | CascadeOrigin::SMILOverride => RuleOrigin::Animation,
                        // A block of no sheet the frame has: nothing to name.
                        _ => return None,
                    };
                    (origin, None, None)
                };
            let declarations = block
                .read_with(&read)
                .declaration_importance_iter()
                .enumerate()
                .map(|(at, (declaration, importance))| {
                    let mut value = String::new();
                    declaration
                        .to_css(&mut value)
                        .expect("writing to a String does not fail");
                    MatchedDeclaration {
                        name: declaration.id().name().into_owned(),
                        value,
                        important: importance == Importance::Important,
                        overridden: overridden.contains(&(key(block), at)),
                    }
                })
                .collect();
            Some(MatchedRule {
                origin,
                selector,
                specificity,
                declarations,
            })
        })
        .collect()
}

/// A block's identity.
fn key(block: &Arc<Locked<PropertyDeclarationBlock>>) -> usize {
    std::ptr::from_ref::<Locked<PropertyDeclarationBlock>>(block) as usize
}

/// The style rules of `frame`'s sheets whose blocks are on `path`, by
/// block. A nested rule's selectors have their `&` replaced by its
/// parent's, as the stylist matches them.
fn find_rules(
    frame: &Frame,
    read: &SharedRwLockReadGuard,
    path: &[(
        Arc<Locked<PropertyDeclarationBlock>>,
        style::rule_tree::CascadeLevel,
    )],
) -> HashMap<usize, Found> {
    let wanted: HashSet<usize> = path.iter().map(|(block, _)| key(block)).collect();
    let mut found = HashMap::new();
    let sheets = std::iter::once((frame.user_agent, None)).chain(
        frame
            .sheets
            .iter()
            .zip(frame.owners)
            .map(|(s, o)| (s, Some(o))),
    );
    for (sheet, owner) in sheets {
        let mut stack: Vec<(&[CssRule], Option<SelectorList<SelectorImpl>>)> =
            vec![(sheet.contents(read).rules(read), None)];
        while let Some((rules, parent)) = stack.pop() {
            for rule in rules {
                let (children, parent) = match rule {
                    CssRule::Style(rule) => {
                        let rule = rule.read_with(read);
                        let selectors = match &parent {
                            Some(parent) => rule.selectors.replace_parent_selector(parent),
                            None => rule.selectors.clone(),
                        };
                        if wanted.contains(&key(&rule.block)) {
                            let (line, column) =
                                (rule.source_location.line + 1, rule.source_location.column);
                            let origin = match owner {
                                Some((element, None)) => RuleOrigin::Style {
                                    element: *element,
                                    line,
                                    column,
                                },
                                Some((element, Some(href))) => RuleOrigin::Linked {
                                    element: *element,
                                    href: href.clone(),
                                    line,
                                    column,
                                },
                                None => RuleOrigin::UserAgent { line, column },
                            };
                            found.insert(
                                key(&rule.block),
                                Found {
                                    origin,
                                    selectors: selectors.clone(),
                                },
                            );
                        }
                        let children: &[CssRule] = match &rule.rules {
                            Some(rules) => &rules.read_with(read).0,
                            None => &[],
                        };
                        (children, Some(selectors))
                    }
                    CssRule::Media(rule) => (&rule.rules.read_with(read).0[..], parent.clone()),
                    CssRule::Supports(rule) => (&rule.rules.read_with(read).0[..], parent.clone()),
                    CssRule::Container(rule) => (&rule.rules.read_with(read).0[..], parent.clone()),
                    CssRule::LayerBlock(rule) => {
                        (&rule.rules.read_with(read).0[..], parent.clone())
                    }
                    CssRule::Document(rule) => (&rule.rules.read_with(read).0[..], parent.clone()),
                    CssRule::Scope(rule) => (&rule.rules.read_with(read).0[..], parent.clone()),
                    CssRule::StartingStyle(rule) => {
                        (&rule.rules.read_with(read).0[..], parent.clone())
                    }
                    _ => continue,
                };
                if !children.is_empty() {
                    stack.push((children, parent));
                }
            }
        }
    }
    found
}
