// Package erk drives Erk, an embedded HTML/CSS UI engine, from Go over
// its C ABI (erk.h); M6.3 of the M6 plan.
//
// Each method of App is the C function of erk.h with Go's types: string
// for ErkStr, NodeID and Subscription for ids, a return value for an out
// parameter, and an error for a status other than ERK_OK. The errors match
// the ErrXxx statuses with errors.Is. The constants are erk.h's, generated
// from it (constants.go). Above them stand a few conveniences by selector:
// OnClick, Find, Click, Type.
//
// # The UI thread
//
// The goroutine that creates an App must stay on one OS thread, Erk's UI
// thread for that app (p1-contract §4). The package locks the main
// goroutine to the main thread in its init, as macOS also wants; another
// goroutine calls runtime.LockOSThread itself before NewApp. Calls from
// elsewhere fail with ErrWrongThread and do nothing; work done elsewhere
// comes back with Post, which any goroutine may call.
//
// # Callbacks
//
// Go functions never cross into C: C holds a cgo.Handle, and the destroy
// Erk calls once per subscription deletes it (M6 plan, decision 4). A
// callback's panic does not cross into C either. It is recovered, the
// event still goes to the other subscriptions, and the call into Erk that
// ran the callback (Tick, Pump, Run, Input, ...) panics with it again when
// it returns, as Rust's resume_unwind does (decision 7).
//
// # Building
//
// cgo compiles against erk.h and links the shared library erk_ffi: point
// CGO_CFLAGS at erk.h's directory and CGO_LDFLAGS at the library's, by hand
// or from the erk.pc that comes with them (pkg-config --cflags --libs erk).
// On Windows cgo needs MinGW-w64's gcc, and erk_ffi.dll beside the program
// or on PATH when it runs.
package erk

/*
#cgo LDFLAGS: -lerk_ffi
#include <stdint.h>
#include <stdlib.h>
#include "erk.h"

// The trampolines, Go functions exported in callbacks.go.
extern void erkGoEvent(void *, ErkApp *, ErkEvent *);
extern void erkGoPost(void *, ErkApp *);
extern void erkGoResource(void *, ErkApp *, uint64_t, uint32_t, ErkStr);
extern void erkGoLog(void *, uint32_t, ErkStr);
extern ErkStatus erkGoClipboardRead(void *, ErkStr *);
extern void erkGoClipboardWrite(void *, ErkStr);
extern void erkGoDestroy(void *);

// A cgo.Handle as the user_data C holds: a number, never a Go pointer.
static void *bridge_key(uintptr_t key) { return (void *)key; }

static ErkEventFn bridge_event(void) { return (ErkEventFn)erkGoEvent; }
static ErkPostFn bridge_post(void) { return erkGoPost; }
static ErkResourceFn bridge_resource(void) { return erkGoResource; }
static ErkLogFn bridge_log(void) { return erkGoLog; }
static ErkClipboardReadFn bridge_clipboard_read(void) { return erkGoClipboardRead; }
static ErkClipboardWriteFn bridge_clipboard_write(void) { return erkGoClipboardWrite; }
static ErkDestroyFn bridge_destroy(void) { return erkGoDestroy; }
*/
import "C"

import (
	"errors"
	"math"
	"runtime"
	"runtime/cgo"
	"sync/atomic"
	"time"
	"unsafe"
)

// The ABI this package was written for: (major << 16) | minor. Until 1.0
// every minor version may break (p1-contract §9), so the library's must
// be exactly this (M6 plan, decision 9).
const bindingABI uint32 = 0<<16 | 22

// loadErr is the library's ABI, refused before any other call.
var loadErr error

func init() {
	// The main goroutine is the main thread's from here on: an app made in
	// main stays on its UI thread.
	runtime.LockOSThread()
	if header := uint32(C.ERK_ABI_VERSION); header != bindingABI {
		loadErr = &AbiMismatchError{Library: header, Binding: bindingABI}
		return
	}
	if found := uint32(C.erk_abi_version()); found != bindingABI {
		loadErr = &AbiMismatchError{Library: found, Binding: bindingABI}
	}
}

// LibraryABI is the ABI of the library this program linked.
func LibraryABI() uint32 {
	return uint32(C.erk_abi_version())
}

// NodeID is a node of an app's document; NodeNone is none.
type NodeID uint64

// Subscription is an event subscription, for Off.
type Subscription uint64

// App is an Erk app: a document, a window or a headless frame.
type App struct {
	c *C.ErkApp
	// The handles the app's configuration holds (its resource and log
	// callbacks), which no destroy deletes: they go with the app.
	owned []cgo.Handle
	// Panics raised by callbacks, raised again when the call that ran them
	// returns (on the UI thread, where callbacks run).
	pending []any
	// Inside Run: a kept panic closes the window, so that Run returns and
	// raises it, as Rust's run ends with a callback's panic.
	inRun bool
}

// Config is an app's configuration; the zero value of a field is Erk's
// default.
type Config struct {
	Width, Height uint32
	// Device pixels per CSS pixel; 0 is the monitor's, or 1 headless.
	Scale float32
	Title string
	// AppHeadless, AppEmbeddedFonts, AppCPU, AppGL.
	Flags uint32
	// Asked for each resource the document needs; answer with
	// ResourceComplete or ResourceFail, now or later, from any goroutine.
	Resource func(request uint64, kind uint32, url string)
	// Erk's messages from LogLevel up (LogError, ..., LogDebug).
	Log      func(level uint32, message string)
	LogLevel uint32
}

