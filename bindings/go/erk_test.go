package erk

// What hello.c checks from C, and the Python binding's tests check from
// Python, from Go (M6 plan, decision 11): a windowless app opens a page,
// the host builds part of it, clicks its button and gets the event;
// strings cross whole and as UTF-8; each subscription's destroy runs once
// and the handles go; a callback's panic comes out of the call that ran
// it; every status matches its ErrXxx.

import (
	"bytes"
	"errors"
	"os"
	"path/filepath"
	"runtime"
	"slices"
	"strings"
	"testing"

	"github.com/eywatronics/erk-engine/bindings/go/internal/constgen"
)

const page = `<body style="margin: 0"><button id="b" style="display: block; ` +
	`width: 100px; height: 40px">Tıkla</button><p id="label">bekliyor</p>`

// headless is a windowless app on the test's goroutine, locked to its
// thread for the test, destroyed after it.
func headless(t *testing.T, config Config) *App {
	t.Helper()
	runtime.LockOSThread()
	if config.Width == 0 {
		config.Width, config.Height = 320, 200
	}
	config.Flags |= AppHeadless | AppEmbeddedFonts
	app, err := NewApp(config)
	if err != nil {
		t.Fatal(err)
	}
	t.Cleanup(func() {
		if err := app.Destroy(); err != nil {
			t.Error(err)
		}
	})
	return app
}

func withPage(t *testing.T) *App {
	t.Helper()
	app := headless(t, Config{})
	must(t, app.LoadHTML(page))
	must(t, app.Tick(1))
	return app
}

func must(t *testing.T, err error) {
	t.Helper()
	if err != nil {
		t.Fatal(err)
	}
}

func get[T any](t *testing.T) func(T, error) T {
	return func(value T, err error) T {
		t.Helper()
		if err != nil {
			t.Fatal(err)
		}
		return value
	}
}

func fails(t *testing.T, err error, want Status) {
	t.Helper()
	if !errors.Is(err, want) {
		t.Fatalf("got %v, want %v", err, want)
	}
}

func find(t *testing.T, app *App, selector string) NodeID {
	t.Helper()
	return get[NodeID](t)(app.Find(selector))
}

func clickNode(t *testing.T, app *App, node NodeID) {
	t.Helper()
	box := get[Box](t)(app.Box(node))
	must(t, app.Click(box.X+box.Width/2, box.Y+box.Height/2))
}

// panics runs fn and returns what it panicked with.
func panics(t *testing.T, fn func()) (raised any) {
	t.Helper()
	defer func() { raised = recover() }()
	fn()
	t.Fatal("no panic")
	return nil
}

// Loading.

func TestTheLibraryIsOfTheBindingsABI(t *testing.T) {
	if LibraryABI() != bindingABI || ABIVersion != bindingABI&0xFFFF {
		t.Fatalf("library %#x, erk.h %d, binding %#x", LibraryABI(), ABIVersion, bindingABI)
	}
	if loadErr != nil {
		t.Fatal(loadErr)
	}
}

func TestAnotherABIIsRefusedBeforeAnyOtherCall(t *testing.T) {
	refused := &AbiMismatchError{Library: 20, Binding: bindingABI}
	if refused.Error() != "erk: the library is ABI 0.20, this binding ABI 0.22" {
		t.Fatal(refused.Error())
	}
	saved := loadErr
	loadErr = refused
	defer func() { loadErr = saved }()
	app, err := NewApp(Config{Flags: AppHeadless})
	if app != nil || err != refused {
		t.Fatalf("got %v, %v", app, err)
	}
}

// header is the erk.h this package was compiled with: CGO_CFLAGS's -I
// directories first, then the repository's.
func header(t *testing.T) []byte {
	t.Helper()
	var dirs []string
	for _, flag := range strings.Fields(os.Getenv("CGO_CFLAGS")) {
		if dir, ok := strings.CutPrefix(flag, "-I"); ok {
			dirs = append(dirs, dir)
		}
	}
	dirs = append(dirs, filepath.Join("..", "..", "include"))
	for _, dir := range dirs {
		if data, err := os.ReadFile(filepath.Join(dir, "erk.h")); err == nil {
			return data
		}
	}
	t.Fatalf("no erk.h in %v", dirs)
	return nil
}

