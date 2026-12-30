//! Erk's C ABI (p1-contract): the `erk` crate's API as plain C functions,
//! declared in `include/erk.h`, which cbindgen generates from this file.
//!
//! Every exported function goes through [`guard`] (CI checks it): a null
//! app is an invalid argument; a call from a thread other than the app's UI
//! thread does nothing and returns `ERK_ERR_WRONG_THREAD` (§4); a call that
//! may not run inside a callback returns `ERK_ERR_REENTRANT` there (§5); a
//! panic never crosses the boundary, it returns `ERK_ERR_PANIC` and poisons
//! the app, after which every call but `erk_app_destroy` returns
//! `ERK_ERR_POISONED` (§8). Two functions may be called from any thread:
//! `erk_app_post` and `erk_resource_complete`.
//!
//! Strings come in as UTF-8 `ErkStr`s, copied before the call returns.
//! Small results go to the caller's buffer, whole or not at all
//! (`ERK_ERR_BUFFER_TOO_SMALL`, with the size needed); large ones come as an
//! `ErkString` the caller gives back to `erk_string_free` (§3). A structure
//! the host fills or Erk fills starts with its size: a shorter one, from an
//! older header, has its missing fields defaulted or left unwritten (§2).
//!
//! The unsafe code here is what a C ABI is: reading the pointers C passes
//! and exporting unmangled symbols. Each item that needs it allows it, and
//! says why.
//!
//! The exported functions take C's raw pointers and are not `unsafe fn`:
//! C, their caller, has no `unsafe`, and their pointer contract is the
//! header's (§2, §3). Rust hosts use the `erk` crate; this crate's Rust
//! library is for its own tests.
#![allow(clippy::not_unsafe_ptr_arg_deref)]

use std::cell::{Cell, RefCell, UnsafeCell};
use std::collections::HashMap;
use std::ffi::{c_char, c_void};
use std::mem::{offset_of, size_of};
use std::panic::{AssertUnwindSafe, catch_unwind};
use std::ptr::NonNull;
use std::rc::Rc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::thread::ThreadId;
use std::time::Duration;

use erk::{
    AccessNode, AccessRole, App, AppHandle, Config, Context, Event, EventKind, Input, Key,
    KeyInput, KeyState, LogLevel, Modifiers, Mutation, Node, NodeKind, Phase, PointerButton,
    PointerInput, PointerKind, Ref, ResourceKind, Responder, Status, Subscription,
};
use erk_devtools::DevTools;

// ---- Versions, status codes --------------------------------------------------

/// The ABI's version: `(major << 16) | minor`. Within a major version
/// functions, constants and trailing structure fields are only added.
pub const ERK_ABI_VERSION: u32 = 22;

/// What a call did: `ERK_OK`, or why it failed.
pub type ErkStatus = i32;
pub const ERK_OK: ErkStatus = 0;
/// A null pointer, bad UTF-8, a value out of range.
pub const ERK_ERR_INVALID_ARGUMENT: ErkStatus = 1;
/// The node was removed, belongs to a replaced document or to another app.
pub const ERK_ERR_STALE_NODE: ErkStatus = 2;
/// Called from a thread other than the app's UI thread; nothing was done.
pub const ERK_ERR_WRONG_THREAD: ErkStatus = 3;
/// The caller's buffer is too small; `*len` holds the size needed.
pub const ERK_ERR_BUFFER_TOO_SMALL: ErkStatus = 4;
pub const ERK_ERR_NOT_FOUND: ErkStatus = 5;
/// Not allowed inside a callback.
pub const ERK_ERR_REENTRANT: ErkStatus = 6;
/// The call panicked; the app is now poisoned.
pub const ERK_ERR_PANIC: ErkStatus = 7;
/// An earlier call panicked; only `erk_app_destroy` works.
pub const ERK_ERR_POISONED: ErkStatus = 8;
/// The platform could not make the window or run its event loop.
pub const ERK_ERR_PLATFORM: ErkStatus = 9;

// ---- Basic types -------------------------------------------------------------

/// A node of an app's document: opaque, meaningful only to the app that
/// gave it, never 0. Not a security token.
pub type ErkNodeId = u64;
/// No node.
pub const ERK_NODE_NONE: ErkNodeId = 0;

/// UTF-8 text in: Erk copies it before the call returns. It need not end
/// with NUL; `ptr` may be null when `len` is 0.
#[repr(C)]
#[derive(Clone, Copy)]
pub struct ErkStr {
    pub ptr: *const c_char,
    pub len: usize,
}

/// Text Erk owns: give it back to `erk_string_free`.
#[repr(C)]
pub struct ErkString {
    pub ptr: *mut c_char,
    pub len: usize,
}

/// An app: one document and its window. Opaque.
pub struct ErkApp {
    /// The UI thread: the one that made the app.
    thread: ThreadId,
    poisoned: AtomicBool,
    /// The context of the callback running now, if one is: calls from
    /// inside it go there (§5).
    current: Cell<Option<NonNull<Context>>>,
    /// The way in from other threads (§4).
    handle: AppHandle,
    /// Resource requests the host has not answered yet, for any thread.
    pending: Arc<Mutex<HashMap<u64, Responder>>>,
    /// The app; only ever touched on the UI thread. Set once made, before
    /// the host sees the pointer.
    app: UnsafeCell<Option<App>>,
    /// The accessibility tree `erk_access_tree` took last, whose strings
    /// the host borrows until the next one; only touched on the UI thread.
    access: RefCell<AccessSnapshot>,
    /// What the app was made with, which DevTools' own app follows.
    config: Config,
    /// DevTools once `erk_devtools_enable` bound it; only touched on the
    /// UI thread.
    devtools: RefCell<Option<Bound>>,
}

/// DevTools bound to an app, and whether a callback asked to toggle it at
/// the end of the turn (`erk_devtools_toggle` there, p1-contract §8.1).
struct Bound {
    devtools: DevTools,
    toggle: Rc<Cell<bool>>,
}

/// An accessibility tree as the host reads it, node by node.
#[derive(Default)]
struct AccessSnapshot {
    nodes: Vec<AccessNode>,
    /// Each node's children, as positions in `nodes`.
    children: Vec<Vec<usize>>,
}

impl AccessSnapshot {
    fn new(nodes: Vec<AccessNode>) -> Self {
        let at: HashMap<Node, usize> = nodes
            .iter()
            .enumerate()
            .map(|(at, node)| (node.node, at))
            .collect();
        let children = nodes
            .iter()
            .map(|node| {
                node.children
                    .iter()
                    .filter_map(|child| at.get(child).copied())
                    .collect()
            })
            .collect();
        Self { nodes, children }
    }
}

/// A subscription, to cancel with `erk_off`; never 0.
pub type ErkSubscription = u64;

// ---- Callbacks ---------------------------------------------------------------

pub type ErkDestroyFn = Option<unsafe extern "C" fn(user_data: *mut c_void)>;
pub type ErkPostFn = Option<unsafe extern "C" fn(user_data: *mut c_void, app: *mut ErkApp)>;
/// Content asks for a resource (CSS `url()`, `<img>`). Answer now or later,
/// from any thread, with `erk_resource_complete`.
pub type ErkResourceFn = Option<
    unsafe extern "C" fn(
        user_data: *mut c_void,
        app: *mut ErkApp,
        request: u64,
        kind: u32,
        url: ErkStr,
    ),
>;
pub type ErkLogFn =
    Option<unsafe extern "C" fn(user_data: *mut c_void, level: u32, message: ErkStr)>;
/// The host's clipboard, read for a paste: point `*text` at its text (in
/// the host's memory, copied before the call returns) and return `ERK_OK`,
/// or return `ERK_ERR_NOT_FOUND` when it holds no text. It must not call Erk.
pub type ErkClipboardReadFn =
    Option<unsafe extern "C" fn(user_data: *mut c_void, text: *mut ErkStr) -> ErkStatus>;
/// The host's clipboard, written by a copy or a cut: `text` is lent for the
/// call. It must not call Erk.
pub type ErkClipboardWriteFn = Option<unsafe extern "C" fn(user_data: *mut c_void, text: ErkStr)>;
pub type ErkEventFn =
    Option<unsafe extern "C" fn(user_data: *mut c_void, app: *mut ErkApp, event: *const ErkEvent)>;

pub const ERK_RESOURCE_IMAGE: u32 = 1;
pub const ERK_RESOURCE_STYLESHEET: u32 = 2;
pub const ERK_RESOURCE_FONT: u32 = 3;

pub const ERK_LOG_ERROR: u32 = 1;
pub const ERK_LOG_WARNING: u32 = 2;
pub const ERK_LOG_INFO: u32 = 3;
pub const ERK_LOG_DEBUG: u32 = 4;

// ---- Application -------------------------------------------------------------

/// No window: the host ticks the app, gives it input and reads its frames.
pub const ERK_APP_HEADLESS: u32 = 1;
/// Draw text with the embedded font only, the same on every machine.
pub const ERK_APP_EMBEDDED_FONTS: u32 = 2;
/// Draw the window on the CPU even where a GPU is available.
pub const ERK_APP_CPU: u32 = 4;
/// Draw the window on the GPU through OpenGL rather than the platform's
/// own graphics API (on Windows DX12): less memory, slower painting; on
/// the CPU where there is no GL. `ERK_APP_CPU` wins. ABI 20.
pub const ERK_APP_GL: u32 = 8;

/// What an app starts with. Fields past `struct_size` take their defaults.
#[repr(C)]
pub struct ErkConfig {
    /// `sizeof(ErkConfig)`.
    pub struct_size: u32,
    /// The viewport in logical pixels.
    pub width: u32,
    pub height: u32,
    /// Device pixels per CSS pixel of a headless app; 0 is 1.
    pub scale: f32,
    pub title: ErkStr,
    /// May be NULL: no resource loads.
    pub resource: ErkResourceFn,
    pub resource_user_data: *mut c_void,
    /// May be NULL.
    pub log: ErkLogFn,
    pub log_user_data: *mut c_void,
    /// The least severe `ERK_LOG_*` the log gets; 0 is `ERK_LOG_WARNING`.
    pub log_level: u32,
    /// `ERK_APP_*` flags.
    pub flags: u32,
}

/// A frame of a headless app: `width` × `height` premultiplied RGBA8
/// pixels, valid until the next tick or the app's end.
#[repr(C)]
pub struct ErkFrame {
    pub struct_size: u32,
    pub width: u32,
    pub height: u32,
    pub rgba: *const u8,
    pub len: usize,
}

pub const ERK_INPUT_POINTER_MOVE: u32 = 1;
pub const ERK_INPUT_POINTER_DOWN: u32 = 2;
pub const ERK_INPUT_POINTER_UP: u32 = 3;
pub const ERK_INPUT_POINTER_LEAVE: u32 = 4;
pub const ERK_INPUT_KEY_DOWN: u32 = 5;
pub const ERK_INPUT_KEY_UP: u32 = 6;
pub const ERK_INPUT_WHEEL: u32 = 7;
/// What an input method is composing in the focused text field: `text`,
/// shown at the caret and underlined but not yet typed, with the caret
/// `caret` bytes into it. Empty text ends the composition. Keys do not edit
/// the field while it lasts.
pub const ERK_INPUT_PREEDIT: u32 = 8;
/// Text an input method committed, `text`: the composition ends and the
/// text is typed in at the caret, an `ERK_EVENT_INPUT`.
pub const ERK_INPUT_COMMIT: u32 = 9;

pub const ERK_BUTTON_NONE: u32 = 0;
pub const ERK_BUTTON_PRIMARY: u32 = 1;
pub const ERK_BUTTON_SECONDARY: u32 = 2;
pub const ERK_BUTTON_MIDDLE: u32 = 3;

pub const ERK_KEY_OTHER: u32 = 0;
pub const ERK_KEY_TAB: u32 = 1;
pub const ERK_KEY_ENTER: u32 = 2;
pub const ERK_KEY_SPACE: u32 = 3;
pub const ERK_KEY_ESCAPE: u32 = 4;
/// The key typed `text`.
pub const ERK_KEY_CHARACTER: u32 = 5;
pub const ERK_KEY_BACKSPACE: u32 = 6;
pub const ERK_KEY_DELETE: u32 = 7;
pub const ERK_KEY_ARROW_LEFT: u32 = 8;
pub const ERK_KEY_ARROW_RIGHT: u32 = 9;
pub const ERK_KEY_ARROW_UP: u32 = 10;
pub const ERK_KEY_ARROW_DOWN: u32 = 11;
pub const ERK_KEY_HOME: u32 = 12;
pub const ERK_KEY_END: u32 = 13;
/// The function keys F1 to F24, one after another: Fn is
/// `ERK_KEY_F1 + n - 1`. `ERK_KEY_OTHER` until ABI 22.
pub const ERK_KEY_F1: u32 = 14;
pub const ERK_KEY_F2: u32 = 15;
pub const ERK_KEY_F3: u32 = 16;
pub const ERK_KEY_F4: u32 = 17;
pub const ERK_KEY_F5: u32 = 18;
pub const ERK_KEY_F6: u32 = 19;
pub const ERK_KEY_F7: u32 = 20;
pub const ERK_KEY_F8: u32 = 21;
pub const ERK_KEY_F9: u32 = 22;
pub const ERK_KEY_F10: u32 = 23;
pub const ERK_KEY_F11: u32 = 24;
pub const ERK_KEY_F12: u32 = 25;
pub const ERK_KEY_F13: u32 = 26;
pub const ERK_KEY_F14: u32 = 27;
pub const ERK_KEY_F15: u32 = 28;
pub const ERK_KEY_F16: u32 = 29;
pub const ERK_KEY_F17: u32 = 30;
pub const ERK_KEY_F18: u32 = 31;
pub const ERK_KEY_F19: u32 = 32;
pub const ERK_KEY_F20: u32 = 33;
pub const ERK_KEY_F21: u32 = 34;
pub const ERK_KEY_F22: u32 = 35;
pub const ERK_KEY_F23: u32 = 36;
pub const ERK_KEY_F24: u32 = 37;