// NewApp makes an app on this goroutine's thread, which becomes its UI
// thread.
func NewApp(config Config) (*App, error) {
	if loadErr != nil {
		return nil, loadErr
	}
	app := &App{}
	var c C.ErkConfig
	c.struct_size = C.uint32_t(C.sizeof_ErkConfig)
	c.width = C.uint32_t(config.Width)
	c.height = C.uint32_t(config.Height)
	c.scale = C.float(config.Scale)
	c.title = str(config.Title)
	defer free(c.title)
	c.flags = C.uint32_t(config.Flags)
	c.log_level = C.uint32_t(config.LogLevel)
	if config.Resource != nil {
		h := register(&entry{app: app, resource: config.Resource})
		app.owned = append(app.owned, h)
		c.resource = C.bridge_resource()
		c.resource_user_data = key(h)
	}
	if config.Log != nil {
		h := register(&entry{app: app, log: config.Log})
		app.owned = append(app.owned, h)
		c.log = C.bridge_log()
		c.log_user_data = key(h)
	}
	var out *C.ErkApp
	if err := app.check(C.erk_app_create(&c, &out), "erk_app_create"); err != nil {
		app.release()
		return nil, err
	}
	app.c = out
	return app, nil
}

func (a *App) release() {
	for _, h := range a.owned {
		h.Delete()
		live.Add(-1)
	}
	a.owned = nil
}

func (a *App) handle() (*C.ErkApp, error) {
	if a.c == nil {
		return nil, ErrDestroyed
	}
	return a.c, nil
}

// Destroy ends the app: every subscription's destroy runs and its ids go
// stale. Again, it does nothing.
func (a *App) Destroy() error {
	if a.c == nil {
		return nil
	}
	if err := a.check(C.erk_app_destroy(a.c), "erk_app_destroy"); err != nil {
		return err
	}
	a.c = nil
	a.release()
	return nil
}

// check raises a callback's panic kept during the call, then turns the
// status into an error.
func (a *App) check(status C.ErkStatus, function string) error {
	if len(a.pending) > 0 {
		first := a.pending[0]
		a.pending = nil
		panic(first)
	}
	if status == statusOK {
		return nil
	}
	return &Error{Status: Status(status), Function: function}
}

// call runs one C function on the app's handle.
func (a *App) call(function string, do func(*C.ErkApp) C.ErkStatus) error {
	c, err := a.handle()
	if err != nil {
		return err
	}
	return a.check(do(c), function)
}

// Strings.

// str copies s into C memory as an ErkStr; free gives it back.
func str(s string) C.ErkStr {
	if s == "" {
		return C.ErkStr{}
	}
	data := C.CBytes(unsafe.Slice(unsafe.StringData(s), len(s)))
	return C.ErkStr{ptr: (*C.char)(data), len: C.size_t(len(s))}
}

func free(s C.ErkStr) {
	if s.ptr != nil {
		C.free(unsafe.Pointer(s.ptr))
	}
}

// lent copies out an ErkStr Erk lends for the length of a call.
func lent(s C.ErkStr) string {
	if s.len == 0 {
		return ""
	}
	return C.GoStringN(s.ptr, C.int(s.len))
}

// taken copies out an ErkString Erk gives, and gives it back.
func taken(s C.ErkString) string {
	defer C.erk_string_free(s)
	if s.len == 0 {
		return ""
	}
	return C.GoStringN(s.ptr, C.int(s.len))
}

// read is text Erk writes into a buffer, whole or not at all: *len says
// the size it needs.
func (a *App) read(function string, do func(*C.ErkApp, *C.char, C.size_t, *C.size_t) C.ErkStatus) (string, error) {
	c, err := a.handle()
	if err != nil {
		return "", err
	}
	capacity := 256
	for {
		buffer := make([]byte, capacity)
		var length C.size_t
		status := do(c, (*C.char)(unsafe.Pointer(&buffer[0])), C.size_t(capacity), &length)
		if status == errBufferTooSmall && int(length) > capacity {
			capacity = int(length)
			continue
		}
		if err := a.check(status, function); err != nil {
			return "", err
		}
		return string(buffer[:length]), nil
	}
}

// The callback table (M6 plan, decision 8): an entry per handle C holds.

type entry struct {
	app      *App
	event    func(Event)
	post     func()
	resource func(uint64, uint32, string)
	log      func(uint32, string)
	read     func() (string, bool)
	write    func(string)
	// The clipboard's last text, which Erk copies before the call that
	// asked for it returns.
	keep C.ErkStr
}

var live atomic.Int64

// CallbackCount is how many callbacks C holds handles to: every
// subscription, posted work, clipboard and configuration callback not yet
// destroyed.
func CallbackCount() int {
	return int(live.Load())
}

func register(e *entry) cgo.Handle {
	live.Add(1)
	return cgo.NewHandle(e)
}

func key(h cgo.Handle) unsafe.Pointer {
	return C.bridge_key(C.uintptr_t(h))
}

// forget takes back a handle a failed call did not take.
func forget(h cgo.Handle) {
	h.Delete()
	live.Add(-1)
}

// The app.

// Run is Erk's event loop: it opens the window and runs until it closes.
// A callback's panic closes the window, and Run raises it when it returns.
func (a *App) Run() error {
	a.inRun = true
	defer func() { a.inRun = false }()
	return a.call("erk_app_run", func(c *C.ErkApp) C.ErkStatus { return C.erk_app_run(c) })
}