func TestEveryConstantOfErkHIsTheBindings(t *testing.T) {
	want, err := constgen.Generate(header(t))
	must(t, err)
	have, err := os.ReadFile("constants.go")
	must(t, err)
	if !bytes.Equal(bytes.ReplaceAll(have, []byte("\r\n"), []byte("\n")), want) {
		t.Fatal("constants.go is not erk.h's: go generate")
	}
}

// What hello.c checks.

func TestAPageWithoutAWindowIsTickedAndItsFrameRead(t *testing.T) {
	app := withPage(t)
	button, label := find(t, app, "#b"), find(t, app, "#label")
	if button == label {
		t.Fatal("one node for two elements")
	}
	frame := get[Frame](t)(app.Frame())
	if frame.Width != 320 || frame.Height != 200 || len(frame.RGBA) != 320*200*4 {
		t.Fatalf("%d x %d, %d bytes", frame.Width, frame.Height, len(frame.RGBA))
	}
	white := []byte{255, 255, 255, 255}
	// The button's grey face, left of its text, is not the white canvas.
	at := (20*320 + 4) * 4
	if bytes.Equal(frame.RGBA[at:at+4], white) {
		t.Fatal("no button")
	}
	at = (150*320 + 300) * 4
	if !bytes.Equal(frame.RGBA[at:at+4], white) {
		t.Fatal("no canvas")
	}
}

func TestTheHostBuildsPartOfThePage(t *testing.T) {
	app := withPage(t)
	node := get[NodeID](t)
	body := find(t, app, "body")
	note := node(app.CreateElement("p"))
	noteText := node(app.CreateText("Go'dan eklendi"))
	must(t, app.Append(note, noteText))
	must(t, app.SetAttr(note, "id", "note"))
	must(t, app.Append(body, note))
	if node(app.Query(NodeNone, "body > p#note")) != note {
		t.Fatal("not found")
	}
	if text := get[string](t)(app.Text(note)); text != "Go'dan eklendi" {
		t.Fatal(text)
	}
	fails(t, app.Append(note, note), ErrInvalidArgument)
	first := node(app.CreateElement("span"))
	must(t, app.InsertBefore(note, first, noteText))
	if node(app.ChildAt(note, 0)) != first {
		t.Fatal("not first")
	}

	must(t, app.SetStyleProperty(note, "margin", "4px 8px"))
	fails(t, app.SetStyleProperty(note, "width", "red"), ErrInvalidArgument)
	if value := get[string](t)(app.StyleProperty(note, "margin-left")); value != "8px" {
		t.Fatal(value)
	}
	must(t, app.RemoveStyleProperty(note, "margin"))
	_, err := app.StyleProperty(note, "margin-left")
	fails(t, err, ErrNotFound)
}

func TestFormControlsHoldAValueAndACheck(t *testing.T) {
	app := withPage(t)
	field := get[NodeID](t)(app.CreateElement("input"))
	must(t, app.SetAttr(field, "value", "eski"))
	long := strings.Repeat("değer ", 40)
	must(t, app.SetValue(field, long))
	if value := get[string](t)(app.Value(field)); value != long {
		t.Fatal(value)
	}
	if value := get[string](t)(app.Attr(field, "value")); value != "eski" {
		t.Fatal(value)
	}
	checkbox := get[NodeID](t)(app.CreateElement("input"))
	must(t, app.SetAttr(checkbox, "type", "checkbox"))
	if get[bool](t)(app.Checked(checkbox)) {
		t.Fatal("checked")
	}
	must(t, app.SetChecked(checkbox, true))
	if !get[bool](t)(app.Checked(checkbox)) {
		t.Fatal("not checked")
	}
	_, err := app.Checked(field)
	fails(t, err, ErrNotFound)
}