pub const ERK_MOD_SHIFT: u32 = 1;
pub const ERK_MOD_CONTROL: u32 = 2;
pub const ERK_MOD_ALT: u32 = 4;
pub const ERK_MOD_META: u32 = 8;

/// Input for a headless app, in CSS pixels. Fields past `struct_size` are 0.
#[repr(C)]
pub struct ErkInput {
    pub struct_size: u32,
    /// `ERK_INPUT_*`.
    pub kind: u32,
    pub x: f32,
    pub y: f32,
    /// How far a wheel scrolls; positive towards the end of the page.
    pub dx: f32,
    pub dy: f32,
    /// `ERK_BUTTON_*`.
    pub button: u32,
    /// `ERK_KEY_*`.
    pub key: u32,
    /// The character an `ERK_KEY_CHARACTER` typed, or an input method's
    /// text (`ERK_INPUT_PREEDIT`, `ERK_INPUT_COMMIT`).
    pub text: ErkStr,
    /// `ERK_MOD_*` bits.
    pub modifiers: u32,
    /// `ERK_INPUT_PREEDIT`: how many bytes into `text` the caret is; past
    /// its end (`UINT32_MAX`) at its end.
    pub caret: u32,
}

// ---- Events ------------------------------------------------------------------

pub const ERK_EVENT_CLICK: u32 = 1;
pub const ERK_EVENT_INPUT: u32 = 2;
pub const ERK_EVENT_CHANGE: u32 = 3;
/// A form is about to be submitted: a submit button's click, or Enter in
/// a one-line field; `source` is the button. `erk_event_prevent_default`
/// keeps a `method=dialog` form's dialog open; Erk sends nothing anywhere.
pub const ERK_EVENT_SUBMIT: u32 = 4;
pub const ERK_EVENT_KEY_DOWN: u32 = 5;
pub const ERK_EVENT_KEY_UP: u32 = 6;
pub const ERK_EVENT_FOCUS: u32 = 7;
pub const ERK_EVENT_BLUR: u32 = 8;
/// A `details` element opened or closed because the user pressed its
/// summary, or a popover opened or closed (not when the host sets `open`
/// or `popover`); it does not bubble.
pub const ERK_EVENT_TOGGLE: u32 = 9;
/// A popover is about to open or close; it does not bubble.
/// `erk_event_prevent_default` keeps one that was opening closed.
pub const ERK_EVENT_BEFORETOGGLE: u32 = 10;
/// The user asked a dialog to close (Escape at a modal one, or a
/// `request-close` command); it does not bubble.
/// `erk_event_prevent_default` keeps it open.
pub const ERK_EVENT_CANCEL: u32 = 11;
/// A dialog the user closed closed (not one the host closes); it does not
/// bubble.
pub const ERK_EVENT_CLOSE: u32 = 12;
/// A button's command at the element its `commandfor` names, before the
/// command runs; `command` and `source` say which and whose. It does not
/// bubble. `erk_event_prevent_default` keeps a built-in command from
/// running; a custom one (`--name`) does nothing else.
pub const ERK_EVENT_COMMAND: u32 = 13;

pub const ERK_PHASE_CAPTURE: u32 = 1;
pub const ERK_PHASE_TARGET: u32 = 2;
pub const ERK_PHASE_BUBBLE: u32 = 3;

/// An event, valid only during the callback.
#[repr(C)]
pub struct ErkEvent {
    pub struct_size: u32,
    /// `ERK_EVENT_*`; ignore kinds you do not know.
    pub kind: u32,
    /// `ERK_PHASE_*`.
    pub phase: u32,
    pub target: ErkNodeId,
    pub current_target: ErkNodeId,
    /// Logical pixels, pointer events.
    pub x: f64,
    pub y: f64,
    /// `ERK_MOD_*` bits.
    pub modifiers: u32,
    /// Key events: the character typed, for `ERK_KEY_CHARACTER`.
    pub text: ErkStr,
    /// Key events: `ERK_KEY_*`.
    pub key: u32,
    /// `ERK_EVENT_COMMAND`: the command, a built-in one as HTML names it
    /// (`show-modal`), a custom one (`--name`) as the button wrote it;
    /// empty for other events.
    pub command: ErkStr,
    /// `ERK_EVENT_COMMAND`: the button that sent it. `ERK_EVENT_SUBMIT`:
    /// the button that submitted the form, 0 when Enter in its only field
    /// did. 0 for other events.
    pub source: ErkNodeId,
}

// ---- Mutations ---------------------------------------------------------------

pub const ERK_MUTATION_CREATE_ELEMENT: u32 = 1;
pub const ERK_MUTATION_CREATE_TEXT: u32 = 2;
pub const ERK_MUTATION_APPEND: u32 = 3;
pub const ERK_MUTATION_INSERT_BEFORE: u32 = 4;
pub const ERK_MUTATION_REMOVE: u32 = 5;
pub const ERK_MUTATION_SET_TEXT: u32 = 6;
pub const ERK_MUTATION_SET_ATTR: u32 = 7;
pub const ERK_MUTATION_REMOVE_ATTR: u32 = 8;
pub const ERK_MUTATION_ADD_CLASS: u32 = 9;
pub const ERK_MUTATION_REMOVE_CLASS: u32 = 10;
pub const ERK_MUTATION_SET_STYLE_PROPERTY: u32 = 11;
pub const ERK_MUTATION_REMOVE_STYLE_PROPERTY: u32 = 12;

/// A node an earlier mutation of the same batch created, by its position:
/// `ERK_NEW_NODE + i` names what mutation `i` created. No real node id is
/// this small: a node id's upper half is its generation, never 0.
pub const ERK_NEW_NODE: ErkNodeId = 1;

/// One change of a batch for `erk_apply`. `node`, `parent` and `before` are
/// node ids or `ERK_NEW_NODE + i`.
///
/// - `ERK_MUTATION_CREATE_ELEMENT`: `value` is the tag.
/// - `ERK_MUTATION_CREATE_TEXT`: `value` is the text.
/// - `ERK_MUTATION_APPEND`: `node` into `parent`, last.
/// - `ERK_MUTATION_INSERT_BEFORE`: `node` into `parent` before `before`
///   (`ERK_NODE_NONE`: last).
/// - `ERK_MUTATION_REMOVE`: `node` and everything in it.
/// - `ERK_MUTATION_SET_TEXT`: `node`'s text to `value`.
/// - `ERK_MUTATION_SET_ATTR`: attribute `name` of `node` to `value`.
/// - `ERK_MUTATION_REMOVE_ATTR`: attribute `name` of `node`.
/// - `ERK_MUTATION_ADD_CLASS`, `ERK_MUTATION_REMOVE_CLASS`: class `value`.
/// - `ERK_MUTATION_SET_STYLE_PROPERTY`: inline style property `name` of
///   `node` to `value`, as `erk_node_set_style_property`.
/// - `ERK_MUTATION_REMOVE_STYLE_PROPERTY`: inline style property `name`.
#[repr(C)]
pub struct ErkMutation {
    /// `sizeof(ErkMutation)`: also the stride of the array.
    pub struct_size: u32,
    /// `ERK_MUTATION_*`.
    pub kind: u32,
    pub node: ErkNodeId,
    pub parent: ErkNodeId,
    pub before: ErkNodeId,
    pub name: ErkStr,
    pub value: ErkStr,
}

// ---- Inspection --------------------------------------------------------------

pub const ERK_NODE_DOCUMENT: u32 = 1;
pub const ERK_NODE_ELEMENT: u32 = 2;
pub const ERK_NODE_TEXT: u32 = 3;
pub const ERK_NODE_COMMENT: u32 = 4;
pub const ERK_NODE_OTHER: u32 = 5;

/// A node's box in the last frame: the border box in CSS pixels relative to
/// the viewport, and the sides, each top, right, bottom, left.
#[repr(C)]
pub struct ErkBox {
    pub struct_size: u32,
    pub x: f32,
    pub y: f32,
    pub width: f32,
    pub height: f32,
    pub margin: [f32; 4],
    pub border: [f32; 4],
    pub padding: [f32; 4],
}

/// A rectangle in CSS pixels relative to the viewport; times the scale the
/// host set, in device pixels.
#[repr(C)]
pub struct ErkRect {
    pub struct_size: u32,
    pub x: f32,
    pub y: f32,
    pub width: f32,
    pub height: f32,
}

/// How long the last frame's stages took, measured outside the core.
#[repr(C)]
pub struct ErkFrameTimings {
    pub struct_size: u32,
    pub frame: u64,
    pub style_ns: u64,
    pub layout_ns: u64,
    pub display_list_ns: u64,
    pub raster_ns: u64,
}

// ---- Accessibility -----------------------------------------------------------

/// A node's role in the accessibility tree (p1-contract §6.1).
pub const ERK_ROLE_DOCUMENT: u32 = 1;
/// An element with no meaning of its own: a `div`, a `span`.
pub const ERK_ROLE_GENERIC: u32 = 2;
/// A run of text.
pub const ERK_ROLE_TEXT: u32 = 3;
pub const ERK_ROLE_PARAGRAPH: u32 = 4;
pub const ERK_ROLE_HEADING: u32 = 5;
pub const ERK_ROLE_LINK: u32 = 6;
pub const ERK_ROLE_BUTTON: u32 = 7;
pub const ERK_ROLE_CHECK_BOX: u32 = 8;
pub const ERK_ROLE_RADIO_BUTTON: u32 = 9;
pub const ERK_ROLE_TEXT_INPUT: u32 = 10;
pub const ERK_ROLE_MULTILINE_TEXT_INPUT: u32 = 11;
pub const ERK_ROLE_PASSWORD_INPUT: u32 = 12;
/// A drop-down select.
pub const ERK_ROLE_COMBO_BOX: u32 = 13;
/// A select's option.
pub const ERK_ROLE_OPTION: u32 = 14;
pub const ERK_ROLE_IMAGE: u32 = 15;
pub const ERK_ROLE_LIST: u32 = 16;
pub const ERK_ROLE_LIST_ITEM: u32 = 17;
pub const ERK_ROLE_DIALOG: u32 = 18;
/// A `fieldset`, or a `details`.
pub const ERK_ROLE_GROUP: u32 = 19;
pub const ERK_ROLE_FORM: u32 = 20;
pub const ERK_ROLE_LABEL: u32 = 21;
pub const ERK_ROLE_NAVIGATION: u32 = 22;
pub const ERK_ROLE_MAIN: u32 = 23;
pub const ERK_ROLE_ARTICLE: u32 = 24;
pub const ERK_ROLE_TABLE: u32 = 25;
pub const ERK_ROLE_TABLE_ROW: u32 = 26;
pub const ERK_ROLE_TABLE_CELL: u32 = 27;

/// What an `ErkAccessNode` says besides its role: `ERK_ACCESS_*` flags.
pub const ERK_ACCESS_HAS_NAME: u32 = 1;
pub const ERK_ACCESS_HAS_VALUE: u32 = 2;
/// A checkbox or radio button; `ERK_ACCESS_CHECKED` says whether it is.
pub const ERK_ACCESS_CHECKABLE: u32 = 4;
pub const ERK_ACCESS_CHECKED: u32 = 8;
/// An option; `ERK_ACCESS_SELECTED` says whether it is.
pub const ERK_ACCESS_SELECTABLE: u32 = 16;
pub const ERK_ACCESS_SELECTED: u32 = 32;
/// A `details`, its summary or a select; `ERK_ACCESS_EXPANDED` says
/// whether it is open.
pub const ERK_ACCESS_EXPANDABLE: u32 = 64;
pub const ERK_ACCESS_EXPANDED: u32 = 128;
pub const ERK_ACCESS_DISABLED: u32 = 256;
pub const ERK_ACCESS_FOCUSED: u32 = 512;
/// `x`, `y`, `width` and `height` hold its box.
pub const ERK_ACCESS_HAS_BOUNDS: u32 = 1024;
/// It can take the focus: a screen reader that asks to move the focus
/// there is answered with `erk_node_focus`.
pub const ERK_ACCESS_FOCUSABLE: u32 = 2048;

/// A node of the accessibility tree `erk_access_tree` took. `name` and
/// `value` are lent: valid until the next `erk_access_tree` or the app's
/// end, and empty unless `ERK_ACCESS_HAS_NAME` or `ERK_ACCESS_HAS_VALUE`
/// says there is one.
#[repr(C)]
pub struct ErkAccessNode {
    pub struct_size: u32,
    /// `ERK_ROLE_*`.
    pub role: u32,
    /// The node; the document's for the tree's root.
    pub node: ErkNodeId,
    /// `ERK_ACCESS_*` flags.
    pub flags: u32,
    /// A heading's level, 1 to 6; 0 for anything else.
    pub level: u32,
    /// What it is called: its label, its alternative text, its text.
    pub name: ErkStr,
    /// A text field's value, a select's selected option.
    pub value: ErkStr,
    /// Its border box in CSS pixels relative to the viewport.
    pub x: f32,
    pub y: f32,
    pub width: f32,
    pub height: f32,
    /// How many children it has; `erk_access_child` gives each.
    pub child_count: usize,
}

