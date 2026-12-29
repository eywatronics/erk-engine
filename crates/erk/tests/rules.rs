//! The rules that match an element, as DevTools' Styles panel shows them
//! (M7.1, M7 plan decision 3): every rule of the last frame's cascade,
//! the one that wins first, with where it came from, its selector and
//! specificity, and which of its declarations lost to another.

use erk::{App, Config, MatchedDeclaration, MatchedRule, ResourceKind, RuleOrigin, Status};

fn app(html: &str) -> App {
    let mut app = App::headless(Config {
        width: 200,
        height: 120,
        system_fonts: false,
        ..Config::default()
    })
    .unwrap();
    app.load_html(html);
    app.tick(0);
    app
}

fn node(app: &App, selector: &str) -> erk::Node {
    app.query(None, selector).unwrap().unwrap()
}

/// `(name, value, important, overridden)` of each declaration.
fn declarations(rule: &MatchedRule) -> Vec<(&str, &str, bool, bool)> {
    rule.declarations
        .iter()
        .map(|d: &MatchedDeclaration| {
            (d.name.as_str(), d.value.as_str(), d.important, d.overridden)
        })
        .collect()
}

const CASCADE: &str = "<!DOCTYPE html><style>
p { color: red; margin: 0 }
#t { color: green }
  .c { color: blue !important; padding: 1px }
</style><style>p.c { margin-left: 3px }</style>
<body><p id=\"t\" class=\"c\" style=\"color: black; padding: 2px\">x</p></body>";

#[test]
fn the_rules_come_strongest_first_with_what_each_lost() {
    let mut app = app(CASCADE);
    let p = node(&app, "#t");
    let rules = app.matched_rules(p).unwrap();
    let sheets = app.query_all(None, "style").unwrap();
    let style = |at: usize, line: u32, column: u32| RuleOrigin::Style {
        element: sheets[at],
        line,
        column,
    };

    // The style attribute beats every rule; its color loses to an
    // !important one all the same.
    assert_eq!(rules[0].origin, RuleOrigin::StyleAttribute);
    assert_eq!(rules[0].selector, None);
    assert_eq!(rules[0].specificity, None);
    assert_eq!(
        declarations(&rules[0]),
        [
            ("color", "black", false, true),
            ("padding-top", "2px", false, false),
            ("padding-right", "2px", false, false),
            ("padding-bottom", "2px", false, false),
            ("padding-left", "2px", false, false),
        ]
    );
    // Then by specificity, and a later sheet's rule over an earlier one's
    // of the same: `p.c` (0,1,1) over `.c` (0,1,0) though it comes later.
    assert_eq!(rules[1].origin, style(0, 3, 1));
    assert_eq!(rules[1].selector.as_deref(), Some("#t"));
    assert_eq!(rules[1].specificity, Some([1, 0, 0]));
    assert_eq!(declarations(&rules[1]), [("color", "green", false, true)]);

    assert_eq!(rules[2].origin, style(1, 1, 1));
    assert_eq!(rules[2].selector.as_deref(), Some("p.c"));
    assert_eq!(rules[2].specificity, Some([0, 1, 1]));
    assert_eq!(
        declarations(&rules[2]),
        [("margin-left", "3px", false, false)]
    );

    // The column is where the rule starts on its line.
    assert_eq!(rules[3].origin, style(0, 4, 3));
    assert_eq!(rules[3].selector.as_deref(), Some(".c"));
    assert_eq!(rules[3].specificity, Some([0, 1, 0]));
    assert_eq!(
        declarations(&rules[3]),
        [
            ("color", "blue", true, false),
            ("padding-top", "1px", false, true),
            ("padding-right", "1px", false, true),
            ("padding-bottom", "1px", false, true),
            ("padding-left", "1px", false, true),
        ]
    );

    assert_eq!(rules[4].origin, style(0, 2, 1));
    assert_eq!(rules[4].selector.as_deref(), Some("p"));
    assert_eq!(rules[4].specificity, Some([0, 0, 1]));
    assert_eq!(
        declarations(&rules[4]),
        [
            ("color", "red", false, true),
            ("margin-top", "0px", false, false),
            ("margin-right", "0px", false, false),
            ("margin-bottom", "0px", false, false),
            ("margin-left", "0px", false, true),
        ]
    );

    // The user agent's rules come last. Its logical margins set the same
    // sides as the page's physical ones, and lose to them.
    let ua: Vec<&MatchedRule> = rules[5..].iter().collect();
    assert!(!ua.is_empty());
    assert!(
        ua.iter()
            .all(|rule| matches!(rule.origin, RuleOrigin::UserAgent { .. })),
        "{ua:#?}"
    );
    let margins = ua
        .iter()
        .find(|rule| {
            rule.declarations
                .iter()
                .any(|d| d.name == "margin-block-start")
        })
        .expect("the user agent's margins for p");
    assert!(
        margins.declarations.iter().all(|d| d.overridden),
        "{margins:#?}"
    );
    let display = ua
        .iter()
        .find(|rule| rule.declarations.iter().any(|d| d.name == "display"))
        .expect("the user agent's display for p");
    assert_eq!(declarations(display), [("display", "block", false, false)]);
    assert!(display.selector.as_deref().unwrap().contains(" p,"));
    assert_eq!(display.specificity, Some([0, 0, 1]));
}