// NoLimit is a turn of Pump that waits until something happens.
const NoLimit time.Duration = -1

// Pump is a turn of the window from the host's loop, waiting at most
// timeout for something to happen (a negative one: no limit); false once
// the window has closed. The first turn opens it.
func (a *App) Pump(timeout time.Duration) (bool, error) {
	nanoseconds := uint64(math.MaxUint64)
	if timeout >= 0 {
		nanoseconds = uint64(timeout.Nanoseconds())
	}
	var running C.uint32_t
	err := a.call("erk_app_pump", func(c *C.ErkApp) C.ErkStatus {
		return C.erk_app_pump(c, C.uint64_t(nanoseconds), &running)
	})
	return running != 0, err
}

// Close closes the window at the end of this turn; from a callback too.
func (a *App) Close() error {
	return a.call("erk_app_close", func(c *C.ErkApp) C.ErkStatus { return C.erk_app_close(c) })
}

// Post runs fn on the app's UI thread before its next frame. The one call
// any goroutine may make; its panic comes out of the tick or turn that ran
// it.
func (a *App) Post(fn func()) error {
	c, err := a.handle()
	if err != nil {
		return err
	}
	h := register(&entry{app: a, post: fn})
	status := C.erk_app_post(c, C.bridge_post(), key(h), C.bridge_destroy())
	if status != statusOK {
		forget(h)
		return &Error{Status: Status(status), Function: "erk_app_post"}
	}
	return nil
}

func (a *App) resourceComplete(request uint64, result Status, mime string, data []byte) error {
	c, err := a.handle()
	if err != nil {
		return err
	}
	m := str(mime)
	defer free(m)
	var bytes unsafe.Pointer
	if len(data) > 0 {
		bytes = C.CBytes(data)
		defer C.free(bytes)
	}
	status := C.erk_resource_complete(c, C.uint64_t(request), C.ErkStatus(result), m,
		(*C.uint8_t)(bytes), C.size_t(len(data)))
	if status != statusOK {
		return &Error{Status: Status(status), Function: "erk_resource_complete"}
	}
	return nil
}

// ResourceComplete answers resource request with its bytes and their MIME
// type (empty: from the bytes). Any goroutine.
func (a *App) ResourceComplete(request uint64, mime string, data []byte) error {
	return a.resourceComplete(request, statusOK, mime, data)
}

// ResourceFail answers resource request with no resource. Any goroutine.
func (a *App) ResourceFail(request uint64, status Status) error {
	return a.resourceComplete(request, status, "", nil)
}

// Tick is a turn of a headless app at nowNs on the host's clock.
func (a *App) Tick(nowNs uint64) error {
	return a.call("erk_app_tick", func(c *C.ErkApp) C.ErkStatus { return C.erk_app_tick(c, C.uint64_t(nowNs)) })
}

// NextTick is when the page next changes by itself, on Tick's clock;
// ErrNotFound while nothing moves.
func (a *App) NextTick() (uint64, error) {
	var out C.uint64_t
	err := a.call("erk_app_next_tick", func(c *C.ErkApp) C.ErkStatus { return C.erk_app_next_tick(c, &out) })
	return uint64(out), err
}

// Rect is a rectangle in CSS pixels.
type Rect struct {
	X, Y, Width, Height float32
}

// CaretRect is the focused text field's caret, as of the last frame.
func (a *App) CaretRect() (Rect, error) {
	var out C.ErkRect
	out.struct_size = C.uint32_t(C.sizeof_ErkRect)
	err := a.call("erk_app_caret_rect", func(c *C.ErkApp) C.ErkStatus { return C.erk_app_caret_rect(c, &out) })
	return Rect{float32(out.x), float32(out.y), float32(out.width), float32(out.height)}, err
}

// SetClipboard gives Erk the host's clipboard: read gives its text (false:
// none), write takes a copy or a cut. Neither may call Erk. Both nil: no
// clipboard.
func (a *App) SetClipboard(read func() (string, bool), write func(string)) error {
	c, err := a.handle()
	if err != nil {
		return err
	}
	if read == nil && write == nil {
		return a.check(C.erk_app_set_clipboard(c, nil, nil, nil, nil), "erk_app_set_clipboard")
	}
	if read == nil {
		read = func() (string, bool) { return "", false }
	}
	if write == nil {
		write = func(string) {}
	}
	h := register(&entry{app: a, read: read, write: write})
	status := C.erk_app_set_clipboard(c, C.bridge_clipboard_read(), C.bridge_clipboard_write(),
		key(h), C.bridge_destroy())
	if status != statusOK {
		forget(h)
	}
	return a.check(status, "erk_app_set_clipboard")
}

// Input is an input event for a headless app, in CSS pixels.
type Input struct {
	// InputPointerMove, ..., InputCommit.
	Kind         uint32
	X, Y, DX, DY float32
	Button, Key  uint32
	Text         string
	Modifiers    uint32
	Caret        uint32
}

// Input gives a headless app an input event.
func (a *App) Input(in Input) error {
	var event C.ErkInput
	event.struct_size = C.uint32_t(C.sizeof_ErkInput)
	event.kind = C.uint32_t(in.Kind)
	event.x, event.y = C.float(in.X), C.float(in.Y)
	event.dx, event.dy = C.float(in.DX), C.float(in.DY)
	event.button = C.uint32_t(in.Button)
	event.key = C.uint32_t(in.Key)
	event.text = str(in.Text)
	defer free(event.text)
	event.modifiers = C.uint32_t(in.Modifiers)
	event.caret = C.uint32_t(in.Caret)
	return a.call("erk_app_input", func(c *C.ErkApp) C.ErkStatus { return C.erk_app_input(c, &event) })
}