fn role(role: AccessRole) -> u32 {
    match role {
        AccessRole::Document => ERK_ROLE_DOCUMENT,
        AccessRole::Generic => ERK_ROLE_GENERIC,
        AccessRole::Text => ERK_ROLE_TEXT,
        AccessRole::Paragraph => ERK_ROLE_PARAGRAPH,
        AccessRole::Heading => ERK_ROLE_HEADING,
        AccessRole::Link => ERK_ROLE_LINK,
        AccessRole::Button => ERK_ROLE_BUTTON,
        AccessRole::CheckBox => ERK_ROLE_CHECK_BOX,
        AccessRole::RadioButton => ERK_ROLE_RADIO_BUTTON,
        AccessRole::TextInput => ERK_ROLE_TEXT_INPUT,
        AccessRole::MultilineTextInput => ERK_ROLE_MULTILINE_TEXT_INPUT,
        AccessRole::PasswordInput => ERK_ROLE_PASSWORD_INPUT,
        AccessRole::ComboBox => ERK_ROLE_COMBO_BOX,
        AccessRole::Option => ERK_ROLE_OPTION,
        AccessRole::Image => ERK_ROLE_IMAGE,
        AccessRole::List => ERK_ROLE_LIST,
        AccessRole::ListItem => ERK_ROLE_LIST_ITEM,
        AccessRole::Dialog => ERK_ROLE_DIALOG,
        AccessRole::Group => ERK_ROLE_GROUP,
        AccessRole::Form => ERK_ROLE_FORM,
        AccessRole::Label => ERK_ROLE_LABEL,
        AccessRole::Navigation => ERK_ROLE_NAVIGATION,
        AccessRole::Main => ERK_ROLE_MAIN,
        AccessRole::Article => ERK_ROLE_ARTICLE,
        AccessRole::Table => ERK_ROLE_TABLE,
        AccessRole::TableRow => ERK_ROLE_TABLE_ROW,
        AccessRole::TableCell => ERK_ROLE_TABLE_CELL,
    }
}

/// `node` as the ABI's, its strings lent from it.
fn access_node(node: &AccessNode, child_count: usize) -> ErkAccessNode {
    let flag = |on: bool, flag: u32| if on { flag } else { 0 };
    let state =
        |state: Option<bool>, has: u32, is: u32| state.map_or(0, |state| has | flag(state, is));
    let (x, y, width, height) = node.bounds.unwrap_or_default();
    ErkAccessNode {
        struct_size: 0,
        role: role(node.role),
        node: node.node.to_raw(),
        flags: flag(node.name.is_some(), ERK_ACCESS_HAS_NAME)
            | flag(node.value.is_some(), ERK_ACCESS_HAS_VALUE)
            | state(node.checked, ERK_ACCESS_CHECKABLE, ERK_ACCESS_CHECKED)
            | state(node.selected, ERK_ACCESS_SELECTABLE, ERK_ACCESS_SELECTED)
            | state(node.expanded, ERK_ACCESS_EXPANDABLE, ERK_ACCESS_EXPANDED)
            | flag(node.disabled, ERK_ACCESS_DISABLED)
            | flag(node.focusable, ERK_ACCESS_FOCUSABLE)
            | flag(node.focused, ERK_ACCESS_FOCUSED)
            | flag(node.bounds.is_some(), ERK_ACCESS_HAS_BOUNDS),
        level: node.level.map_or(0, u32::from),
        name: lent(node.name.as_deref().unwrap_or_default()),
        value: lent(node.value.as_deref().unwrap_or_default()),
        x,
        y,
        width,
        height,
        child_count,
    }
}

// ---- The guard ---------------------------------------------------------------

/// What a call may do.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Calls {
    /// Anything but the loop: also from inside a callback.
    Document,
    /// The loop and the app's end: not from inside a callback.
    Loop,
}

/// Run `work` on `app` as p1-contract §4, §5 and §8 say: on its UI thread
/// only, not poisoned, not re-entered where that is not allowed, and with
/// any panic turned into `ERK_ERR_PANIC`, which poisons the app.
#[allow(unsafe_code)] // SAFETY: reads the thread and flags through the caller's app pointer, checked non-null.
fn guard(
    app: *mut ErkApp,
    calls: Calls,
    work: impl FnOnce(&ErkApp) -> Result<(), ErkStatus>,
) -> ErkStatus {
    if app.is_null() {
        return ERK_ERR_INVALID_ARGUMENT;
    }
    // SAFETY: a non-null app pointer is one erk_app_create returned and
    // erk_app_destroy has not taken back (the caller's promise, §2); only
    // fields any thread may read are read before the thread check.
    let shared = unsafe { &*app };
    if shared.thread != std::thread::current().id() {
        return ERK_ERR_WRONG_THREAD;
    }
    if shared.poisoned.load(Ordering::Acquire) {
        return ERK_ERR_POISONED;
    }
    if calls == Calls::Loop && shared.current.get().is_some() {
        return ERK_ERR_REENTRANT;
    }
    match catch_unwind(AssertUnwindSafe(|| work(shared))) {
        Ok(Ok(())) => ERK_OK,
        Ok(Err(status)) => status,
        Err(_) => {
            shared.poisoned.store(true, Ordering::Release);
            ERK_ERR_PANIC
        }
    }
}

/// Run `work` without an app: a panic is `ERK_ERR_PANIC`, nothing to poison.
fn guard_free(work: impl FnOnce() -> Result<(), ErkStatus>) -> ErkStatus {
    match catch_unwind(AssertUnwindSafe(work)) {
        Ok(Ok(())) => ERK_OK,
        Ok(Err(status)) => status,
        Err(_) => ERK_ERR_PANIC,
    }
}

impl ErkApp {
    /// The document API: the running callback's context, or the app's.
    // SAFETY: the app and the callback's context are the UI thread's, checked by the guard.
    // The app lives in an UnsafeCell: the guard confines it to the UI thread,
    // and each call takes one borrow for as long as it runs.
    #[allow(unsafe_code, clippy::mut_from_ref)]
    fn cx(&self) -> &mut Context {
        match self.current.get() {
            // SAFETY: set by the callback that is running, for the time it
            // runs, from the `&mut Context` it was given.
            Some(mut cx) => unsafe { cx.as_mut() },
            // SAFETY: no callback runs, so nothing else borrows the app;
            // the guard checked the thread.
            None => unsafe { &mut *self.app.get() }
                .as_mut()
                .expect("an app is made before its pointer is given out"),
        }
    }

    /// The app itself, for the loop: never from inside a callback (the
    /// guard checks it).
    // SAFETY: the UI thread's, outside any callback, checked by the guard.
    // The app lives in an UnsafeCell: the guard confines it to the UI thread,
    // and each call takes one borrow for as long as it runs.
    #[allow(unsafe_code, clippy::mut_from_ref)]
    fn app(&self) -> &mut App {
        // SAFETY: as `cx`, and no callback is running.
        unsafe { &mut *self.app.get() }
            .as_mut()
            .expect("an app is made before its pointer is given out")
    }

    /// Run `callback` with `cx` as the context calls go to.
    fn calling(&self, cx: &mut Context, callback: impl FnOnce()) {
        let before = self.current.replace(Some(NonNull::from(cx)));
        callback();
        self.current.set(before);
    }
}

// ---- Raw values in and out ---------------------------------------------------

/// The text `s` holds, copied.
#[allow(unsafe_code)] // SAFETY: reads the bytes C passes as (ptr, len).
fn text(s: ErkStr) -> Result<String, ErkStatus> {
    if s.len == 0 {
        return Ok(String::new());
    }
    if s.ptr.is_null() {
        return Err(ERK_ERR_INVALID_ARGUMENT);
    }
    // SAFETY: the caller promises `len` readable bytes at `ptr` (§3).
    let bytes = unsafe { std::slice::from_raw_parts(s.ptr.cast::<u8>(), s.len) };
    String::from_utf8(bytes.to_vec()).map_err(|_| ERK_ERR_INVALID_ARGUMENT)
}

/// `s` lent to C for a callback.
fn lent(s: &str) -> ErkStr {
    ErkStr {
        ptr: s.as_ptr().cast(),
        len: s.len(),
    }
}

/// Write `value` to `out`.
#[allow(unsafe_code)] // SAFETY: writes through the out pointer C passes, checked non-null.
fn put<T>(out: *mut T, value: T) -> Result<(), ErkStatus> {
    if out.is_null() {
        return Err(ERK_ERR_INVALID_ARGUMENT);
    }
    // SAFETY: the caller gives a pointer to a writable T.
    unsafe { out.write(value) };
    Ok(())
}

/// `text` into the caller's buffer, whole or not at all; `*len` is always
/// the size needed.
#[allow(unsafe_code)] // SAFETY: writes up to `cap` bytes into the caller's buffer.
fn put_text(text: &str, buf: *mut c_char, cap: usize, len: *mut usize) -> Result<(), ErkStatus> {
    put(len, text.len())?;
    if cap < text.len() {
        return Err(ERK_ERR_BUFFER_TOO_SMALL);
    }
    if text.is_empty() {
        return Ok(());
    }
    if buf.is_null() {
        return Err(ERK_ERR_INVALID_ARGUMENT);
    }
    // SAFETY: the caller gives `cap` writable bytes at `buf`, and `cap` is
    // at least the text's length.
    unsafe { std::ptr::copy_nonoverlapping(text.as_ptr(), buf.cast::<u8>(), text.len()) };
    Ok(())
}

/// `text` as an `ErkString` the caller frees.
fn owned(text: String) -> ErkString {
    let bytes = text.into_bytes().into_boxed_slice();
    let len = bytes.len();
    ErkString {
        ptr: Box::into_raw(bytes).cast::<c_char>(),
        len,
    }
}

/// Write the part of `value` the caller's structure has room for: its
/// `struct_size`, which it keeps.
#[allow(unsafe_code)] // SAFETY: reads the caller's struct_size, then writes no more bytes than it says.
fn put_sized<T>(out: *mut T, value: T) -> Result<(), ErkStatus> {
    if out.is_null() {
        return Err(ERK_ERR_INVALID_ARGUMENT);
    }
    // SAFETY: every sized structure starts with its `uint32_t struct_size`,
    // which the caller set.
    let room = unsafe { out.cast::<u32>().read() } as usize;
    if room < size_of::<u32>() {
        return Err(ERK_ERR_INVALID_ARGUMENT);
    }
    let size = room.min(size_of::<T>());
    // SAFETY: the caller's structure has `room` writable bytes; the first
    // four (struct_size) are left as they are.
    unsafe {
        let from = (&raw const value).cast::<u8>();
        std::ptr::copy_nonoverlapping(
            from.add(size_of::<u32>()),
            out.cast::<u8>().add(size_of::<u32>()),
            size - size_of::<u32>(),
        );
    }
    Ok(())
}

/// Field `$field` of the caller's structure `$from`, if its `struct_size`
/// reaches it; else `$default`.
macro_rules! field {
    ($from:expr, $type:ty, $field:ident, $default:expr) => {{
        let end = offset_of!($type, $field) + size_of_field::<$type, _>(|s| &s.$field);
        #[allow(unsafe_code)] // SAFETY: reads a field the caller's struct_size covers.
        let value = if (unsafe { (*$from).struct_size } as usize) >= end {
            // SAFETY: the caller's structure is at least `end` bytes long.
            unsafe { (&raw const (*$from).$field).read_unaligned() }
        } else {
            $default
        };
        value
    }};
}

const fn size_of_field<T, F>(_: fn(&T) -> &F) -> usize {
    size_of::<F>()
}

fn node(id: ErkNodeId) -> Result<Node, ErkStatus> {
    Node::from_raw(id).ok_or(ERK_ERR_INVALID_ARGUMENT)
}

fn raw(node: Option<Node>) -> ErkNodeId {
    node.map_or(ERK_NODE_NONE, Node::to_raw)
}

fn status(status: Status) -> ErkStatus {
    status as ErkStatus
}

/// `Result<T, Status>` as the ABI's status.
trait AbiResult<T> {
    fn abi(self) -> Result<T, ErkStatus>;
}

impl<T> AbiResult<T> for Result<T, Status> {
    fn abi(self) -> Result<T, ErkStatus> {
        self.map_err(status)
    }
}

/// A raw pointer that may cross to the UI thread: the host's `user_data`,
/// and the app it was posted to, for a call that runs there.
struct Posted(*mut c_void, *mut ErkApp);

// SAFETY: the pointers are only used on the app's UI thread, where the host
// posted them to be used (§4: erk_app_post's contract).
#[allow(unsafe_code)]
unsafe impl Send for Posted {}

/// The host's `destroy`, called once when what holds it is dropped (§5).
struct Destroy(ErkDestroyFn, *mut c_void);

impl Drop for Destroy {
    #[allow(unsafe_code)] // SAFETY: calls the host's destroy with its own user_data, once.
    fn drop(&mut self) {
        if let Some(destroy) = self.0 {
            // SAFETY: the host gave this function and pointer together.
            unsafe { destroy(self.1) };
        }
    }
}

// SAFETY: a posted destroy runs on the UI thread with the posted work.
#[allow(unsafe_code)]
unsafe impl Send for Destroy {}

// ---- Exported functions ------------------------------------------------------

#[allow(unsafe_code)] // SAFETY: an exported symbol; takes and returns plain values.
#[unsafe(no_mangle)]
pub extern "C" fn erk_abi_version() -> u32 {
    ERK_ABI_VERSION
}

/// Give back a string Erk made. A null string is ignored.
#[allow(unsafe_code)] // SAFETY: takes back the allocation `owned` made.
#[unsafe(no_mangle)]
pub extern "C" fn erk_string_free(s: ErkString) {
    let _ = guard_free(|| {
        if !s.ptr.is_null() {
            // SAFETY: `owned` made (ptr, len) from a boxed byte slice.
            drop(unsafe {
                Box::from_raw(std::ptr::slice_from_raw_parts_mut(
                    s.ptr.cast::<u8>(),
                    s.len,
                ))
            });
        }
        Ok(())
    });
}

