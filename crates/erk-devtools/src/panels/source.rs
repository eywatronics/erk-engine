//! DevTools' own reader of a rule's text (M7.3, M7 plan decision 4 and
//! open question 3): where each declaration of a block is written, so that
//! Styles edits only that range of a `<style>` element's text or a `style`
//! attribute and leaves the rest of it, its layout and its comments, as
//! the author wrote them.
//!
//! The engine says where a rule starts (its selector, line and column);
//! this finds its block from there and splits the block at the `;` that
//! end declarations, skipping strings, comments, parentheses and nested
//! rules. It parses no value: whether a declaration is one Erk takes is
//! the engine's answer (the matched rules, [`erk::Context::longhands`]).
//! A disabled declaration is a comment holding one, as Chrome writes it.

use std::ops::Range;

/// A declaration as its block writes it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Written {
    pub(crate) name: String,
    /// The value as written, `!important` left out.
    pub(crate) value: String,
    pub(crate) important: bool,
    /// Commented out: `/* name: value; */`.
    pub(crate) disabled: bool,
    /// The declaration with its `;`, or the comment that holds it.
    pub(crate) span: Range<usize>,
    /// Where its value is written, `!important` included: what an edit of
    /// the value replaces.
    pub(crate) value_span: Range<usize>,
}

/// The byte offset of `line` (from 1) and `column` (from 1, in UTF-16
/// code units) in `text`, as the engine counts a rule's place.
pub(crate) fn offset(text: &str, line: u32, column: u32) -> Option<usize> {
    let mut start = 0;
    for _ in 1..line {
        start += text[start..].find('\n')? + 1;
    }
    let mut units = 1;
    for (at, c) in text[start..].char_indices() {
        if units >= column || c == '\n' {
            return Some(start + at);
        }
        units += c.len_utf16() as u32;
    }
    (units >= column).then_some(text.len())
}

/// The block of the rule that starts at `start`: what lies between its
/// `{` and the `}` that closes it (or the end of the text, as CSS closes
/// what the sheet leaves open).
pub(crate) fn block(text: &str, start: usize) -> Option<Range<usize>> {
    let bytes = text.as_bytes();
    let mut at = start;
    while at < bytes.len() {
        match bytes[at] {
            b'{' => {
                let end = closing(text, at + 1);
                return Some(at + 1..end);
            }
            _ => at = skip(text, at),
        }
    }
    None
}

/// The declarations of `range`, a block's content or a `style`
/// attribute, disabled ones too, in the order they are written. Nested
/// rules, and what is not a declaration, are left out.
pub(crate) fn declarations(text: &str, range: Range<usize>) -> Vec<Written> {
    let bytes = text.as_bytes();
    let mut found = Vec::new();
    let mut start = None;
    let mut depth = 0u32;
    let mut at = range.start;
    while at < range.end {
        let c = bytes[at];
        if c == b'/' && bytes.get(at + 1) == Some(&b'*') {
            let end = comment_end(text, at).min(range.end);
            if start.is_none() {
                // What the comment holds, without the declaration's `;`.
                let held = text[at + 2..end.saturating_sub(2).max(at + 2)].trim_end();
                let held = held.strip_suffix(';').unwrap_or(held);
                if let Some(mut written) = one(text, at + 2..at + 2 + held.len()) {
                    written.disabled = true;
                    written.span = at..end;
                    found.push(written);
                }
            }
            at = end;
            continue;
        }
        match c {
            b'{' if depth == 0 => {
                // A nested rule: none of it is this block's.
                at = (closing(text, at + 1) + 1).min(range.end);
                start = None;
                continue;
            }
            b';' if depth == 0 => {
                if let Some(begin) = start.take()
                    && let Some(mut written) = one(text, begin..at)
                {
                    written.span = begin..at + 1;
                    found.push(written);
                }
            }
            b'(' | b'[' => depth += 1,
            b')' | b']' => depth = depth.saturating_sub(1),
            _ => {}
        }
        if start.is_none() && !c.is_ascii_whitespace() && c != b';' {
            start = Some(at);
        }
        at = skip(text, at).min(range.end);
    }
    if let Some(begin) = start {
        let end = begin + text[begin..range.end].trim_end().len();
        if let Some(mut written) = one(text, begin..end) {
            written.span = begin..end;
            found.push(written);
        }
    }
    found
}

