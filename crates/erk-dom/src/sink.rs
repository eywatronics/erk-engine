use std::borrow::Cow;
use std::cell::{Ref, RefCell};

use html5ever::tendril::{StrTendril, TendrilSink};
use html5ever::tree_builder::{ElementFlags, NodeOrText, QuirksMode, TreeBuilderOpts, TreeSink};
use html5ever::{Attribute as HtmlAttribute, ParseOpts, QualName, parse_document};

use crate::{Doctype, Document, ElementData, NodeData, NodeId, ProcessingInstruction};

/// How documents are parsed: as a browser with scripting disabled does
/// (HTML §13.2.4.1), because Erk never runs scripts (p1-embedded §3.3).
/// The content of `<noscript>` is markup, not raw text, and shows.
fn options() -> ParseOpts {
    ParseOpts {
        tree_builder: TreeBuilderOpts {
            scripting_enabled: false,
            ..TreeBuilderOpts::default()
        },
        ..ParseOpts::default()
    }
}

impl Document {
    /// Parse a complete HTML document.
    pub fn parse_html(html: &str) -> Self {
        parse_document(Sink::default(), options()).one(html)
    }

    /// Replace this document with `html`, parsed into the same arena: every
    /// node of the old one is removed first, so its ids are stale and none
    /// names a node of the new one (p1-contract §2). The document node
    /// stays.
    pub fn load_html(&mut self, html: &str) {
        self.clear();
        let doc = RefCell::new(std::mem::take(self));
        *self = parse_document(Sink { doc }, options()).one(html);
    }
}

// html5ever's TreeSink methods take &self, so the document sits behind a
// RefCell. RefCell is fine here; what the DOM forbids is owning nodes through
// reference counting.
#[derive(Default)]
struct Sink {
    doc: RefCell<Document>,
}

/// How deep the parser nests nodes: the document is 0 and `<html>` 1. A node
/// whose parent is deeper is attached to the parent's parent instead, as
/// Blink's parser does (kMaximumHTMLParserDOMTreeDepth), so Erk builds the
/// same tree as Chrome. Without a limit, a few thousand nested elements
/// overflowed the renderer thread's stack.
const MAX_PARENT_DEPTH: usize = 512;

fn depth(doc: &Document, id: NodeId) -> usize {
    let mut depth = 0;
    let mut node = doc.get(id).parent;
    while let Some(parent) = node {
        depth += 1;
        node = doc.get(parent).parent;
    }
    depth
}

impl Sink {
    fn append_text(doc: &mut Document, parent: NodeId, text: &str) {
        if let Some(last) = doc.get(parent).last_child
            && let NodeData::Text(existing) = &mut doc.get_mut(last).data
        {
            existing.push_str(text);
            return;
        }
        let id = doc.create(NodeData::Text(text.to_owned()));
        doc.append(parent, id);
    }
}

impl TreeSink for Sink {
    type Handle = NodeId;
    type Output = Document;
    type ElemName<'a> = Ref<'a, QualName>;

    fn finish(self) -> Document {
        // The arena grew as the parser went; a document is mostly as
        // large as its page made it.
        let mut doc = self.doc.into_inner();
        doc.shrink_to_fit();
        doc
    }