/// Make an app on this thread, which becomes its UI thread.
#[allow(unsafe_code)] // SAFETY: an exported symbol; reads the caller's config within its struct_size.
#[unsafe(no_mangle)]
pub extern "C" fn erk_app_create(config: *const ErkConfig, out: *mut *mut ErkApp) -> ErkStatus {
    guard_free(|| {
        if config.is_null() || out.is_null() {
            return Err(ERK_ERR_INVALID_ARGUMENT);
        }
        // SAFETY: the caller's config starts with its struct_size.
        let size = unsafe { (*config).struct_size } as usize;
        if size < offset_of!(ErkConfig, scale) {
            return Err(ERK_ERR_INVALID_ARGUMENT);
        }
        let none = ErkStr {
            ptr: std::ptr::null(),
            len: 0,
        };
        let width = field!(config, ErkConfig, width, 0);
        let height = field!(config, ErkConfig, height, 0);
        let scale = field!(config, ErkConfig, scale, 0.0);
        let title = text(field!(config, ErkConfig, title, none))?;
        let resource = field!(config, ErkConfig, resource, None);
        let resource_user_data =
            field!(config, ErkConfig, resource_user_data, std::ptr::null_mut());
        let log = field!(config, ErkConfig, log, None);
        let log_user_data = field!(config, ErkConfig, log_user_data, std::ptr::null_mut());
        let log_level = field!(config, ErkConfig, log_level, 0);
        let flags = field!(config, ErkConfig, flags, 0);
        let defaults = Config::default();
        let config = Config {
            width,
            height,
            scale: if scale == 0.0 { 1.0 } else { scale },
            title: if title.is_empty() {
                defaults.title.clone()
            } else {
                title
            },
            log_level: match log_level {
                0 => LogLevel::Warning,
                ERK_LOG_ERROR => LogLevel::Error,
                ERK_LOG_WARNING => LogLevel::Warning,
                ERK_LOG_INFO => LogLevel::Info,
                ERK_LOG_DEBUG => LogLevel::Debug,
                _ => return Err(ERK_ERR_INVALID_ARGUMENT),
            },
            system_fonts: flags & ERK_APP_EMBEDDED_FONTS == 0,
            gpu: flags & ERK_APP_CPU == 0,
            gl: flags & ERK_APP_GL != 0,
        };
        let made_with = config.clone();
        let mut app = if flags & ERK_APP_HEADLESS != 0 {
            App::headless(config)
        } else {
            App::new(config)
        }
        .abi()?;
        let handle = app.handle();
        let erk_app = Box::into_raw(Box::new(ErkApp {
            thread: std::thread::current().id(),
            poisoned: AtomicBool::new(false),
            current: Cell::new(None),
            handle,
            pending: Arc::default(),
            // Set below, once the callbacks know the app's address.
            app: UnsafeCell::new(None),
            access: RefCell::default(),
            config: made_with,
            devtools: RefCell::default(),
        }));
        // SAFETY: just made; not shared yet.
        let shared = unsafe { &*erk_app };
        if let Some(log) = log {
            let user_data = Posted(log_user_data, erk_app);
            app.set_log(move |level, message| {
                // SAFETY: the host gave the function and its user_data.
                unsafe { log(user_data.0, level as u32, lent(message)) };
            });
        }
        if let Some(resource) = resource {
            let pending = shared.pending.clone();
            let user_data = Posted(resource_user_data, erk_app);
            app.set_resource_provider(move |cx, request, responder| {
                if let Ok(mut pending) = pending.lock() {
                    pending.insert(request.id, responder);
                }
                let kind = match request.kind {
                    ResourceKind::Image => ERK_RESOURCE_IMAGE,
                    ResourceKind::Stylesheet => ERK_RESOURCE_STYLESHEET,
                    ResourceKind::Font => ERK_RESOURCE_FONT,
                };
                // SAFETY: the app outlives its provider.
                let shared = unsafe { &*user_data.1 };
                shared.calling(cx, || {
                    // SAFETY: the host gave the function and its user_data.
                    unsafe {
                        resource(
                            user_data.0,
                            user_data.1,
                            request.id,
                            kind,
                            lent(&request.url),
                        )
                    };
                });
            });
        }
        // SAFETY: not shared yet; no callback can run.
        unsafe { *shared.app.get() = Some(app) };
        put(out, erk_app)
    })
}

/// End the app: every subscription's destroy runs once, and its ids go
/// stale. Not from inside a callback; works on a poisoned app.
#[allow(unsafe_code)] // SAFETY: an exported symbol; takes back the box erk_app_create made.
#[unsafe(no_mangle)]
pub extern "C" fn erk_app_destroy(app: *mut ErkApp) -> ErkStatus {
    if app.is_null() {
        return ERK_ERR_INVALID_ARGUMENT;
    }
    // SAFETY: as in `guard`: a live app; only the thread and callback state
    // are read before deciding.
    let shared = unsafe { &*app };
    if shared.thread != std::thread::current().id() {
        return ERK_ERR_WRONG_THREAD;
    }
    if shared.current.get().is_some() {
        return ERK_ERR_REENTRANT;
    }
    // SAFETY: erk_app_create made the box; the host gives it back once.
    guard_free(|| {
        drop(unsafe { Box::from_raw(app) });
        Ok(())
    })
}

/// Erk's event loop: open the window and run until it closes.
#[allow(unsafe_code)] // SAFETY: an exported symbol; the guard checks the app pointer.
#[unsafe(no_mangle)]
pub extern "C" fn erk_app_run(app: *mut ErkApp) -> ErkStatus {
    guard(app, Calls::Loop, |app| {
        app.app().run().map_err(|_| ERK_ERR_PLATFORM)
    })
}

/// A turn of Erk's window from the host's own event loop (§7), for hosts
/// that cannot give their thread to `erk_app_run`. The first turn opens
/// the window. With nothing to do it waits until something comes, at most
/// `timeout_ns` (0: not at all; `UINT64_MAX`: no limit) and no later than
/// the page's next turn. `*running` is 1 while the window is open; once it
/// has closed every turn gives 0 without waiting. `ERK_ERR_PLATFORM` as
/// `erk_app_run`, also for a headless app and for a window `erk_app_run`
/// ran. ABI 21.
#[allow(unsafe_code)] // SAFETY: an exported symbol; the guard checks the app pointer.
#[unsafe(no_mangle)]
pub extern "C" fn erk_app_pump(app: *mut ErkApp, timeout_ns: u64, running: *mut u32) -> ErkStatus {
    guard(app, Calls::Loop, |app| {
        if running.is_null() {
            return Err(ERK_ERR_INVALID_ARGUMENT);
        }
        let timeout = (timeout_ns != u64::MAX).then(|| Duration::from_nanos(timeout_ns));
        let open = app.app().pump(timeout).map_err(|_| ERK_ERR_PLATFORM)?;
        put(running, u32::from(open))
    })
}

/// Close the window at the end of this turn (§7): `erk_app_run` returns,
/// `erk_app_pump` gives `*running` 0. From inside a callback too. A
/// headless app has no window: nothing happens. ABI 21.
#[allow(unsafe_code)] // SAFETY: an exported symbol; the guard checks the app pointer.
#[unsafe(no_mangle)]
pub extern "C" fn erk_app_close(app: *mut ErkApp) -> ErkStatus {
    guard(app, Calls::Document, |app| {
        app.cx().close();
        Ok(())
    })
}

/// Run `fn(user_data, app)` on the app's UI thread before its next frame;
/// `destroy(user_data)` after it, or when the app ends first. Any thread.
#[allow(unsafe_code)] // SAFETY: an exported symbol; reads only the thread-safe handle of the app.
#[unsafe(no_mangle)]
pub extern "C" fn erk_app_post(
    app: *mut ErkApp,
    function: ErkPostFn,
    user_data: *mut c_void,
    destroy: ErkDestroyFn,
) -> ErkStatus {
    guard_free(|| {
        let (Some(function), false) = (function, app.is_null()) else {
            return Err(ERK_ERR_INVALID_ARGUMENT);
        };
        // SAFETY: a live app; the handle may be used from any thread.
        let handle = unsafe { &(*app).handle };
        let posted = Posted(user_data, app);
        let destroy = Destroy(destroy, user_data);
        handle
            .post(move |cx| {
                let _destroy = destroy;
                let posted = posted;
                // SAFETY: on the UI thread, the app is alive while it runs
                // its posted work.
                let shared = unsafe { &*posted.1 };
                shared.calling(cx, || {
                    // SAFETY: the host gave the function and its user_data.
                    unsafe { function(posted.0, posted.1) };
                });
            })
            .abi()
    })
}

/// Answer resource request `request`: `ERK_OK` with the bytes and their MIME
/// type (empty: from the bytes), any other status for none. Any thread; Erk
/// copies the bytes.
#[allow(unsafe_code)] // SAFETY: an exported symbol; reads the caller's bytes and the thread-safe pending table.
#[unsafe(no_mangle)]
pub extern "C" fn erk_resource_complete(
    app: *mut ErkApp,
    request: u64,
    result: ErkStatus,
    mime: ErkStr,
    data: *const u8,
    len: usize,
) -> ErkStatus {
    guard_free(|| {
        if app.is_null() || (data.is_null() && len > 0) {
            return Err(ERK_ERR_INVALID_ARGUMENT);
        }
        let mime = text(mime)?;
        // SAFETY: a live app; the pending table may be used from any thread.
        let pending = unsafe { &(*app).pending };
        let responder = pending
            .lock()
            .map_err(|_| ERK_ERR_PANIC)?
            .remove(&request)
            .ok_or(ERK_ERR_NOT_FOUND)?;
        if result == ERK_OK {
            let bytes = if len == 0 {
                Vec::new()
            } else {
                // SAFETY: the caller gives `len` readable bytes at `data`.
                unsafe { std::slice::from_raw_parts(data, len) }.to_vec()
            };
            responder.respond(&mime, bytes);
        } else {
            responder.missing();
        }
        Ok(())
    })
}

/// The content of resource `url` changed: the host's file watcher saw it
/// (§6, hot reload). Erk asks the resource callback for it again on the
/// next turn and keeps what it has until the answer: a style sheet then
/// restyles only what its rules can match, and the document, the focus,
/// the selection and the fields' values stay; an image is decoded again.
/// `*asked` is 1 if the document had asked for `url`, 0 for any other
/// URL, which is ignored. From inside a callback too. ABI 22.
#[allow(unsafe_code)] // SAFETY: an exported symbol; the guard checks the app pointer.
#[unsafe(no_mangle)]
pub extern "C" fn erk_resource_changed(
    app: *mut ErkApp,
    url: ErkStr,
    asked: *mut u32,
) -> ErkStatus {
    guard(app, Calls::Document, |app| {
        if asked.is_null() {
            return Err(ERK_ERR_INVALID_ARGUMENT);
        }
        let changed = app.cx().resource_changed(&text(url)?);
        put(asked, u32::from(changed))
    })
}

/// Bind DevTools, which the library carries, to the app (p1-contract
/// §8.1): `key`, an `ERK_KEY_*` (Chrome's is `ERK_KEY_F12`), opens and
/// closes it in the page's window and in DevTools' own, and the page never
/// gets it; `ERK_KEY_OTHER` binds no key, for `erk_devtools_toggle` alone.
/// DevTools' app is the page's kind: a window drawn as the page's is, or
/// headless. Until it opens the page is neither observed nor changed.
/// `ERK_ERR_INVALID_ARGUMENT` for `ERK_KEY_CHARACTER`, an unknown key, and
/// a second call: once per app. Not from inside a callback. ABI 22.
#[allow(unsafe_code)] // SAFETY: an exported symbol; the guard checks the app pointer.
#[unsafe(no_mangle)]
pub extern "C" fn erk_devtools_enable(app: *mut ErkApp, key: u32) -> ErkStatus {
    guard(app, Calls::Loop, |shared| {
        let key = match named_key(key).ok_or(ERK_ERR_INVALID_ARGUMENT)? {
            Key::Other => None,
            key => Some(key),
        };
        let mut bound = shared.devtools.borrow_mut();
        if bound.is_some() {
            return Err(ERK_ERR_INVALID_ARGUMENT);
        }
        let app = shared.app();
        let devtools = erk_devtools::enable(app, devtools_options(&shared.config, key));
        // A toggle asked for inside a callback, done once the turn is over.
        let toggle = Rc::new(Cell::new(false));
        let (asked, toggled) = (Rc::clone(&toggle), devtools.clone());
        app.on_turn(move |app| {
            if asked.take() {
                toggle_or_log(app, &toggled);
            }
        });
        *bound = Some(Bound { devtools, toggle });
        Ok(())
    })
}

/// DevTools' options for a page made with `page`: its own app is drawn as
/// the page is (the CPU, GL), with its fonts, scale and log level, in a window of
/// DevTools' default size titled after the page's, as `erk-shell`'s is.
fn devtools_options(page: &Config, key: Option<Key>) -> erk_devtools::Options {
    let defaults = erk_devtools::Options::default();
    erk_devtools::Options {
        key,
        config: Config {
            title: format!("DevTools — {}", page.title),
            scale: page.scale,
            log_level: page.log_level,
            system_fonts: page.system_fonts,
            gpu: page.gpu,
            gl: page.gl,
            ..defaults.config
        },
    }
}

