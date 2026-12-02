use html5ever::{LocalName, QualName, ns};

use crate::NodeId;

/// A node and its links to the rest of the tree.
///
/// Links are ids into the owning document's arena, never pointers, so the
/// tree can be cyclic (parent ↔ child) without reference counting.
pub struct Node {
    pub(crate) parent: Option<NodeId>,
    pub(crate) first_child: Option<NodeId>,
    pub(crate) last_child: Option<NodeId>,
    pub(crate) prev_sibling: Option<NodeId>,
    pub(crate) next_sibling: Option<NodeId>,
    pub data: NodeData,
}

impl Node {
    pub(crate) fn new(data: NodeData) -> Self {
        Self {
            parent: None,
            first_child: None,
            last_child: None,
            prev_sibling: None,
            next_sibling: None,
            data,
        }
    }

    pub fn parent(&self) -> Option<NodeId> {
        self.parent
    }

    pub fn first_child(&self) -> Option<NodeId> {
        self.first_child
    }

    pub fn last_child(&self) -> Option<NodeId> {
        self.last_child
    }

    pub fn prev_sibling(&self) -> Option<NodeId> {
        self.prev_sibling
    }

    pub fn next_sibling(&self) -> Option<NodeId> {
        self.next_sibling
    }

    pub fn as_element(&self) -> Option<&ElementData> {
        match &self.data {
            NodeData::Element(element) => Some(element),
            _ => None,
        }
    }

    pub fn as_text(&self) -> Option<&str> {
        match &self.data {
            NodeData::Text(text) => Some(text),
            _ => None,
        }
    }
}

// Text is stored as String rather than html5ever's StrTendril: tendrils are
// not Send, and Stylo's parallel traversal needs a DOM it can share across
// threads.
//
// Every node is one arena slot, text included, so a slot is as large as the
// largest of these. A document has one doctype and seldom a processing
// instruction: they are boxed, and an element is its name and one box
// (M5.13).
pub enum NodeData {
    Document,
    DocumentFragment,
    Doctype(Box<Doctype>),
    Element(ElementData),
    Text(String),
    Comment(String),
    ProcessingInstruction(Box<ProcessingInstruction>),
}

pub struct Doctype {
    pub name: String,
    pub public_id: String,
    pub system_id: String,
}

pub struct ProcessingInstruction {
    pub target: String,
    pub data: String,
}

pub struct ElementData {
    pub name: QualName,
    /// Its attributes and what few elements have, in one box: `None` for an
    /// element with neither. Inline they took 32 bytes of every arena slot,
    /// text included, and left the node's kind no spare value to be told by:
    /// a slot was 120 bytes, 88 like this (M5.13).
    extra: Option<Box<ElementExtra>>,
}

#[derive(Default)]
struct ElementExtra {
    attrs: Vec<Attribute>,
    /// The document fragment holding a `<template>`'s contents.
    template_contents: Option<NodeId>,
    mathml_annotation_xml_integration_point: bool,
}

impl ElementData {
    pub(crate) fn new(name: QualName, attrs: Vec<Attribute>) -> Self {
        let extra = (!attrs.is_empty()).then(|| {
            Box::new(ElementExtra {
                attrs,
                ..ElementExtra::default()
            })
        });
        Self { name, extra }
    }

    fn extra_mut(&mut self) -> &mut ElementExtra {
        self.extra.get_or_insert_with(Box::default)
    }

    /// Its attributes, in the order they were set.
    pub fn attrs(&self) -> &[Attribute] {
        self.extra.as_deref().map_or(&[], |extra| &extra.attrs)
    }

    pub(crate) fn attrs_mut(&mut self) -> &mut Vec<Attribute> {
        &mut self.extra_mut().attrs
    }

    /// Give back the box when it no longer holds anything.
    pub(crate) fn tidy(&mut self) {
        if self.extra.as_deref().is_some_and(|extra| {
            extra.attrs.is_empty()
                && extra.template_contents.is_none()
                && !extra.mathml_annotation_xml_integration_point
        }) {
            self.extra = None;
        }
    }

    pub(crate) fn set_template_contents(&mut self, contents: NodeId) {
        self.extra_mut().template_contents = Some(contents);
    }

    pub(crate) fn set_mathml_annotation_xml_integration_point(&mut self) {
        self.extra_mut().mathml_annotation_xml_integration_point = true;
    }

    pub(crate) fn is_mathml_annotation_xml_integration_point(&self) -> bool {
        self.extra
            .as_deref()
            .is_some_and(|extra| extra.mathml_annotation_xml_integration_point)
    }

    /// The value of an attribute in no namespace, such as `id` or `class`.
    pub fn attr(&self, local: &LocalName) -> Option<&str> {
        self.attrs()
            .iter()
            .find(|attr| attr.name.ns == ns!() && attr.name.local == *local)
            .map(|attr| attr.value.as_str())
    }

    pub fn template_contents(&self) -> Option<NodeId> {
        self.extra
            .as_deref()
            .and_then(|extra| extra.template_contents)
    }
}

pub struct Attribute {
    pub name: QualName,
    pub value: String,
}

impl From<html5ever::Attribute> for Attribute {
    fn from(attr: html5ever::Attribute) -> Self {
        Self {
            name: attr.name,
            value: attr.value.to_string(),
        }
    }
}

#[cfg(test)]
mod tests {
    use crate::Document;

    #[test]
    fn an_element_boxes_only_what_it_has() {
        let mut doc = Document::parse_html("<p>yalın</p><p id=a class=b>nitelikli</p>");
        let html = doc.children(doc.root()).last().unwrap();
        let body = doc.children(html).last().unwrap();
        let mut ps = doc.children(body);
        let (bare, attributed) = (ps.next().unwrap(), ps.next().unwrap());
        let boxed = |doc: &Document, id| {
            doc.node(id)
                .and_then(|node| node.as_element())
                .unwrap()
                .extra
                .is_some()
        };
        assert!(!boxed(&doc, bare), "an element with no attributes");
        assert!(boxed(&doc, attributed));

        // Its last attribute gone, the box goes; a new one brings it back.
        doc.remove_attr(attributed, "id").unwrap();
        assert!(boxed(&doc, attributed), "one attribute is left");
        doc.remove_attr(attributed, "class").unwrap();
        assert!(!boxed(&doc, attributed));
        doc.set_attr(bare, "title", "başlık").unwrap();
        assert!(boxed(&doc, bare));
        assert_eq!(
            doc.node(bare).unwrap().as_element().unwrap().attrs()[0].value,
            "başlık"
        );

        // A template keeps its box for its contents with no attributes.
        let template = doc.create_element("template").unwrap();
        doc.set_attr(template, "lang", "tr").unwrap();
        doc.remove_attr(template, "lang").unwrap();
        assert!(boxed(&doc, template), "its contents are in the box");
        let element = doc.node(template).unwrap().as_element().unwrap();
        assert!(element.template_contents().is_some());
    }
}