// Frame is a headless app's frame: premultiplied RGBA8, a row after
// another, copied out of Erk.
type Frame struct {
	Width, Height int
	RGBA          []byte
}

// Frame is a headless app's last frame; ErrNotFound before the first.
func (a *App) Frame() (Frame, error) {
	var out C.ErkFrame
	out.struct_size = C.uint32_t(C.sizeof_ErkFrame)
	if err := a.call("erk_app_frame", func(c *C.ErkApp) C.ErkStatus { return C.erk_app_frame(c, &out) }); err != nil {
		return Frame{}, err
	}
	return Frame{int(out.width), int(out.height), C.GoBytes(unsafe.Pointer(out.rgba), C.int(out.len))}, nil
}

// The document.

func (a *App) node(function string, do func(*C.ErkApp, *C.ErkNodeId) C.ErkStatus) (NodeID, error) {
	var out C.ErkNodeId
	err := a.call(function, func(c *C.ErkApp) C.ErkStatus { return do(c, &out) })
	return NodeID(out), err
}

func (a *App) onNode(function string, node NodeID, do func(*C.ErkApp, C.ErkNodeId) C.ErkStatus) error {
	return a.call(function, func(c *C.ErkApp) C.ErkStatus { return do(c, C.ErkNodeId(node)) })
}

func (a *App) withText(function string, node NodeID, text string,
	do func(*C.ErkApp, C.ErkNodeId, C.ErkStr) C.ErkStatus) error {
	s := str(text)
	defer free(s)
	return a.call(function, func(c *C.ErkApp) C.ErkStatus { return do(c, C.ErkNodeId(node), s) })
}

func (a *App) withTwo(function string, node NodeID, name, value string,
	do func(*C.ErkApp, C.ErkNodeId, C.ErkStr, C.ErkStr) C.ErkStatus) error {
	n, v := str(name), str(value)
	defer free(n)
	defer free(v)
	return a.call(function, func(c *C.ErkApp) C.ErkStatus { return do(c, C.ErkNodeId(node), n, v) })
}

func (a *App) flag(function string, do func(*C.ErkApp, *C.uint32_t) C.ErkStatus) (bool, error) {
	var out C.uint32_t
	err := a.call(function, func(c *C.ErkApp) C.ErkStatus { return do(c, &out) })
	return out != 0, err
}

func (a *App) size(function string, do func(*C.ErkApp, *C.size_t) C.ErkStatus) (int, error) {
	var out C.size_t
	err := a.call(function, func(c *C.ErkApp) C.ErkStatus { return do(c, &out) })
	return int(out), err
}

// Focus moves the focus to node.
func (a *App) Focus(node NodeID) error {
	return a.onNode("erk_node_focus", node, func(c *C.ErkApp, n C.ErkNodeId) C.ErkStatus {
		return C.erk_node_focus(c, n)
	})
}

// LoadHTML shows html instead of the document; the old ids go stale.
func (a *App) LoadHTML(html string) error {
	s := str(html)
	defer free(s)
	return a.call("erk_load_html", func(c *C.ErkApp) C.ErkStatus { return C.erk_load_html(c, s) })
}

// DocumentRoot is the document node, whose child is the html element.
func (a *App) DocumentRoot() (NodeID, error) {
	return a.node("erk_document_root", func(c *C.ErkApp, out *C.ErkNodeId) C.ErkStatus {
		return C.erk_document_root(c, out)
	})
}

// Query is the first element inside scope (NodeNone: the document)
// matching selector, or NodeNone.
func (a *App) Query(scope NodeID, selector string) (NodeID, error) {
	s := str(selector)
	defer free(s)
	return a.node("erk_query", func(c *C.ErkApp, out *C.ErkNodeId) C.ErkStatus {
		return C.erk_query(c, C.ErkNodeId(scope), s, out)
	})
}

// QueryAll is every element inside scope matching selector, in document
// order.
func (a *App) QueryAll(scope NodeID, selector string) ([]NodeID, error) {
	c, err := a.handle()
	if err != nil {
		return nil, err
	}
	s := str(selector)
	defer free(s)
	capacity := 64
	for {
		out := make([]C.ErkNodeId, capacity)
		var length C.size_t
		status := C.erk_query_all(c, C.ErkNodeId(scope), s, &out[0], C.size_t(capacity), &length)
		if status == errBufferTooSmall && int(length) > capacity {
			capacity = int(length)
			continue
		}
		if err := a.check(status, "erk_query_all"); err != nil {
			return nil, err
		}
		nodes := make([]NodeID, length)
		for i := range nodes {
			nodes[i] = NodeID(out[i])
		}
		return nodes, nil
	}
}

// TransactionBegin starts a transaction: the frames wait for its commit.
func (a *App) TransactionBegin() error {
	return a.call("erk_transaction_begin", func(c *C.ErkApp) C.ErkStatus { return C.erk_transaction_begin(c) })
}

// TransactionCommit ends the transaction TransactionBegin started.
func (a *App) TransactionCommit() error {
	return a.call("erk_transaction_commit", func(c *C.ErkApp) C.ErkStatus { return C.erk_transaction_commit(c) })
}

// SetText replaces node's children with text.
func (a *App) SetText(node NodeID, text string) error {
	return a.withText("erk_node_set_text", node, text, func(c *C.ErkApp, n C.ErkNodeId, s C.ErkStr) C.ErkStatus {
		return C.erk_node_set_text(c, n, s)
	})
}