#[test]
fn within_a_rule_the_later_declaration_of_a_side_wins() {
    // A block keeps one declaration per property, but a logical and a
    // physical one can set the same side: the later wins.
    let mut app = app(
        "<style>p { margin-inline-start: 5px; margin-left: 6px; margin-right: 7px; margin-inline-end: 8px }</style><body><p>x</p></body>",
    );
    let p = node(&app, "p");
    let rules = app.matched_rules(p).unwrap();
    assert_eq!(
        declarations(&rules[0]),
        [
            ("margin-inline-start", "5px", false, true),
            ("margin-left", "6px", false, false),
            ("margin-right", "7px", false, true),
            ("margin-inline-end", "8px", false, false),
        ]
    );
}

#[test]
fn a_selector_list_counts_the_most_specific_selector_that_matches() {
    let mut app = app(
        "<style>b, #t, div.c { color: red }</style><body><div id=t class=c>x</div><b>y</b></body>",
    );
    let (t, b) = (node(&app, "#t"), node(&app, "b"));
    let div = app.matched_rules(t).unwrap();
    assert_eq!(div[0].selector.as_deref(), Some("b, #t, div.c"));
    assert_eq!(div[0].specificity, Some([1, 0, 0]));
    let b = app.matched_rules(b).unwrap();
    assert_eq!(b[0].specificity, Some([0, 0, 1]));
}