/// `devtools` toggled at the end of a turn, where no host waits for a
/// status: a DevTools that cannot open says so in the log, as its key does.
fn toggle_or_log(app: &mut App, devtools: &DevTools) {
    if let Err(status) = devtools.toggle(app) {
        app.log(
            LogLevel::Error,
            &format!("DevTools could not open: {status}"),
        );
    }
}

/// Open DevTools if it is closed, close it if it is open (p1-contract
/// §8.1). `ERK_ERR_NOT_FOUND` before `erk_devtools_enable`. From inside a
/// callback too, a host's own DevTools button: then it is done at the end
/// of the turn (for a headless app's input, at its next tick), and a
/// DevTools that cannot open says so in the log; two calls in one turn
/// undo each other. ABI 22.
#[allow(unsafe_code)] // SAFETY: an exported symbol; the guard checks the app pointer.
#[unsafe(no_mangle)]
pub extern "C" fn erk_devtools_toggle(app: *mut ErkApp) -> ErkStatus {
    guard(app, Calls::Document, |shared| {
        let bound = shared.devtools.borrow();
        let bound = bound.as_ref().ok_or(ERK_ERR_NOT_FOUND)?;
        if shared.current.get().is_some() {
            // Inside a callback the app runs the callback: it is borrowed.
            bound.toggle.set(!bound.toggle.get());
            return Ok(());
        }
        bound.devtools.toggle(shared.app()).abi()
    })
}

/// A turn of a headless app at `now_ns` (§7): what arrived is handled, and a
/// frame painted if something that shows has changed.
#[allow(unsafe_code)] // SAFETY: an exported symbol; the guard checks the app pointer.
#[unsafe(no_mangle)]
pub extern "C" fn erk_app_tick(app: *mut ErkApp, now_ns: u64) -> ErkStatus {
    guard(app, Calls::Loop, |app| {
        app.app().tick(now_ns);
        Ok(())
    })
}

/// When the app's page next looks different with nothing done to it, on
/// the clock `erk_app_tick` is given (§7): the caret's next blink, or the
/// next frame while a transition runs. A host running its own loop ticks
/// then. `ERK_ERR_NOT_FOUND` while nothing on the page moves by itself.
#[allow(unsafe_code)] // SAFETY: an exported symbol; the guard checks the app pointer.
#[unsafe(no_mangle)]
pub extern "C" fn erk_app_next_tick(app: *mut ErkApp, out_ns: *mut u64) -> ErkStatus {
    guard(app, Calls::Document, |app| {
        let next = app.app().next_tick().ok_or(ERK_ERR_NOT_FOUND)?;
        put(out_ns, next)
    })
}

/// Where the focused text field's caret is, as of the last frame: the box
/// around it once the transforms around its field have moved it, there
/// while it blinks off too (M5 plan, decision 6). A host that draws the
/// frames in its own window reads it after each tick and puts the input
/// method's candidate window there; Erk's own window does that itself.
/// `ERK_ERR_NOT_FOUND` without a focused text field.
#[allow(unsafe_code)] // SAFETY: an exported symbol; the guard checks the app pointer.
#[unsafe(no_mangle)]
pub extern "C" fn erk_app_caret_rect(app: *mut ErkApp, out: *mut ErkRect) -> ErkStatus {
    guard(app, Calls::Document, |app| {
        let rect = app.app().caret_rect().ok_or(ERK_ERR_NOT_FOUND)?;
        put_sized(
            out,
            ErkRect {
                struct_size: 0,
                x: rect.x,
                y: rect.y,
                width: rect.width,
                height: rect.height,
            },
        )
    })
}

/// Where the app's copied text goes and pasted text comes from (M5 plan,
/// decision 5): the host's clipboard, through `read` and `write`, both
/// required. The app owns `user_data` from here: `destroy` runs once, when
/// another clipboard is set or the app is destroyed. Until a clipboard is
/// set the app has its own, which copies and pastes within it. Not from
/// inside a callback.
#[allow(unsafe_code)] // SAFETY: an exported symbol; the guard checks the app pointer.
#[unsafe(no_mangle)]
pub extern "C" fn erk_app_set_clipboard(
    app: *mut ErkApp,
    read: ErkClipboardReadFn,
    write: ErkClipboardWriteFn,
    user_data: *mut c_void,
    destroy: ErkDestroyFn,
) -> ErkStatus {
    guard(app, Calls::Loop, move |shared| {
        let (Some(read), Some(write)) = (read, write) else {
            // A call that fails leaves user_data, and its destroy, with the
            // host.
            return Err(ERK_ERR_INVALID_ARGUMENT);
        };
        shared.app().set_clipboard(HostClipboard {
            read,
            write,
            user_data,
            _destroy: Destroy(destroy, user_data),
        });
        Ok(())
    })
}

/// The host's clipboard, through its two functions.
struct HostClipboard {
    read: unsafe extern "C" fn(*mut c_void, *mut ErkStr) -> ErkStatus,
    write: unsafe extern "C" fn(*mut c_void, ErkStr),
    user_data: *mut c_void,
    _destroy: Destroy,
}

impl erk::Clipboard for HostClipboard {
    fn read(&mut self) -> Option<String> {
        let mut out = ErkStr {
            ptr: std::ptr::null(),
            len: 0,
        };
        #[allow(unsafe_code)] // SAFETY: the host gave the function and its user_data.
        let status = unsafe { (self.read)(self.user_data, &mut out) };
        // Copied before the host's memory can go.
        (status == ERK_OK).then(|| text(out).ok()).flatten()
    }

    fn write(&mut self, copied: &str) {
        #[allow(unsafe_code)] // SAFETY: the host gave the function and its user_data.
        unsafe {
            (self.write)(self.user_data, lent(copied))
        };
    }
}

/// Give a headless app input, as a window would.
#[allow(unsafe_code)] // SAFETY: an exported symbol; reads the caller's input within its struct_size.
#[unsafe(no_mangle)]
pub extern "C" fn erk_app_input(app: *mut ErkApp, input: *const ErkInput) -> ErkStatus {
    guard(app, Calls::Loop, |app| {
        if input.is_null() {
            return Err(ERK_ERR_INVALID_ARGUMENT);
        }
        let none = ErkStr {
            ptr: std::ptr::null(),
            len: 0,
        };
        let kind = field!(input, ErkInput, kind, 0);
        let (x, y) = (
            field!(input, ErkInput, x, 0.0),
            field!(input, ErkInput, y, 0.0),
        );
        let bits = field!(input, ErkInput, modifiers, 0);
        let modifiers = Modifiers {
            shift: bits & ERK_MOD_SHIFT != 0,
            control: bits & ERK_MOD_CONTROL != 0,
            alt: bits & ERK_MOD_ALT != 0,
            meta: bits & ERK_MOD_META != 0,
        };
        let pointer = |kind| {
            let button = match field!(input, ErkInput, button, 0) {
                ERK_BUTTON_NONE => PointerButton::None,
                ERK_BUTTON_PRIMARY => PointerButton::Primary,
                ERK_BUTTON_SECONDARY => PointerButton::Secondary,
                ERK_BUTTON_MIDDLE => PointerButton::Middle,
                _ => return Err(ERK_ERR_INVALID_ARGUMENT),
            };
            Ok(Input::Pointer(PointerInput {
                kind,
                x,
                y,
                button,
                modifiers,
            }))
        };
        let key = |state| {
            let key = match field!(input, ErkInput, key, 0) {
                ERK_KEY_CHARACTER => Key::Character(text(field!(input, ErkInput, text, none))?),
                code => named_key(code).ok_or(ERK_ERR_INVALID_ARGUMENT)?,
            };
            Ok::<_, ErkStatus>(Input::Key(KeyInput {
                key,
                state,
                modifiers,
            }))
        };
        let input = match kind {
            ERK_INPUT_POINTER_MOVE => pointer(PointerKind::Move)?,
            ERK_INPUT_POINTER_DOWN => pointer(PointerKind::Down)?,
            ERK_INPUT_POINTER_UP => pointer(PointerKind::Up)?,
            ERK_INPUT_POINTER_LEAVE => pointer(PointerKind::Leave)?,
            ERK_INPUT_KEY_DOWN => key(KeyState::Down)?,
            ERK_INPUT_KEY_UP => key(KeyState::Up)?,
            ERK_INPUT_WHEEL => Input::Wheel {
                dx: field!(input, ErkInput, dx, 0.0),
                dy: field!(input, ErkInput, dy, 0.0),
                x,
                y,
            },
            ERK_INPUT_PREEDIT => Input::Preedit {
                text: text(field!(input, ErkInput, text, none))?,
                caret: Some(field!(input, ErkInput, caret, u32::MAX) as usize),
            },
            ERK_INPUT_COMMIT => Input::Commit(text(field!(input, ErkInput, text, none))?),
            _ => return Err(ERK_ERR_INVALID_ARGUMENT),
        };
        app.app().input(input);
        Ok(())
    })
}

/// A headless app's last frame; `ERK_ERR_NOT_FOUND` before the first.
#[allow(unsafe_code)] // SAFETY: an exported symbol; writes the caller's frame within its struct_size.
#[unsafe(no_mangle)]
pub extern "C" fn erk_app_frame(app: *mut ErkApp, out: *mut ErkFrame) -> ErkStatus {
    guard(app, Calls::Loop, |app| {
        let frame = app.app().frame().ok_or(ERK_ERR_NOT_FOUND)?;
        put_sized(
            out,
            ErkFrame {
                struct_size: 0,
                width: u32::from(frame.width()),
                height: u32::from(frame.height()),
                rgba: frame.rgba().as_ptr(),
                len: frame.rgba().len(),
            },
        )
    })
}

/// Move the focus to `node` without a pointer, as a screen reader does
/// when it asks (DOM's `focus()`): a focusable element
/// (`ERK_ACCESS_FOCUSABLE`) takes it and shows it (`:focus-visible`); any
/// other node leaves it where it is. The blur and focus events reach their
/// subscriptions before this returns, so it is not called from inside one,
/// as `erk_app_input` is not.
#[allow(unsafe_code)] // SAFETY: an exported symbol; the guard checks the app pointer.
#[unsafe(no_mangle)]
pub extern "C" fn erk_node_focus(app: *mut ErkApp, node_id: ErkNodeId) -> ErkStatus {
    guard(app, Calls::Loop, |app| {
        app.app().focus(node(node_id)?).abi()
    })
}

/// Show `html` instead of the document; the old ids go stale.
#[allow(unsafe_code)] // SAFETY: an exported symbol; the guard checks the app pointer.
#[unsafe(no_mangle)]
pub extern "C" fn erk_load_html(app: *mut ErkApp, html: ErkStr) -> ErkStatus {
    guard(app, Calls::Document, |app| {
        app.cx().load_html(&text(html)?);
        Ok(())
    })
}

#[allow(unsafe_code)] // SAFETY: an exported symbol; the guard checks the app pointer.
#[unsafe(no_mangle)]
pub extern "C" fn erk_document_root(app: *mut ErkApp, out: *mut ErkNodeId) -> ErkStatus {
    guard(app, Calls::Document, |app| {
        put(out, app.cx().root().to_raw())
    })
}

/// The first element inside `scope` (`ERK_NODE_NONE`: the document)
/// matching `selector`; `*out` is `ERK_NODE_NONE` when none does.
#[allow(unsafe_code)] // SAFETY: an exported symbol; the guard checks the app pointer.
#[unsafe(no_mangle)]
pub extern "C" fn erk_query(
    app: *mut ErkApp,
    scope: ErkNodeId,
    selector: ErkStr,
    out: *mut ErkNodeId,
) -> ErkStatus {
    guard(app, Calls::Document, |app| {
        let scope = (scope != ERK_NODE_NONE).then(|| node(scope)).transpose()?;
        let found = app.cx().query(scope, &text(selector)?).abi()?;
        put(out, raw(found))
    })
}

/// Open a transaction: until the outermost one is committed no frame is
/// prepared, so none shows the document halfway through a group of
/// changes (p1-contract §10, v0.6). Transactions nest.
#[allow(unsafe_code)] // SAFETY: an exported symbol; the guard checks the app pointer.
#[unsafe(no_mangle)]
pub extern "C" fn erk_transaction_begin(app: *mut ErkApp) -> ErkStatus {
    guard(app, Calls::Document, |app| {
        app.cx().begin_transaction();
        Ok(())
    })
}

/// Close the innermost transaction; `ERK_ERR_INVALID_ARGUMENT` if none is
/// open.
#[allow(unsafe_code)] // SAFETY: an exported symbol; the guard checks the app pointer.
#[unsafe(no_mangle)]
pub extern "C" fn erk_transaction_commit(app: *mut ErkApp) -> ErkStatus {
    guard(app, Calls::Document, |app| {
        app.cx().commit_transaction().abi()
    })
}

#[allow(unsafe_code)] // SAFETY: an exported symbol; the guard checks the app pointer.
#[unsafe(no_mangle)]
pub extern "C" fn erk_node_set_text(
    app: *mut ErkApp,
    node_id: ErkNodeId,
    value: ErkStr,
) -> ErkStatus {
    guard(app, Calls::Document, |app| {
        app.cx().set_text(node(node_id)?, &text(value)?).abi()
    })
}

/// `node`'s text as `textContent`; `*len` is the bytes needed (no NUL).
#[allow(unsafe_code)] // SAFETY: an exported symbol; the guard checks the app pointer.
#[unsafe(no_mangle)]
pub extern "C" fn erk_node_text(
    app: *mut ErkApp,
    node_id: ErkNodeId,
    buf: *mut c_char,
    cap: usize,
    len: *mut usize,
) -> ErkStatus {
    guard(app, Calls::Document, |app| {
        let value = app.cx().text(node(node_id)?).abi()?;
        put_text(&value, buf, cap, len)
    })
}