/// `text` with `range` written as `with`.
pub(crate) fn replace(text: &str, range: Range<usize>, with: &str) -> String {
    let mut changed = String::with_capacity(text.len() + with.len());
    changed.push_str(&text[..range.start]);
    changed.push_str(with);
    changed.push_str(&text[range.end..]);
    changed
}

/// `text` with `written` commented out, as Chrome disables a declaration.
pub(crate) fn disable(text: &str, written: &Written) -> String {
    let declaration = &text[written.span.clone()];
    let end = if declaration.ends_with(';') { "" } else { ";" };
    replace(
        text,
        written.span.clone(),
        &format!("/* {declaration}{end} */"),
    )
}

/// `text` with disabled `written` as a declaration again.
pub(crate) fn enable(text: &str, written: &Written) -> String {
    let comment = &text[written.span.clone()];
    let inner = comment
        .strip_prefix("/*")
        .and_then(|inner| inner.strip_suffix("*/"))
        .unwrap_or(comment)
        .trim();
    replace(text, written.span.clone(), inner)
}

/// `text` with `declaration` (`name: value`) added at the end of block
/// `range`: on a line of its own, indented as the last one, when the
/// block has its declarations on lines of their own.
pub(crate) fn add(text: &str, range: Range<usize>, declaration: &str) -> String {
    let content = &text[range.clone()];
    let kept = content.trim_end();
    let at = range.start + kept.len();
    let after = |c: char| kept.ends_with(c) || kept.ends_with("*/");
    let separator = if kept.trim().is_empty() || after(';') || after('}') {
        ""
    } else {
        ";"
    };
    let declaration = declaration.trim().trim_end_matches(';');
    let gap = match kept.rfind('\n') {
        Some(line) => {
            let indent: String = kept[line + 1..]
                .chars()
                .take_while(|c| *c == ' ' || *c == '\t')
                .collect();
            format!("\n{indent}")
        }
        None if kept.trim().is_empty() => String::new(),
        None => " ".to_owned(),
    };
    replace(text, at..at, &format!("{separator}{gap}{declaration};"))
}

/// One declaration written in `range`, without its `;`: `None` when it is
/// not `name: value`.
fn one(text: &str, range: Range<usize>) -> Option<Written> {
    let written = &text[range.clone()];
    let colon = written.find(':')?;
    let name = written[..colon].trim();
    let is_name = |c: char| c.is_alphanumeric() || c == '-' || c == '_';
    if name.is_empty() || !name.chars().all(is_name) {
        return None;
    }
    let value_start = range.start + colon + 1;
    let raw = &text[value_start..range.end];
    let lead = raw.len() - raw.trim_start().len();
    let whole = raw.trim();
    let mut value = whole;
    let mut important = false;
    if let Some(bang) = value.rfind('!')
        && value[bang + 1..].trim().eq_ignore_ascii_case("important")
    {
        important = true;
        value = value[..bang].trim_end();
    }
    let begin = value_start + lead;
    Some(Written {
        name: name.to_owned(),
        value: value.to_owned(),
        important,
        disabled: false,
        span: range.clone(),
        value_span: begin..begin + whole.len(),
    })
}

/// Past what starts at `at`: a string or a comment whole, else one
/// character.
fn skip(text: &str, at: usize) -> usize {
    let bytes = text.as_bytes();
    match bytes[at] {
        quote @ (b'"' | b'\'') => {
            let mut next = at + 1;
            while next < bytes.len() {
                match bytes[next] {
                    b'\\' => next += 2,
                    c if c == quote => return next + 1,
                    _ => next += 1,
                }
            }
            bytes.len()
        }
        b'/' if bytes.get(at + 1) == Some(&b'*') => comment_end(text, at),
        _ => at + text[at..].chars().next().map_or(1, char::len_utf8),
    }
}

/// Past the comment that starts at `at`.
fn comment_end(text: &str, at: usize) -> usize {
    text[at + 2..]
        .find("*/")
        .map_or(text.len(), |end| at + 2 + end + 2)
}