#[test]
fn a_rule_in_a_media_query_that_applies_matches_and_one_that_does_not_does_not() {
    // The viewport is 200 px wide.
    let mut app = app("<style>
@media (min-width: 100px) { p { color: green } }
@media (min-width: 300px) { p { color: red } }
</style><body><p>x</p></body>");
    let p = node(&app, "p");
    let rules = app.matched_rules(p).unwrap();
    let author: Vec<_> = rules
        .iter()
        .filter(|rule| matches!(rule.origin, RuleOrigin::Style { .. }))
        .collect();
    assert_eq!(author.len(), 1, "{author:#?}");
    assert_eq!(declarations(author[0]), [("color", "green", false, false)]);
    assert!(matches!(
        author[0].origin,
        RuleOrigin::Style {
            line: 2,
            column: 29,
            ..
        }
    ));
}

#[test]
fn the_rules_are_the_last_frames() {
    let mut app = app("<style>p { color: red }</style><body><p>x</p></body>");
    let p = node(&app, "p");
    let sheet = node(&app, "style");
    let text = app.child_at(sheet, 0).unwrap().unwrap();
    app.set_text(text, ".c { color: blue }").unwrap();
    app.add_class(p, "c").unwrap();
    let before = app.matched_rules(p).unwrap();
    assert_eq!(before[0].selector.as_deref(), Some("p"));
    app.tick(1);
    let after = app.matched_rules(p).unwrap();
    assert_eq!(after[0].selector.as_deref(), Some(".c"));
    assert_eq!(declarations(&after[0]), [("color", "blue", false, false)]);
}

#[test]
fn a_node_without_a_style_has_no_rules() {
    let mut fresh = App::headless(Config {
        system_fonts: false,
        ..Config::default()
    })
    .unwrap();
    // No frame yet.
    let root = fresh.root();
    assert_eq!(fresh.matched_rules(root), Err(Status::NotFound));
    let mut app = app("<body><p id=p>x</p><div style=\"display: none\"><b>y</b></div></body>");
    let p = node(&app, "#p");
    let text = app.child_at(p, 0).unwrap().unwrap();
    assert_eq!(app.matched_rules(text), Err(Status::NotFound));
    // Inside display: none: never styled.
    let b = node(&app, "b");
    assert_eq!(app.matched_rules(b), Err(Status::NotFound));
    app.load_html("<p>yeni</p>");
    assert_eq!(app.matched_rules(p), Err(Status::StaleNode));
}

/// A written declaration maps to the longhands a matched rule lists for it
/// (M7.3): DevTools strikes `padding: 2px` through by them.
/// Siblings whose style attributes say the same share one style (Stylo's
/// style sharing): each still has its attribute's rule, and a page rule
/// that says the same stays the page's.
#[test]
fn siblings_with_the_same_style_attribute_each_have_its_rule() {
    let mut app = app("<style>i { color: red }</style>\
         <p><i style=\"color: red\">a</i><i style=\"color: red\">b</i></p>");
    let both = app.query_all(None, "i").unwrap();
    for at in both {
        let rules = app.matched_rules(at).unwrap();
        let origins: Vec<_> = rules.iter().map(|rule| &rule.origin).take(2).collect();
        assert!(
            matches!(
                origins[..],
                [&RuleOrigin::StyleAttribute, &RuleOrigin::Style { .. }]
            ),
            "{origins:?}"
        );
    }
}

#[test]
fn a_property_sets_the_longhands_a_matched_rule_lists_for_it() {
    let mut app = app(CASCADE);
    let p = node(&app, "#t");
    let rules = app.matched_rules(p).unwrap();
    let listed: Vec<&str> = rules[0].declarations[1..]
        .iter()
        .map(|d| d.name.as_str())
        .collect();
    assert_eq!(app.longhands("padding").unwrap(), listed);
    assert_eq!(app.longhands("color").unwrap(), ["color"]);
    assert_eq!(app.longhands("--accent").unwrap(), ["--accent"]);
    // An alias is the property it stands for.
    assert_eq!(app.longhands("word-wrap").unwrap(), ["overflow-wrap"]);
    assert_eq!(app.longhands("colour"), Err(Status::InvalidArgument));
}

// Chrome as the oracle for the page's rules (M7 plan, M7.1): which author
// rules match each element, in their sheets' order, `<style>` and linked
// sheets alike (M7.5's step before). The user agent's rules are Erk's own
// and left out; so is the order of the cascade, which Chrome does not
// expose (the tests above check it), but the color each element ends up
// with says which sheet won.

/// The pages Chrome is asked about, beside this file.
fn rules_dir() -> std::path::PathBuf {
    std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/rules")
}

/// Every page, by name, with its text.
fn rule_pages() -> Vec<(String, String)> {
    let mut pages: Vec<_> = std::fs::read_dir(rules_dir())
        .unwrap()
        .map(|entry| entry.unwrap().path())
        .filter(|path| path.extension().is_some_and(|e| e == "html"))
        .map(|path| {
            let name = path.file_stem().unwrap().to_string_lossy().into_owned();
            (name, std::fs::read_to_string(&path).unwrap())
        })
        .collect();
    pages.sort();
    assert!(!pages.is_empty());
    pages
}

/// FNV-1a of the page without carriage returns, as the reference test
/// hashes its pages: a page changed since Chrome saw it is caught.
fn page_hash(html: &str) -> String {
    let mut hash: u64 = 0xcbf2_9ce4_8422_2325;
    for byte in html.bytes().filter(|&byte| byte != b'\r') {
        hash ^= u64::from(byte);
        hash = hash.wrapping_mul(0x0000_0100_0000_01b3);
    }
    format!("{hash:016x}")
}

/// `index tag sheet selector` for each author rule matching each element
/// of the body (the body first, then the rest in document order), each
/// element's rules in their sheets' order, then `index tag = color`: the
/// color the cascade gave it, which says which sheet won. A sheet is a
/// `<style>` or a linked sheet, served from beside the page; the pages
/// link no other.
fn erk_page_rules(html: &str) -> String {
    let mut app = App::headless(Config {
        width: 800,
        height: 600,
        system_fonts: false,
        ..Config::default()
    })
    .unwrap();
    app.set_resource_provider(|_, request, responder| {
        match std::fs::read(rules_dir().join(&request.url)) {
            Ok(css) if request.kind == ResourceKind::Stylesheet => {
                responder.respond("text/css", css);
            }
            _ => responder.missing(),
        }
    });
    app.load_html(html);
    app.tick(0);
    let sheets = app.query_all(None, "style, link").unwrap();
    let elements = app.query_all(None, "body, body *").unwrap();
    let mut out = String::new();
    for (index, element) in elements.into_iter().enumerate() {
        let tag = app.tag(element).unwrap().unwrap();
        let mut author: Vec<_> = app
            .matched_rules(element)
            .unwrap()
            .into_iter()
            .filter_map(|rule| match rule.origin {
                RuleOrigin::Style {
                    element,
                    line,
                    column,
                }
                | RuleOrigin::Linked {
                    element,
                    line,
                    column,
                    ..
                } => {
                    let sheet = sheets.iter().position(|s| *s == element).unwrap();
                    Some((sheet, line, column, rule.selector.unwrap()))
                }
                _ => None,
            })
            .collect();
        author.sort();
        for (sheet, _, _, selector) in author {
            out.push_str(&format!("{index} {tag} {sheet} {selector}\n"));
        }
        let style = app.computed_style(element).unwrap();
        let color = style
            .lines()
            .find_map(|line| line.strip_prefix("color: "))
            .unwrap()
            .trim_end_matches(';');
        out.push_str(&format!("{index} {tag} = {color}\n"));
    }
    out
}

#[test]
fn the_page_rules_are_the_ones_chrome_matches() {
    for (name, html) in rule_pages() {
        let path = rules_dir().join(format!("{name}.chrome.txt"));
        let chrome = std::fs::read_to_string(&path).unwrap_or_else(|_| {
            panic!(
                "{name} has no Chrome capture; run \
                 cargo test -p erk --test rules -- --ignored capture_chrome_rules"
            )
        });
        let chrome = chrome.replace("\r\n", "\n");
        let (header, expected) = chrome.split_once('\n').unwrap();
        assert!(
            header.ends_with(&format!(" {}", page_hash(&html))),
            "{name} changed since Chrome saw it ({header}); capture it again"
        );
        let erk = erk_page_rules(&html);
        assert!(
            erk == expected,
            "{name}: Erk's rules differ from Chrome's\n--- Erk\n{erk}--- Chrome\n{expected}"
        );
    }
}

/// Added at the start of the `<head>` of a copy of each page, so that the
/// body is the page's own (`:last-child` stays true): once the document is
/// parsed, writes `index tag sheet selectorText` for each style rule of
/// each sheet that each element matches, then `index tag = color` with its
/// computed color, into a `<pre>`. A rule inside `@media` or `@supports`
/// counts only where the condition holds, as in the cascade. Only the
/// capture runs it, in Chrome; Erk never runs scripts.
const RULES_SCRIPT: &str = r#"<script id="erk-rules-script">
document.addEventListener('DOMContentLoaded', () => {
function* styleRules(rules) {
  for (const rule of rules) {
    if (rule instanceof CSSStyleRule) {
      yield rule;
    } else if (rule instanceof CSSMediaRule) {
      if (matchMedia(rule.conditionText).matches) yield* styleRules(rule.cssRules);
    } else if (rule instanceof CSSSupportsRule) {
      if (CSS.supports(rule.conditionText)) yield* styleRules(rule.cssRules);
    }
  }
}
const sheets = [...document.styleSheets];
const elements = [document.body, ...document.body.querySelectorAll('*')]
  .filter((e) => e.id !== 'erk-rules-script');
const lines = [];
elements.forEach((element, index) => {
  sheets.forEach((sheet, at) => {
    for (const rule of styleRules(sheet.cssRules)) {
      if (element.matches(rule.selectorText)) {
        lines.push([index, element.localName, at, rule.selectorText].join(' '));
      }
    }
  });
  lines.push([index, element.localName, '=', getComputedStyle(element).color].join(' '));
});
const pre = document.createElement('pre');
pre.id = 'erk-rules';
pre.textContent = lines.join('\n');
document.body.appendChild(pre);
});
</script>
"#;

/// Ask Chrome which rules match each element of each page. Not part of the
/// normal run: it needs Chrome (`ERK_CHROME`, or where it is installed).
#[test]
#[ignore]
fn capture_chrome_rules() {
    let chrome = find_chrome();
    let version = chrome_version(&chrome);
    let work = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../target/rules-capture");
    let _ = std::fs::remove_dir_all(&work);
    std::fs::create_dir_all(&work).unwrap();
    // The sheets the pages link, beside them.
    for entry in std::fs::read_dir(rules_dir()).unwrap() {
        let path = entry.unwrap().path();
        if path.extension().is_some_and(|e| e == "css") {
            std::fs::copy(&path, work.join(path.file_name().unwrap())).unwrap();
        }
    }
    for (name, html) in rule_pages() {
        // After the doctype: anything before it puts Chrome in quirks mode.
        let at = html.find("<head>").expect("the page has a <head>") + "<head>".len();
        let page = work.join(format!("{name}.html"));
        std::fs::write(
            &page,
            format!("{}{RULES_SCRIPT}{}", &html[..at], &html[at..]),
        )
        .unwrap();
        let output = std::process::Command::new(&chrome)
            .args([
                "--headless",
                "--disable-gpu",
                "--no-first-run",
                "--no-default-browser-check",
                "--allow-file-access-from-files",
                "--window-size=800,600",
                &format!("--user-data-dir={}", work.join("profile").display()),
                "--dump-dom",
                &file_url(&page),
            ])
            .output()
            .expect("Chrome runs");
        assert!(output.status.success(), "Chrome failed on {name}");
        let dom = String::from_utf8_lossy(&output.stdout);
        let open = r#"<pre id="erk-rules">"#;
        let start = dom.find(open).expect("the script ran") + open.len();
        let len = dom[start..].find("</pre>").expect("the <pre> is closed");
        let lines = dom[start..start + len]
            .replace("\r\n", "\n")
            .replace("&gt;", ">")
            .replace("&lt;", "<")
            .replace("&quot;", "\"")
            .replace("&amp;", "&");
        std::fs::write(
            rules_dir().join(format!("{name}.chrome.txt")),
            format!(
                "# {version}, page {}\n{}\n",
                page_hash(&html),
                lines.trim_end()
            ),
        )
        .unwrap();
        println!("captured {name}");
    }
}

/// Chrome: `ERK_CHROME`, or where it is installed.
fn find_chrome() -> std::path::PathBuf {
    if let Some(path) = std::env::var_os("ERK_CHROME") {
        return path.into();
    }
    let candidates: &[&str] = if cfg!(windows) {
        &[
            r"C:\Program Files\Google\Chrome\Application\chrome.exe",
            r"C:\Program Files (x86)\Google\Chrome\Application\chrome.exe",
        ]
    } else if cfg!(target_os = "macos") {
        &["/Applications/Google Chrome.app/Contents/MacOS/Google Chrome"]
    } else {
        &[
            "/usr/bin/google-chrome",
            "/usr/bin/google-chrome-stable",
            "/usr/bin/chromium",
        ]
    };
    candidates
        .iter()
        .map(std::path::PathBuf::from)
        .find(|path| path.exists())
        .expect("Chrome not found; set ERK_CHROME")
}

/// Chrome's version. On Windows `chrome.exe --version` hands the command
/// line to a running Chrome instead of printing; the version is read from
/// the executable's version resource there (as the reference test does).
fn chrome_version(chrome: &std::path::Path) -> String {
    let output = if cfg!(windows) {
        let literal = chrome.to_string_lossy().replace('\'', "''");
        std::process::Command::new("powershell")
            .args([
                "-NoProfile",
                "-Command",
                &format!("(Get-Item -LiteralPath '{literal}').VersionInfo.ProductVersion"),
            ])
            .output()
    } else {
        std::process::Command::new(chrome).arg("--version").output()
    };
    let version = output
        .map(|out| String::from_utf8_lossy(&out.stdout).trim().to_owned())
        .unwrap_or_default();
    assert!(!version.is_empty(), "no version for {}", chrome.display());
    if cfg!(windows) {
        format!("Google Chrome {version}")
    } else {
        version
    }
}

/// A `file://` URL for a path on disk, its few unsafe characters escaped.
fn file_url(path: &std::path::Path) -> String {
    let path = path.canonicalize().unwrap();
    let path = path.to_string_lossy();
    let path = path.trim_start_matches(r"\\?\").replace('\\', "/");
    let mut url = String::from(if path.starts_with('/') {
        "file://"
    } else {
        "file:///"
    });
    for c in path.chars() {
        match c {
            ' ' => url.push_str("%20"),
            '#' => url.push_str("%23"),
            '%' => url.push_str("%25"),
            '?' => url.push_str("%3F"),
            _ => url.push(c),
        }
    }
    url
}