func TestABatchNamesWhatItCreatedAndSaysWhereItStopped(t *testing.T) {
	app := withPage(t)
	body := find(t, app, "body")
	batch := []Mutation{
		{Kind: MutationCreateElement, Value: "ul"},
		{Kind: MutationCreateElement, Value: "li"},
		{Kind: MutationSetText, Node: NewNode + 1, Value: "toplu"},
		{Kind: MutationAppend, Parent: NewNode + 0, Node: NewNode + 1},
		{Kind: MutationAppend, Parent: body, Node: NewNode + 0},
		{Kind: MutationSetAttr, Node: NewNode + 0, Name: "class", Value: "liste"},
	}
	var created []NodeID
	must(t, app.Transaction(func() (err error) {
		created, err = app.Apply(batch)
		return err
	}))
	fails(t, app.TransactionCommit(), ErrInvalidArgument)
	if len(created) != 6 || created[3] != NodeNone {
		t.Fatal(created)
	}
	items := get[[]NodeID](t)(app.QueryAll(NodeNone, "ul.liste > li"))
	if len(items) != 1 || items[0] != created[1] {
		t.Fatal(items)
	}

	// The third fails: the two before it stay applied, and it says where.
	stopped := []Mutation{
		{Kind: MutationAddClass, Node: created[0], Value: "bir"},
		{Kind: MutationAddClass, Node: created[0], Value: "iki"},
		{Kind: MutationAppend, Parent: created[0], Node: created[0]},
		{Kind: MutationAddClass, Node: created[0], Value: "üç"},
	}
	_, err := app.Apply(stopped)
	fails(t, err, ErrInvalidArgument)
	var stop *Error
	if !errors.As(err, &stop) || stop.FailedAt != 2 || stop.Function != "erk_apply" {
		t.Fatalf("%#v", err)
	}
	if !get[bool](t)(app.HasClass(created[0], "iki")) || get[bool](t)(app.HasClass(created[0], "üç")) {
		t.Fatal("the batch did not stop at its third")
	}
}

func TestATransactionEndsWhenItsFunctionFails(t *testing.T) {
	app := withPage(t)
	broken := errors.New("kırık")
	if err := app.Transaction(func() error { return broken }); err != broken {
		t.Fatal(err)
	}
	// Committed: there is none left to commit.
	fails(t, app.TransactionCommit(), ErrInvalidArgument)
}

func TestManyNodesComeBackFromQueryAll(t *testing.T) {
	app := withPage(t)
	body := find(t, app, "body")
	var made []NodeID
	for range 300 {
		item := get[NodeID](t)(app.CreateElement("i"))
		must(t, app.Append(body, item))
		made = append(made, item)
	}
	found := get[[]NodeID](t)(app.QueryAll(body, "i"))
	if len(found) != 300 || found[0] != made[0] || found[299] != made[299] {
		t.Fatal(len(found))
	}
	if none := get[[]NodeID](t)(app.QueryAll(body, "table")); len(none) != 0 {
		t.Fatal(none)
	}
}

func TestStringsCrossWholeAndAsUTF8(t *testing.T) {
	app := withPage(t)
	label := find(t, app, "#label")
	for _, text := range []string{"", "ğüşiöç ıİ — ∑ 🙂", strings.Repeat("uzun ", 5000)} {
		must(t, app.SetText(label, text))
		if got := get[string](t)(app.Text(label)); got != text {
			t.Fatalf("%d bytes back for %d", len(got), len(text))
		}
	}
	fails(t, app.SetText(label, "\xff\xfe"), ErrInvalidArgument)
}

func TestAClickReachesItsCallbackWithTheEvent(t *testing.T) {
	app := withPage(t)
	button, label := find(t, app, "#b"), find(t, app, "#label")
	var events []Event
	inside := false
	subscription := get[Subscription](t)(app.On(button, EventClick, func(event Event) {
		events = append(events, event)
		// Inside a callback the document may change; the loop may not run.
		must(t, app.SetText(label, "tıklandı"))
		fails(t, app.Tick(0), ErrReentrant)
		inside = true
	}))
	if subscription == 0 {
		t.Fatal("no subscription")
	}
	clickNode(t, app, button)
	if !inside || len(events) != 1 {
		t.Fatal(events)
	}
	event := events[0]
	if event.Kind != EventClick || event.Phase != PhaseTarget || event.Target != button ||
		event.CurrentTarget != button || event.X <= 0 || event.Y <= 0 {
		t.Fatalf("%+v", event)
	}
	if text := get[string](t)(app.Text(label)); text != "tıklandı" {
		t.Fatal(text)
	}

	// The press focused the button: Enter clicks it, unless a subscription
	// prevents what the key does by default.
	fails(t, app.PreventDefault(), ErrInvalidArgument)
	var keys []uint32
	keyed := get[Subscription](t)(app.On(button, EventKeyDown, func(event Event) {
		keys = append(keys, event.Key)
		must(t, app.PreventDefault())
	}))
	must(t, app.Press(KeyEnter, "", 0))
	if len(keys) != 1 || keys[0] != KeyEnter || len(events) != 1 {
		t.Fatal(keys, len(events))
	}
	must(t, app.Off(keyed))
	must(t, app.Press(KeyEnter, "", 0))
	if len(events) != 2 {
		t.Fatal(len(events))
	}
}

