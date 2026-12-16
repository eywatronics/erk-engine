package main

// TodoMVC driven as the Rust example's test drives it
// (crates/erk/tests/todomvc.rs). The frame halfway through is that test's
// golden image, pixel for pixel (M6 plan, decision 11): a binding that
// behaved differently would show here. The golden image is the Rust one,
// copied into testdata/ by .github/scripts/stage-go-binding.sh.

import (
	"errors"
	"image"
	"image/png"
	"os"
	"runtime"
	"slices"
	"testing"

	erk "github.com/eywatronics/erk-engine/bindings/go"
)

type driver struct {
	t   *testing.T
	app *erk.App
}

func (d driver) must(err error) {
	d.t.Helper()
	if err != nil {
		d.t.Fatal(err)
	}
}

func (d driver) find(scope erk.NodeID, selector string) erk.NodeID {
	d.t.Helper()
	node, err := d.app.Query(scope, selector)
	d.must(err)
	if node == erk.NodeNone {
		d.t.Fatalf("no %s", selector)
	}
	return node
}

func (d driver) text(node erk.NodeID) string {
	d.t.Helper()
	text, err := d.app.Text(node)
	d.must(err)
	return text
}

// isShown is whether node has a box: a hidden one has none.
func (d driver) isShown(node erk.NodeID) bool {
	d.t.Helper()
	_, err := d.app.Box(node)
	if errors.Is(err, erk.ErrNotFound) {
		return false
	}
	d.must(err)
	return true
}

// click clicks the middle of node's box, and paints the change.
func (d driver) click(node erk.NodeID) {
	d.t.Helper()
	box, err := d.app.Box(node)
	d.must(err)
	d.must(d.app.Click(box.X+box.Width/2, box.Y+box.Height/2))
	d.must(d.app.Tick(0))
}

func (d driver) typeText(text string) {
	d.t.Helper()
	d.must(d.app.Type(text))
	d.must(d.app.Tick(0))
}

func (d driver) press(key uint32) {
	d.t.Helper()
	d.must(d.app.Press(key, "", 0))
	d.must(d.app.Tick(0))
}

func (d driver) add(title string) {
	d.t.Helper()
	d.typeText(title)
	d.press(erk.KeyEnter)
}

// shown is the titles of the rows shown.
func (d driver) shown() []string {
	d.t.Helper()
	rows, err := d.app.QueryAll(erk.NodeNone, ".todo")
	d.must(err)
	var titles []string
	for _, row := range rows {
		if d.isShown(row) {
			titles = append(titles, d.text(d.find(row, ".label")))
		}
	}
	return titles
}

func (d driver) row(title string) erk.NodeID {
	d.t.Helper()
	rows, err := d.app.QueryAll(erk.NodeNone, ".todo")
	d.must(err)
	for _, row := range rows {
		if d.text(d.find(row, ".label")) == title {
			return row
		}
	}
	d.t.Fatalf("no row %q", title)
	return erk.NodeNone
}

func (d driver) has(node erk.NodeID, class string) bool {
	d.t.Helper()
	has, err := d.app.HasClass(node, class)
	d.must(err)
	return has
}

func (d driver) expect(got, want []string) {
	d.t.Helper()
	if !slices.Equal(got, want) {
		d.t.Fatalf("got %q, want %q", got, want)
	}
}

func (d driver) expectText(node erk.NodeID, want string) {
	d.t.Helper()
	if got := d.text(node); got != want {
		d.t.Fatalf("got %q, want %q", got, want)
	}
}