// Text is node's text as textContent.
func (a *App) Text(node NodeID) (string, error) {
	return a.read("erk_node_text", func(c *C.ErkApp, buf *C.char, capacity C.size_t, length *C.size_t) C.ErkStatus {
		return C.erk_node_text(c, C.ErkNodeId(node), buf, capacity, length)
	})
}

// CreateElement is a new element, not in the document yet.
func (a *App) CreateElement(tag string) (NodeID, error) {
	s := str(tag)
	defer free(s)
	return a.node("erk_node_create", func(c *C.ErkApp, out *C.ErkNodeId) C.ErkStatus {
		return C.erk_node_create(c, s, out)
	})
}

// CreateText is a new text node, not in the document yet.
func (a *App) CreateText(value string) (NodeID, error) {
	s := str(value)
	defer free(s)
	return a.node("erk_text_create", func(c *C.ErkApp, out *C.ErkNodeId) C.ErkStatus {
		return C.erk_text_create(c, s, out)
	})
}

// Append makes child parent's last child.
func (a *App) Append(parent, child NodeID) error {
	return a.call("erk_node_append", func(c *C.ErkApp) C.ErkStatus {
		return C.erk_node_append(c, C.ErkNodeId(parent), C.ErkNodeId(child))
	})
}

// InsertBefore puts child into parent before before (NodeNone: last).
func (a *App) InsertBefore(parent, child, before NodeID) error {
	return a.call("erk_node_insert_before", func(c *C.ErkApp) C.ErkStatus {
		return C.erk_node_insert_before(c, C.ErkNodeId(parent), C.ErkNodeId(child), C.ErkNodeId(before))
	})
}

// Remove removes node and everything in it; their subscriptions end.
func (a *App) Remove(node NodeID) error {
	return a.onNode("erk_node_remove", node, func(c *C.ErkApp, n C.ErkNodeId) C.ErkStatus {
		return C.erk_node_remove(c, n)
	})
}

// SetAttr sets node's attribute name.
func (a *App) SetAttr(node NodeID, name, value string) error {
	return a.withTwo("erk_node_set_attr", node, name, value, func(c *C.ErkApp, n C.ErkNodeId, k, v C.ErkStr) C.ErkStatus {
		return C.erk_node_set_attr(c, n, k, v)
	})
}

// DialogShow opens a dialog element, not modal.
func (a *App) DialogShow(node NodeID) error {
	return a.onNode("erk_dialog_show", node, func(c *C.ErkApp, n C.ErkNodeId) C.ErkStatus {
		return C.erk_dialog_show(c, n)
	})
}

// DialogShowModal opens a dialog element as a modal one.
func (a *App) DialogShowModal(node NodeID) error {
	return a.onNode("erk_dialog_show_modal", node, func(c *C.ErkApp, n C.ErkNodeId) C.ErkStatus {
		return C.erk_dialog_show_modal(c, n)
	})
}

// DialogClose closes a dialog element with returnValue.
func (a *App) DialogClose(node NodeID, returnValue string) error {
	return a.withText("erk_dialog_close", node, returnValue, func(c *C.ErkApp, n C.ErkNodeId, s C.ErkStr) C.ErkStatus {
		return C.erk_dialog_close(c, n, s)
	})
}

// DialogReturnValue is a dialog element's returnValue.
func (a *App) DialogReturnValue(node NodeID) (string, error) {
	return a.read("erk_dialog_return_value", func(c *C.ErkApp, buf *C.char, capacity C.size_t, length *C.size_t) C.ErkStatus {
		return C.erk_dialog_return_value(c, C.ErkNodeId(node), buf, capacity, length)
	})
}

// PopoverShow shows a popover element.
func (a *App) PopoverShow(node NodeID) error {
	return a.onNode("erk_popover_show", node, func(c *C.ErkApp, n C.ErkNodeId) C.ErkStatus {
		return C.erk_popover_show(c, n)
	})
}

// PopoverHide hides a popover element.
func (a *App) PopoverHide(node NodeID) error {
	return a.onNode("erk_popover_hide", node, func(c *C.ErkApp, n C.ErkNodeId) C.ErkStatus {
		return C.erk_popover_hide(c, n)
	})
}

// RemoveAttr removes node's attribute name.
func (a *App) RemoveAttr(node NodeID, name string) error {
	return a.withText("erk_node_remove_attr", node, name, func(c *C.ErkApp, n C.ErkNodeId, s C.ErkStr) C.ErkStatus {
		return C.erk_node_remove_attr(c, n, s)
	})
}

// Attr is node's attribute name; ErrNotFound without one.
func (a *App) Attr(node NodeID, name string) (string, error) {
	s := str(name)
	defer free(s)
	return a.read("erk_node_attr", func(c *C.ErkApp, buf *C.char, capacity C.size_t, length *C.size_t) C.ErkStatus {
		return C.erk_node_attr(c, C.ErkNodeId(node), s, buf, capacity, length)
	})
}

// Value is a form control's value.
func (a *App) Value(node NodeID) (string, error) {
	return a.read("erk_node_value", func(c *C.ErkApp, buf *C.char, capacity C.size_t, length *C.size_t) C.ErkStatus {
		return C.erk_node_value(c, C.ErkNodeId(node), buf, capacity, length)
	})
}