func TestCaptureRunsBeforeBubblingAndCanStopIt(t *testing.T) {
	app := withPage(t)
	body, button := find(t, app, "body"), find(t, app, "#b")
	type seen struct {
		how   string
		phase uint32
		node  NodeID
	}
	var order []seen
	bubble := func(event Event) {
		order = append(order, seen{"bubble", event.Phase, event.CurrentTarget})
		must(t, app.StopPropagation())
	}
	get[Subscription](t)(app.OnCapture(body, EventClick, func(event Event) {
		order = append(order, seen{"capture", event.Phase, event.CurrentTarget})
	}))
	get[Subscription](t)(app.On(button, EventClick, bubble))
	get[Subscription](t)(app.On(body, EventClick, bubble))
	clickNode(t, app, button)
	want := []seen{{"capture", PhaseCapture, body}, {"bubble", PhaseTarget, button}}
	if len(order) != 2 || order[0] != want[0] || order[1] != want[1] {
		t.Fatal(order)
	}
}

func TestEachDestroyRunsOnceAndTheHandlesGo(t *testing.T) {
	runtime.LockOSThread()
	app, err := NewApp(Config{Width: 320, Height: 200, Flags: AppHeadless | AppEmbeddedFonts})
	must(t, err)
	must(t, app.LoadHTML(page))
	start := CallbackCount()
	nothing := func(Event) {}
	expect := func(n int) {
		t.Helper()
		if CallbackCount() != start+n {
			t.Fatalf("%d callbacks, want %d", CallbackCount()-start, n)
		}
	}

	// Cancelled.
	subscription := get[Subscription](t)(app.OnClick("#b", nothing))
	expect(1)
	must(t, app.Off(subscription))
	expect(0)
	fails(t, app.Off(subscription), ErrNotFound)
	// Its node removed.
	get[Subscription](t)(app.OnClick("#b", nothing))
	must(t, app.Remove(find(t, app, "#b")))
	expect(0)
	// Its document replaced.
	must(t, app.LoadHTML(page))
	get[Subscription](t)(app.OnClick("#b", nothing))
	must(t, app.LoadHTML("<p>yeni</p>"))
	expect(0)
	// The app ended, with work posted and a clipboard set too.
	get[Subscription](t)(app.OnClick("p", nothing))
	must(t, app.Post(func() {}))
	must(t, app.SetClipboard(func() (string, bool) { return "", false }, func(string) {}))
	expect(3)
	must(t, app.Destroy())
	expect(0)
	// Ended: every call says so, and a second Destroy does nothing.
	if err := app.LoadHTML(page); err != ErrDestroyed {
		t.Fatal(err)
	}
	must(t, app.Destroy())
}

func TestTenThousandSubscriptionsLeaveNothingBehind(t *testing.T) {
	app := withPage(t)
	button := find(t, app, "#b")
	start := CallbackCount()
	for range 10_000 {
		must(t, app.Off(get[Subscription](t)(app.On(button, EventClick, func(Event) {}))))
	}
	if CallbackCount() != start {
		t.Fatal(CallbackCount() - start)
	}
}

func TestAFailedSubscriptionTakesNothing(t *testing.T) {
	app := withPage(t)
	start := CallbackCount()
	_, err := app.On(0xDEAD_0000_0001, EventClick, func(Event) {})
	fails(t, err, ErrStaleNode)
	if CallbackCount() != start {
		t.Fatal(CallbackCount() - start)
	}
}

// A callback's panic.

func TestACallbacksPanicComesOutOfTheCallThatRanIt(t *testing.T) {
	app := withPage(t)
	button := find(t, app, "#b")
	var reached []uint32
	get[Subscription](t)(app.On(button, EventClick, func(Event) { panic("geri atılmalı") }))
	get[Subscription](t)(app.On(button, EventClick, func(event Event) { reached = append(reached, event.Kind) }))
	box := get[Box](t)(app.Box(button))
	must(t, app.Input(Input{Kind: InputPointerDown, X: box.X + 5, Y: box.Y + 5, Button: ButtonPrimary}))
	raised := panics(t, func() {
		_ = app.Input(Input{Kind: InputPointerUp, X: box.X + 5, Y: box.Y + 5, Button: ButtonPrimary})
	})
	if raised != "geri atılmalı" {
		t.Fatal(raised)
	}
	// The event still reached the other subscription, and nothing is left
	// to raise from the next call.
	if len(reached) != 1 || reached[0] != EventClick {
		t.Fatal(reached)
	}
	must(t, app.Tick(2))
}