func TestTodoMVCIsTheRustOnePixelForPixel(t *testing.T) {
	runtime.LockOSThread()
	before := erk.CallbackCount()
	app, err := erk.NewApp(erk.Config{Width: 520, Height: 560, Flags: erk.AppHeadless | erk.AppEmbeddedFonts})
	if err != nil {
		t.Fatal(err)
	}
	d := driver{t, app}
	list, err := mount(app)
	d.must(err)
	d.must(app.Tick(0))
	field := d.find(erk.NodeNone, ".new-todo")
	counter := d.find(erk.NodeNone, ".todo-count")
	// Nothing yet: no footer.
	if d.isShown(d.find(erk.NodeNone, ".footer")) {
		t.Fatal("a footer for no tasks")
	}

	// Typing goes to the field once it has the focus.
	d.click(field)
	d.add("Süt al")
	d.add("Ekmek")
	// White space alone is no task.
	d.typeText("   ")
	d.press(erk.KeyEnter)
	// Backspace takes back what was typed.
	d.typeText("Kitap okx")
	d.press(erk.KeyBackspace)
	d.add("u")
	var titles []string
	for _, item := range list.todos {
		titles = append(titles, item.title)
	}
	d.expect(titles, []string{"Süt al", "Ekmek", "Kitap oku"})
	d.expect(d.shown(), []string{"Süt al", "Ekmek", "Kitap oku"})
	d.expectText(counter, "3 görev kaldı")
	d.expectText(field, "Ne yapılacak?")

	// Tick one off; the clear button appears.
	ekmek := d.row("Ekmek")
	d.click(d.find(ekmek, ".toggle"))
	if !d.has(ekmek, "completed") {
		t.Fatal("not completed")
	}
	d.expectText(counter, "2 görev kaldı")
	if !d.isShown(d.find(erk.NodeNone, ".clear-completed")) {
		t.Fatal("no clear button")
	}

	// The click took the focus from the field: typing goes nowhere until
	// the field has it again.
	d.typeText("kayıp")
	d.expectText(field, "Ne yapılacak?")
	d.click(field)
	// A task half typed, one ticked off: the golden image.
	d.typeText("Yeni gö")
	d.expectText(field, "Yeni gö")
	goldenFrame(t, app)
	d.press(erk.KeyEscape)
	d.expectText(field, "Ne yapılacak?")

	// The filters.
	d.click(d.find(erk.NodeNone, "#active"))
	if list.filter != "active" {
		t.Fatal(list.filter)
	}
	d.expect(d.shown(), []string{"Süt al", "Kitap oku"})
	d.click(d.find(erk.NodeNone, "#completed"))
	d.expect(d.shown(), []string{"Ekmek"})
	if !d.has(d.find(erk.NodeNone, "#completed"), "selected") || d.has(d.find(erk.NodeNone, "#all"), "selected") {
		t.Fatal("the wrong filter is selected")
	}
	d.click(d.find(erk.NodeNone, "#all"))
	d.expect(d.shown(), []string{"Süt al", "Ekmek", "Kitap oku"})

	// Remove one, then clear the completed one.
	d.click(d.find(d.row("Süt al"), ".destroy"))
	d.expect(d.shown(), []string{"Ekmek", "Kitap oku"})
	d.click(d.find(erk.NodeNone, ".clear-completed"))
	if len(list.todos) != 1 || list.todos[0].title != "Kitap oku" {
		t.Fatal(list.todos)
	}
	d.expect(d.shown(), []string{"Kitap oku"})
	d.expectText(counter, "1 görev kaldı")
	if d.isShown(d.find(erk.NodeNone, ".clear-completed")) {
		t.Fatal("a clear button for none completed")
	}

	// The last one, and the footer goes with it.
	d.click(d.find(d.row("Kitap oku"), ".destroy"))
	if len(list.todos) != 0 || d.isShown(d.find(erk.NodeNone, ".footer")) {
		t.Fatal("left over")
	}
	d.must(list.err)
	// The rows' subscriptions went with them: only the page's own are left
	// (the field's, the clear button's and three filters').
	if got := erk.CallbackCount(); got != before+5 {
		t.Fatalf("%d callbacks, want 5", got-before)
	}
	d.must(app.Destroy())
	if got := erk.CallbackCount(); got != before {
		t.Fatalf("%d callbacks after Destroy", got-before)
	}
}

// unpremultiply is premultiplied RGBA8 as Erk's PNGs store it straight:
// vello_common's Pixmap::take_unpremultiplied, whose arithmetic is
// float32's. Each step converts to float32 explicitly, which Go's spec says
// rounds and keeps the compiler from fusing a multiply and an add.
func unpremultiply(rgba []byte) []byte {
	out := slices.Clone(rgba)
	for at := 3; at < len(out); at += 4 {
		alpha := out[at]
		if alpha == 0 || alpha == 255 {
			continue
		}
		scale := float32(255.0) / float32(alpha)
		for channel := at - 3; channel < at; channel++ {
			out[channel] = uint8(float32(float32(float32(out[channel])*scale) + 0.5))
		}
	}
	return out
}

func goldenFrame(t *testing.T, app *erk.App) {
	t.Helper()
	file, err := os.Open("testdata/todomvc.png")
	if err != nil {
		t.Fatalf("no golden image: stage the binding (%v)", err)
	}
	defer file.Close()
	decoded, err := png.Decode(file)
	if err != nil {
		t.Fatal(err)
	}
	// An 8-bit RGBA PNG decodes straight, as it is stored.
	golden, ok := decoded.(*image.NRGBA)
	if !ok {
		t.Fatalf("the golden image decodes as %T", decoded)
	}
	frame, err := app.Frame()
	if err != nil {
		t.Fatal(err)
	}
	bounds := golden.Bounds()
	if frame.Width != bounds.Dx() || frame.Height != bounds.Dy() {
		t.Fatalf("%d x %d, golden %d x %d", frame.Width, frame.Height, bounds.Dx(), bounds.Dy())
	}
	actual := unpremultiply(frame.RGBA)
	differ := 0
	for y := range frame.Height {
		row := golden.Pix[y*golden.Stride : y*golden.Stride+frame.Width*4]
		for x := 0; x < frame.Width*4; x += 4 {
			at := y*frame.Width*4 + x
			if !slices.Equal(actual[at:at+4], row[x:x+4]) {
				differ++
			}
		}
	}
	if differ > 0 {
		t.Fatalf("the frame differs from Rust's golden image in %d pixels", differ)
	}
}