/// A new element named `tag`, not in the document yet: insert it with
/// `erk_node_append` or `erk_node_insert_before`, or let it go with
/// `erk_node_remove`. HTML lowercases the name.
#[allow(unsafe_code)] // SAFETY: an exported symbol; the guard checks the app pointer.
#[unsafe(no_mangle)]
pub extern "C" fn erk_node_create(app: *mut ErkApp, tag: ErkStr, out: *mut ErkNodeId) -> ErkStatus {
    guard(app, Calls::Document, |app| {
        let made = app.cx().create_element(&text(tag)?).abi()?;
        put(out, made.to_raw())
    })
}

/// A new text node, not in the document yet.
#[allow(unsafe_code)] // SAFETY: an exported symbol; the guard checks the app pointer.
#[unsafe(no_mangle)]
pub extern "C" fn erk_text_create(
    app: *mut ErkApp,
    value: ErkStr,
    out: *mut ErkNodeId,
) -> ErkStatus {
    guard(app, Calls::Document, |app| {
        let made = app.cx().create_text(&text(value)?);
        put(out, made.to_raw())
    })
}

/// Make `child` the last child of `parent`, moving it from wherever it
/// was. `ERK_ERR_INVALID_ARGUMENT` where DOM refuses it.
#[allow(unsafe_code)] // SAFETY: an exported symbol; the guard checks the app pointer.
#[unsafe(no_mangle)]
pub extern "C" fn erk_node_append(
    app: *mut ErkApp,
    parent: ErkNodeId,
    child: ErkNodeId,
) -> ErkStatus {
    guard(app, Calls::Document, |app| {
        app.cx().append(node(parent)?, node(child)?).abi()
    })
}

/// Insert `child` into `parent` before `before`, a child of `parent`, or
/// last for `ERK_NODE_NONE`.
#[allow(unsafe_code)] // SAFETY: an exported symbol; the guard checks the app pointer.
#[unsafe(no_mangle)]
pub extern "C" fn erk_node_insert_before(
    app: *mut ErkApp,
    parent: ErkNodeId,
    child: ErkNodeId,
    before: ErkNodeId,
) -> ErkStatus {
    guard(app, Calls::Document, |app| {
        let before = (before != ERK_NODE_NONE)
            .then(|| node(before))
            .transpose()?;
        app.cx()
            .insert_before(node(parent)?, node(child)?, before)
            .abi()
    })
}

/// Remove `node` and everything in it: their ids go stale and their
/// subscriptions end.
#[allow(unsafe_code)] // SAFETY: an exported symbol; the guard checks the app pointer.
#[unsafe(no_mangle)]
pub extern "C" fn erk_node_remove(app: *mut ErkApp, node_id: ErkNodeId) -> ErkStatus {
    guard(app, Calls::Document, |app| {
        app.cx().remove(node(node_id)?).abi()
    })
}

#[allow(unsafe_code)] // SAFETY: an exported symbol; the guard checks the app pointer.
#[unsafe(no_mangle)]
pub extern "C" fn erk_node_set_attr(
    app: *mut ErkApp,
    node_id: ErkNodeId,
    name: ErkStr,
    value: ErkStr,
) -> ErkStatus {
    guard(app, Calls::Document, |app| {
        app.cx()
            .set_attr(node(node_id)?, &text(name)?, &text(value)?)
            .abi()
    })
}

/// Show dialog `node` as DOM's `show()` does: it gets `open` and the
/// focus goes into it. `ERK_ERR_INVALID_ARGUMENT` for an element that is
/// not a dialog, or a modal one. No event.
#[allow(unsafe_code)] // SAFETY: an exported symbol; the guard checks the app pointer.
#[unsafe(no_mangle)]
pub extern "C" fn erk_dialog_show(app: *mut ErkApp, node_id: ErkNodeId) -> ErkStatus {
    guard(app, Calls::Document, |app| {
        app.cx().show_dialog(node(node_id)?).abi()
    })
}

/// Show dialog `node` as DOM's `showModal()` does: in the top layer, a
/// backdrop behind it, the page behind it inert, the focus inside it;
/// Escape then sends `ERK_EVENT_CANCEL`, whose default closes it, then
/// `ERK_EVENT_CLOSE`. `ERK_ERR_INVALID_ARGUMENT` for an element that is
/// not a dialog, one shown otherwise, an open popover, or one outside the
/// document. No event.
#[allow(unsafe_code)] // SAFETY: an exported symbol; the guard checks the app pointer.
#[unsafe(no_mangle)]
pub extern "C" fn erk_dialog_show_modal(app: *mut ErkApp, node_id: ErkNodeId) -> ErkStatus {
    guard(app, Calls::Document, |app| {
        app.cx().show_modal_dialog(node(node_id)?).abi()
    })
}

/// Close dialog `node` as DOM's `close()` does; its return value becomes
/// `return_value`, or stays as it was when `return_value.ptr` is null.
/// The focus goes back where it was. `ERK_ERR_INVALID_ARGUMENT` for an
/// element that is not a dialog. No event.
#[allow(unsafe_code)] // SAFETY: an exported symbol; the guard checks the app pointer.
#[unsafe(no_mangle)]
pub extern "C" fn erk_dialog_close(
    app: *mut ErkApp,
    node_id: ErkNodeId,
    return_value: ErkStr,
) -> ErkStatus {
    guard(app, Calls::Document, |app| {
        let value = if return_value.ptr.is_null() && return_value.len == 0 {
            None
        } else {
            Some(text(return_value)?)
        };
        app.cx()
            .close_dialog(node(node_id)?, value.as_deref())
            .abi()
    })
}

/// Dialog `node`'s return value (DOM's `returnValue`), into the caller's
/// buffer as `erk_node_attr` does: empty until it is closed with one.
/// `ERK_ERR_INVALID_ARGUMENT` for an element that is not a dialog.
#[allow(unsafe_code)] // SAFETY: an exported symbol; the guard checks the app pointer.
#[unsafe(no_mangle)]
pub extern "C" fn erk_dialog_return_value(
    app: *mut ErkApp,
    node_id: ErkNodeId,
    buf: *mut c_char,
    cap: usize,
    len: *mut usize,
) -> ErkStatus {
    guard(app, Calls::Document, |app| {
        let value = app.cx().dialog_return_value(node(node_id)?).abi()?;
        put_text(&value, buf, cap, len)
    })
}

/// Show popover `node` as DOM's `showPopover()` does, with no event.
/// `ERK_ERR_INVALID_ARGUMENT` for an element without `popover`, or one
/// that cannot open.
#[allow(unsafe_code)] // SAFETY: an exported symbol; the guard checks the app pointer.
#[unsafe(no_mangle)]
pub extern "C" fn erk_popover_show(app: *mut ErkApp, node_id: ErkNodeId) -> ErkStatus {
    guard(app, Calls::Document, |app| {
        app.cx().show_popover(node(node_id)?).abi()
    })
}

/// Hide popover `node` as DOM's `hidePopover()` does, with no event.
/// `ERK_ERR_INVALID_ARGUMENT` for an element without `popover`.
#[allow(unsafe_code)] // SAFETY: an exported symbol; the guard checks the app pointer.
#[unsafe(no_mangle)]
pub extern "C" fn erk_popover_hide(app: *mut ErkApp, node_id: ErkNodeId) -> ErkStatus {
    guard(app, Calls::Document, |app| {
        app.cx().hide_popover(node(node_id)?).abi()
    })
}

/// Remove attribute `name`; `ERK_ERR_NOT_FOUND` if there was none.
#[allow(unsafe_code)] // SAFETY: an exported symbol; the guard checks the app pointer.
#[unsafe(no_mangle)]
pub extern "C" fn erk_node_remove_attr(
    app: *mut ErkApp,
    node_id: ErkNodeId,
    name: ErkStr,
) -> ErkStatus {
    guard(app, Calls::Document, |app| {
        match app.cx().remove_attr(node(node_id)?, &text(name)?).abi()? {
            true => Ok(()),
            false => Err(ERK_ERR_NOT_FOUND),
        }
    })
}

/// Attribute `name`'s value; `ERK_ERR_NOT_FOUND` without one.
#[allow(unsafe_code)] // SAFETY: an exported symbol; the guard checks the app pointer.
#[unsafe(no_mangle)]
pub extern "C" fn erk_node_attr(
    app: *mut ErkApp,
    node_id: ErkNodeId,
    name: ErkStr,
    buf: *mut c_char,
    cap: usize,
    len: *mut usize,
) -> ErkStatus {
    guard(app, Calls::Document, |app| {
        let value = app
            .cx()
            .attr(node(node_id)?, &text(name)?)
            .abi()?
            .ok_or(ERK_ERR_NOT_FOUND)?;
        put_text(&value, buf, cap, len)
    })
}

/// Element `node`'s value as DOM's `value` reads it: what was set, or else
/// what the markup says (an `input`'s `value` attribute, a `textarea`'s
/// text, a `select`'s selected option), into the caller's buffer as
/// `erk_node_attr` does. `ERK_ERR_NOT_FOUND` for an element that has no
/// value.
#[allow(unsafe_code)] // SAFETY: an exported symbol; the guard checks the app pointer.
#[unsafe(no_mangle)]
pub extern "C" fn erk_node_value(
    app: *mut ErkApp,
    node_id: ErkNodeId,
    buf: *mut c_char,
    cap: usize,
    len: *mut usize,
) -> ErkStatus {
    guard(app, Calls::Document, |app| {
        let value = app
            .cx()
            .value(node(node_id)?)
            .abi()?
            .ok_or(ERK_ERR_NOT_FOUND)?;
        put_text(&value, buf, cap, len)
    })
}

/// Set element `node`'s value as DOM's `value` does: a `select` selects
/// its first option with that value. No `ERK_EVENT_INPUT` follows: those
/// are the user's. `ERK_ERR_INVALID_ARGUMENT` for an element that has no
/// value.
#[allow(unsafe_code)] // SAFETY: an exported symbol; the guard checks the app pointer.
#[unsafe(no_mangle)]
pub extern "C" fn erk_node_set_value(
    app: *mut ErkApp,
    node_id: ErkNodeId,
    value: ErkStr,
) -> ErkStatus {
    guard(app, Calls::Document, |app| {
        app.cx().set_value(node(node_id)?, &text(value)?).abi()
    })
}

/// Whether element `node`, a checkbox or radio button, is checked, or an
/// `option` selected: `*out` is 1 or 0. `ERK_ERR_NOT_FOUND` for any other
/// element.
#[allow(unsafe_code)] // SAFETY: an exported symbol; the guard checks the app pointer.
#[unsafe(no_mangle)]
pub extern "C" fn erk_node_checked(
    app: *mut ErkApp,
    node_id: ErkNodeId,
    out: *mut u32,
) -> ErkStatus {
    guard(app, Calls::Document, |app| {
        let checked = app
            .cx()
            .checked(node(node_id)?)
            .abi()?
            .ok_or(ERK_ERR_NOT_FOUND)?;
        put(out, u32::from(checked))
    })
}

/// Check (`checked` 1) or uncheck (0) element `node`, a checkbox or radio
/// button, or select or unselect an `option`; a radio button checked
/// unchecks the others of its group (same `name`, same form), an option
/// selected in a single-choice list the other options.
/// `ERK_ERR_INVALID_ARGUMENT` for any other element or another `checked`.
#[allow(unsafe_code)] // SAFETY: an exported symbol; the guard checks the app pointer.
#[unsafe(no_mangle)]
pub extern "C" fn erk_node_set_checked(
    app: *mut ErkApp,
    node_id: ErkNodeId,
    checked: u32,
) -> ErkStatus {
    guard(app, Calls::Document, |app| {
        let checked = match checked {
            0 => false,
            1 => true,
            _ => return Err(ERK_ERR_INVALID_ARGUMENT),
        };
        app.cx().set_checked(node(node_id)?, checked).abi()
    })
}

/// Set property `name` of element `node`'s inline style to `value`, as
/// CSSOM's `element.style.setProperty` does: a shorthand sets its
/// longhands, `--name` is a custom property, an empty value removes the
/// property. The `style` attribute is rewritten with it.
/// `ERK_ERR_INVALID_ARGUMENT` for a name Erk does not know or a value the
/// property does not take; nothing changes then.
#[allow(unsafe_code)] // SAFETY: an exported symbol; the guard checks the app pointer.
#[unsafe(no_mangle)]
pub extern "C" fn erk_node_set_style_property(
    app: *mut ErkApp,
    node_id: ErkNodeId,
    name: ErkStr,
    value: ErkStr,
) -> ErkStatus {
    guard(app, Calls::Document, |app| {
        app.cx()
            .set_style_property(node(node_id)?, &text(name)?, &text(value)?)
            .abi()
    })
}

/// Remove property `name` (a shorthand with its longhands) from element
/// `node`'s inline style.
#[allow(unsafe_code)] // SAFETY: an exported symbol; the guard checks the app pointer.
#[unsafe(no_mangle)]
pub extern "C" fn erk_node_remove_style_property(
    app: *mut ErkApp,
    node_id: ErkNodeId,
    name: ErkStr,
) -> ErkStatus {
    guard(app, Calls::Document, |app| {
        app.cx()
            .remove_style_property(node(node_id)?, &text(name)?)
            .abi()
    })
}