func TestAPostedFunctionsPanicComesOutOfTheTick(t *testing.T) {
	app := withPage(t)
	must(t, app.Post(func() { panic("tick") }))
	if raised := panics(t, func() { _ = app.Tick(2) }); raised != "tick" {
		t.Fatal(raised)
	}
	must(t, app.Tick(3))
}

func TestTheFirstOfSeveralPanicsIsRaised(t *testing.T) {
	app := withPage(t)
	button := find(t, app, "#b")
	get[Subscription](t)(app.On(button, EventClick, func(Event) { panic("birinci") }))
	get[Subscription](t)(app.On(button, EventClick, func(Event) { panic("ikinci") }))
	if raised := panics(t, func() { clickNode(t, app, button) }); raised != "birinci" {
		t.Fatal(raised)
	}
	must(t, app.Tick(2))
}

// Threads.

func TestWorkPostedFromAnotherGoroutineRunsOnTheUIThread(t *testing.T) {
	app := withPage(t)
	start := CallbackCount()
	ran := 0
	posted := make(chan error)
	go func() { posted <- app.Post(func() { ran++ }) }()
	must(t, <-posted)
	if ran != 0 {
		t.Fatal("ran before the tick")
	}
	must(t, app.Tick(2))
	if ran != 1 || CallbackCount() != start {
		t.Fatal(ran, CallbackCount()-start)
	}
}

func TestACallFromAnotherThreadIsRefused(t *testing.T) {
	app := withPage(t)
	done := make(chan error)
	go func() {
		// Locked to a thread of its own: the test's is locked to the test.
		runtime.LockOSThread()
		defer runtime.UnlockOSThread()
		done <- app.LoadHTML("<p>başka</p>")
	}()
	err := <-done
	fails(t, err, ErrWrongThread)
	var refused *Error
	if !errors.As(err, &refused) || refused.Function != "erk_load_html" {
		t.Fatalf("%#v", err)
	}
	find(t, app, "#b")
}

// Errors.

func TestARemovedNodeIsAnErrorNotACrash(t *testing.T) {
	app := withPage(t)
	label := find(t, app, "#label")
	must(t, app.LoadHTML("<p>yeni</p>"))
	_, err := app.Text(label)
	fails(t, err, ErrStaleNode)
	if err.Error() != "erk_node_text: stale node (2)" {
		t.Fatal(err)
	}
}

func TestEveryStatusMatchesItsError(t *testing.T) {
	statuses := []Status{ErrInvalidArgument, ErrStaleNode, ErrWrongThread, ErrBufferTooSmall,
		ErrNotFound, ErrReentrant, ErrPanic, ErrPoisoned, ErrPlatform}
	for i, status := range statuses {
		if int(status) != i+1 {
			t.Fatalf("%v is %d", status, int(status))
		}
		err := error(&Error{Status: status, Function: "erk_x"})
		for _, other := range statuses {
			if errors.Is(err, other) != (other == status) {
				t.Fatalf("%v matches %v", err, other)
			}
		}
		if strings.Contains(status.Error(), "unknown") {
			t.Fatal(status.Error())
		}
	}
	if unknown := (&Error{Status: 1000, Function: "erk_x"}); unknown.Error() != "erk_x: unknown status (1000)" {
		t.Fatal(unknown.Error())
	}
}

func TestAHeadlessAppHasNoWindowToPumpOrRun(t *testing.T) {
	app := withPage(t)
	_, err := app.Pump(10_000_000)
	fails(t, err, ErrPlatform)
	fails(t, app.Run(), ErrPlatform)
	must(t, app.Close())
}

// The rest of the ABI.

