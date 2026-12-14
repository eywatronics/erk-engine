use erk_dom::{Document, LocalName, NodeId, local_name};
use erk_style::StyleEngine;
use taffy::Layout;

use super::{Layouts, layout};
use crate::text::TextEngine;

const WIDTH: f32 = 800.0;
const HEIGHT: f32 = 600.0;

/// Lay out `body` with the UA body margin removed, so positions inside it are
/// easy to read.
fn lay_out(body: &str) -> (Document, Layouts) {
    let html = format!("<style>body {{ margin: 0 }}</style><body>{body}</body>");
    let doc = Document::parse_html(&html);
    let styles = StyleEngine::with_font_metrics(
        WIDTH,
        HEIGHT,
        std::sync::Arc::new(crate::text::EmbeddedFontMetrics),
    )
    .style(&doc);
    let layouts = layout(
        &doc,
        &styles,
        &crate::resources::Resources::default(),
        &mut TextEngine::new(),
        (WIDTH, HEIGHT),
        None,
    )
    .0;
    (doc, layouts)
}

/// The result holds a box's layout, text and image for the boxes alone:
/// most slots have none (M5.13). Here 2000 hidden elements, 2000 runs of
/// white space between them and twenty boxes.
#[test]
fn the_result_holds_room_for_boxes_not_slots() {
    let hidden = "<i style='display: none'></i> ".repeat(2000);
    let shown = "<div>kutu</div>".repeat(20);
    let (doc, layouts) = lay_out(&format!("{hidden}{shown}"));
    let slots = doc.capacity_hint();
    assert!(slots > 4000, "{slots} slots");
    let held = layouts.held_bytes();
    // A slot's place in the boxes, four bytes, and some 30 boxes (the
    // twenty, the document's, its root's, the body's, their paragraphs).
    let bound = slots * 4 + 30 * (size_of::<Layout>() + 64);
    assert!(held <= bound, "{held} bytes held for {slots} slots");
    // What they hold is still there.
    let divs = all(&doc, &local_name!("div"));
    assert_eq!(divs.len(), 20);
    for div in divs {
        assert!(layouts.get(div).is_some());
        assert!(layouts.text(div).is_some());
    }
    let hidden = all(&doc, &local_name!("i"));
    assert!(hidden.iter().all(|i| layouts.get(*i).is_none()));
}

/// The text a paragraph draws is the layout the shape cache keeps for the
/// next frame, not a copy of it (M5.13): its glyphs are held once.
#[test]
fn a_paragraph_s_lines_are_held_once() {
    let doc = Document::parse_html("<body><p>bir iki üç dört</p></body>");
    let styles = StyleEngine::with_font_metrics(
        WIDTH,
        HEIGHT,
        std::sync::Arc::new(crate::text::EmbeddedFontMetrics),
    )
    .style(&doc);
    let mut text = TextEngine::new();
    let (layouts, state) = layout(
        &doc,
        &styles,
        &crate::resources::Resources::default(),
        &mut text,
        (WIDTH, HEIGHT),
        None,
    );
    let p = all(&doc, &local_name!("p"))[0];
    let drawn = &layouts.text(p).expect("the paragraph's text").layout;
    assert!(text.keeps(drawn));
    // So is the paragraph the box holds.
    let held = state.nodes[p.index() as usize]
        .paragraph
        .as_ref()
        .expect("a paragraph");
    assert!(text.keeps_paragraph(held));
}

/// The text a paragraph draws reads the paragraph its box holds, not
/// copies of its text and text nodes (M5.13: they were 72 bytes and two
/// blocks more in each of the card page's 20 000 paragraphs).
#[test]
fn a_paragraph_s_text_is_held_once() {
    let doc = Document::parse_html("<body><p>bir <b>iki</b> üç</p></body>");
    let styles = StyleEngine::with_font_metrics(
        WIDTH,
        HEIGHT,
        std::sync::Arc::new(crate::text::EmbeddedFontMetrics),
    )
    .style(&doc);
    let (layouts, state) = layout(
        &doc,
        &styles,
        &crate::resources::Resources::default(),
        &mut TextEngine::new(),
        (WIDTH, HEIGHT),
        None,
    );
    let p = all(&doc, &local_name!("p"))[0];
    let drawn = layouts.text(p).expect("the paragraph's text");
    let held = state.nodes[p.index() as usize]
        .paragraph
        .as_ref()
        .expect("a paragraph");
    assert_eq!(drawn.text(), "bir iki üç");
    assert_eq!(drawn.sources().len(), 3);
    assert!(std::ptr::eq(drawn.text(), held.text.as_str()));
    assert!(std::ptr::eq(drawn.sources(), held.sources.as_slice()));
    assert!(
        size_of::<super::ShapedText>() <= 120,
        "a paragraph's text is {} bytes",
        size_of::<super::ShapedText>()
    );
}

#[test]
fn a_paragraph_holds_no_room_it_does_not_use() {
    // A card's line: one text node, no styled range, no inline box,
    // decoration, raised or relatively positioned element, no kept space.
    let (doc, state) = tree_of("<div>bir kartın satırı, biraz uzunca</div>");
    let div = all(&doc, &local_name!("div"))[0];
    let held = state.nodes[div.index() as usize]
        .paragraph
        .as_ref()
        .expect("a paragraph");
    assert_eq!(held.text, "bir kartın satırı, biraz uzunca");
    assert_eq!(held.text.capacity(), held.text.len(), "the text's room");
    assert_eq!(held.sources.len(), 1);
    assert_eq!(held.sources.capacity(), 1, "the sources' room");
    // The lists it leaves empty hold nothing.
    assert_eq!(held.list_rooms(), [0; 7]);
    // 288 bytes with `Vec`s.
    assert!(
        size_of::<crate::text::Paragraph>() <= 160,
        "a paragraph is {} bytes",
        size_of::<crate::text::Paragraph>()
    );
}

/// Elements with the given tag, in tree order.
fn all(doc: &Document, tag: &LocalName) -> Vec<NodeId> {
    let mut found = Vec::new();
    let mut stack = vec![doc.root()];
    while let Some(id) = stack.pop() {
        if doc
            .node(id)
            .and_then(|node| node.as_element())
            .is_some_and(|element| element.name.local == *tag)
        {
            found.push(id);
        }
        let mut children: Vec<_> = doc.children(id).collect();
        children.reverse();
        stack.extend(children);
    }
    found
}

fn divs(doc: &Document, layouts: &Layouts) -> Vec<Layout> {
    all(doc, &local_name!("div"))
        .into_iter()
        .map(|id| *layouts.get(id).expect("div has a box"))
        .collect()
}