// SetValue sets a form control's value.
func (a *App) SetValue(node NodeID, value string) error {
	return a.withText("erk_node_set_value", node, value, func(c *C.ErkApp, n C.ErkNodeId, s C.ErkStr) C.ErkStatus {
		return C.erk_node_set_value(c, n, s)
	})
}

// Checked is whether a checkbox or radio button is checked.
func (a *App) Checked(node NodeID) (bool, error) {
	return a.flag("erk_node_checked", func(c *C.ErkApp, out *C.uint32_t) C.ErkStatus {
		return C.erk_node_checked(c, C.ErkNodeId(node), out)
	})
}

// SetChecked checks or unchecks a checkbox or radio button.
func (a *App) SetChecked(node NodeID, checked bool) error {
	var on C.uint32_t
	if checked {
		on = 1
	}
	return a.onNode("erk_node_set_checked", node, func(c *C.ErkApp, n C.ErkNodeId) C.ErkStatus {
		return C.erk_node_set_checked(c, n, on)
	})
}

// SetStyleProperty sets a property of node's style attribute.
func (a *App) SetStyleProperty(node NodeID, name, value string) error {
	return a.withTwo("erk_node_set_style_property", node, name, value,
		func(c *C.ErkApp, n C.ErkNodeId, k, v C.ErkStr) C.ErkStatus {
			return C.erk_node_set_style_property(c, n, k, v)
		})
}

// RemoveStyleProperty removes a property of node's style attribute.
func (a *App) RemoveStyleProperty(node NodeID, name string) error {
	return a.withText("erk_node_remove_style_property", node, name, func(c *C.ErkApp, n C.ErkNodeId, s C.ErkStr) C.ErkStatus {
		return C.erk_node_remove_style_property(c, n, s)
	})
}

// StyleProperty is a property of node's style attribute; ErrNotFound if
// it is not set.
func (a *App) StyleProperty(node NodeID, name string) (string, error) {
	s := str(name)
	defer free(s)
	return a.read("erk_node_style_property", func(c *C.ErkApp, buf *C.char, capacity C.size_t, length *C.size_t) C.ErkStatus {
		return C.erk_node_style_property(c, C.ErkNodeId(node), s, buf, capacity, length)
	})
}

// AddClass adds a class to node.
func (a *App) AddClass(node NodeID, class string) error {
	return a.withText("erk_node_add_class", node, class, func(c *C.ErkApp, n C.ErkNodeId, s C.ErkStr) C.ErkStatus {
		return C.erk_node_add_class(c, n, s)
	})
}

// RemoveClass removes a class from node.
func (a *App) RemoveClass(node NodeID, class string) error {
	return a.withText("erk_node_remove_class", node, class, func(c *C.ErkApp, n C.ErkNodeId, s C.ErkStr) C.ErkStatus {
		return C.erk_node_remove_class(c, n, s)
	})
}

// HasClass is whether node has a class.
func (a *App) HasClass(node NodeID, class string) (bool, error) {
	s := str(class)
	defer free(s)
	return a.flag("erk_node_has_class", func(c *C.ErkApp, out *C.uint32_t) C.ErkStatus {
		return C.erk_node_has_class(c, C.ErkNodeId(node), s, out)
	})
}

// Mutation is one change of a batch for Apply (MutationXxx); Node, Parent
// and Before are node ids or NewNode + i, the node the batch's i-th
// mutation created.
type Mutation struct {
	Kind                 uint32
	Node, Parent, Before NodeID
	Name, Value          string
}

// Apply applies mutations in order, in one call; the ids each created
// (NodeNone for the rest). The first that fails stops the batch and the
// ones before it stay applied: its *Error's FailedAt is its position.
func (a *App) Apply(mutations []Mutation) ([]NodeID, error) {
	c, err := a.handle()
	if err != nil {
		return nil, err
	}
	count := len(mutations)
	batch := make([]C.ErkMutation, max(count, 1))
	for i, m := range mutations {
		item := &batch[i]
		item.struct_size = C.uint32_t(C.sizeof_ErkMutation)
		item.kind = C.uint32_t(m.Kind)
		item.node = C.ErkNodeId(m.Node)
		item.parent = C.ErkNodeId(m.Parent)
		item.before = C.ErkNodeId(m.Before)
		item.name = str(m.Name)
		item.value = str(m.Value)
	}
	defer func() {
		for i := range mutations {
			free(batch[i].name)
			free(batch[i].value)
		}
	}()
	created := make([]C.ErkNodeId, max(count, 1))
	var failedAt C.size_t
	status := C.erk_apply(c, &batch[0], C.size_t(count), &created[0], &failedAt)
	if err := a.check(status, "erk_apply"); err != nil {
		var stopped *Error
		if errors.As(err, &stopped) {
			stopped.FailedAt = int(failedAt)
		}
		return nil, err
	}
	nodes := make([]NodeID, count)
	for i := range nodes {
		nodes[i] = NodeID(created[i])
	}
	return nodes, nil
}

// Events.

// Event is an event a subscription got, copied: the C one is valid only
// during the callback.
type Event struct {
	// EventClick, ..., EventCommand.
	Kind uint32
	// PhaseCapture, PhaseTarget, PhaseBubble.
	Phase                 uint32
	Target, CurrentTarget NodeID
	X, Y                  float64
	Modifiers             uint32
	Text                  string
	Key                   uint32
	Command               string
	Source                NodeID
}

