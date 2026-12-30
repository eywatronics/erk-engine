//! What DevTools' tests share: a windowless page with DevTools bound to
//! it, DevTools' own input through the page's app (as its window would
//! give it, `App::input_attached`), and reading the tree off DevTools'
//! document.

#![allow(dead_code)]

use erk::{
    App, Attachment, Config, Input, Key, KeyInput, KeyState, Modifiers, Node, PointerButton,
    PointerInput, PointerKind,
};
use erk_devtools::{DevTools, Options};

pub const DEMO: &str = include_str!("../../../../examples/m2-demo.html");

/// A page and DevTools bound to it; `now` is the clock the ticks get.
pub struct Fixture {
    pub app: App,
    pub devtools: DevTools,
    now: u64,
}

pub fn options() -> Options {
    Options {
        key: Some(Key::Function(12)),
        config: Config {
            width: 640,
            height: 420,
            system_fonts: false,
            ..Config::default()
        },
    }
}

pub fn page(html: &str) -> App {
    let mut app = App::headless(Config {
        width: 800,
        height: 600,
        system_fonts: false,
        ..Config::default()
    })
    .unwrap();
    app.load_html(html);
    app.tick(0);
    app
}

impl Fixture {
    /// `html` with DevTools bound, closed.
    pub fn new(html: &str) -> Self {
        Self::with(page(html), options())
    }

    pub fn with(mut app: App, options: Options) -> Self {
        let devtools = erk_devtools::enable(&mut app, options);
        Self {
            app,
            devtools,
            now: 0,
        }
    }

    /// `html` with DevTools open on it and painted.
    pub fn open(html: &str) -> Self {
        let mut fixture = Self::new(html);
        fixture.press(Key::Function(12));
        fixture.tick();
        assert!(fixture.devtools.is_open(&fixture.app));
        fixture
    }

    pub fn tick(&mut self) {
        self.now += 1_000_000;
        self.app.tick(self.now);
    }

    /// `key` pressed and released on the page.
    pub fn press(&mut self, key: Key) {
        for state in [KeyState::Down, KeyState::Up] {
            self.app.input(key_input(key.clone(), state));
        }
    }

    pub fn attachment(&self) -> Attachment {
        self.devtools.attachment().expect("DevTools is open")
    }

    /// DevTools' own app.
    pub fn tool(&self) -> &App {
        self.app.attached(self.attachment()).expect("attached")
    }

    /// Give DevTools' app `input`, as its window would.
    pub fn tool_input(&mut self, input: Input) {
        let attachment = self.attachment();
        self.app.input_attached(attachment, input).unwrap();
    }

    /// A click on DevTools' `node` (in its document), then a turn.
    pub fn click_tool(&mut self, node: Node) {
        let found = self.tool().node_box(node).expect("on screen");
        let (x, y) = (found.x + found.width / 2.0, found.y + found.height / 2.0);
        for kind in [PointerKind::Down, PointerKind::Up] {
            self.tool_input(pointer(kind, x, y));
        }
        self.tick();
    }

    /// A click on the page's `node`, then a turn.
    pub fn click_page(&mut self, node: Node) {
        let found = self.app.node_box(node).expect("on the page");
        self.app
            .click(found.x + found.width / 2.0, found.y + found.height / 2.0);
        self.tick();
    }

    /// The tree's lines on screen, top to bottom.
    pub fn lines(&self) -> Vec<String> {
        self.rows()
            .into_iter()
            .map(|row| self.tool().text(row).unwrap())
            .collect()
    }

    /// The row elements that show a line.
    pub fn rows(&self) -> Vec<Node> {
        let tool = self.tool();
        tool.query_all(None, ".row")
            .unwrap()
            .into_iter()
            .filter(|row| !tool.has_class(*row, "gone").unwrap())
            .collect()
    }

    /// The row whose line is `text`.
    pub fn row(&self, text: &str) -> Node {
        let rows = self.rows();
        let at = self
            .lines()
            .iter()
            .position(|line| line == text)
            .unwrap_or_else(|| panic!("no line {text:?} in {:#?}", self.lines()));
        rows[at]
    }

    /// The toggle of the row whose line is `text`.
    pub fn toggle(&self, text: &str) -> Node {
        let row = self.row(text);
        self.tool().query(Some(row), ".toggle").unwrap().unwrap()
    }

    /// The selected row's line, if one is on screen.
    pub fn selected_line(&self) -> Option<String> {
        let tool = self.tool();
        let row = tool.query(None, ".row.selected").unwrap()?;
        Some(tool.text(row).unwrap())
    }

    /// Show the panel titled `title`, then a turn.
    pub fn show(&mut self, title: &str) {
        assert!(
            self.devtools.show_panel(&mut self.app, title),
            "no panel {title}"
        );
        self.tick();
    }

    /// The panel on screen.
    pub fn active_panel(&self) -> Node {
        self.tool().query(None, ".panel.active").unwrap().unwrap()
    }

    /// The entries of the panel on screen that show a line, top to bottom.
    pub fn entries(&self) -> Vec<Node> {
        let tool = self.tool();
        tool.query_all(Some(self.active_panel()), ".entry")
            .unwrap()
            .into_iter()
            .filter(|entry| !tool.has_class(*entry, "gone").unwrap())
            .collect()
    }

    /// Each entry on screen as its runs of text.
    pub fn cells(&self) -> Vec<Vec<String>> {
        let tool = self.tool();
        self.entries()
            .into_iter()
            .map(|entry| {
                tool.children(entry)
                    .unwrap()
                    .into_iter()
                    .map(|span| tool.text(span).unwrap())
                    .collect()
            })
            .collect()
    }