#[test]
fn explicit_width_is_used() {
    let (doc, layouts) = lay_out(r#"<div style="width: 100px; height: 10px"></div>"#);
    let div = divs(&doc, &layouts)[0];
    assert_eq!((div.size.width, div.size.height), (100.0, 10.0));
}

#[test]
fn a_block_without_width_fills_its_container() {
    let (doc, layouts) = lay_out(r#"<div style="height: 10px"></div>"#);
    assert_eq!(divs(&doc, &layouts)[0].size.width, WIDTH);
}

#[test]
fn block_siblings_stack_vertically() {
    let (doc, layouts) =
        lay_out(r#"<div style="height: 50px"></div><div style="height: 30px"></div>"#);
    let [first, second] = divs(&doc, &layouts)[..] else {
        panic!("expected two divs");
    };
    assert_eq!(first.location.y, 0.0);
    assert_eq!(second.location.y, 50.0);

    let body = all(&doc, &local_name!("body"))[0];
    assert_eq!(layouts.get(body).unwrap().size.height, 80.0);
}

#[test]
fn margin_top_offsets_the_box() {
    let (doc, layouts) = lay_out(
        r#"<div style="height: 10px"></div><div style="margin-top: 20px; height: 10px"></div>"#,
    );
    assert_eq!(divs(&doc, &layouts)[1].location.y, 30.0);
}

#[test]
fn adjacent_vertical_margins_collapse() {
    // CSS 2 §8.3.1: the gap between siblings is max(20, 30) = 30, not 50.
    let (doc, layouts) = lay_out(
        r#"<div style="margin-bottom: 20px; height: 10px"></div>
           <div style="margin-top: 30px; height: 10px"></div>"#,
    );
    assert_eq!(divs(&doc, &layouts)[1].location.y, 40.0);
}

#[test]
fn display_none_generates_no_box() {
    let (doc, layouts) = lay_out(
        r#"<div style="display: none; height: 50px"></div><div style="height: 10px"></div>"#,
    );
    let ids = all(&doc, &local_name!("div"));
    assert!(layouts.get(ids[0]).is_none());
    assert_eq!(layouts.get(ids[1]).unwrap().location.y, 0.0);
}

#[test]
fn an_out_of_flow_element_with_display_none_generates_no_box() {
    // Between blocks and inside a line: a closed popover is both fixed and
    // display: none.
    let (doc, layouts) = lay_out(
        r#"<div style="position: fixed; display: none"></div><p>a<b>c<span style="position: absolute; display: none"></span></b>b</p>"#,
    );
    assert!(layouts.get(all(&doc, &local_name!("div"))[0]).is_none());
    assert!(layouts.get(all(&doc, &local_name!("span"))[0]).is_none());
}

#[test]
fn calc_widths_resolve_against_the_container() {
    let (doc, layouts) = lay_out(r#"<div style="width: calc(50% - 20px); height: 10px"></div>"#);
    assert_eq!(divs(&doc, &layouts)[0].size.width, WIDTH / 2.0 - 20.0);
}

#[test]
fn padding_and_border_widen_the_border_box() {
    let (doc, layouts) = lay_out(
        r#"<div style="width: 100px; height: 10px; padding: 5px; border: 2px solid"></div>"#,
    );
    let div = divs(&doc, &layouts)[0];
    assert_eq!(div.size.width, 100.0 + 2.0 * 5.0 + 2.0 * 2.0);
    assert_eq!(div.padding.left, 5.0);
    assert_eq!(div.border.left, 2.0);
}

fn boxes(doc: &Document, layouts: &Layouts, tag: &LocalName) -> Vec<Layout> {
    all(doc, tag)
        .into_iter()
        .map(|id| *layouts.get(id).expect("element has a box"))
        .collect()
}

/// Height of one line of 16px Noto Sans with `line-height: normal`.
fn one_line() -> f32 {
    let (doc, layouts) = lay_out("<p>x</p>");
    boxes(&doc, &layouts, &local_name!("p"))[0].size.height
}

#[test]
fn a_paragraph_is_one_line_high() {
    // Noto Sans at 16px: ascent 17.10 rounds to 17, descent 4.69 to 5, no
    // line gap, as Chrome computes `line-height: normal`. Unrounded it
    // would be 21.79.
    assert_eq!(one_line(), 22.0);
}

#[test]
fn smaller_text_at_the_end_of_a_line_does_not_shorten_it() {
    // Every line box starts with the strut of its block's font (CSS 2
    // §10.8.1). Parley 0.11 takes a line's height from its last run when
    // that run is the smaller: the paragraph came out 15 high, not 22.
    for body in [
        r#"<p>Bildirimler<span style="font-size: 11px">3</span></p>"#,
        r#"<p>Bildirimler <span style="font-size: 11px">3</span></p>"#,
        r#"<p>Bild<span style="font-size: 11px">3</span>irimler</p>"#,
    ] {
        let (doc, layouts) = lay_out(body);
        let p = boxes(&doc, &layouts, &local_name!("p"))[0];
        assert_eq!(p.size.height, one_line(), "{body}");
    }
}

#[test]
fn a_narrow_container_wraps_the_paragraph() {
    let (doc, layouts) = lay_out(
        r#"<div style="width: 120px"><p>Erk sayfayı önce çizer, sonra izole eder,
        en son betik çalıştırır.</p></div>"#,
    );
    let p = boxes(&doc, &layouts, &local_name!("p"))[0];
    let lines = (p.size.height / one_line()).round();
    assert!(lines >= 3.0, "expected at least 3 lines, got {lines}");
    assert_eq!(p.size.width, 120.0);
}

#[test]
fn paragraphs_stack_with_collapsed_margins() {
    // Both paragraphs have 1em (16px) vertical margins from the UA sheet; the
    // gap between them collapses to 16px.
    let (doc, layouts) = lay_out("<p>bir</p><p>iki</p>");
    let [first, second] = boxes(&doc, &layouts, &local_name!("p"))[..] else {
        panic!("expected two paragraphs");
    };
    assert_eq!(
        second.location.y,
        first.location.y + first.size.height + 16.0
    );
}

#[test]
fn inline_elements_contribute_their_text() {
    let (doc, layouts) = lay_out("<p>Merhaba <b>dünya</b></p>");
    let p = all(&doc, &local_name!("p"))[0];
    let lines = layouts.text(p).expect("paragraph has shaped text").lines();
    let text = &lines.layout;
    assert_eq!(text.len(), 1);
    assert!(
        text.width() > 50.0,
        "both words should be shaped, width {}",
        text.width()
    );
    assert!(
        layouts.get(all(&doc, &local_name!("b"))[0]).is_none(),
        "inline boxes are not in the tree yet"
    );
}

#[test]
fn headings_are_larger_than_paragraphs() {
    let (doc, layouts) = lay_out("<h1>Başlık</h1>");
    let h1 = boxes(&doc, &layouts, &local_name!("h1"))[0];
    // 2em = 32px font size: a line about twice as tall as body text.
    assert!(h1.size.height > 1.8 * one_line());
}

#[test]
fn ex_and_ch_come_from_the_embedded_font() {
    // Noto Sans: x-height 536 and '0' advance 572 font units per 1000, so at
    // 16px 10ex = 85.8px and 10ch = 91.5px. The fixed fallback would give 80.
    let (doc, layouts) = lay_out(
        r#"<div style="width: 10ex; height: 1px"></div><div style="width: 10ch; height: 1px"></div>"#,
    );
    let [ex, ch] = divs(&doc, &layouts)[..] else {
        panic!("expected two divs");
    };
    assert_eq!(ex.size.width, 86.0);
    assert_eq!(ch.size.width, 92.0);
}

#[test]
fn text_beside_blocks_gets_anonymous_boxes() {
    // M0 kept the <p> and dropped "önce" and "sonra".
    let (doc, layouts) = lay_out(r#"<div>önce<p style="margin: 0">blok</p>sonra</div>"#);
    let div = all(&doc, &local_name!("div"))[0];
    let anonymous = layouts.anonymous(div);
    let texts: Vec<&str> = anonymous.iter().map(|a| a.text.text()).collect();
    assert_eq!(texts, ["önce", "sonra"]);

    // Anonymous box, paragraph, anonymous box: stacked in tree order.
    let p = *layouts.get(all(&doc, &local_name!("p"))[0]).unwrap();
    let (before, after) = (anonymous[0].layout, anonymous[1].layout);
    assert_eq!(before.location.y, 0.0);
    assert_eq!(p.location.y, before.size.height);
    assert_eq!(after.location.y, p.location.y + p.size.height);
    assert_eq!(
        layouts.get(div).unwrap().size.height,
        before.size.height + p.size.height + after.size.height
    );
}

#[test]
fn whitespace_between_blocks_makes_no_anonymous_box() {
    let (doc, layouts) = lay_out("<div>\n  <p>a</p>\n  <p>b</p>\n</div>");
    let div = all(&doc, &local_name!("div"))[0];
    assert!(layouts.anonymous(div).is_empty());
}

/// The text of each glyph run of `id`'s paragraph, with whether it was
/// shaped with the bold face and its colour.
fn runs(layouts: &Layouts, id: NodeId) -> Vec<(String, bool, [u8; 4])> {
    let shaped = layouts.text(id).expect("a paragraph");
    let mut runs = Vec::new();
    for line in shaped.lines().layout.lines() {
        let ranges = crate::text::glyph_run_ranges(&line);
        let glyph_runs = line.items().filter_map(|item| match item {
            parley::PositionedLayoutItem::GlyphRun(run) => Some(run),
            parley::PositionedLayoutItem::InlineBox(_) => None,
        });
        for (run, range) in glyph_runs.zip(ranges) {
            let bold = crate::text::is_bold_face(run.run().font());
            runs.push((
                shaped.text()[range].to_owned(),
                bold,
                run.style().brush.color,
            ));
        }
    }
    runs
}

#[test]
fn an_inline_element_keeps_its_own_weight() {
    let (doc, layouts) = lay_out("<p>a <b>kalın</b> c</p>");
    let p = all(&doc, &local_name!("p"))[0];
    assert_eq!(layouts.text(p).unwrap().text(), "a kalın c");
    let runs = runs(&layouts, p);
    let bold: Vec<&str> = runs
        .iter()
        .filter(|(_, bold, _)| *bold)
        .map(|(text, ..)| text.as_str())
        .collect();
    // The collapsed spaces belong to the regular text around the <b>.
    assert_eq!(bold, ["kalın"]);
}

#[test]
fn an_inline_element_keeps_its_own_colour() {
    let (doc, layouts) =
        lay_out(r#"<p style="color: black">x<span style="color: red">kırmızı</span>y</p>"#);
    let p = all(&doc, &local_name!("p"))[0];
    let red: Vec<String> = runs(&layouts, p)
        .into_iter()
        .filter(|(.., colour)| *colour == [255, 0, 0, 255])
        .map(|(text, ..)| text)
        .collect();
    assert_eq!(red, ["kırmızı"]);
}

/// Each line of `id`'s paragraph: where it starts and how wide it is
/// without its trailing whitespace, relative to the content box.
fn lines(layouts: &Layouts, id: NodeId) -> Vec<(f32, f32)> {
    let shaped = layouts.text(id).expect("a paragraph");
    shaped
        .lines()
        .layout
        .lines()
        .map(|line| {
            // Justification widens the clusters, not the line's metrics, so
            // the width comes from where the glyph runs actually end.
            let runs: Vec<(f32, f32)> = line
                .items()
                .filter_map(|item| match item {
                    parley::PositionedLayoutItem::GlyphRun(run) => {
                        Some((run.offset(), run.advance()))
                    }
                    parley::PositionedLayoutItem::InlineBox(_) => None,
                })
                .collect();
            let start = runs.first().expect("a glyph run").0;
            let end = runs
                .iter()
                .map(|(offset, advance)| offset + advance)
                .fold(start, f32::max);
            (start, end - start - line.metrics().trailing_whitespace)
        })
        .collect()
}

fn paragraph_lines(style: &str) -> Vec<(f32, f32)> {
    let (doc, layouts) = lay_out(&format!(
        r#"<p style="width: 400px; margin: 0; {style}">Erk ortalar.</p>"#
    ));
    lines(&layouts, all(&doc, &local_name!("p"))[0])
}

#[test]
fn text_align_moves_the_line_within_the_box() {
    let [(start, width)] = paragraph_lines("")[..] else {
        panic!("one line");
    };
    assert!(start.abs() < 0.5, "left by default, started at {start}");
    let [(center, _)] = paragraph_lines("text-align: center")[..] else {
        panic!("one line");
    };
    assert!(
        (center - (400.0 - width) / 2.0).abs() < 0.5,
        "centre at {center}"
    );
    let [(right, _)] = paragraph_lines("text-align: right")[..] else {
        panic!("one line");
    };
    assert!((right - (400.0 - width)).abs() < 0.5, "right at {right}");
}

#[test]
fn the_align_attribute_aligns_text() {
    let (doc, layouts) = lay_out(r#"<p align="center" style="width: 400px; margin: 0">Erk</p>"#);
    let [(start, width)] = lines(&layouts, all(&doc, &local_name!("p"))[0])[..] else {
        panic!("one line");
    };
    assert!(
        (start - (400.0 - width) / 2.0).abs() < 0.5,
        "started at {start}"
    );
}

#[test]
fn justified_lines_fill_the_box_except_the_last() {
    let (doc, layouts) = lay_out(
        r#"<p style="width: 300px; margin: 0; text-align: justify">Erk bu paragrafı iki yana yaslar: her satır kutunun iki kenarına dayanır, kelimeler arasındaki boşluklar büyür; son satır ise doğal genişliğinde kalır.</p>"#,
    );
    let lines = lines(&layouts, all(&doc, &local_name!("p"))[0]);
    assert!(lines.len() >= 3, "{lines:?}");
    let (last, full) = lines.split_last().unwrap();
    for (start, width) in full {
        assert!(
            start.abs() < 0.5 && (width - 300.0).abs() < 1.0,
            "{lines:?}"
        );
    }
    assert!(last.1 < 290.0, "the last line is stretched: {lines:?}");
}

/// The width of a paragraph's widest line.
fn line_width(body: &str) -> f32 {
    let (doc, layouts) = lay_out(body);
    let p = all(&doc, &local_name!("p"))[0];
    layouts.text(p).expect("a paragraph").layout.width()
}

#[test]
fn inline_padding_border_and_margin_take_room_in_the_line() {
    let plain = line_width("<p><span>a</span>b</p>");
    let padded = line_width(r#"<p><span style="padding: 0 20px">a</span>b</p>"#);
    let all_sides = line_width(
        r#"<p><span style="padding: 0 5px; border: 3px solid; margin: 0 2px">a</span>b</p>"#,
    );
    assert_eq!(padded - plain, 40.0);
    assert_eq!(all_sides - plain, 20.0);
}

#[test]
fn inline_padding_extends_the_background_but_not_the_line() {
    let (doc, layouts) =
        lay_out(r#"<p><span style="background: red; padding: 5px 10px">abc</span></p>"#);
    let p = all(&doc, &local_name!("p"))[0];
    let shaped = layouts.text(p).expect("a paragraph");
    let [rect] = shaped.decorations()[..] else {
        panic!("expected one background, got {:?}", shaped.decorations());
    };
    // The content area is the font's ascent and descent (17 + 5), then the
    // padding.
    assert_eq!(rect.height, 22.0 + 10.0);
    assert_eq!(rect.x, 0.0);
    assert!((rect.width - shaped.layout.width()).abs() < 0.01);
    let baseline = shaped.layout.baseline(0).unwrap();
    assert_eq!(rect.y, baseline - 17.0 - 5.0);
    assert_eq!(
        boxes(&doc, &layouts, &local_name!("p"))[0].size.height,
        one_line()
    );
}

#[test]
fn a_wrapped_inline_background_gets_one_rectangle_per_line() {
    let (doc, layouts) = lay_out(
        r#"<div style="width: 120px"><p><span style="background: red">uzun bir metin satırlara bölünür</span></p></div>"#,
    );
    let p = all(&doc, &local_name!("p"))[0];
    let shaped = layouts.text(p).expect("a paragraph");
    let lines = shaped.layout.line_count();
    assert!(lines > 1);
    assert_eq!(shaped.decorations().len(), lines);
    for (index, rect) in shaped.decorations().iter().enumerate() {
        let baseline = shaped.layout.baseline(index).unwrap();
        assert_eq!(rect.y, baseline - 17.0, "line {index}");
        assert!(
            rect.width > 0.0 && rect.x + rect.width <= 120.0,
            "line {index}: {rect:?}"
        );
    }
}

#[test]
fn a_collapsed_space_stays_in_the_element_it_was_written_in() {
    let rect = |body: &str| {
        let (doc, layouts) = lay_out(body);
        let p = all(&doc, &local_name!("p"))[0];
        layouts.text(p).expect("a paragraph").decorations()[0]
    };
    let a = line_width("<p>a</p>");
    let a_space_b = line_width("<p>a b</p>");
    // `a <span>b</span>`: the space is before the span.
    let after = rect(r#"<p>a <span style="background: red">b</span></p>"#);
    assert!(after.x > a, "{after:?}");
    // `<span>a </span>b`: the space is inside it.
    let inside = rect(r#"<p><span style="background: red">a </span>b</p>"#);
    assert!(inside.width > a && inside.width < a_space_b, "{inside:?}");
}

#[test]
fn an_inline_block_is_laid_out_and_sits_on_the_baseline() {
    let (doc, layouts) = lay_out(
        r#"<p>ab <span style="display: inline-block; width: 50px; height: 30px; margin-left: 4px"></span> cd</p>"#,
    );
    let p = all(&doc, &local_name!("p"))[0];
    let span = boxes(&doc, &layouts, &local_name!("span"))[0];
    assert_eq!((span.size.width, span.size.height), (50.0, 30.0));
    let shaped = layouts.text(p).expect("a paragraph");
    // Without line boxes, an inline-block's baseline is its bottom margin
    // edge: the box stands on the line's baseline.
    let baseline = shaped.layout.baseline(0).unwrap();
    assert_eq!(span.location.y + span.size.height, baseline);
    assert!(span.location.x >= line_width("<p>ab </p>") + 4.0);
    // The line grows to hold it: 30px above the baseline, the strut's 5px
    // below.
    assert_eq!(
        boxes(&doc, &layouts, &local_name!("p"))[0].size.height,
        35.0
    );
}

#[test]
fn an_inline_block_with_text_aligns_its_text_with_the_line() {
    let (doc, layouts) =
        lay_out(r#"<p>x<span style="display: inline-block; padding: 4px">OK</span>y</p>"#);
    let p = all(&doc, &local_name!("p"))[0];
    let span_id = all(&doc, &local_name!("span"))[0];
    let span = *layouts.get(span_id).unwrap();
    let outer = layouts.text(p).unwrap().layout.baseline(0).unwrap();
    let inner = layouts.text(span_id).unwrap().layout.baseline(0).unwrap();
    assert_eq!(span.location.y + 4.0 + inner, outer);
    // 4px of padding above and below the text's line: the line box is 8px
    // taller than one line of text.
    assert_eq!(
        boxes(&doc, &layouts, &local_name!("p"))[0].size.height,
        one_line() + 8.0
    );
    assert_eq!(span.size.height, one_line() + 8.0);
}

#[test]
fn text_after_a_tall_line_moves_down() {
    let (doc, layouts) = lay_out(
        r#"<div style="width: 60px"><p>a <span style="display: inline-block; width: 10px; height: 40px"></span> bbbbbb cc</p></div>"#,
    );
    let p = all(&doc, &local_name!("p"))[0];
    let shaped = &layouts.text(p).unwrap().layout;
    assert!(shaped.line_count() >= 2);
    let first = shaped.baseline(0).unwrap();
    let second = shaped.baseline(1).unwrap();
    // The second line starts below the first line's 40px box and the strut
    // below its baseline, then has its own 17px above its baseline.
    assert_eq!(first, 40.0);
    assert_eq!(second, 40.0 + 5.0 + 17.0);
}

#[test]
fn an_inline_block_beside_blocks_is_placed_relative_to_its_block() {
    let (doc, layouts) = lay_out(
        r#"<div><p style="margin: 0">blok</p>metin <span style="display: inline-block; width: 10px; height: 10px"></span></div>"#,
    );
    let span = boxes(&doc, &layouts, &local_name!("span"))[0];
    // Below the block paragraph's line, standing on the anonymous line's
    // baseline (17px down in its 22px line).
    assert_eq!(span.location.y, one_line() + 17.0 - 10.0);
}

#[test]
fn an_inline_block_inside_an_inline_element_gets_a_box() {
    let (doc, layouts) = lay_out(
        r#"<p>a <b>kalın <span style="display: inline-block; width: 12px; height: 12px"></span></b></p>"#,
    );
    let span = boxes(&doc, &layouts, &local_name!("span"))[0];
    assert_eq!((span.size.width, span.size.height), (12.0, 12.0));
    assert!(span.location.x > 0.0);
}

#[test]
fn a_background_stops_before_the_space_a_line_breaks_at() {
    let (doc, layouts) = lay_out(
        r#"<div style="width: 120px"><p><span style="background: red">uzun bir metin satırlara bölünür</span></p></div>"#,
    );
    let p = all(&doc, &local_name!("p"))[0];
    let rect = layouts.text(p).unwrap().decorations()[0];
    let (start, width) = lines(&layouts, p)[0];
    assert!((rect.x - start).abs() < 0.01, "{rect:?}");
    assert!(
        (rect.x + rect.width - (start + width)).abs() < 0.01,
        "{rect:?}"
    );
}

/// The `vertical-align` raise of each glyph run in `id`'s paragraph, with
/// its text.
fn raises(layouts: &Layouts, id: NodeId) -> Vec<(String, f32)> {
    let shaped = layouts.text(id).expect("a paragraph");
    let mut runs = Vec::new();
    for line in shaped.lines().layout.lines() {
        let ranges = crate::text::glyph_run_ranges(&line);
        let glyph_runs = line.items().filter_map(|item| match item {
            parley::PositionedLayoutItem::GlyphRun(run) => Some(run),
            parley::PositionedLayoutItem::InlineBox(_) => None,
        });
        for (run, range) in glyph_runs.zip(ranges) {
            runs.push((shaped.text()[range].to_owned(), run.style().brush.raise));
        }
    }
    runs
}

#[test]
fn sup_and_sub_move_their_text_off_the_baseline() {
    let (doc, layouts) = lay_out("<p>x<sup>2</sup> y<sub>i</sub></p>");
    let p = all(&doc, &local_name!("p"))[0];
    let runs = raises(&layouts, p);
    let raise_of = |text: &str| {
        runs.iter()
            .find(|(run, _)| run.contains(text))
            .unwrap_or_else(|| panic!("no run with {text:?} in {runs:?}"))
            .1
    };
    // Blink's offsets, from the parent's 16px font: a third plus one up, a
    // fifth plus one down, each cut to Blink's 1/64 px layout unit (6.333
    // to 405/64, 4.2 to 268/64).
    assert_eq!(raise_of("2"), 405.0 / 64.0);
    assert_eq!(raise_of("i"), -268.0 / 64.0);
    assert_eq!(raise_of("x"), 0.0);
    // Raised text needs room: the line is taller than one line of text.
    assert!(boxes(&doc, &layouts, &local_name!("p"))[0].size.height > one_line());
}

#[test]
fn a_raised_background_moves_with_its_text() {
    let (doc, layouts) =
        lay_out(r#"<p>x<span style="vertical-align: 6px; background: red">y</span></p>"#);
    let p = all(&doc, &local_name!("p"))[0];
    let shaped = layouts.text(p).unwrap();
    let rect = shaped.decorations()[0];
    let baseline = shaped.layout.baseline(0).unwrap();
    assert_eq!(rect.y, baseline - 6.0 - 17.0);
}

/// The first span's box and its paragraph's first baseline.
fn aligned_box(body: &str) -> (Layout, f32) {
    let (doc, layouts) = lay_out(body);
    let p = all(&doc, &local_name!("p"))[0];
    let span = boxes(&doc, &layouts, &local_name!("span"))[0];
    (span, layouts.text(p).unwrap().layout.baseline(0).unwrap())
}

#[test]
fn vertical_align_places_an_inline_block_against_the_parent() {
    let block = |align: &str, height: u32| {
        format!(
            r#"<p>x<span style="display: inline-block; width: 10px; height: {height}px; vertical-align: {align}"></span></p>"#
        )
    };
    // A length raises the bottom (its baseline) off the line's baseline.
    let (span, baseline) = aligned_box(&block("5px", 10));
    assert_eq!(span.location.y + 10.0, baseline - 5.0);
    // `middle`: the box's middle half the parent's x-height above the
    // baseline.
    let (span, baseline) = aligned_box(&block("middle", 20));
    let x_height = crate::text::x_height(16.0, 400.0);
    assert!((span.location.y + 10.0 - (baseline - x_height / 2.0)).abs() < 1.0);
    // `text-top`: the top with the top of the parent's content area, the
    // font's 17px ascent above the baseline.
    let (span, baseline) = aligned_box(&block("text-top", 30));
    assert_eq!(span.location.y, baseline - 17.0);
    // `text-bottom`: the bottom with the bottom of the content area, 5px
    // below the baseline.
    let (span, baseline) = aligned_box(&block("text-bottom", 30));
    assert_eq!(span.location.y + 30.0, baseline + 5.0);
}

#[test]
fn vertical_align_top_and_bottom_follow_the_line_box() {
    let block = |align: &str| {
        format!(
            r#"<p style="line-height: 40px">x<span style="display: inline-block; width: 10px; height: 10px; vertical-align: {align}"></span></p>"#
        )
    };
    let (top, _) = aligned_box(&block("top"));
    assert_eq!(top.location.y, 0.0);
    let (bottom, _) = aligned_box(&block("bottom"));
    assert_eq!(bottom.location.y + 10.0, 40.0);
}

#[test]
fn a_line_aligned_box_taller_than_the_line_grows_it() {
    let (doc, layouts) = lay_out(
        r#"<p>x<span style="display: inline-block; width: 10px; height: 50px; vertical-align: top"></span></p>"#,
    );
    let span = boxes(&doc, &layouts, &local_name!("span"))[0];
    assert_eq!(span.location.y, 0.0);
    assert_eq!(
        boxes(&doc, &layouts, &local_name!("p"))[0].size.height,
        50.0
    );
}

#[test]
fn positions_snap_to_absolute_pixels() {
    // The second div starts at 10.4px and its child 0.4px below that, at
    // 10.8px: Chrome draws the child at pixel 11. Rounding each offset on
    // its own would put it at 10 + 0.
    let (doc, layouts) = lay_out(
        r#"<div style="height: 10.4px"></div><div style="padding-top: 0.4px"><div style="height: 5px"></div></div>"#,
    );
    let down = divs(&doc, &layouts);
    assert_eq!(down[1].location.y, 10.0);
    assert_eq!(down[2].location.y, 1.0);
    // Across too: a div at 10.4px, its child 0.4px right of that.
    let (doc, layouts) = lay_out(
        r#"<div style="margin-left: 10.4px; padding-left: 0.4px"><div style="height: 5px"></div></div>"#,
    );
    let across = divs(&doc, &layouts);
    assert_eq!(across[0].location.x, 10.0);
    assert_eq!(across[1].location.x, 1.0);
}

/// Layout rounds each box as Taffy's `round_layout` does (M5.14: in the
/// walk that snaps it, not in a walk of Taffy's own): every field of a box
/// that `round_layout` writes, down a chain of boxes at fractions of a
/// pixel. The position is snapped instead (above).
#[test]
fn boxes_round_as_taffy_rounds_them() {
    use taffy::{NodeId, RoundTree, TraversePartialTree, TraverseTree, round_layout};
    /// Boxes each the only child of the one before.
    struct Chain {
        unrounded: Vec<Layout>,
        rounded: Vec<Layout>,
    }
    impl TraversePartialTree for Chain {
        type ChildIter<'a> = std::option::IntoIter<NodeId>;
        fn child_ids(&self, parent: NodeId) -> Self::ChildIter<'_> {
            let next = usize::from(parent) + 1;
            (next < self.unrounded.len())
                .then(|| NodeId::from(next))
                .into_iter()
        }
        fn child_count(&self, parent: NodeId) -> usize {
            self.child_ids(parent).count()
        }
        fn get_child_id(&self, parent: NodeId, _: usize) -> NodeId {
            NodeId::from(usize::from(parent) + 1)
        }
    }
    impl TraverseTree for Chain {}
    impl RoundTree for Chain {
        fn get_unrounded_layout(&self, id: NodeId) -> Layout {
            self.unrounded[usize::from(id)]
        }
        fn set_final_layout(&mut self, id: NodeId, layout: &Layout) {
            self.rounded[usize::from(id)] = *layout;
        }
    }
    // Sevenths of a pixel: fractions on both sides of a half.
    let mut seed = 7_u32;
    let mut fraction = |most: u32| {
        seed = seed.wrapping_mul(1_103_515_245).wrapping_add(12_345);
        ((seed >> 8) % (most * 7)) as f32 / 7.0
    };
    let mut unrounded = Vec::new();
    for _ in 0..300 {
        let mut layout = Layout::new();
        for (edges, most) in [
            (&mut layout.border, 4),
            (&mut layout.padding, 6),
            (&mut layout.margin, 6),
        ] {
            *edges = taffy::Rect {
                left: fraction(most),
                right: fraction(most),
                top: fraction(most),
                bottom: fraction(most),
            };
        }
        layout.location = taffy::Point {
            x: fraction(30),
            y: fraction(30),
        };
        layout.size = taffy::Size {
            width: fraction(80),
            height: fraction(80),
        };
        unrounded.push(layout);
    }
    let mut chain = Chain {
        rounded: vec![Layout::new(); unrounded.len()],
        unrounded,
    };
    round_layout(&mut chain, NodeId::from(0_usize));
    let (mut x, mut y) = (0.0, 0.0);
    for (unrounded, taffy) in chain.unrounded.iter().zip(&chain.rounded) {
        let unrounded = super::Unrounded::of(unrounded);
        x += unrounded.location.x;
        y += unrounded.location.y;
        let ours = super::rounded(&unrounded, x, y);
        assert_eq!(
            Layout {
                location: taffy.location,
                ..ours
            },
            *taffy
        );
    }
}

#[test]
fn raised_and_lowered_text_make_room_on_their_own_side() {
    let height = |body: &str| {
        let (doc, layouts) = lay_out(body);
        let p = all(&doc, &local_name!("p"))[0];
        layouts.text(p).unwrap().layout.height
    };
    // `<sup>` (13.33px, 14px ascent, 4px descent) raised 405/64: the line
    // reaches 14 + 405/64 above the baseline, the strut's 5 below.
    assert_eq!(height("<p>x<sup>2</sup></p>"), 14.0 + 405.0 / 64.0 + 5.0);
    // `<sub>` lowered 268/64: the strut's 17 above, 4 + 268/64 below.
    assert_eq!(height("<p>x<sub>2</sub></p>"), 17.0 + 4.0 + 268.0 / 64.0);
}

#[test]
fn relative_position_offsets_the_box_but_not_the_flow() {
    let (doc, layouts) = lay_out(
        r#"<div style="position: relative; top: 10px; left: 5px; height: 20px"></div><div style="height: 10px"></div>"#,
    );
    let divs = divs(&doc, &layouts);
    assert_eq!((divs[0].location.x, divs[0].location.y), (5.0, 10.0));
    assert_eq!(divs[1].location.y, 20.0);
}

#[test]
fn static_position_ignores_insets() {
    let (doc, layouts) = lay_out(r#"<div style="top: 50px; left: 9px; height: 10px"></div>"#);
    let div = divs(&doc, &layouts)[0];
    assert_eq!((div.location.x, div.location.y), (0.0, 0.0));
}

#[test]
fn an_absolute_box_is_placed_in_its_nearest_positioned_ancestor() {
    // The static middle div is the DOM parent; the relative outer div is the
    // containing block.
    let (doc, layouts) = lay_out(
        r#"<div style="position: relative; margin-left: 30px; width: 200px; height: 100px"><div style="margin-left: 15px; height: 10px"><div style="position: absolute; right: 10px; bottom: 10px; width: 20px; height: 20px"></div></div></div>"#,
    );
    let [outer, middle, inner] = divs(&doc, &layouts)[..] else {
        panic!("three divs");
    };
    assert_eq!(outer.location.x, 30.0);
    assert_eq!(middle.location.x, 15.0);
    // 200 - 10 - 20 from the outer div's left, relative to the middle div.
    assert_eq!(inner.location.x, 170.0 - 15.0);
    assert_eq!(inner.location.y, 70.0);
}

#[test]
fn without_a_positioned_ancestor_the_viewport_contains() {
    let (doc, layouts) = lay_out(
        r#"<div style="height: 30px"><div style="position: absolute; bottom: 0; right: 0; width: 20px; height: 20px"></div></div>"#,
    );
    let inner = divs(&doc, &layouts)[1];
    assert_eq!(
        (inner.location.x, inner.location.y),
        (WIDTH - 20.0, HEIGHT - 20.0)
    );
}

#[test]
fn a_fixed_box_ignores_its_positioned_ancestors() {
    let (doc, layouts) = lay_out(
        r#"<div style="position: relative; margin: 40px; height: 30px"><div style="position: fixed; top: 0; left: 0; width: 20px; height: 20px"></div></div>"#,
    );
    let inner = divs(&doc, &layouts)[1];
    // At the viewport's corner: 40px up and left of its parent.
    assert_eq!((inner.location.x, inner.location.y), (-40.0, -40.0));
}

#[test]
fn an_absolute_element_does_not_split_its_paragraph() {
    let (doc, layouts) =
        lay_out(r#"<p>önce <span style="position: absolute; top: 0">x</span>sonra</p>"#);
    let p = all(&doc, &local_name!("p"))[0];
    let shaped = layouts.text(p).expect("still one paragraph");
    assert_eq!(shaped.text(), "önce sonra");
    assert!(layouts.anonymous(p).is_empty());
    // The span has a box of its own, its text in an anonymous paragraph.
    let span = all(&doc, &local_name!("span"))[0];
    assert!(layouts.get(span).is_some());
    assert_eq!(layouts.anonymous(span).len(), 1);
}

#[test]
fn a_positioned_block_of_text_lays_out_its_absolute_children() {
    let (doc, layouts) = lay_out(
        r#"<div style="position: relative; padding: 4px">metin <span style="position: absolute; top: 0; left: 0; width: 5px; height: 5px"></span></div>"#,
    );
    let div = all(&doc, &local_name!("div"))[0];
    assert_eq!(
        layouts.anonymous(div).len(),
        1,
        "its text in an anonymous box"
    );
    let span = boxes(&doc, &layouts, &local_name!("span"))[0];
    assert_eq!((span.location.x, span.location.y), (0.0, 0.0));
    assert_eq!((span.size.width, span.size.height), (5.0, 5.0));
}

#[test]
fn a_float_is_laid_out_as_if_not_floated() {
    let (doc, layouts) = lay_out(
        r#"<div style="float: left; width: 50px; height: 50px"></div><p style="margin: 0">metin</p>"#,
    );
    let p = boxes(&doc, &layouts, &local_name!("p"))[0];
    // Below the float, not beside it: Parley's lines do not flow around
    // floats, so text beside one would be drawn over it.
    assert_eq!(p.location.y, 50.0);
    assert!(layouts.text(all(&doc, &local_name!("p"))[0]).is_some());
}

#[test]
fn text_alone_in_a_flex_container_is_a_flex_item() {
    // justify-content centres the anonymous item holding the text: the text
    // must not become the container's own paragraph.
    let (doc, layouts) = lay_out(
        r#"<div style="display: flex; justify-content: center; width: 400px">Merhaba</div>"#,
    );
    let div = all(&doc, &local_name!("div"))[0];
    assert!(layouts.text(div).is_none());
    let [item] = layouts.anonymous(div) else {
        panic!("one anonymous item");
    };
    let width = item.text.layout.width();
    assert!(
        (item.layout.location.x - (400.0 - width) / 2.0).abs() <= 0.5,
        "{:?}",
        item.layout.location
    );
}

#[test]
fn order_rearranges_flex_items() {
    let (doc, layouts) = lay_out(
        r#"<div style="display: flex"><div style="width: 10px; height: 5px; order: 2"></div><div style="width: 20px; height: 5px"></div><div style="width: 30px; height: 5px; order: -1"></div></div>"#,
    );
    let items = &divs(&doc, &layouts)[1..];
    // Laid out as order -1 (30px), 0 (20px), 2 (10px).
    assert_eq!(items[2].location.x, 0.0);
    assert_eq!(items[1].location.x, 30.0);
    assert_eq!(items[0].location.x, 50.0);
}

#[test]
fn flex_grow_shrink_basis_and_gap_share_the_line() {
    let (doc, layouts) = lay_out(
        r#"<div style="display: flex; width: 300px; gap: 10px"><div style="flex: 1"></div><div style="flex: 2"></div><div style="flex: 0 0 50px"></div></div>"#,
    );
    let items = &divs(&doc, &layouts)[1..];
    // 300 - 2 gaps - 50 leaves 230 to share 1:2.
    let first = 230.0 / 3.0;
    assert!((items[0].size.width - first).abs() <= 1.0);
    assert!((items[1].size.width - 2.0 * first).abs() <= 1.0);
    assert_eq!(items[2].size.width, 50.0);
    assert_eq!(items[2].location.x, 250.0);
}

#[test]
fn wrapping_columns_and_alignment_follow_the_container() {
    let (doc, layouts) = lay_out(
        r#"<div style="display: flex; flex-wrap: wrap; width: 100px; align-items: flex-end"><div style="width: 60px; height: 10px"></div><div style="width: 60px; height: 20px"></div></div><div style="display: flex; flex-direction: column; align-items: center; width: 100px"><div style="width: 40px; height: 10px"></div></div>"#,
    );
    let d = divs(&doc, &layouts);
    // Wrapped onto a second line.
    assert_eq!(d[2].location.y, 10.0);
    // Column, centred across.
    assert_eq!(d[4].location.x, 30.0);
}

#[test]
fn an_absolute_block_with_auto_insets_sits_where_it_would_have_been() {
    let (doc, layouts) = lay_out(
        r#"<div style="height: 30px"></div><div style="position: absolute; width: 10px; height: 10px; margin-left: 4px"></div><div style="height: 20px"></div>"#,
    );
    let d = divs(&doc, &layouts);
    // After the first block, at the content edge plus its margin.
    assert_eq!((d[1].location.x, d[1].location.y), (4.0, 30.0));
    // It takes no room: the next block follows the first.
    assert_eq!(d[2].location.y, 30.0);
}

#[test]
fn an_absolute_inline_sits_at_its_place_in_the_line() {
    let (doc, layouts) =
        lay_out(r#"<p>ab<span style="position: absolute; width: 5px; height: 5px"></span>cd</p>"#);
    let span = boxes(&doc, &layouts, &local_name!("span"))[0];
    let ab = line_width("<p>ab</p>");
    assert!(
        (span.location.x - ab).abs() <= 1.0,
        "{:?} vs {ab}",
        span.location
    );
    assert_eq!(span.location.y, 0.0);
    // The line is not broken around it.
    let p = all(&doc, &local_name!("p"))[0];
    assert_eq!(layouts.text(p).unwrap().text(), "abcd");
}

#[test]
fn an_absolute_block_inside_a_line_starts_below_it() {
    let (doc, layouts) = lay_out(
        r#"<div>metin <div style="position: absolute; width: 5px; height: 5px"></div> sonra</div>"#,
    );
    let inner = divs(&doc, &layouts)[1];
    assert_eq!((inner.location.x, inner.location.y), (0.0, one_line()));
}

#[test]
fn only_the_auto_axis_takes_the_static_position() {
    let (doc, layouts) = lay_out(
        r#"<div style="position: relative; height: 50px"><div style="height: 20px"></div><div style="position: absolute; left: 5px; width: 10px; height: 10px"></div></div>"#,
    );
    let d = divs(&doc, &layouts);
    assert_eq!((d[2].location.x, d[2].location.y), (5.0, 20.0));
}

#[test]
fn a_flex_container_places_its_absolute_children() {
    // As the containing block, it centres the child like a sole flex item;
    // otherwise the child starts at its content edge.
    let (doc, layouts) = lay_out(
        r#"<div style="position: relative; display: flex; justify-content: center; width: 200px; height: 100px"><div style="position: absolute; width: 20px; height: 20px"></div></div><div style="display: flex; padding: 7px"><div style="position: absolute; width: 20px; height: 20px"></div></div>"#,
    );
    let d = divs(&doc, &layouts);
    assert_eq!(d[1].location.x, 90.0);
    assert_eq!((d[3].location.x, d[3].location.y), (7.0, 7.0));
}

#[test]
fn an_absolutely_positioned_child_splits_a_flex_containers_text() {
    // "Two" and "lines" are two anonymous flex items, stacked in a column
    // (CSS Flexbox §4: each contiguous run of text is one).
    let (doc, layouts) = lay_out(
        r#"<div style="display: flex; flex-direction: column">Two <span style="position: absolute"></span>lines</div>"#,
    );
    let div = all(&doc, &local_name!("div"))[0];
    let height = layouts.get(div).unwrap().size.height;
    assert_eq!(height, 2.0 * one_line(), "two items, a line each");
    assert_eq!(layouts.anonymous(div).len(), 2);
}

#[test]
fn an_absolutely_positioned_flex_child_starts_where_a_sole_item_would() {
    // The containing block is the outer div, not the flex container: the
    // static position follows the container's alignment (CSS Flexbox 4.1).
    let place = |container: &str| {
        let (doc, layouts) = lay_out(&format!(
            r#"<div style="position: relative">
                <div style="display: flex; width: 200px; height: 100px; padding: 10px; {container}">
                    <div style="position: absolute; width: 40px; height: 20px; margin: 5px"></div>
                </div>
            </div>"#
        ));
        let abspos = all(&doc, &local_name!("div"))[2];
        let location = layouts.get(abspos).unwrap().location;
        (location.x, location.y)
    };
    // From the outer div's corner: the container's padding (10), then the
    // free space (200 - 50 across, 100 - 30 down), then the margin (5).
    assert_eq!(place(""), (15.0, 15.0), "flex-start");
    assert_eq!(place("justify-content: center"), (90.0, 15.0));
    assert_eq!(place("justify-content: flex-end"), (165.0, 15.0));
    assert_eq!(place("align-items: center"), (15.0, 50.0));
    assert_eq!(place("align-items: flex-end"), (15.0, 85.0));
    assert_eq!(
        place("flex-direction: row-reverse"),
        (165.0, 15.0),
        "reversed start"
    );
    assert_eq!(
        place("flex-direction: column; justify-content: center; align-items: flex-end"),
        (165.0, 50.0)
    );
    assert_eq!(
        place("justify-content: space-around"),
        (90.0, 15.0),
        "a sole item"
    );
}

#[test]
fn a_block_inside_an_inline_element_splits_it_into_anonymous_boxes() {
    // CSS 2 §9.2.1.1: the text before and after the block goes into
    // anonymous block boxes of the div around the span, the block gets a
    // box of its own between them.
    let (doc, layouts) = lay_out("<div><span>önce<p style='margin: 0'>blok</p>sonra</span></div>");
    let div = all(&doc, &local_name!("div"))[0];
    let anonymous = layouts.anonymous(div);
    let texts: Vec<&str> = anonymous.iter().map(|a| a.text.text()).collect();
    assert_eq!(texts, ["önce", "sonra"]);
    let p_id = all(&doc, &local_name!("p"))[0];
    assert_eq!(layouts.text(p_id).map(|text| text.text()), Some("blok"));
    // Relative to the div, the nearest box above it: the span has none.
    let p = *layouts.get(p_id).expect("the block has a box");
    let (before, after) = (anonymous[0].layout, anonymous[1].layout);
    assert_eq!(before.location.y, 0.0);
    assert_eq!(p.location.y, before.size.height);
    assert_eq!(after.location.y, p.location.y + p.size.height);
}

#[test]
fn a_block_alone_inside_an_inline_element_gets_its_box() {
    let (doc, layouts) =
        lay_out("<span><div style='width: 40px; height: 40px; background: red'></div></span>");
    let div = divs(&doc, &layouts)[0];
    assert_eq!(
        (
            div.location.x,
            div.location.y,
            div.size.width,
            div.size.height
        ),
        (0.0, 0.0, 40.0, 40.0)
    );
    // Nothing but the block: no empty line before or after it.
    let body = all(&doc, &local_name!("body"))[0];
    assert!(layouts.anonymous(body).is_empty());
    assert_eq!(layouts.get(body).unwrap().size.height, 40.0);
}

#[test]
fn a_block_deep_inside_inline_elements_splits_each_of_them() {
    let (doc, layouts) = lay_out("<div><a href=#>bir <b>iki<div>üç</div>dört</b> beş</a></div>");
    let outer = all(&doc, &local_name!("div"))[0];
    let texts: Vec<&str> = layouts
        .anonymous(outer)
        .iter()
        .map(|a| a.text.text())
        .collect();
    assert_eq!(texts, ["bir iki", "dört beş"]);
    // The text after the block keeps the bold of the `b` it is in.
    let after = &layouts.anonymous(outer)[1].text;
    let bold: Vec<bool> = after
        .lines()
        .layout
        .lines()
        .flat_map(|line| {
            line.items()
                .filter_map(|item| match item {
                    parley::PositionedLayoutItem::GlyphRun(run) => {
                        Some(crate::text::is_bold_face(run.run().font()))
                    }
                    parley::PositionedLayoutItem::InlineBox(_) => None,
                })
                .collect::<Vec<_>>()
        })
        .collect();
    assert_eq!(bold, [true, false], "{:?}", after.text());
}

#[test]
fn whitespace_around_a_block_inside_an_inline_element_makes_no_box() {
    // A card wrapped in a link, as pages write it.
    let (doc, layouts) =
        lay_out("<div><a href=#>\n  <div style='height: 30px'>kart</div>\n</a></div>");
    let outer = all(&doc, &local_name!("div"))[0];
    assert!(layouts.anonymous(outer).is_empty());
    assert_eq!(layouts.get(outer).unwrap().size.height, 30.0);
}

#[test]
fn a_split_inline_element_has_its_start_edge_first_and_its_end_edge_last() {
    // box-decoration-break: slice: the left border on the first fragment,
    // the right on the last, neither where the block splits it.
    let (doc, layouts) = lay_out(
        "<div><span style='border: 3px solid blue; background: red'>a<div>b</div>c</span></div>",
    );
    let outer = all(&doc, &local_name!("div"))[0];
    let anonymous = layouts.anonymous(outer);
    let borders: Vec<[f32; 4]> = anonymous
        .iter()
        .flat_map(|a| a.text.decorations().iter().map(|rect| rect.border))
        .collect();
    assert_eq!(borders, [[3.0, 0.0, 3.0, 3.0], [3.0, 3.0, 3.0, 0.0]]);
    // Each edge takes room in its own fragment's line only.
    let (plain_doc, plain) = lay_out("<div><span>a<div>b</div>c</span></div>");
    let plain_outer = all(&plain_doc, &local_name!("div"))[0];
    let widths = |layouts: &Layouts, id| -> Vec<f32> {
        layouts
            .anonymous(id)
            .iter()
            .map(|a| a.text.layout.width())
            .collect()
    };
    let (bordered, plain) = (widths(&layouts, outer), widths(&plain, plain_outer));
    let grown: Vec<f32> = bordered.iter().zip(&plain).map(|(b, p)| b - p).collect();
    assert_eq!(grown, [3.0, 3.0]);
}

#[test]
fn a_hidden_element_inside_an_inline_element_neither_shows_nor_splits_it() {
    let (doc, layouts) =
        lay_out("<div><span>a<b style='display: none'>gizli<div>blok</div></b>c</span></div>");
    let outer = all(&doc, &local_name!("div"))[0];
    assert_eq!(layouts.text(outer).map(|text| text.text()), Some("ac"));
}

#[test]
fn a_block_level_control_inside_a_label_gets_its_box() {
    let (doc, layouts) = lay_out(
        "<label><input type=checkbox style='display: block; width: 40px; height: 40px'> etiket</label>",
    );
    let input = all(&doc, &local_name!("input"))[0];
    let layout = layouts.get(input).expect("the checkbox has a box");
    assert_eq!((layout.size.width, layout.size.height), (40.0, 40.0));
    let body = all(&doc, &local_name!("body"))[0];
    let texts: Vec<&str> = layouts
        .anonymous(body)
        .iter()
        .map(|a| a.text.text())
        .collect();
    assert_eq!(texts, ["etiket"]);
}

#[test]
fn a_block_level_image_inside_an_inline_element_is_on_a_line_of_its_own() {
    // As beside blocks: a block-level replaced element is a block, not an
    // atom in the line.
    let (doc, layouts) = lay_out(
        "<div><span><img style='display: block; width: 30px; height: 20px'>sonra</span></div>",
    );
    let img = all(&doc, &local_name!("img"))[0];
    let image = layouts.get(img).expect("the image has a box");
    assert_eq!((image.location.y, image.size.height), (0.0, 20.0));
    let outer = all(&doc, &local_name!("div"))[0];
    let after = &layouts.anonymous(outer)[0];
    assert_eq!(
        (after.text.text(), after.layout.location.y),
        ("sonra", 20.0)
    );
}

/// The border-box sizes of the `input`s of `html`, in document order.
fn input_sizes(html: &str) -> Vec<(f32, f32)> {
    let (doc, layouts) = lay_out(html);
    all(&doc, &local_name!("input"))
        .into_iter()
        .map(|input| {
            let layout = layouts.get(input).expect("the input has a box");
            (layout.size.width, layout.size.height)
        })
        .collect()
}

#[test]
fn a_drawn_checkbox_or_radio_button_stretches_as_a_flex_item() {
    // Its 13 px is a natural size, not a width and height the user agent
    // sets: an auto cross size stretches, a given size stays (WPT
    // stretch-flex-item-checkbox-input and -radio-input).
    for kind in ["checkbox", "radio"] {
        let sizes = input_sizes(&format!(
            "<div style='display: flex; width: 50px; height: 50px'>\
             <input type={kind} style='width: 100%; margin: 0'></div>\
             <div style='display: flex; flex-direction: column; width: 50px; height: 50px'>\
             <input type={kind} style='height: 100%; margin: 0'></div>\
             <div style='display: flex; align-items: start'><input type={kind}></div>"
        ));
        assert_eq!(sizes, [(50.0, 50.0), (50.0, 50.0), (13.0, 13.0)], "{kind}");
    }
}

#[test]
fn a_drawn_checkbox_keeps_its_natural_size_where_the_style_leaves_it() {
    let sizes = input_sizes(
        "<input type=checkbox><input type=checkbox style='width: 30px'>\
         <input type=checkbox style='display: block'>\
         <input type=checkbox style='display: block; padding: 0 5px'>",
    );
    // In a line, with one dimension given, and as a block, which Taffy
    // would stretch to the container; a border-box width takes the
    // padding in.
    assert_eq!(
        sizes,
        [(13.0, 13.0), (30.0, 13.0), (13.0, 13.0), (23.0, 13.0)]
    );
}

#[test]
fn a_checkbox_left_to_the_page_has_no_natural_size() {
    // `appearance: none`: Chrome's natural size is none, so what the page
    // gives is all there is.
    let sizes = input_sizes(
        "<input type=checkbox style='appearance: none; border: 1px solid'>\
         <input type=radio style='appearance: none; width: 9px; height: 9px'>",
    );
    assert_eq!(sizes, [(2.0, 2.0), (9.0, 9.0)]);
}

#[test]
fn a_buttons_content_is_centred_in_it_unless_the_page_aligns_it() {
    // Chrome centres what a button holds when the button is higher; the
    // label of an input button too (M5.10).
    let (doc, layouts) = lay_out(
        "<button style='height: 40px; padding: 0; border: 0'>x</button>\
         <input type=submit style='height: 40px; padding: 0; border: 0'>\
         <button style='display: block; height: 40px; padding: 0; border: 0'>y</button>\
         <button style='height: 40px; padding: 0; border: 0; align-content: start'>z</button>",
    );
    let tops: Vec<f32> = all(&doc, &local_name!("button"))
        .into_iter()
        .chain(all(&doc, &local_name!("input")))
        .map(|button| layouts.anonymous(button)[0].layout.location.y)
        .collect();
    let line = layouts.anonymous(all(&doc, &local_name!("button"))[0])[0]
        .layout
        .size
        .height;
    let middle = (40.0 - line) / 2.0;
    assert_eq!(tops, [middle, middle, 0.0, middle], "{line}");
}

#[test]
fn a_drop_down_select_leaves_chromes_room_and_counts_grouped_options_indented() {
    // The widths, less the 1px border on each side: the widest label, with
    // Chrome's 4px before it and 16px for the arrow after it, which a
    // page's padding adds to; an option in a group counts 14px wider; with
    // `appearance: none` there is no room (M5.10, measured in Chrome).
    let (doc, layouts) = lay_out(
        "<select><option>Elma</option></select>\
         <select><optgroup label=g><option>Elma</option></optgroup></select>\
         <select style='padding: 0 10px'><option>Elma</option></select>\
         <select style='appearance: none'><option>Elma</option></select>\
         <select style='height: 40px'><option>Elma</option></select>",
    );
    let selects = all(&doc, &local_name!("select"));
    let label = |select| layouts.anonymous(select)[0].layout;
    let text = label(selects[3]).size.width;
    let widths: Vec<f32> = selects
        .iter()
        .map(|select| layouts.get(*select).unwrap().size.width - 2.0 - text)
        .collect();
    // Rounded to whole pixels where they are: within one.
    for (width, expected) in widths.iter().zip([20.0, 34.0, 40.0, 0.0, 20.0]) {
        assert!((width - expected).abs() <= 1.0, "{widths:?} {text}");
    }
    // The label sits 4px in and 1px down, centred in a higher select.
    let first = label(selects[0]);
    assert_eq!((first.location.x, first.location.y), (5.0, 2.0));
    let high = label(selects[4]);
    assert_eq!(high.location.y, 1.0 + (38.0 - high.size.height) / 2.0);
}

/// Lay out `html` from nothing, and keep the tree it leaves.
fn tree_of(html: &str) -> (Document, super::LayoutState) {
    let doc = Document::parse_html(html);
    let styles = StyleEngine::with_font_metrics(
        WIDTH,
        HEIGHT,
        std::sync::Arc::new(crate::text::EmbeddedFontMetrics),
    )
    .style(&doc);
    let (_, state) = layout(
        &doc,
        &styles,
        &crate::resources::Resources::default(),
        &mut TextEngine::new(),
        (WIDTH, HEIGHT),
        None,
    );
    (doc, state)
}

/// Text in its block's own language is in the paragraph's base style: no
/// styled range repeats it (M5.13: B16 found one over every paragraph of
/// a page with `<html lang>`, 305 bytes each). Text in another language
/// keeps its own.
#[test]
fn text_in_its_block_s_language_needs_no_styled_range() {
    let (doc, state) = tree_of(
        "<html lang=tr><body><p>bir iki</p><p>üç <span lang=en>four</span></p></body></html>",
    );
    let paragraphs: Vec<&crate::text::Paragraph> = all(&doc, &local_name!("p"))
        .into_iter()
        .map(|p| {
            &**state.nodes[p.index() as usize]
                .paragraph
                .as_ref()
                .expect("a paragraph")
        })
        .collect();
    let (turkish, english) = (crate::fonts::language("tr"), crate::fonts::language("en"));
    assert!(turkish.is_some() && english.is_some());
    assert_eq!(paragraphs[0].languages(), (turkish, vec![]));
    assert_eq!(
        paragraphs[1].languages(),
        (turkish, vec![("four", english)])
    );
}

/// Boxes styled alike hold one Taffy style between them (M5.13: B16 found
/// 488 bytes of it in each of the card page's 30 000 boxes, which Stylo
/// gives five computed styles).
#[test]
fn boxes_styled_alike_share_one_style() {
    let cards: String = (0..50)
        .map(|i| {
            format!(
                "<div class=card><div class=title>Kart {i}</div><div class=text>Metin {i}.</div></div>"
            )
        })
        .collect();
    let (_doc, state) = tree_of(&format!(
        "<style>.card {{ padding: 8px; border: 1px solid #ccc }} .title {{ font-weight: bold }} \
         .text {{ color: #555 }}</style><body>{cards}</body>"
    ));
    let boxes: Vec<&super::BoxData> = state
        .nodes
        .iter()
        .filter_map(|node| node.0.as_deref())
        .filter(|node| node.in_tree)
        .collect();
    // Equal styles are looked for among the boxes of one computed style:
    // one held per computed style and value.
    let mut values: Vec<(usize, &taffy::Style<super::Atom>)> = Vec::new();
    let mut held: Vec<*const taffy::Style<super::Atom>> = Vec::new();
    for node in &boxes {
        let source = node
            .style_source
            .as_ref()
            .map_or(0, |source| &**source as *const _ as usize);
        if !values
            .iter()
            .any(|(from, style)| *from == source && **style == *node.style)
        {
            values.push((source, &node.style));
        }
        let at: *const taffy::Style<super::Atom> = &*node.style;
        if !held.contains(&at) {
            held.push(at);
        }
    }
    assert!(boxes.len() > 150, "{}", boxes.len());
    assert!(values.len() < 10, "{}", values.len());
    assert_eq!(
        held.len(),
        values.len(),
        "one style per computed style and value"
    );
}

/// A style shared and then changed for one box changes for that box only.
#[test]
fn a_shared_style_changed_changes_one_box() {
    let mut style = super::SharedStyle::from(taffy::Style::DEFAULT);
    let other = style.clone();
    style.flex_grow = 2.0;
    assert_eq!(other.flex_grow, 0.0);
    assert_eq!(style.flex_grow, 2.0);
}

/// Styles are compared by value, wherever they are held: a box built again
/// alike keeps Taffy's cache (`keep_unchanged`) though its style was made
/// again.
#[test]
fn equal_styles_held_apart_are_equal() {
    let one = super::SharedStyle::from(taffy::Style::DEFAULT);
    let other = super::SharedStyle::from(taffy::Style::DEFAULT);
    assert!(one == other);
    let mut grown = other.clone();
    grown.flex_grow = 1.0;
    assert!(one != grown);
}

#[test]
fn only_the_slots_that_make_a_box_hold_one() {
    // Text and white space, an element inside `display: none` and the room
    // kept for the arena to grow make no box, and hold none (M5.13: B16
    // found a full node, 2064 bytes, in each).
    let (doc, state) = tree_of(
        "<body>\n<div>a <span>b</span></div>\n<div style='display: none'><p>c</p></div>\n<p>d</p></body>",
    );
    let boxed = |at: usize| state.nodes[at].0.is_some();
    let mut stack = vec![(doc.root(), false)];
    let mut texts = 0;
    while let Some((id, hidden)) = stack.pop() {
        let element = doc.node(id).and_then(|node| node.as_element());
        let hidden = hidden
            || element.is_some_and(|element| {
                element
                    .attr(&local_name!("style"))
                    .is_some_and(|style| style.contains("none"))
            });
        if element.is_none() && id != doc.root() {
            texts += 1;
            assert!(!boxed(id.index() as usize), "text {id:?} holds a box");
        }
        if hidden {
            assert!(!boxed(id.index() as usize), "{id:?} inside display: none");
        }
        stack.extend(doc.children(id).map(|child| (child, hidden)));
    }
    assert!(texts >= 5, "the page has text and white space");
    let arena = doc.capacity_hint();
    assert!(state.slots > arena, "room to grow");
    assert!((arena..state.slots).all(|at| !boxed(at)));
    // Each box made is in the tree: nothing is written where none is.
    for (at, node) in state.nodes.iter().enumerate() {
        assert!(
            node.0.is_none() || node.in_tree,
            "slot {at} holds a box out of the tree"
        );
    }
}

#[test]
fn only_the_boxes_that_have_rare_fields_hold_them() {
    // Cards hold none (M5.13); an image, a checkbox, an absolutely
    // positioned element, a select's label and a textarea each hold theirs.
    let (doc, state) = tree_of(
        "<body><div class=card><div>Kart 1</div><div>bir cümle</div></div>\
         <img id=img><input id=check type=checkbox>\
         <div style='position: relative'><span id=abs style='position: absolute'>x</span></div>\
         <select id=select><option>bir</option><option>iki</option></select>\
         <textarea id=area></textarea></body>",
    );
    let by_id = |id: &str| {
        let mut stack = vec![doc.root()];
        while let Some(node) = stack.pop() {
            if doc
                .node(node)
                .and_then(|node| node.as_element())
                .is_some_and(|element| element.attr(&local_name!("id")) == Some(id))
            {
                return node.index() as usize;
            }
            stack.extend(doc.children(node));
        }
        panic!("no #{id}");
    };
    let rare = |at: usize| state.nodes[at].rare.as_deref();
    for div in all(&doc, &local_name!("div")).into_iter().take(3) {
        assert!(rare(div.index() as usize).is_none(), "a card's box");
    }
    assert!(rare(by_id("img")).is_some_and(|rare| rare.replaced.is_some()));
    assert!(rare(by_id("check")).is_some_and(|rare| rare.check_control));
    assert!(rare(by_id("abs")).is_some_and(|rare| rare.static_position.is_some()));
    assert!(rare(by_id("area")).is_some_and(|rare| rare.field && rare.field_height.is_some()));
    // The select's label is an anonymous box after the arena's slots.
    let labels = state.nodes[state.slots..]
        .iter()
        .filter_map(|node| node.rare.as_deref())
        .filter(|rare| rare.option_labels.len() == 2)
        .count();
    assert_eq!(labels, 1, "the select's label holds its options");
    // Every box with rare fields is one of those.
    let holding = state
        .nodes
        .iter()
        .filter(|node| node.rare.is_some())
        .count();
    assert!(holding <= 6, "{holding} boxes hold rare fields");
    // 944 bytes with the rare fields in it.
    assert!(
        size_of::<super::BoxData>() <= 888,
        "a box is {} bytes",
        size_of::<super::BoxData>()
    );
}

#[test]
fn a_box_holds_its_key_and_unrounded_layout_in_less_room() {
    // Two anonymous paragraph boxes in one block, one in another, and an
    // absolutely positioned element's placeholder.
    let (_, state) = tree_of(
        "<body><div>bir<div>iki</div>üç</div><div>dört<p>beş</p></div>\
         <div style='position: relative'><p>altı</p>\
         <span style='position: absolute; display: block'>yedi</span></div></body>",
    );
    let (mut anonymous, mut placeholders, mut elements) = (Vec::new(), 0, 0);
    for node in &state.nodes {
        match (node.kind, node.key()) {
            (super::BoxKind::Anonymous(block), key) => {
                let shape = node.shape_key.expect("an anonymous box's shape key");
                assert_eq!(key, Some(super::BoxKey::Anonymous(block, shape)));
                anonymous.push(key);
            }
            (super::BoxKind::Placeholder(element), key) => {
                assert_eq!(key, Some(super::BoxKey::Placeholder(element)));
                placeholders += 1;
            }
            (super::BoxKind::Element, key) => {
                assert_eq!(key, Some(super::BoxKey::Element));
                elements += 1;
            }
            (super::BoxKind::Unkeyed, key) => assert_eq!(key, None),
        }
    }
    assert!(anonymous.len() >= 3, "{} anonymous boxes", anonymous.len());
    assert_eq!(placeholders, 1);
    assert!(elements >= 6, "{elements} element boxes");
    // Each anonymous box is told apart by its block and its text.
    let distinct: std::collections::HashSet<_> = anonymous.iter().collect();
    assert_eq!(distinct.len(), anonymous.len());

    // What Taffy rounds is what it wrote, but for what Erk never reads.
    let side = |base: f32| taffy::Rect {
        left: base,
        right: base + 1.0,
        top: base + 2.0,
        bottom: base + 3.0,
    };
    let written = Layout {
        order: 7,
        location: taffy::Point { x: 1.5, y: 2.25 },
        size: taffy::Size {
            width: 30.75,
            height: 40.5,
        },
        scrollbar_size: taffy::Size {
            width: 9.0,
            height: 9.0,
        },
        border: side(1.0),
        padding: side(5.0),
        margin: side(9.0),
        ..Layout::new()
    };
    let read = super::Unrounded::of(&written).layout();
    assert_eq!(
        (
            read.location,
            read.size,
            read.border,
            read.padding,
            read.margin
        ),
        (
            written.location,
            written.size,
            written.border,
            written.padding,
            written.margin
        )
    );
    assert_eq!((read.order, read.scrollbar_size), (0, taffy::Size::ZERO));

    // 408 bytes with the whole unrounded layout, the whole key and a `Vec`
    // of the blocks it pushed.
    assert!(
        size_of::<super::BoxData>() <= 352,
        "a box is {} bytes",
        size_of::<super::BoxData>()
    );
}

#[test]
fn room_made_for_the_arena_holds_no_box() {
    // The arena outgrew the room kept: the anonymous boxes move up, and
    // the slots between stay empty; the boxes keep naming their children.
    let (_, mut state) =
        tree_of("<body><div>a<img style='display: inline-block'><div>b</div>c</div></body>");
    let boxes =
        |state: &super::LayoutState| state.nodes.iter().filter(|node| node.0.is_some()).count();
    let before = boxes(&state);
    let anonymous: Vec<usize> = (state.slots..state.nodes.len())
        .filter(|at| state.nodes[*at].0.is_some())
        .collect();
    assert!(anonymous.len() >= 2, "the anonymous boxes around the block");
    let old = state.slots;
    // The block that holds the anonymous boxes, and its children.
    let holder = (0..old)
        .find(|at| {
            state.nodes[*at]
                .children
                .iter()
                .any(|child| usize::from(*child) >= old)
        })
        .expect("a block holds them");
    let children: Vec<usize> = state.nodes[holder]
        .children
        .iter()
        .map(|child| usize::from(*child))
        .collect();
    state.grow(old + 100);
    // It names them where they moved to.
    let moved: Vec<usize> = children
        .iter()
        .map(|at| if *at >= old { at + 100 } else { *at })
        .collect();
    let now: Vec<usize> = state.nodes[holder]
        .children
        .iter()
        .map(|child| usize::from(*child))
        .collect();
    assert_eq!(now, moved);
    assert_eq!(state.slots, old + 100);
    assert!((old..old + 100).all(|at| state.nodes[at].0.is_none()));
    assert_eq!(boxes(&state), before);
    for at in anonymous {
        let moved = &state.nodes[at + 100];
        assert!(moved.in_tree);
        // Its atomic inline, an element, kept its slot.
        assert!(moved.children.iter().all(|child| usize::from(*child) < old));
    }
}

/// A paragraph box not laid out again keeps the text made for it while its
/// content box keeps its size, wherever the box lands; when the size
/// changes, a relative offset in percent follows it (M5.4). The box holds
/// the size it was made for, not its whole layout (M5.13).
#[test]
fn a_paragraph_that_only_moves_keeps_its_text() {
    let mut doc = Document::parse_html(
        "<body style='margin: 0'><div id=c style='width: 400px'>\
         <div id=a style='height: 10px'></div>\
         <p id=p style='margin: 0'>metin <span style='position: relative; left: 50%'>kayan</span></p>\
         </div></body>",
    );
    let by_id = |doc: &Document, id: &str| {
        let mut stack = vec![doc.root()];
        while let Some(node) = stack.pop() {
            if doc
                .node(node)
                .and_then(|node| node.as_element())
                .is_some_and(|element| element.attr(&local_name!("id")) == Some(id))
            {
                return node;
            }
            stack.extend(doc.children(node));
        }
        panic!("no #{id}");
    };
    let (c, a, p) = (by_id(&doc, "c"), by_id(&doc, "a"), by_id(&doc, "p"));
    let mut text = TextEngine::new();
    let mut frame = |doc: &Document, previous: Option<(super::LayoutState, Vec<NodeId>)>| {
        let styles = StyleEngine::with_font_metrics(
            WIDTH,
            HEIGHT,
            std::sync::Arc::new(crate::text::EmbeddedFontMetrics),
        )
        .style(doc);
        let touched = previous.as_ref().map(|(_, deep)| super::Touched {
            deep: deep.clone(),
            shallow: Vec::new(),
        });
        layout(
            doc,
            &styles,
            &crate::resources::Resources::default(),
            &mut text,
            (WIDTH, HEIGHT),
            previous.map(|(state, _)| state).zip(touched.as_ref()),
        )
    };
    let held = |layouts: &Layouts| layouts.laid_out(p).unwrap().text.clone().unwrap();
    let (first, state) = frame(&doc, None);
    let before = held(&first);
    assert_eq!(first.get(p).unwrap().location.y, 10.0);
    assert_eq!(before.relative, [(200.0, 0.0)]);

    // The block above grows: the paragraph moves down, as wide as it was.
    doc.set_attr(a, "style", "height: 30px").unwrap();
    let (moved, state) = frame(&doc, Some((state, vec![a])));
    assert_eq!(moved.get(p).unwrap().location.y, 30.0);
    assert!(
        std::sync::Arc::ptr_eq(&before, &held(&moved)),
        "a paragraph that only moved made its text again"
    );

    // Its container narrows: the offset in percent follows the width.
    doc.set_attr(c, "style", "width: 200px").unwrap();
    let (narrow, _) = frame(&doc, Some((state, vec![c])));
    let after = held(&narrow);
    assert!(!std::sync::Arc::ptr_eq(&before, &after));
    assert_eq!(after.relative, [(100.0, 0.0)]);
    assert!(
        size_of::<super::BoxData>() <= 536,
        "a box is {} bytes",
        size_of::<super::BoxData>()
    );
}

/// A box holds its unrounded layout alone: Taffy rounds the whole tree
/// again every frame, and the final layout lives in the frame (M5.13). A
/// box Taffy's cache skips still lands where a whole layout puts it, at a
/// fraction of a pixel rounded the same way.
#[test]
fn a_box_not_laid_out_again_is_rounded_again() {
    let html = "<body style='margin: 0'><div id=a style='height: 10.4px'></div>\
                <div id=b style='height: 20.3px; padding-top: 0.6px'>\
                <div id=d style='height: 5.5px'></div></div>\
                <div id=e style='height: 3px'></div></body>";
    let mut doc = Document::parse_html(html);
    let by_id = |doc: &Document, id: &str| {
        let mut stack = vec![doc.root()];
        while let Some(node) = stack.pop() {
            if doc
                .node(node)
                .and_then(|node| node.as_element())
                .is_some_and(|element| element.attr(&local_name!("id")) == Some(id))
            {
                return node;
            }
            stack.extend(doc.children(node));
        }
        panic!("no #{id}");
    };
    let (b, d, e) = (by_id(&doc, "b"), by_id(&doc, "d"), by_id(&doc, "e"));
    let mut text = TextEngine::new();
    let mut frame = |doc: &Document, previous: Option<(super::LayoutState, Vec<NodeId>)>| {
        let styles = StyleEngine::with_font_metrics(
            WIDTH,
            HEIGHT,
            std::sync::Arc::new(crate::text::EmbeddedFontMetrics),
        )
        .style(doc);
        let touched = previous.as_ref().map(|(_, deep)| super::Touched {
            deep: deep.clone(),
            shallow: Vec::new(),
        });
        layout(
            doc,
            &styles,
            &crate::resources::Resources::default(),
            &mut text,
            (WIDTH, HEIGHT),
            previous.map(|(state, _)| state).zip(touched.as_ref()),
        )
    };
    let (first, state) = frame(&doc, None);
    let (at_b, at_d) = (*first.get(b).unwrap(), *first.get(d).unwrap());
    assert_eq!(at_b.location.y, 10.0);
    assert_eq!((at_d.location.y, at_d.size.height), (1.0, 6.0));

    // The last box grows; the ones above it are not laid out again.
    doc.set_attr(e, "style", "height: 9px").unwrap();
    let (second, _) = frame(&doc, Some((state, vec![e])));
    assert!(second.laid_out < first.laid_out, "{}", second.laid_out);
    assert_eq!(*second.get(b).unwrap(), at_b);
    assert_eq!(*second.get(d).unwrap(), at_d);
    assert_eq!(second.get(e).unwrap().size.height, 9.0);
    assert!(
        size_of::<super::BoxData>() <= 448,
        "a box is {} bytes",
        size_of::<super::BoxData>()
    );
}

/// A block taken as it is gives its absolutely positioned descendants to
/// the containing block built again above it, from what its build found;
/// the list lives with the fields few boxes have (M5.13: on B16's page of
/// 10 000 cards no box has one).
#[test]
fn a_block_taken_as_it_is_gives_its_absolute_element_again() {
    let html = "<body style='margin: 0'>\
                <div id=c style='position: relative; padding: 4px'>\
                <div id=p style='height: 10px'>\
                <div id=x style='position: absolute; left: 5px; top: 6px; \
                width: 7px; height: 8px'></div></div></div></body>";
    let mut doc = Document::parse_html(html);
    let by_id = |doc: &Document, id: &str| {
        let mut stack = vec![doc.root()];
        while let Some(node) = stack.pop() {
            if doc
                .node(node)
                .and_then(|node| node.as_element())
                .is_some_and(|element| element.attr(&local_name!("id")) == Some(id))
            {
                return node;
            }
            stack.extend(doc.children(node));
        }
        panic!("no #{id}");
    };
    let (c, x) = (by_id(&doc, "c"), by_id(&doc, "x"));
    let mut text = TextEngine::new();
    let mut frame = |doc: &Document, previous: Option<(super::LayoutState, Vec<NodeId>)>| {
        let styles = StyleEngine::with_font_metrics(
            WIDTH,
            HEIGHT,
            std::sync::Arc::new(crate::text::EmbeddedFontMetrics),
        )
        .style(doc);
        let touched = previous.as_ref().map(|(_, shallow)| super::Touched {
            deep: Vec::new(),
            shallow: shallow.clone(),
        });
        layout(
            doc,
            &styles,
            &crate::resources::Resources::default(),
            &mut text,
            (WIDTH, HEIGHT),
            previous.map(|(state, _)| state).zip(touched.as_ref()),
        )
    };
    let (first, state) = frame(&doc, None);
    let at_x = *first.get(x).unwrap();
    // Placed from its parent in the DOM, which sits in the padding.
    assert_eq!((at_x.location.x, at_x.location.y), (1.0, 2.0));
    assert_eq!((at_x.size.width, at_x.size.height), (7.0, 8.0));

    // The containing block gains a child: it is built again, the block
    // that found the element is not.
    let more = doc.create_element("div").unwrap();
    doc.set_attr(more, "style", "height: 3px").unwrap();
    doc.append(c, more);
    let (second, _) = frame(&doc, Some((state, vec![c])));
    assert!(second.laid_out < first.laid_out, "{}", second.laid_out);
    // Its place among the containing block's children moves on by one.
    let place = |layout: &Layout| (layout.location, layout.size);
    assert_eq!(second.get(x).map(place), Some(place(&at_x)));
    let (whole, _) = frame(&doc, None);
    assert_eq!(whole.get(x).map(place), Some(place(&at_x)));
    assert!(
        size_of::<super::BoxData>() <= 408,
        "a box is {} bytes",
        size_of::<super::BoxData>()
    );
}

/// The element of `doc` with the id `id`.
fn by_id(doc: &Document, id: &str) -> NodeId {
    let mut stack = vec![doc.root()];
    while let Some(node) = stack.pop() {
        if doc
            .node(node)
            .and_then(|node| node.as_element())
            .is_some_and(|element| element.attr(&local_name!("id")) == Some(id))
        {
            return node;
        }
        stack.extend(doc.children(node));
    }
    panic!("no #{id}");
}

/// `doc` laid out after `previous`, the tree the last layout left, with
/// the nodes `touched` names changed; and each node's layouts compared
/// with a layout from nothing's.
fn placed_again(
    text: &mut TextEngine,
    doc: &Document,
    previous: Option<(super::LayoutState, super::Touched)>,
) -> (Layouts, super::LayoutState) {
    let styles = StyleEngine::with_font_metrics(
        WIDTH,
        HEIGHT,
        std::sync::Arc::new(crate::text::EmbeddedFontMetrics),
    )
    .style(doc);
    let resources = crate::resources::Resources::default();
    let (state, touched) = previous.unzip();
    let (layouts, state) = layout(
        doc,
        &styles,
        &resources,
        text,
        (WIDTH, HEIGHT),
        state.zip(touched.as_ref()),
    );
    let (fresh, _) = layout(
        doc,
        &styles,
        &resources,
        &mut TextEngine::new(),
        (WIDTH, HEIGHT),
        None,
    );
    let mut stack = vec![doc.root()];
    while let Some(node) = stack.pop() {
        assert_eq!(layouts.get(node), fresh.get(node), "{node:?}");
        let anonymous = |layouts: &Layouts| {
            layouts
                .anonymous(node)
                .iter()
                .map(|anonymous| anonymous.layout)
                .collect::<Vec<_>>()
        };
        assert_eq!(anonymous(&layouts), anonymous(&fresh), "{node:?}");
        stack.extend(doc.children(node));
    }
    (layouts, state)
}

fn deep(nodes: &[NodeId]) -> super::Touched {
    super::Touched {
        deep: nodes.to_vec(),
        shallow: Vec::new(),
    }
}

/// A frame places only the boxes whose layout or place changed: the rest
/// keep their final layouts from the frame before. On B20's page of
/// 10 000 elements a keystroke placed all 10 000 boxes (M5.14).
#[test]
fn a_frame_places_again_only_the_boxes_that_moved() {
    let html = "<body style='margin: 0'><div id=a style='height: 10.4px'></div>\
                <div id=b style='height: 20.3px; padding-top: 0.6px'>\
                <div id=d style='height: 5.5px'></div></div>\
                <div id=e style='height: 3px'></div></body>";
    let mut doc = Document::parse_html(html);
    let (a, e) = (by_id(&doc, "a"), by_id(&doc, "e"));
    let mut text = TextEngine::new();
    let (first, state) = placed_again(&mut text, &doc, None);
    assert_eq!(first.placed, 7, "the document, html, body and four divs");

    // The last box grows: it, and the boxes that hold it, are placed.
    doc.set_attr(e, "style", "height: 9px").unwrap();
    let (second, state) = placed_again(&mut text, &doc, Some((state, deep(&[e]))));
    assert_eq!(second.placed, 4, "e, body, html and the document");

    // The first box grows by a fraction: the boxes after it move, and
    // what they hold rounds otherwise (d lands a pixel nearer b's top).
    doc.set_attr(a, "style", "height: 10.6px").unwrap();
    let (third, _) = placed_again(&mut text, &doc, Some((state, deep(&[a]))));
    assert_eq!(third.placed, 7);
}

/// A paragraph whose text changes without its size is placed with what
/// holds it, and none of its siblings.
#[test]
fn text_changed_in_place_places_its_box_and_those_above() {
    let html = "<body style='margin: 0'><div style='height: 10px'></div>\
                <p id=p style='margin: 0; width: 100px'>abc</p>\
                <div style='height: 10px'></div></body>";
    let mut doc = Document::parse_html(html);
    let p = by_id(&doc, "p");
    let mut text = TextEngine::new();
    let (first, state) = placed_again(&mut text, &doc, None);
    assert_eq!(first.placed, 6);
    let abc = doc.children(p).next().unwrap();
    doc.set_text(abc, "abd").unwrap();
    let touched = super::Touched {
        deep: Vec::new(),
        shallow: vec![p],
    };
    let (second, _) = placed_again(&mut text, &doc, Some((state, touched)));
    assert_eq!(second.placed, 4, "p, body, html and the document");
}

/// A box added, or one gone, changes which boxes there are: every box is
/// placed again.
#[test]
fn a_box_added_places_every_box_again() {
    let html = "<body style='margin: 0'><div id=a style='height: 10px'></div></body>";
    let mut doc = Document::parse_html(html);
    let a = by_id(&doc, "a");
    let body = doc.node(a).and_then(|node| node.parent()).unwrap();
    let mut text = TextEngine::new();
    let (_, state) = placed_again(&mut text, &doc, None);
    let b = doc.create_element("div").unwrap();
    doc.append(body, b);
    let (second, state) = placed_again(&mut text, &doc, Some((state, deep(&[body]))));
    assert_eq!(second.placed, 5);
    assert!(doc.remove(a));
    let (third, _) = placed_again(&mut text, &doc, Some((state, deep(&[body]))));
    assert_eq!(third.placed, 4);
}

/// An element moved to its static position leaves final layouts placing
/// alone does not give: the frame after places every box again.
#[test]
fn a_box_at_its_static_position_places_every_box_again() {
    let html = "<body style='margin: 0'><div style='height: 10px'></div>\
                <div style='position: absolute; width: 5px; height: 5px'></div>\
                <div id=e style='height: 3px'></div></body>";
    let mut doc = Document::parse_html(html);
    let e = by_id(&doc, "e");
    let mut text = TextEngine::new();
    let (first, state) = placed_again(&mut text, &doc, None);
    doc.set_attr(e, "style", "height: 9px").unwrap();
    let (second, _) = placed_again(&mut text, &doc, Some((state, deep(&[e]))));
    assert_eq!(second.placed, first.placed);
}

/// A box built again as nothing, all zeros as a box never laid out is,
/// is placed again all the same.
#[test]
fn a_box_built_again_as_nothing_is_placed_again() {
    let html = "<body style='margin: 0'><div id=a style='width: 10px; height: 10px'></div>\
                <div style='height: 3px'></div></body>";
    let mut doc = Document::parse_html(html);
    let a = by_id(&doc, "a");
    let mut text = TextEngine::new();
    let (_, state) = placed_again(&mut text, &doc, None);
    doc.set_attr(a, "style", "width: 0; height: 0").unwrap();
    let (second, _) = placed_again(&mut text, &doc, Some((state, deep(&[a]))));
    assert_eq!(second.get(a).unwrap().size.width, 0.0);
}

/// An element moved to its static position leaves final layouts placing
/// alone does not give: the frame after places every box again, its
/// containing block not built again.
#[test]
fn a_box_at_its_static_position_in_a_box_kept_places_every_box_again() {
    let html = "<body style='margin: 0'><div style='position: relative'>\
                <div style='height: 10px'></div>\
                <div style='position: absolute; width: 5px; height: 5px'></div></div>\
                <div id=e style='height: 3px'></div></body>";
    let mut doc = Document::parse_html(html);
    let e = by_id(&doc, "e");
    let mut text = TextEngine::new();
    let (first, state) = placed_again(&mut text, &doc, None);
    doc.set_attr(e, "style", "height: 9px").unwrap();
    let (second, _) = placed_again(&mut text, &doc, Some((state, deep(&[e]))));
    assert_eq!(second.placed, first.placed);
}

/// An arena grown moves the anonymous boxes up, those of blocks not built
/// again too: every box is placed again.
#[test]
fn an_arena_grown_places_every_box_again() {
    let html = "<body style='margin: 0'><div>text<div></div></div>\
                <div id=e style='height: 3px'></div></body>";
    let mut doc = Document::parse_html(html);
    let e = by_id(&doc, "e");
    let mut text = TextEngine::new();
    let (first, state) = placed_again(&mut text, &doc, None);
    for _ in 0..200 {
        doc.create_element("div").unwrap();
    }
    doc.set_attr(e, "style", "height: 9px").unwrap();
    let (second, _) = placed_again(&mut text, &doc, Some((state, deep(&[e]))));
    assert_eq!(second.placed, first.placed);
}

/// A box that takes a static position where it is in the tree, under its
/// containing block, adds to what placing collects: every box is placed
/// again.
#[test]
fn a_box_taking_a_static_position_places_every_box_again() {
    let html = "<body style='margin: 0'><div style='position: relative'>\
                <div style='height: 10px'></div><div id=s style='height: 5px'></div>\
                <div style='height: 7px'></div></div></body>";
    let mut doc = Document::parse_html(html);
    let s = by_id(&doc, "s");
    let mut text = TextEngine::new();
    let (first, state) = placed_again(&mut text, &doc, None);
    doc.set_attr(s, "style", "position: absolute; width: 5px; height: 5px")
        .unwrap();
    let (second, _) = placed_again(&mut text, &doc, Some((state, deep(&[s]))));
    assert_eq!(
        second.placed,
        first.placed + 1,
        "and the placeholder in its place"
    );
}

/// A paragraph whose atom a relatively positioned inline comes to hold
/// adds to what placing collects: every box is placed again.
#[test]
fn a_paragraph_moving_an_atom_places_every_box_again() {
    let html = "<body style='margin: 0'><p style='margin: 0'>a <span id=r>\
                <span style='display: inline-block; width: 5px; height: 5px'></span>\
                </span></p></body>";
    let mut doc = Document::parse_html(html);
    let r = by_id(&doc, "r");
    let mut text = TextEngine::new();
    let (first, state) = placed_again(&mut text, &doc, None);
    doc.set_attr(r, "style", "position: relative; top: 3px")
        .unwrap();
    let (second, _) = placed_again(&mut text, &doc, Some((state, deep(&[r]))));
    assert_eq!(second.placed, first.placed);
}

/// Text changed in an anonymous paragraph makes the paragraph again, in a
/// new slot: the box it was, placed again with what holds it and none of
/// its siblings. B20's field is in such a paragraph, and every keystroke
/// placed every box (M5.14).
#[test]
fn an_anonymous_paragraph_made_again_places_only_it_and_those_above() {
    let html = "<body style='margin: 0'>text <span id=s>abc</span>\
                <div style='height: 10px'></div><div style='height: 10px'></div></body>";
    let mut doc = Document::parse_html(html);
    let s = by_id(&doc, "s");
    let mut text = TextEngine::new();
    let (first, state) = placed_again(&mut text, &doc, None);
    assert_eq!(
        first.placed, 6,
        "the document, html, body, the paragraph, two divs"
    );
    let abc = doc.children(s).next().unwrap();
    for value in ["abd", "abdefgh"] {
        doc.set_text(abc, value).unwrap();
    }
    let touched = super::Touched {
        deep: Vec::new(),
        shallow: vec![s],
    };
    let (second, state) = placed_again(&mut text, &doc, Some((state, touched)));
    assert_eq!(
        second.placed, 4,
        "the paragraph, body, html and the document"
    );
    doc.set_text(abc, "a").unwrap();
    let touched = super::Touched {
        deep: Vec::new(),
        shallow: vec![s],
    };
    let (third, _) = placed_again(&mut text, &doc, Some((state, touched)));
    assert_eq!(
        third.placed, 4,
        "and again, from the slot it was renamed to"
    );
}

/// `doc` laid out after `previous`, the layouts and the tree the last
/// layout left, with the nodes `touched` names changed: the last layouts
/// are handed on to be written in. Each node's layouts and text are
/// compared with a layout from nothing's.
fn written_again(
    text: &mut TextEngine,
    doc: &Document,
    previous: Option<(Layouts, super::LayoutState, super::Touched)>,
) -> (Layouts, super::LayoutState, super::Since) {
    let styles = StyleEngine::with_font_metrics(
        WIDTH,
        HEIGHT,
        std::sync::Arc::new(crate::text::EmbeddedFontMetrics),
    )
    .style(doc);
    let resources = crate::resources::Resources::default();
    let (last, state, touched) = match previous {
        Some((last, state, touched)) => (Some(last), Some(state), Some(touched)),
        None => (None, None, None),
    };
    let (layouts, state, since) = super::layout_over(
        doc,
        &styles,
        &resources,
        text,
        (WIDTH, HEIGHT),
        state.zip(touched.as_ref()),
        last,
    );
    let (fresh, _) = layout(
        doc,
        &styles,
        &resources,
        &mut TextEngine::new(),
        (WIDTH, HEIGHT),
        None,
    );
    let text_of = |shaped: &super::ShapedText| {
        (
            shaped.text().to_owned(),
            shaped.layout.width(),
            shaped.layout.height,
        )
    };
    let mut stack = vec![doc.root()];
    while let Some(node) = stack.pop() {
        assert_eq!(layouts.get(node), fresh.get(node), "{node:?}");
        assert_eq!(
            layouts.text(node).map(text_of),
            fresh.text(node).map(text_of),
            "{node:?}"
        );
        let anonymous = |layouts: &Layouts| {
            layouts
                .anonymous(node)
                .iter()
                .map(|anonymous| (anonymous.layout, text_of(&anonymous.text)))
                .collect::<Vec<_>>()
        };
        assert_eq!(anonymous(&layouts), anonymous(&fresh), "{node:?}");
        stack.extend(doc.children(node));
    }
    (layouts, state, since)
}

/// A frame that places again only some boxes writes only those in the
/// last frame's boxes, and says which changed: B20's keystroke made all
/// 10 000 again, and the scroll tables compared them all (M5.14).
#[test]
fn a_frame_writes_again_only_the_boxes_placed_again() {
    let html = "<body style='margin: 0'><div id=a style='height: 10.4px'></div>\
                <div id=b style='height: 20.3px; padding-top: 0.6px'>\
                <div id=d style='height: 5.5px'></div></div>\
                <div id=e style='height: 3px'></div></body>";
    let mut doc = Document::parse_html(html);
    let (a, e) = (by_id(&doc, "a"), by_id(&doc, "e"));
    let mut text = TextEngine::new();
    let (first, state, since) = written_again(&mut text, &doc, None);
    assert_eq!(first.written, 7, "the document, html, body and four divs");
    assert!(matches!(since, super::Since::Fresh(None)));

    // The last box grows: it, and the boxes that hold it, are written.
    doc.set_attr(e, "style", "height: 9px").unwrap();
    let (second, state, since) = written_again(&mut text, &doc, Some((first, state, deep(&[e]))));
    assert_eq!(second.written, 4, "e, body, html and the document");
    assert!(matches!(since, super::Since::Patched(None)), "boxes grew");

    // The first box grows by a fraction: every box moves or rounds
    // otherwise.
    doc.set_attr(a, "style", "height: 10.6px").unwrap();
    let (third, _, _) = written_again(&mut text, &doc, Some((second, state, deep(&[a]))));
    assert_eq!(third.written, 7);
}

/// A paragraph whose text changes without its size is written with what
/// holds it, and is the one slot whose text changed.
#[test]
fn text_changed_in_place_writes_its_box_and_tells_it_changed() {
    let html = "<body style='margin: 0'><div style='height: 10px'></div>\
                <p id=p style='margin: 0; width: 100px'>abc</p>\
                <div style='height: 10px'></div></body>";
    let mut doc = Document::parse_html(html);
    let p = by_id(&doc, "p");
    let mut text = TextEngine::new();
    let (first, state, _) = written_again(&mut text, &doc, None);
    let abc = doc.children(p).next().unwrap();
    doc.set_text(abc, "abcabc").unwrap();
    let touched = super::Touched {
        deep: Vec::new(),
        shallow: vec![p],
    };
    let (second, _, since) = written_again(&mut text, &doc, Some((first, state, touched)));
    assert_eq!(second.written, 4, "p, body, html and the document");
    match since {
        super::Since::Patched(Some(changed)) => {
            assert_eq!(changed, [p.index() as usize]);
        }
        _ => panic!("a patch with the text changed"),
    }
}

/// An absolutely positioned element sits in its containing block, not in
/// its DOM parent: its parent moving leaves it where it was in the layout
/// tree, and moves it from its parent. It is written again.
#[test]
fn an_element_whose_dom_parent_moved_is_written_again() {
    let html = "<body style='margin: 0'><div style='position: relative'>\
                <div id=g style='height: 10px'></div>\
                <div id=m style='height: 10px'><div id=x style='position: absolute; \
                left: 3px; top: 4px; width: 5px; height: 5px'></div></div></div></body>";
    let mut doc = Document::parse_html(html);
    let (g, x) = (by_id(&doc, "g"), by_id(&doc, "x"));
    let mut text = TextEngine::new();
    let (first, state, _) = written_again(&mut text, &doc, None);
    assert_eq!(first.get(x).unwrap().location.y, -6.0, "4px below m's top");
    doc.set_attr(g, "style", "height: 20px").unwrap();
    let (second, _, since) = written_again(&mut text, &doc, Some((first, state, deep(&[g]))));
    assert!(matches!(since, super::Since::Patched(_)));
    assert_eq!(second.get(x).unwrap().location.y, -16.0, "m is 10px lower");
}

/// An anonymous paragraph that moves in a block that does not is written
/// again in its block's boxes.
#[test]
fn an_anonymous_paragraph_that_moved_writes_its_block_again() {
    let html = "<body style='margin: 0'><div id=k style='height: 50px'>\
                <div id=g style='height: 10px'></div>text</div></body>";
    let mut doc = Document::parse_html(html);
    let (g, k) = (by_id(&doc, "g"), by_id(&doc, "k"));
    let mut text = TextEngine::new();
    let (first, state, _) = written_again(&mut text, &doc, None);
    assert_eq!(first.anonymous(k)[0].layout.location.y, 10.0);
    doc.set_attr(g, "style", "height: 20px").unwrap();
    let (second, _, since) = written_again(&mut text, &doc, Some((first, state, deep(&[g]))));
    assert!(matches!(since, super::Since::Patched(None)));
    assert_eq!(second.anonymous(k)[0].layout.location.y, 20.0);
    assert_eq!(second.written, 5, "g, k, body, html and the document");
}

/// A text node added to a paragraph grows the arena by a slot with no
/// box: the boxes are written in, and the slots are not those they were.
#[test]
fn a_text_node_added_writes_its_paragraph_and_tells_the_slots_changed() {
    let html = "<body style='margin: 0'><p id=p style='margin: 0'>abc</p>\
                <div style='height: 10px'></div></body>";
    let mut doc = Document::parse_html(html);
    let p = by_id(&doc, "p");
    let mut text = TextEngine::new();
    let (first, state, _) = written_again(&mut text, &doc, None);
    let slots = doc.capacity_hint();
    let added = doc.create_text(" def");
    doc.append(p, added);
    assert!(doc.capacity_hint() > slots);
    let touched = super::Touched {
        deep: Vec::new(),
        shallow: vec![p],
    };
    let (second, _, since) = written_again(&mut text, &doc, Some((first, state, touched)));
    assert!(matches!(since, super::Since::Patched(None)));
    assert_eq!(second.text(p).unwrap().text(), "abc def");
}

/// An element given its insets back moves to its static position after
/// placing, in a tree that kept its shape: the boxes are laid out whole,
/// not written in the last frame's.
#[test]
fn a_box_moved_to_its_static_position_is_not_written_in_the_last_boxes() {
    let html = "<body style='margin: 0'><div style='position: relative'>\
                <div style='height: 7px'></div><div id=s style='position: absolute; \
                left: 2px; top: 3px; width: 5px; height: 5px'></div></div></body>";
    let mut doc = Document::parse_html(html);
    let s = by_id(&doc, "s");
    let mut text = TextEngine::new();
    let (first, state, _) = written_again(&mut text, &doc, None);
    assert_eq!(first.get(s).unwrap().location.y, 3.0);
    doc.set_attr(s, "style", "position: absolute; width: 5px; height: 5px")
        .unwrap();
    let (second, _, since) = written_again(&mut text, &doc, Some((first, state, deep(&[s]))));
    assert!(matches!(since, super::Since::Fresh(Some(_))));
    assert_eq!(
        second.get(s).unwrap().location.y,
        7.0,
        "below the first div"
    );
}