// A 1 x 1 opaque red PNG.
var red = []byte{
	0x89, 0x50, 0x4e, 0x47, 0x0d, 0x0a, 0x1a, 0x0a, 0x00, 0x00, 0x00, 0x0d, 0x49, 0x48, 0x44, 0x52,
	0x00, 0x00, 0x00, 0x01, 0x00, 0x00, 0x00, 0x01, 0x08, 0x02, 0x00, 0x00, 0x00, 0x90, 0x77, 0x53,
	0xde, 0x00, 0x00, 0x00, 0x0c, 0x49, 0x44, 0x41, 0x54, 0x08, 0xd7, 0x63, 0xf8, 0xcf, 0xc0, 0x00,
	0x00, 0x03, 0x01, 0x01, 0x00, 0x18, 0xdd, 0x8d, 0xb0, 0x00, 0x00, 0x00, 0x00, 0x49, 0x45, 0x4e,
	0x44, 0xae, 0x42, 0x60, 0x82,
}

func TestResourcesAreAskedOfTheHostAndAnsweredFromAnyGoroutine(t *testing.T) {
	type ask struct {
		request uint64
		kind    uint32
		url     string
	}
	var asked []ask
	var logs []string
	start := CallbackCount()
	func() {
		app := headless(t, Config{
			Resource: func(request uint64, kind uint32, url string) { asked = append(asked, ask{request, kind, url}) },
			Log: func(level uint32, message string) {
				if level <= LogWarning {
					logs = append(logs, message)
				}
			},
			LogLevel: LogDebug,
		})
		must(t, app.LoadHTML(`<body style="margin: 0"><img src="kırmızı.png" style="display: block; `+
			`width: 20px; height: 20px"><img src="bozuk.png">`))
		must(t, app.Tick(0))
		if len(asked) != 2 || asked[0].url != "kırmızı.png" || asked[1].url != "bozuk.png" ||
			asked[0].kind != ResourceImage || asked[1].kind != ResourceImage {
			t.Fatal(asked)
		}
		answered := make(chan error, 2)
		go func() {
			answered <- app.ResourceComplete(asked[0].request, "image/png", red)
			answered <- app.ResourceComplete(asked[1].request, "", []byte("png değil"))
		}()
		must(t, <-answered)
		must(t, <-answered)
		// Answered once: a second answer finds no request.
		fails(t, app.ResourceComplete(asked[0].request, "", red), ErrNotFound)
		must(t, app.Tick(1))
		frame := get[Frame](t)(app.Frame())
		at := (10*frame.Width + 10) * 4
		if !bytes.Equal(frame.RGBA[at:at+3], []byte{255, 0, 0}) {
			t.Fatal(frame.RGBA[at : at+4])
		}
		// The bytes that are no image are told to the log.
		if !strings.Contains(strings.Join(logs, "\n"), "bozuk.png") {
			t.Fatal(logs)
		}
		must(t, app.Destroy())
	}()
	// The configuration's callbacks went with the app.
	if CallbackCount() != start {
		t.Fatal(CallbackCount() - start)
	}
}

func TestAResourceCanFail(t *testing.T) {
	var requests []uint64
	app := headless(t, Config{Resource: func(request uint64, kind uint32, url string) {
		requests = append(requests, request)
	}})
	must(t, app.LoadHTML(`<img src="yok.png">`))
	must(t, app.Tick(0))
	if len(requests) != 1 {
		t.Fatal(requests)
	}
	must(t, app.ResourceFail(requests[0], ErrNotFound))
	fails(t, app.ResourceFail(requests[0], ErrNotFound), ErrNotFound)
}

func TestTheClipboardIsTheHosts(t *testing.T) {
	app := withPage(t)
	var written []string
	must(t, app.SetClipboard(func() (string, bool) { return "yapıştırılan", true },
		func(text string) { written = append(written, text) }))
	field := get[NodeID](t)(app.CreateElement("input"))
	must(t, app.Append(find(t, app, "body"), field))
	must(t, app.SetValue(field, "kopya"))
	must(t, app.Tick(2))
	must(t, app.Focus(field))
	must(t, app.Press(KeyCharacter, "a", ModControl))
	must(t, app.Press(KeyCharacter, "c", ModControl))
	if len(written) != 1 || written[0] != "kopya" {
		t.Fatal(written)
	}
	must(t, app.Press(KeyCharacter, "v", ModControl))
	if value := get[string](t)(app.Value(field)); value != "yapıştırılan" {
		t.Fatal(value)
	}
	must(t, app.Tick(3))
	if caret := get[Rect](t)(app.CaretRect()); caret.Height <= 0 {
		t.Fatal(caret)
	}
	if next := get[uint64](t)(app.NextTick()); next <= 3 {
		t.Fatal(next)
	}
}