    /// Each entry on screen as one line of text.
    pub fn texts(&self) -> Vec<String> {
        let tool = self.tool();
        self.entries()
            .into_iter()
            .map(|entry| tool.text(entry).unwrap())
            .collect()
    }

    /// The first entry on screen whose text is `text`.
    pub fn entry(&self, text: &str) -> Node {
        let at = self
            .texts()
            .iter()
            .position(|line| line == text)
            .unwrap_or_else(|| panic!("no entry {text:?} in {:#?}", self.texts()));
        self.entries()[at]
    }

    /// The run of entry `entry` whose text is `text`.
    pub fn run(&self, entry: Node, text: &str) -> Node {
        let tool = self.tool();
        tool.children(entry)
            .unwrap()
            .into_iter()
            .find(|span| tool.text(*span).unwrap() == text)
            .unwrap_or_else(|| panic!("no run {text:?} in {:?}", tool.text(entry)))
    }

    /// The class of `node` in DevTools' document.
    pub fn class(&self, node: Node) -> String {
        self.tool().attr(node, "class").unwrap().unwrap_or_default()
    }

    /// The page's `node`, picked on the page with DevTools' pick mode.
    pub fn pick(&mut self, node: Node) {
        let pick = self.pick_button();
        self.click_tool(pick);
        self.click_page(node);
    }

    /// The wheel turned by `dy` over DevTools' `node`, then a turn.
    pub fn wheel_over(&mut self, node: Node, dy: f32) {
        let found = self.tool().node_box(node).expect("on screen");
        let (x, y) = (found.x + found.width / 2.0, found.y + found.height / 2.0);
        self.tool_input(wheel(dy, x, y));
        self.tick();
    }

    pub fn pick_button(&self) -> Node {
        self.tool().query(None, "#pick").unwrap().unwrap()
    }

    /// The tab titled `title`.
    pub fn tab(&self, title: &str) -> Node {
        let tool = self.tool();
        tool.query_all(None, ".tab")
            .unwrap()
            .into_iter()
            .find(|tab| tool.text(*tab).unwrap() == title)
            .unwrap_or_else(|| panic!("no tab {title}"))
    }

    /// Show the panel titled `title`, as a click on its tab does.
    pub fn show_panel(&mut self, title: &str) {
        let tab = self.tab(title);
        self.click_tool(tab);
    }

    /// Select the page's node `selector` as the pick mode does.
    pub fn select(&mut self, selector: &str) -> Node {
        let pick = self.pick_button();
        self.click_tool(pick);
        let target = node(&self.app, selector);
        self.click_page(target);
        assert_eq!(self.devtools.selected(), Some(target));
        target
    }

    /// The lines of the list `list` (`.rules`, `.computed`) in DevTools.
    pub fn list_rows(&self, list: &str) -> Vec<Node> {
        let tool = self.tool();
        let list = tool.query(None, list).unwrap().unwrap();
        tool.query_all(Some(list), ".line").unwrap()
    }

    /// What each line of `list` says.
    pub fn list_lines(&self, list: &str) -> Vec<String> {
        self.list_rows(list)
            .into_iter()
            .map(|row| self.tool().text(row).unwrap())
            .collect()
    }

    /// The line of `list` that says `text`.
    pub fn list_row(&self, list: &str, text: &str) -> Node {
        let lines = self.list_lines(list);
        let at = lines
            .iter()
            .position(|line| line == text)
            .unwrap_or_else(|| panic!("no line {text:?} in {lines:#?}"));
        self.list_rows(list)[at]
    }

    /// The part of class `class` in DevTools' `row`.
    pub fn part(&self, row: Node, class: &str) -> Node {
        self.tool()
            .query(Some(row), &format!(".{class}"))
            .unwrap()
            .unwrap_or_else(|| panic!("no .{class} in the row"))
    }

    /// Type `text` into DevTools' focused field over what it holds, and
    /// press `key` there.
    pub fn type_over(&mut self, text: &str, key: Key) {
        let all = Input::Key(KeyInput {
            key: Key::Character("a".to_owned()),
            state: KeyState::Down,
            modifiers: Modifiers {
                control: true,
                ..Modifiers::default()
            },
        });
        self.tool_input(all);
        if !text.is_empty() {
            self.tool_input(Input::Commit(text.to_owned()));
        } else {
            self.tool_input(key_input(Key::Backspace, KeyState::Down));
        }
        for state in [KeyState::Down, KeyState::Up] {
            self.tool_input(key_input(key.clone(), state));
        }
        self.tick();
    }

    pub fn png(app: &App) -> Vec<u8> {
        app.frame().expect("a frame").to_png().expect("pixels")
    }
}

pub fn key_input(key: Key, state: KeyState) -> Input {
    Input::Key(KeyInput {
        key,
        state,
        modifiers: Modifiers::default(),
    })
}

pub fn pointer(kind: PointerKind, x: f32, y: f32) -> Input {
    Input::Pointer(PointerInput {
        kind,
        x,
        y,
        button: PointerButton::Primary,
        modifiers: Modifiers::default(),
    })
}

pub fn wheel(dy: f32, x: f32, y: f32) -> Input {
    Input::Wheel { dx: 0.0, dy, x, y }
}

pub fn node(app: &App, selector: &str) -> Node {
    app.query(None, selector).unwrap().unwrap()
}