/// Property `name` of element `node`'s inline style, serialized as CSSOM's
/// `getPropertyValue` does, into `buf` as `erk_node_text` writes it;
/// `ERK_ERR_NOT_FOUND` when it is not set.
#[allow(unsafe_code)] // SAFETY: an exported symbol; writes at most `cap` bytes to `buf` and one size to `len`.
#[unsafe(no_mangle)]
pub extern "C" fn erk_node_style_property(
    app: *mut ErkApp,
    node_id: ErkNodeId,
    name: ErkStr,
    buf: *mut c_char,
    cap: usize,
    len: *mut usize,
) -> ErkStatus {
    guard(app, Calls::Document, |app| {
        let value = app
            .cx()
            .style_property(node(node_id)?, &text(name)?)
            .abi()?
            .ok_or(ERK_ERR_NOT_FOUND)?;
        put_text(&value, buf, cap, len)
    })
}

#[allow(unsafe_code)] // SAFETY: an exported symbol; the guard checks the app pointer.
#[unsafe(no_mangle)]
pub extern "C" fn erk_node_add_class(
    app: *mut ErkApp,
    node_id: ErkNodeId,
    class: ErkStr,
) -> ErkStatus {
    guard(app, Calls::Document, |app| {
        app.cx().add_class(node(node_id)?, &text(class)?).abi()
    })
}

#[allow(unsafe_code)] // SAFETY: an exported symbol; the guard checks the app pointer.
#[unsafe(no_mangle)]
pub extern "C" fn erk_node_remove_class(
    app: *mut ErkApp,
    node_id: ErkNodeId,
    class: ErkStr,
) -> ErkStatus {
    guard(app, Calls::Document, |app| {
        app.cx().remove_class(node(node_id)?, &text(class)?).abi()
    })
}

/// `*out` is 1 if element `node`'s classes hold `class`, else 0.
#[allow(unsafe_code)] // SAFETY: an exported symbol; the guard checks the app pointer.
#[unsafe(no_mangle)]
pub extern "C" fn erk_node_has_class(
    app: *mut ErkApp,
    node_id: ErkNodeId,
    class: ErkStr,
    out: *mut u32,
) -> ErkStatus {
    guard(app, Calls::Document, |app| {
        let has = app.cx().has_class(node(node_id)?, &text(class)?).abi()?;
        put(out, u32::from(has))
    })
}

/// Every element inside `scope` (`ERK_NODE_NONE`: the document) matching
/// `selector`, in document order, into `out`: all of them or none.
/// `*len` is always how many there are; `ERK_ERR_BUFFER_TOO_SMALL` when
/// `cap` is less.
#[allow(unsafe_code)] // SAFETY: an exported symbol; writes at most `cap` ids into the caller's array.
#[unsafe(no_mangle)]
pub extern "C" fn erk_query_all(
    app: *mut ErkApp,
    scope: ErkNodeId,
    selector: ErkStr,
    out: *mut ErkNodeId,
    cap: usize,
    len: *mut usize,
) -> ErkStatus {
    guard(app, Calls::Document, |app| {
        let scope = (scope != ERK_NODE_NONE).then(|| node(scope)).transpose()?;
        let found = app.cx().query_all(scope, &text(selector)?).abi()?;
        put(len, found.len())?;
        if cap < found.len() {
            return Err(ERK_ERR_BUFFER_TOO_SMALL);
        }
        if found.is_empty() {
            return Ok(());
        }
        if out.is_null() {
            return Err(ERK_ERR_INVALID_ARGUMENT);
        }
        for (at, node) in found.iter().enumerate() {
            // SAFETY: the caller gives `cap` writable ids at `out`, and `at`
            // is below `found.len()`, at most `cap`.
            unsafe { out.add(at).write(node.to_raw()) };
        }
        Ok(())
    })
}

/// A node id or a reference to what an earlier mutation created.
fn reference(id: ErkNodeId) -> Result<Ref, ErkStatus> {
    // No generation in the upper half: not a node id, a batch position.
    if id != ERK_NODE_NONE && id >> 32 == 0 {
        let at = usize::try_from(id - ERK_NEW_NODE).map_err(|_| ERK_ERR_INVALID_ARGUMENT)?;
        return Ok(Ref::New(at));
    }
    Ok(Ref::Node(node(id)?))
}

/// The mutation `raw` describes, its fields read within its struct_size.
fn mutation(raw: *const ErkMutation) -> Result<Mutation, ErkStatus> {
    let none = ErkStr {
        ptr: std::ptr::null(),
        len: 0,
    };
    let kind = field!(raw, ErkMutation, kind, 0);
    let target = || reference(field!(raw, ErkMutation, node, ERK_NODE_NONE));
    let parent = || reference(field!(raw, ErkMutation, parent, ERK_NODE_NONE));
    let name = || text(field!(raw, ErkMutation, name, none));
    let value = || text(field!(raw, ErkMutation, value, none));
    Ok(match kind {
        ERK_MUTATION_CREATE_ELEMENT => Mutation::CreateElement(value()?),
        ERK_MUTATION_CREATE_TEXT => Mutation::CreateText(value()?),
        ERK_MUTATION_APPEND => Mutation::Append {
            parent: parent()?,
            child: target()?,
        },
        ERK_MUTATION_INSERT_BEFORE => {
            let before = field!(raw, ErkMutation, before, ERK_NODE_NONE);
            Mutation::InsertBefore {
                parent: parent()?,
                child: target()?,
                before: (before != ERK_NODE_NONE)
                    .then(|| reference(before))
                    .transpose()?,
            }
        }
        ERK_MUTATION_REMOVE => Mutation::Remove(target()?),
        ERK_MUTATION_SET_TEXT => Mutation::SetText(target()?, value()?),
        ERK_MUTATION_SET_ATTR => Mutation::SetAttr(target()?, name()?, value()?),
        ERK_MUTATION_REMOVE_ATTR => Mutation::RemoveAttr(target()?, name()?),
        ERK_MUTATION_ADD_CLASS => Mutation::AddClass(target()?, value()?),
        ERK_MUTATION_REMOVE_CLASS => Mutation::RemoveClass(target()?, value()?),
        ERK_MUTATION_SET_STYLE_PROPERTY => Mutation::SetStyleProperty(target()?, name()?, value()?),
        ERK_MUTATION_REMOVE_STYLE_PROPERTY => Mutation::RemoveStyleProperty(target()?, name()?),
        _ => return Err(ERK_ERR_INVALID_ARGUMENT),
    })
}

/// Apply `count` mutations in order, in one call (p1-contract §10). The ids
/// the batch created go to `created` (`count` entries, `ERK_NODE_NONE` for
/// mutations that create nothing; may be NULL). The first that fails stops
/// the batch: its position goes to `*failed_at` (may be NULL) and its
/// status is returned; the ones before it stay applied.
#[allow(unsafe_code)] // SAFETY: an exported symbol; reads `count` mutations and writes `count` ids.
#[unsafe(no_mangle)]
pub extern "C" fn erk_apply(
    app: *mut ErkApp,
    mutations: *const ErkMutation,
    count: usize,
    created: *mut ErkNodeId,
    failed_at: *mut usize,
) -> ErkStatus {
    guard(app, Calls::Document, |app| {
        if count == 0 {
            return Ok(());
        }
        if mutations.is_null() {
            return Err(ERK_ERR_INVALID_ARGUMENT);
        }
        // SAFETY: every element starts with its struct_size, the array's
        // stride.
        let stride = unsafe { (*mutations).struct_size } as usize;
        if stride < offset_of!(ErkMutation, node) {
            return Err(ERK_ERR_INVALID_ARGUMENT);
        }
        let report = |at: usize, status: ErkStatus| -> ErkStatus {
            if !failed_at.is_null() {
                // SAFETY: the caller gives a writable size_t when not NULL.
                unsafe { failed_at.write(at) };
            }
            status
        };
        let mut batch = Vec::with_capacity(count);
        for at in 0..count {
            // SAFETY: the caller gives `count` mutations `stride` bytes
            // apart.
            let raw = unsafe { mutations.cast::<u8>().add(at * stride) }.cast::<ErkMutation>();
            batch.push(mutation(raw).map_err(|status| report(at, status))?);
        }
        let made = match app.cx().apply(&batch) {
            Ok(made) => made,
            Err(failed) => return Err(report(failed.index, status(failed.status))),
        };
        if !created.is_null() {
            for (at, node) in made.into_iter().enumerate() {
                // SAFETY: the caller gives `count` writable ids at `created`.
                unsafe { created.add(at).write(raw(node)) };
            }
        }
        Ok(())
    })
}

/// The key `ERK_KEY_*` names, but the character key, which needs its text.
fn named_key(code: u32) -> Option<Key> {
    Some(match code {
        ERK_KEY_OTHER => Key::Other,
        ERK_KEY_TAB => Key::Tab,
        ERK_KEY_ENTER => Key::Enter,
        ERK_KEY_SPACE => Key::Space,
        ERK_KEY_ESCAPE => Key::Escape,
        ERK_KEY_BACKSPACE => Key::Backspace,
        ERK_KEY_DELETE => Key::Delete,
        ERK_KEY_ARROW_LEFT => Key::ArrowLeft,
        ERK_KEY_ARROW_RIGHT => Key::ArrowRight,
        ERK_KEY_ARROW_UP => Key::ArrowUp,
        ERK_KEY_ARROW_DOWN => Key::ArrowDown,
        ERK_KEY_HOME => Key::Home,
        ERK_KEY_END => Key::End,
        ERK_KEY_F1..=ERK_KEY_F24 => Key::Function((code - ERK_KEY_F1 + 1) as u8),
        _ => return None,
    })
}

/// `key`'s `ERK_KEY_*`.
fn key_code(key: &Key) -> u32 {
    match key {
        Key::Other => ERK_KEY_OTHER,
        Key::Tab => ERK_KEY_TAB,
        Key::Enter => ERK_KEY_ENTER,
        Key::Space => ERK_KEY_SPACE,
        Key::Escape => ERK_KEY_ESCAPE,
        Key::Backspace => ERK_KEY_BACKSPACE,
        Key::Delete => ERK_KEY_DELETE,
        Key::ArrowLeft => ERK_KEY_ARROW_LEFT,
        Key::ArrowRight => ERK_KEY_ARROW_RIGHT,
        Key::ArrowUp => ERK_KEY_ARROW_UP,
        Key::ArrowDown => ERK_KEY_ARROW_DOWN,
        Key::Home => ERK_KEY_HOME,
        Key::End => ERK_KEY_END,
        Key::Character(_) => ERK_KEY_CHARACTER,
        Key::Function(n @ 1..=24) => ERK_KEY_F1 + u32::from(*n) - 1,
        Key::Function(_) => ERK_KEY_OTHER,
    }
}

/// The `ERK_MOD_*` bits of `modifiers`.
fn modifier_bits(modifiers: Modifiers) -> u32 {
    [
        (modifiers.shift, ERK_MOD_SHIFT),
        (modifiers.control, ERK_MOD_CONTROL),
        (modifiers.alt, ERK_MOD_ALT),
        (modifiers.meta, ERK_MOD_META),
    ]
    .into_iter()
    .filter(|(held, _)| *held)
    .fold(0, |bits, (_, bit)| bits | bit)
}

fn kind_of(kind: u32) -> Result<EventKind, ErkStatus> {
    match kind {
        ERK_EVENT_CLICK => Ok(EventKind::Click),
        ERK_EVENT_INPUT => Ok(EventKind::Input),
        ERK_EVENT_CHANGE => Ok(EventKind::Change),
        ERK_EVENT_SUBMIT => Ok(EventKind::Submit),
        ERK_EVENT_KEY_DOWN => Ok(EventKind::KeyDown),
        ERK_EVENT_KEY_UP => Ok(EventKind::KeyUp),
        ERK_EVENT_FOCUS => Ok(EventKind::Focus),
        ERK_EVENT_BLUR => Ok(EventKind::Blur),
        ERK_EVENT_TOGGLE => Ok(EventKind::Toggle),
        ERK_EVENT_BEFORETOGGLE => Ok(EventKind::BeforeToggle),
        ERK_EVENT_CANCEL => Ok(EventKind::Cancel),
        ERK_EVENT_CLOSE => Ok(EventKind::Close),
        ERK_EVENT_COMMAND => Ok(EventKind::Command),
        _ => Err(ERK_ERR_INVALID_ARGUMENT),
    }
}

/// The host's event callback: the function, its data and its destroy.
struct HostCallback {
    function: ErkEventFn,
    user_data: *mut c_void,
    destroy: ErkDestroyFn,
}

fn subscribe(
    app: *mut ErkApp,
    node_id: ErkNodeId,
    kind: u32,
    capture: bool,
    callback: HostCallback,
    out: *mut ErkSubscription,
) -> ErkStatus {
    let HostCallback {
        function,
        user_data,
        destroy,
    } = callback;
    guard(app, Calls::Document, move |shared| {
        let Some(function) = function else {
            return Err(ERK_ERR_INVALID_ARGUMENT);
        };
        if out.is_null() {
            return Err(ERK_ERR_INVALID_ARGUMENT);
        }
        let (node, kind) = (node(node_id)?, kind_of(kind)?);
        // A stale node fails here, before the subscription owns user_data:
        // a call that fails leaves it, and its destroy, with the host.
        shared.cx().kind(node).abi()?;
        let destroy = Destroy(destroy, user_data);
        let target = Posted(user_data, app);
        let callback = move |cx: &mut Context, event: &Event| {
            let _ = &destroy;
            let event = ErkEvent {
                struct_size: size_of::<ErkEvent>() as u32,
                kind: event.kind as u32,
                phase: match event.phase {
                    Phase::Capture => ERK_PHASE_CAPTURE,
                    Phase::Target => ERK_PHASE_TARGET,
                    Phase::Bubble => ERK_PHASE_BUBBLE,
                },
                target: event.target.to_raw(),
                current_target: event.current_target.to_raw(),
                x: f64::from(event.x),
                y: f64::from(event.y),
                modifiers: modifier_bits(event.modifiers),
                text: match &event.key {
                    Some(Key::Character(typed)) => lent(typed),
                    _ => lent(""),
                },
                key: event.key.as_ref().map_or(ERK_KEY_OTHER, key_code),
                command: lent(event.command.as_deref().unwrap_or("")),
                source: event.source.map_or(0, Node::to_raw),
            };
            #[allow(unsafe_code)] // SAFETY: the app outlives its subscriptions.
            let shared = unsafe { &*target.1 };
            shared.calling(cx, || {
                #[allow(unsafe_code)] // SAFETY: the host gave the function and its user_data.
                unsafe {
                    function(target.0, target.1, &event)
                };
            });
        };
        let cx = shared.cx();
        let subscription = if capture {
            cx.on_capture(node, kind, callback)
        } else {
            cx.on(node, kind, callback)
        }
        .abi()?;
        put(out, subscription.to_raw())
    })
}