func TestTheDocumentCanBeWalkedAndInspected(t *testing.T) {
	app := withPage(t)
	node := get[NodeID](t)
	root := node(app.DocumentRoot())
	if get[uint32](t)(app.Kind(root)) != NodeDocument {
		t.Fatal("not the document")
	}
	button := find(t, app, "#b")
	body := node(app.Parent(button))
	if tag := get[string](t)(app.Tag(body)); tag != "body" {
		t.Fatal(tag)
	}
	if get[int](t)(app.ChildCount(body)) != 2 || node(app.ChildAt(body, 0)) != button ||
		node(app.ChildAt(body, 2)) != NodeNone {
		t.Fatal("children")
	}
	if get[uint32](t)(app.Kind(node(app.ChildAt(button, 0)))) != NodeText {
		t.Fatal("not text")
	}
	if get[int](t)(app.AttributeCount(button)) != 2 {
		t.Fatal("attributes")
	}
	name, value, err := app.AttributeAt(button, 0)
	if err != nil || name != "id" || value != "b" {
		t.Fatal(name, value, err)
	}
	_, _, err = app.AttributeAt(button, 2)
	fails(t, err, ErrNotFound)
	must(t, app.RemoveAttr(button, "id"))
	_, err = app.Attr(button, "id")
	fails(t, err, ErrNotFound)

	box := get[Box](t)(app.Box(button))
	if box.Width != 100 || box.Height != 40 {
		t.Fatal(box)
	}
	if at := node(app.InspectAt(50, 20)); at != button && at != node(app.ChildAt(button, 0)) {
		t.Fatal(at)
	}
	if node(app.InspectAt(310, 190)) == button {
		t.Fatal("the button is everywhere")
	}
	must(t, app.Highlight(button))
	must(t, app.Highlight(NodeNone))
	must(t, app.Tick(2))
	if timings := get[FrameTimings](t)(app.LastFrameTimings()); timings.Frame < 1 {
		t.Fatal(timings)
	}
	if style := get[string](t)(app.ComputedStyle(button)); !strings.Contains(style, "display: block;") {
		t.Fatal(style)
	}
	_, err = app.ComputedStyle(root)
	fails(t, err, ErrNotFound)
}

func TestAScreenReaderFindsTheButtonByItsName(t *testing.T) {
	app := withPage(t)
	button := find(t, app, "#b")
	count := get[int](t)(app.AccessTree())
	if count <= 1 {
		t.Fatal(count)
	}
	var found []AccessNode
	todo := []int{0}
	for len(todo) > 0 {
		index := todo[len(todo)-1]
		todo = todo[:len(todo)-1]
		node := get[AccessNode](t)(app.AccessNode(index))
		if node.Node == button {
			found = append(found, node)
		}
		for at := range node.ChildCount {
			todo = append(todo, get[int](t)(app.AccessChild(index, at)))
		}
	}
	if len(found) != 1 || found[0].Role != RoleButton || found[0].Flags&AccessHasName == 0 ||
		found[0].Name != "Tıkla" {
		t.Fatal(found)
	}
	_, err := app.AccessNode(count)
	fails(t, err, ErrNotFound)
}

func TestDialogsAndPopoversOpenAndClose(t *testing.T) {
	app := withPage(t)
	must(t, app.LoadHTML(`<dialog id="d">diyalog</dialog><div id="p" popover>açılır</div>`))
	dialog, popover := find(t, app, "#d"), find(t, app, "#p")
	must(t, app.DialogShow(dialog))
	if open := get[string](t)(app.Attr(dialog, "open")); open != "" {
		t.Fatal(open)
	}
	must(t, app.DialogClose(dialog, "tamam"))
	if value := get[string](t)(app.DialogReturnValue(dialog)); value != "tamam" {
		t.Fatal(value)
	}
	must(t, app.DialogShowModal(dialog))
	must(t, app.DialogClose(dialog, ""))
	_, err := app.Attr(dialog, "open")
	fails(t, err, ErrNotFound)
	must(t, app.PopoverShow(popover))
	must(t, app.PopoverHide(popover))
	must(t, app.AddClass(popover, "a"))
	if !get[bool](t)(app.HasClass(popover, "a")) {
		t.Fatal("no class")
	}
	must(t, app.RemoveClass(popover, "a"))
	if get[bool](t)(app.HasClass(popover, "a")) {
		t.Fatal("class")
	}
}