func (a *App) subscribe(function string, node NodeID, kind uint32, fn func(Event),
	do func(*C.ErkApp, C.ErkNodeId, C.uint32_t, C.ErkEventFn, unsafe.Pointer, C.ErkDestroyFn, *C.ErkSubscription) C.ErkStatus,
) (Subscription, error) {
	c, err := a.handle()
	if err != nil {
		return 0, err
	}
	h := register(&entry{app: a, event: fn})
	var out C.ErkSubscription
	status := do(c, C.ErkNodeId(node), C.uint32_t(kind), C.bridge_event(), key(h), C.bridge_destroy(), &out)
	if status != statusOK {
		// A call that fails takes nothing: the handle is still the binding's.
		forget(h)
	}
	return Subscription(out), a.check(status, function)
}

// On calls fn when an event of kind (EventXxx) reaches node at its target
// or bubbling up; the subscription is for Off.
func (a *App) On(node NodeID, kind uint32, fn func(Event)) (Subscription, error) {
	return a.subscribe("erk_on", node, kind, fn,
		func(c *C.ErkApp, n C.ErkNodeId, k C.uint32_t, f C.ErkEventFn, u unsafe.Pointer, d C.ErkDestroyFn, out *C.ErkSubscription) C.ErkStatus {
			return C.erk_on(c, n, k, f, u, d, out)
		})
}

// OnCapture is On in the capture phase.
func (a *App) OnCapture(node NodeID, kind uint32, fn func(Event)) (Subscription, error) {
	return a.subscribe("erk_on_capture", node, kind, fn,
		func(c *C.ErkApp, n C.ErkNodeId, k C.uint32_t, f C.ErkEventFn, u unsafe.Pointer, d C.ErkDestroyFn, out *C.ErkSubscription) C.ErkStatus {
			return C.erk_on_capture(c, n, k, f, u, d, out)
		})
}

// Off ends a subscription.
func (a *App) Off(subscription Subscription) error {
	return a.call("erk_off", func(c *C.ErkApp) C.ErkStatus { return C.erk_off(c, C.ErkSubscription(subscription)) })
}

// StopPropagation stops the event being handled from going further.
func (a *App) StopPropagation() error {
	return a.call("erk_event_stop_propagation", func(c *C.ErkApp) C.ErkStatus { return C.erk_event_stop_propagation(c) })
}

// PreventDefault cancels the default action of the event being handled.
func (a *App) PreventDefault() error {
	return a.call("erk_event_prevent_default", func(c *C.ErkApp) C.ErkStatus { return C.erk_event_prevent_default(c) })
}

// Reading the document.

// Parent is node's parent, or NodeNone.
func (a *App) Parent(node NodeID) (NodeID, error) {
	return a.node("erk_node_parent", func(c *C.ErkApp, out *C.ErkNodeId) C.ErkStatus {
		return C.erk_node_parent(c, C.ErkNodeId(node), out)
	})
}

// ChildAt is node's child at index; NodeNone past the last.
func (a *App) ChildAt(node NodeID, index int) (NodeID, error) {
	return a.node("erk_node_child_at", func(c *C.ErkApp, out *C.ErkNodeId) C.ErkStatus {
		return C.erk_node_child_at(c, C.ErkNodeId(node), C.size_t(index), out)
	})
}

// ChildCount is how many children node has.
func (a *App) ChildCount(node NodeID) (int, error) {
	return a.size("erk_node_child_count", func(c *C.ErkApp, out *C.size_t) C.ErkStatus {
		return C.erk_node_child_count(c, C.ErkNodeId(node), out)
	})
}

// Kind is node's kind: NodeDocument, NodeElement, NodeText, ...
func (a *App) Kind(node NodeID) (uint32, error) {
	var out C.uint32_t
	err := a.call("erk_node_kind", func(c *C.ErkApp) C.ErkStatus { return C.erk_node_kind(c, C.ErkNodeId(node), &out) })
	return uint32(out), err
}

// Tag is an element's tag name.
func (a *App) Tag(node NodeID) (string, error) {
	return a.read("erk_node_tag", func(c *C.ErkApp, buf *C.char, capacity C.size_t, length *C.size_t) C.ErkStatus {
		return C.erk_node_tag(c, C.ErkNodeId(node), buf, capacity, length)
	})
}

// AttributeCount is how many attributes an element has.
func (a *App) AttributeCount(node NodeID) (int, error) {
	return a.size("erk_node_attribute_count", func(c *C.ErkApp, out *C.size_t) C.ErkStatus {
		return C.erk_node_attribute_count(c, C.ErkNodeId(node), out)
	})
}

// AttributeAt is an element's attribute at index, in the order written.
func (a *App) AttributeAt(node NodeID, index int) (name, value string, err error) {
	c, err := a.handle()
	if err != nil {
		return "", "", err
	}
	var n, v C.ErkString
	status := C.erk_node_attribute_at(c, C.ErkNodeId(node), C.size_t(index), &n, &v)
	// Both are Erk's, given back even when the call failed (null is ignored).
	name, value = taken(n), taken(v)
	if err := a.check(status, "erk_node_attribute_at"); err != nil {
		return "", "", err
	}
	return name, value, nil
}

// Box is a node's border box in the last frame, relative to the viewport.
// Each side's array is top, right, bottom, left.
type Box struct {
	X, Y, Width, Height     float32
	Margin, Border, Padding [4]float32
}

func sides(c [4]C.float) [4]float32 {
	return [4]float32{float32(c[0]), float32(c[1]), float32(c[2]), float32(c[3])}
}