/// Where the `}` is that closes a block whose content starts at `start`.
fn closing(text: &str, start: usize) -> usize {
    let bytes = text.as_bytes();
    let mut depth = 0u32;
    let mut at = start;
    while at < bytes.len() {
        match bytes[at] {
            b'{' => depth += 1,
            b'}' if depth == 0 => return at,
            b'}' => depth -= 1,
            _ => {}
        }
        at = skip(text, at);
    }
    bytes.len()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn names(text: &str, range: Range<usize>) -> Vec<(String, String, bool, bool)> {
        declarations(text, range)
            .into_iter()
            .map(|w| (w.name, w.value, w.important, w.disabled))
            .collect()
    }

    fn owned(list: &[(&str, &str, bool, bool)]) -> Vec<(String, String, bool, bool)> {
        list.iter()
            .map(|(n, v, i, d)| (n.to_string(), v.to_string(), *i, *d))
            .collect()
    }

    #[test]
    fn a_place_counts_lines_from_one_and_columns_in_utf16_units() {
        let text = "a {}\n  ğ😀b {}\n";
        assert_eq!(offset(text, 1, 1), Some(0));
        assert_eq!(offset(text, 2, 3), Some(7));
        // `ğ` is one unit and two bytes, the emoji two units and four.
        assert_eq!(&text[offset(text, 2, 6).unwrap()..][..1], "b");
        assert_eq!(offset(text, 9, 1), None);
        // Counted in bytes, `ğ` would take two columns.
        assert_eq!(offset("ğxy", 1, 3), Some(3));
    }

    #[test]
    fn a_block_is_found_past_strings_and_comments_and_closes_at_its_brace() {
        let text = r#"a[title="{"] /* { */ { color: red; b { x: y } } c { }"#;
        let range = block(text, 0).unwrap();
        assert_eq!(&text[range], " color: red; b { x: y } ");
        let open = "p { color: red";
        assert_eq!(&open[block(open, 0).unwrap()], " color: red");
    }

    #[test]
    fn declarations_are_split_where_they_end_and_nowhere_else() {
        let text = r#" background: url("a;b") , url(c;d); content: "x;y" ;
            color: red !IMPORTANT; /* a note */ /* margin: 0 auto; */
            & .c { width: 1px; } width:2px "#;
        assert_eq!(
            names(text, 0..text.len()),
            owned(&[
                ("background", r#"url("a;b") , url(c;d)"#, false, false),
                ("content", r#""x;y""#, false, false),
                ("color", "red", true, false),
                ("margin", "0 auto", false, true),
                ("width", "2px", false, false),
            ])
        );
    }

    #[test]
    fn a_declaration_knows_where_it_and_its_value_are_written() {
        let text = "color : red ; width: 1px !important";
        let found = declarations(text, 0..text.len());
        assert_eq!(&text[found[0].span.clone()], "color : red ;");
        assert_eq!(&text[found[0].value_span.clone()], "red");
        assert_eq!(&text[found[1].span.clone()], "width: 1px !important");
        assert_eq!(&text[found[1].value_span.clone()], "1px !important");
    }

    #[test]
    fn what_is_not_a_declaration_is_left_out() {
        let text = "color red; : x; a b: c; /* just words */ --x: 1";
        assert_eq!(
            names(text, 0..text.len()),
            owned(&[("--x", "1", false, false)])
        );
    }

    #[test]
    fn a_value_changes_alone() {
        let text = "p {\n  color: red; /* keep */\n  margin: 0 auto;\n}";
        let range = block(text, 0).unwrap();
        let found = declarations(text, range);
        let changed = replace(text, found[1].value_span.clone(), "4px");
        assert_eq!(changed, "p {\n  color: red; /* keep */\n  margin: 4px;\n}");
    }

    #[test]
    fn disabling_comments_a_declaration_out_and_enabling_takes_it_back() {
        for text in ["color: red; width: 1px", "color: red; width: 1px;"] {
            let found = declarations(text, 0..text.len());
            let off = disable(text, &found[1]);
            assert_eq!(off, "color: red; /* width: 1px; */");
            let again = declarations(&off, 0..off.len());
            assert!(again[1].disabled);
            assert_eq!(enable(&off, &again[1]), "color: red; width: 1px;");
        }
    }

    #[test]
    fn a_declaration_is_added_at_the_end_as_the_block_is_written() {
        let one_line = "p { color: red }";
        let range = block(one_line, 0).unwrap();
        assert_eq!(
            add(one_line, range, "width: 1px"),
            "p { color: red; width: 1px; }"
        );
        let lines = "p {\n    color: red;\n}";
        let range = block(lines, 0).unwrap();
        assert_eq!(
            add(lines, range, "width: 1px;"),
            "p {\n    color: red;\n    width: 1px;\n}"
        );
        assert_eq!(add("", 0..0, "color: red"), "color: red;");
        let commented = "color: red; /* width: 1px; */";
        assert_eq!(
            add(commented, 0..commented.len(), "top: 0"),
            "color: red; /* width: 1px; */ top: 0;"
        );
    }
}