/// Call `fn(user_data, app, event)` when an event of `kind` reaches `node`
/// at its target or bubbling up; `destroy(user_data)` once, when the
/// subscription ends (`erk_off`, the node leaving the document, the app's
/// end). A call that fails takes nothing: `user_data` stays the host's.
#[allow(unsafe_code)] // SAFETY: an exported symbol; the guard checks the app pointer.
#[unsafe(no_mangle)]
pub extern "C" fn erk_on(
    app: *mut ErkApp,
    node_id: ErkNodeId,
    kind: u32,
    function: ErkEventFn,
    user_data: *mut c_void,
    destroy: ErkDestroyFn,
    out: *mut ErkSubscription,
) -> ErkStatus {
    let callback = HostCallback {
        function,
        user_data,
        destroy,
    };
    subscribe(app, node_id, kind, false, callback, out)
}

/// `erk_on` in the capture phase: on the way down, and at the target before
/// the bubble subscriptions there.
#[allow(unsafe_code)] // SAFETY: an exported symbol; the guard checks the app pointer.
#[unsafe(no_mangle)]
pub extern "C" fn erk_on_capture(
    app: *mut ErkApp,
    node_id: ErkNodeId,
    kind: u32,
    function: ErkEventFn,
    user_data: *mut c_void,
    destroy: ErkDestroyFn,
    out: *mut ErkSubscription,
) -> ErkStatus {
    let callback = HostCallback {
        function,
        user_data,
        destroy,
    };
    subscribe(app, node_id, kind, true, callback, out)
}

#[allow(unsafe_code)] // SAFETY: an exported symbol; the guard checks the app pointer.
#[unsafe(no_mangle)]
pub extern "C" fn erk_off(app: *mut ErkApp, subscription: ErkSubscription) -> ErkStatus {
    guard(app, Calls::Document, |app| {
        let subscription = Subscription::from_raw(subscription).ok_or(ERK_ERR_INVALID_ARGUMENT)?;
        app.cx().off(subscription).abi()
    })
}

/// Inside an event callback: the event goes no further than this node.
#[allow(unsafe_code)] // SAFETY: an exported symbol; the guard checks the app pointer.
#[unsafe(no_mangle)]
pub extern "C" fn erk_event_stop_propagation(app: *mut ErkApp) -> ErkStatus {
    guard(app, Calls::Document, |app| {
        if app.current.get().is_none() {
            return Err(ERK_ERR_INVALID_ARGUMENT);
        }
        app.cx().stop_propagation();
        Ok(())
    })
}

/// Inside an event callback: what the event does by default is not done.
/// For a key, Tab no longer moves the focus and Enter or Space no longer
/// clicks the focused button or link (ABI 8).
#[allow(unsafe_code)] // SAFETY: an exported symbol; the guard checks the app pointer.
#[unsafe(no_mangle)]
pub extern "C" fn erk_event_prevent_default(app: *mut ErkApp) -> ErkStatus {
    guard(app, Calls::Document, |app| {
        if app.current.get().is_none() {
            return Err(ERK_ERR_INVALID_ARGUMENT);
        }
        app.cx().prevent_default();
        Ok(())
    })
}

#[allow(unsafe_code)] // SAFETY: an exported symbol; the guard checks the app pointer.
#[unsafe(no_mangle)]
pub extern "C" fn erk_node_parent(
    app: *mut ErkApp,
    node_id: ErkNodeId,
    out: *mut ErkNodeId,
) -> ErkStatus {
    guard(app, Calls::Document, |app| {
        let parent = app.cx().parent(node(node_id)?).abi()?;
        put(out, raw(parent))
    })
}

/// `node`'s child at `index`; `*out` is `ERK_NODE_NONE` past the last.
#[allow(unsafe_code)] // SAFETY: an exported symbol; the guard checks the app pointer.
#[unsafe(no_mangle)]
pub extern "C" fn erk_node_child_at(
    app: *mut ErkApp,
    node_id: ErkNodeId,
    index: usize,
    out: *mut ErkNodeId,
) -> ErkStatus {
    guard(app, Calls::Document, |app| {
        let child = app.cx().child_at(node(node_id)?, index).abi()?;
        put(out, raw(child))
    })
}

#[allow(unsafe_code)] // SAFETY: an exported symbol; the guard checks the app pointer.
#[unsafe(no_mangle)]
pub extern "C" fn erk_node_child_count(
    app: *mut ErkApp,
    node_id: ErkNodeId,
    out: *mut usize,
) -> ErkStatus {
    guard(app, Calls::Document, |app| {
        put(out, app.cx().child_count(node(node_id)?).abi()?)
    })
}

/// `ERK_NODE_*`.
#[allow(unsafe_code)] // SAFETY: an exported symbol; the guard checks the app pointer.
#[unsafe(no_mangle)]
pub extern "C" fn erk_node_kind(app: *mut ErkApp, node_id: ErkNodeId, out: *mut u32) -> ErkStatus {
    guard(app, Calls::Document, |app| {
        let kind = match app.cx().kind(node(node_id)?).abi()? {
            NodeKind::Document => ERK_NODE_DOCUMENT,
            NodeKind::Element => ERK_NODE_ELEMENT,
            NodeKind::Text => ERK_NODE_TEXT,
            NodeKind::Comment => ERK_NODE_COMMENT,
            NodeKind::Other => ERK_NODE_OTHER,
        };
        put(out, kind)
    })
}

/// An element's tag name; `ERK_ERR_NOT_FOUND` for other nodes.
#[allow(unsafe_code)] // SAFETY: an exported symbol; the guard checks the app pointer.
#[unsafe(no_mangle)]
pub extern "C" fn erk_node_tag(
    app: *mut ErkApp,
    node_id: ErkNodeId,
    buf: *mut c_char,
    cap: usize,
    len: *mut usize,
) -> ErkStatus {
    guard(app, Calls::Document, |app| {
        let tag = app
            .cx()
            .tag(node(node_id)?)
            .abi()?
            .ok_or(ERK_ERR_NOT_FOUND)?;
        put_text(&tag, buf, cap, len)
    })
}

#[allow(unsafe_code)] // SAFETY: an exported symbol; the guard checks the app pointer.
#[unsafe(no_mangle)]
pub extern "C" fn erk_node_attribute_count(
    app: *mut ErkApp,
    node_id: ErkNodeId,
    out: *mut usize,
) -> ErkStatus {
    guard(app, Calls::Document, |app| {
        put(out, app.cx().attributes(node(node_id)?).abi()?.len())
    })
}

/// An element's attribute at `index`, in the order written; free both
/// strings. `ERK_ERR_NOT_FOUND` past the last.
#[allow(unsafe_code)] // SAFETY: an exported symbol; the guard checks the app pointer.
#[unsafe(no_mangle)]
pub extern "C" fn erk_node_attribute_at(
    app: *mut ErkApp,
    node_id: ErkNodeId,
    index: usize,
    name: *mut ErkString,
    value: *mut ErkString,
) -> ErkStatus {
    guard(app, Calls::Document, |app| {
        if name.is_null() || value.is_null() {
            return Err(ERK_ERR_INVALID_ARGUMENT);
        }
        let (found_name, found_value) = app
            .cx()
            .attributes(node(node_id)?)
            .abi()?
            .into_iter()
            .nth(index)
            .ok_or(ERK_ERR_NOT_FOUND)?;
        put(name, owned(found_name))?;
        put(value, owned(found_value))
    })
}

/// `node`'s box in the last frame; `ERK_ERR_NOT_FOUND` without one.
#[allow(unsafe_code)] // SAFETY: an exported symbol; the guard checks the app pointer.
#[unsafe(no_mangle)]
pub extern "C" fn erk_node_box(
    app: *mut ErkApp,
    node_id: ErkNodeId,
    out: *mut ErkBox,
) -> ErkStatus {
    guard(app, Calls::Document, |app| {
        let found = app.cx().node_box(node(node_id)?).abi()?;
        put_sized(
            out,
            ErkBox {
                struct_size: 0,
                x: found.x,
                y: found.y,
                width: found.width,
                height: found.height,
                margin: found.margin,
                border: found.border,
                padding: found.padding,
            },
        )
    })
}

/// `node`'s computed style as `name: value;` lines; free the string.
#[allow(unsafe_code)] // SAFETY: an exported symbol; the guard checks the app pointer.
#[unsafe(no_mangle)]
pub extern "C" fn erk_node_computed_style(
    app: *mut ErkApp,
    node_id: ErkNodeId,
    out: *mut ErkString,
) -> ErkStatus {
    guard(app, Calls::Document, |app| {
        let style = app.cx().computed_style(node(node_id)?).abi()?;
        put(out, owned(style))
    })
}

/// The topmost node at `x`, `y` in the last frame; `ERK_NODE_NONE` if none.
#[allow(unsafe_code)] // SAFETY: an exported symbol; the guard checks the app pointer.
#[unsafe(no_mangle)]
pub extern "C" fn erk_inspect_at(
    app: *mut ErkApp,
    x: f32,
    y: f32,
    out: *mut ErkNodeId,
) -> ErkStatus {
    guard(app, Calls::Document, |app| {
        put(out, raw(app.cx().inspect_at(x, y)))
    })
}

/// Highlight `node`'s boxes over the page; `ERK_NODE_NONE` clears.
#[allow(unsafe_code)] // SAFETY: an exported symbol; the guard checks the app pointer.
#[unsafe(no_mangle)]
pub extern "C" fn erk_highlight(app: *mut ErkApp, node_id: ErkNodeId) -> ErkStatus {
    guard(app, Calls::Document, |app| {
        let target = (node_id != ERK_NODE_NONE)
            .then(|| node(node_id))
            .transpose()?;
        app.cx().highlight(target).abi()
    })
}

/// How long the last painted frame's stages took; `ERK_ERR_NOT_FOUND`
/// before the first.
#[allow(unsafe_code)] // SAFETY: an exported symbol; the guard checks the app pointer.
#[unsafe(no_mangle)]
pub extern "C" fn erk_last_frame_timings(app: *mut ErkApp, out: *mut ErkFrameTimings) -> ErkStatus {
    guard(app, Calls::Loop, |app| {
        let timings = app.app().last_frame_timings().ok_or(ERK_ERR_NOT_FOUND)?;
        put_sized(
            out,
            ErkFrameTimings {
                struct_size: 0,
                frame: timings.frame,
                style_ns: timings.style_ns,
                layout_ns: timings.layout_ns,
                display_list_ns: timings.display_list_ns,
                raster_ns: timings.raster_ns,
            },
        )
    })
}

/// Take the last frame's accessibility tree (p1-contract §6.1), for a host
/// that hands it to the platform itself: `*count` nodes, the document's at
/// position 0 and each node before what it holds. It is kept until the
/// next call, which the strings `erk_access_node` lends last until.
#[allow(unsafe_code)] // SAFETY: an exported symbol; the guard checks the app pointer.
#[unsafe(no_mangle)]
pub extern "C" fn erk_access_tree(app: *mut ErkApp, count: *mut usize) -> ErkStatus {
    guard(app, Calls::Document, |app| {
        if count.is_null() {
            return Err(ERK_ERR_INVALID_ARGUMENT);
        }
        let snapshot = AccessSnapshot::new(app.cx().access_tree());
        put(count, snapshot.nodes.len())?;
        *app.access.borrow_mut() = snapshot;
        Ok(())
    })
}

/// The node at `index` of the tree `erk_access_tree` took;
/// `ERK_ERR_NOT_FOUND` past the last.
#[allow(unsafe_code)] // SAFETY: an exported symbol; the guard checks the app pointer.
#[unsafe(no_mangle)]
pub extern "C" fn erk_access_node(
    app: *mut ErkApp,
    index: usize,
    out: *mut ErkAccessNode,
) -> ErkStatus {
    guard(app, Calls::Document, |app| {
        let snapshot = app.access.borrow();
        let found = snapshot.nodes.get(index).ok_or(ERK_ERR_NOT_FOUND)?;
        put_sized(out, access_node(found, snapshot.children[index].len()))
    })
}

/// The position, in the tree `erk_access_tree` took, of child `at` of the
/// node at `index`; `ERK_ERR_NOT_FOUND` past either's last.
#[allow(unsafe_code)] // SAFETY: an exported symbol; the guard checks the app pointer.
#[unsafe(no_mangle)]
pub extern "C" fn erk_access_child(
    app: *mut ErkApp,
    index: usize,
    at: usize,
    out: *mut usize,
) -> ErkStatus {
    guard(app, Calls::Document, |app| {
        let snapshot = app.access.borrow();
        let children = snapshot.children.get(index).ok_or(ERK_ERR_NOT_FOUND)?;
        put(out, *children.get(at).ok_or(ERK_ERR_NOT_FOUND)?)
    })
}

#[cfg(test)]
mod tests;