// Box is node's border box in the last frame; ErrNotFound for a node
// with no box.
func (a *App) Box(node NodeID) (Box, error) {
	var out C.ErkBox
	out.struct_size = C.uint32_t(C.sizeof_ErkBox)
	if err := a.call("erk_node_box", func(c *C.ErkApp) C.ErkStatus { return C.erk_node_box(c, C.ErkNodeId(node), &out) }); err != nil {
		return Box{}, err
	}
	return Box{
		X: float32(out.x), Y: float32(out.y), Width: float32(out.width), Height: float32(out.height),
		Margin: sides(out.margin), Border: sides(out.border), Padding: sides(out.padding),
	}, nil
}

// ComputedStyle is node's computed style as "name: value;" lines.
func (a *App) ComputedStyle(node NodeID) (string, error) {
	c, err := a.handle()
	if err != nil {
		return "", err
	}
	var out C.ErkString
	status := C.erk_node_computed_style(c, C.ErkNodeId(node), &out)
	style := taken(out)
	if err := a.check(status, "erk_node_computed_style"); err != nil {
		return "", err
	}
	return style, nil
}

// InspectAt is the topmost node at x, y in the last frame, or NodeNone.
func (a *App) InspectAt(x, y float32) (NodeID, error) {
	return a.node("erk_inspect_at", func(c *C.ErkApp, out *C.ErkNodeId) C.ErkStatus {
		return C.erk_inspect_at(c, C.float(x), C.float(y), out)
	})
}

// Highlight highlights node's boxes over the page; NodeNone clears.
func (a *App) Highlight(node NodeID) error {
	return a.onNode("erk_highlight", node, func(c *C.ErkApp, n C.ErkNodeId) C.ErkStatus {
		return C.erk_highlight(c, n)
	})
}

// FrameTimings is how long the last frame's stages took.
type FrameTimings struct {
	Frame                                      uint64
	StyleNs, LayoutNs, DisplayListNs, RasterNs uint64
}

// LastFrameTimings is the last frame's timings; ErrNotFound before one.
func (a *App) LastFrameTimings() (FrameTimings, error) {
	var out C.ErkFrameTimings
	out.struct_size = C.uint32_t(C.sizeof_ErkFrameTimings)
	err := a.call("erk_last_frame_timings", func(c *C.ErkApp) C.ErkStatus { return C.erk_last_frame_timings(c, &out) })
	return FrameTimings{uint64(out.frame), uint64(out.style_ns), uint64(out.layout_ns),
		uint64(out.display_list_ns), uint64(out.raster_ns)}, err
}

// The accessibility tree.

// AccessTree takes the last frame's accessibility tree: how many nodes it
// has.
func (a *App) AccessTree() (int, error) {
	return a.size("erk_access_tree", func(c *C.ErkApp, out *C.size_t) C.ErkStatus {
		return C.erk_access_tree(c, out)
	})
}

// AccessNode is a node of the accessibility tree AccessTree took.
type AccessNode struct {
	// RoleXxx.
	Role uint32
	Node NodeID
	// AccessXxx flags.
	Flags, Level        uint32
	Name, Value         string
	X, Y, Width, Height float32
	ChildCount          int
}

// AccessNode is the node at index of the tree AccessTree took.
func (a *App) AccessNode(index int) (AccessNode, error) {
	var out C.ErkAccessNode
	out.struct_size = C.uint32_t(C.sizeof_ErkAccessNode)
	if err := a.call("erk_access_node", func(c *C.ErkApp) C.ErkStatus { return C.erk_access_node(c, C.size_t(index), &out) }); err != nil {
		return AccessNode{}, err
	}
	return AccessNode{
		Role: uint32(out.role), Node: NodeID(out.node), Flags: uint32(out.flags), Level: uint32(out.level),
		Name: lent(out.name), Value: lent(out.value),
		X: float32(out.x), Y: float32(out.y), Width: float32(out.width), Height: float32(out.height),
		ChildCount: int(out.child_count),
	}, nil
}

// AccessChild is the position in the tree of child at of the node at
// index.
func (a *App) AccessChild(index, at int) (int, error) {
	return a.size("erk_access_child", func(c *C.ErkApp, out *C.size_t) C.ErkStatus {
		return C.erk_access_child(c, C.size_t(index), C.size_t(at), out)
	})
}

// DevTools and hot reload (ABI 22).

// DevToolsEnable binds Erk's DevTools to the app: key (KeyF12, as in
// Chrome; KeyOther: none) opens and closes it in a window of its own and
// never reaches the page. Once per app; not from a callback.
func (a *App) DevToolsEnable(key uint32) error {
	return a.call("erk_devtools_enable", func(c *C.ErkApp) C.ErkStatus {
		return C.erk_devtools_enable(c, C.uint32_t(key))
	})
}

// DevToolsToggle opens DevTools if it is closed and closes it if it is
// open; from a callback, at the end of the turn. ErrNotFound before
// DevToolsEnable.
func (a *App) DevToolsToggle() error {
	return a.call("erk_devtools_toggle", func(c *C.ErkApp) C.ErkStatus { return C.erk_devtools_toggle(c) })
}

// ResourceChanged says resource url's content changed (hot reload): Erk
// asks the Resource callback for it again and applies it in place, a
// style sheet without losing the page's state. Whether the document had
// asked for url; any other URL is ignored.
func (a *App) ResourceChanged(url string) (bool, error) {
	s := str(url)
	defer free(s)
	return a.flag("erk_resource_changed", func(c *C.ErkApp, out *C.uint32_t) C.ErkStatus {
		return C.erk_resource_changed(c, s, out)
	})
}