// The conveniences.

func TestFindSaysWhatItDidNotFind(t *testing.T) {
	app := withPage(t)
	_, err := app.Find("#yok")
	fails(t, err, ErrNotFound)
	if !strings.Contains(err.Error(), `"#yok"`) {
		t.Fatal(err)
	}
	_, err = app.OnClick("#yok", func(Event) {})
	fails(t, err, ErrNotFound)
}

func TestTypeSendsASpaceAsTheSpaceKey(t *testing.T) {
	app := withPage(t)
	// A focused checkbox toggles on Space, as a keyboard sends it: a named
	// key, not the character " ".
	must(t, app.LoadHTML(`<input type="checkbox" id="c">`))
	must(t, app.Tick(1))
	box := find(t, app, "#c")
	must(t, app.Focus(box))
	must(t, app.Type(" "))
	must(t, app.Tick(2))
	if !get[bool](t)(app.Checked(box)) {
		t.Fatal("not checked")
	}
}

// DevTools and hot reload.

func TestDevToolsTakesItsKeyFromThePage(t *testing.T) {
	app := withPage(t)
	var keys []uint32
	get[Subscription](t)(app.On(find(t, app, "body"), EventKeyDown, func(event Event) {
		keys = append(keys, event.Key)
	}))
	fails(t, app.DevToolsToggle(), ErrNotFound)
	must(t, app.Press(KeyF12, "", 0))
	fails(t, app.DevToolsEnable(KeyCharacter), ErrInvalidArgument)
	must(t, app.EnableDevTools())
	fails(t, app.EnableDevTools(), ErrInvalidArgument)
	must(t, app.Press(KeyF12, "", 0))
	must(t, app.Press(KeyF11, "", 0))
	if len(keys) != 2 || keys[0] != KeyF12 || keys[1] != KeyF11 {
		t.Fatal(keys)
	}
	must(t, app.DevToolsToggle())
	must(t, app.DevToolsToggle())
}

func TestAHostsButtonTogglesDevToolsFromItsCallback(t *testing.T) {
	app := withPage(t)
	must(t, app.DevToolsEnable(KeyOther))
	var toggled []error
	get[Subscription](t)(app.On(find(t, app, "#b"), EventClick, func(Event) {
		toggled = append(toggled, app.DevToolsToggle())
	}))
	clickNode(t, app, find(t, app, "#b"))
	must(t, app.Tick(2))
	if len(toggled) != 1 || toggled[0] != nil {
		t.Fatal(toggled)
	}
}

func TestAChangedStyleSheetIsAskedForAgainAndApplied(t *testing.T) {
	var requests []uint64
	app := headless(t, Config{Resource: func(request uint64, kind uint32, url string) {
		if kind != ResourceStylesheet || url != "sayfa.css" {
			t.Errorf("%d %q", kind, url)
		}
		requests = append(requests, request)
	}})
	must(t, app.LoadHTML(`<link rel="stylesheet" href="sayfa.css"><input id="f">`))
	must(t, app.Tick(0))
	must(t, app.ResourceComplete(requests[0], "text/css", []byte("input { color: rgb(255, 0, 0) }")))
	must(t, app.Tick(1))
	field := find(t, app, "#f")
	must(t, app.Focus(field))
	must(t, app.Type("abc"))
	if !get[bool](t)(app.ResourceChanged("sayfa.css")) {
		t.Fatal("sayfa.css not asked for")
	}
	if get[bool](t)(app.ResourceChanged("başka.css")) {
		t.Fatal("başka.css asked for")
	}
	must(t, app.Tick(2))
	if len(requests) != 2 {
		t.Fatal(requests)
	}
	must(t, app.ResourceComplete(requests[1], "text/css", []byte("input { color: rgb(0, 0, 255) }")))
	must(t, app.Tick(3))
	if value := get[string](t)(app.Value(field)); value != "abc" {
		t.Fatal(value)
	}
	style := get[string](t)(app.ComputedStyle(field))
	if !slices.Contains(strings.Split(style, "\n"), "color: rgb(0, 0, 255);") {
		t.Fatal(style)
	}
}