    // Parse errors are recoverable by definition; the tree builder has
    // already applied the spec's recovery. Nothing to surface yet.
    fn parse_error(&self, _msg: Cow<'static, str>) {}

    fn get_document(&self) -> NodeId {
        self.doc.borrow().root()
    }

    fn elem_name<'a>(&'a self, target: &'a NodeId) -> Ref<'a, QualName> {
        Ref::map(self.doc.borrow(), |doc| match &doc.get(*target).data {
            NodeData::Element(element) => &element.name,
            _ => panic!("elem_name called on a non-element node"),
        })
    }

    fn create_element(
        &self,
        name: QualName,
        attrs: Vec<HtmlAttribute>,
        flags: ElementFlags,
    ) -> NodeId {
        let mut doc = self.doc.borrow_mut();
        let mut element = ElementData::new(name, attrs.into_iter().map(Into::into).collect());
        if flags.mathml_annotation_xml_integration_point {
            element.set_mathml_annotation_xml_integration_point();
        }
        if flags.template {
            let contents = doc.create(NodeData::DocumentFragment);
            element.set_template_contents(contents);
        }
        doc.create(NodeData::Element(element))
    }

    fn create_comment(&self, text: StrTendril) -> NodeId {
        self.doc
            .borrow_mut()
            .create(NodeData::Comment(text.to_string()))
    }

    fn create_pi(&self, target: StrTendril, data: StrTendril) -> NodeId {
        self.doc
            .borrow_mut()
            .create(NodeData::ProcessingInstruction(Box::new(
                ProcessingInstruction {
                    target: target.to_string(),
                    data: data.to_string(),
                },
            )))
    }

    fn append(&self, parent: &NodeId, child: NodeOrText<NodeId>) {
        let mut doc = self.doc.borrow_mut();
        let mut parent = *parent;
        if depth(&doc, parent) > MAX_PARENT_DEPTH
            && let Some(grandparent) = doc.get(parent).parent
        {
            parent = grandparent;
        }
        match child {
            NodeOrText::AppendNode(node) => doc.append(parent, node),
            NodeOrText::AppendText(text) => Self::append_text(&mut doc, parent, &text),
        }
    }

    fn append_based_on_parent_node(
        &self,
        element: &NodeId,
        prev_element: &NodeId,
        child: NodeOrText<NodeId>,
    ) {
        let has_parent = self.doc.borrow().get(*element).parent.is_some();
        if has_parent {
            self.append_before_sibling(element, child);
        } else {
            self.append(prev_element, child);
        }
    }

    fn append_doctype_to_document(
        &self,
        name: StrTendril,
        public_id: StrTendril,
        system_id: StrTendril,
    ) {
        let mut doc = self.doc.borrow_mut();
        let doctype = doc.create(NodeData::Doctype(Box::new(Doctype {
            name: name.to_string(),
            public_id: public_id.to_string(),
            system_id: system_id.to_string(),
        })));
        let root = doc.root();
        doc.append(root, doctype);
    }

    fn get_template_contents(&self, target: &NodeId) -> NodeId {
        self.doc
            .borrow()
            .get(*target)
            .as_element()
            .and_then(|element| element.template_contents())
            .expect("get_template_contents called on a non-template element")
    }

    fn same_node(&self, x: &NodeId, y: &NodeId) -> bool {
        x == y
    }

    fn set_quirks_mode(&self, mode: QuirksMode) {
        self.doc.borrow_mut().quirks_mode = mode;
    }

    fn append_before_sibling(&self, sibling: &NodeId, new_node: NodeOrText<NodeId>) {
        let mut doc = self.doc.borrow_mut();
        match new_node {
            NodeOrText::AppendNode(node) => doc.insert_before(*sibling, node),
            NodeOrText::AppendText(text) => {
                // Merge with a text node that already precedes the sibling,
                // as append() does with a trailing one.
                if let Some(prev) = doc.get(*sibling).prev_sibling
                    && let NodeData::Text(existing) = &mut doc.get_mut(prev).data
                {
                    existing.push_str(&text);
                    return;
                }
                let id = doc.create(NodeData::Text(text.to_string()));
                doc.insert_before(*sibling, id);
            }
        }
    }

    fn add_attrs_if_missing(&self, target: &NodeId, attrs: Vec<HtmlAttribute>) {
        let mut doc = self.doc.borrow_mut();
        let NodeData::Element(element) = &mut doc.get_mut(*target).data else {
            panic!("add_attrs_if_missing called on a non-element node");
        };
        for attr in attrs {
            if !element
                .attrs()
                .iter()
                .any(|existing| existing.name == attr.name)
            {
                element.attrs_mut().push(attr.into());
            }
        }
    }

    fn remove_from_parent(&self, target: &NodeId) {
        self.doc.borrow_mut().detach(*target);
    }

    fn reparent_children(&self, node: &NodeId, new_parent: &NodeId) {
        let mut doc = self.doc.borrow_mut();
        while let Some(child) = doc.get(*node).first_child {
            doc.append(*new_parent, child);
        }
    }

    fn is_mathml_annotation_xml_integration_point(&self, handle: &NodeId) -> bool {
        self.doc
            .borrow()
            .get(*handle)
            .as_element()
            .is_some_and(|element| element.is_mathml_annotation_xml_integration_point())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_parsed_document_holds_room_for_its_nodes_alone() {
        // The arena grew as the parser went; what it did not fill is given
        // back (M5.13), whether the page was parsed into a new document or
        // loaded into an old one.
        let page = "<div class=card><div>Kart</div><div>bir cümle</div></div>\n".repeat(2000);
        let doc = Document::parse_html(&page);
        assert!(doc.capacity_hint() > 10_000);
        assert_eq!(doc.room(), doc.capacity_hint());
        let mut loaded = Document::parse_html("<p>a</p>");
        loaded.load_html(&page);
        assert_eq!(loaded.room(), loaded.capacity_hint());
    }
}
