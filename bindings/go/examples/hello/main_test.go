package main

import (
	"os"
	"regexp"
	"runtime"
	"testing"

	erk "github.com/eywatronics/erk-engine/bindings/go"
)

// README's example is this one, as it is.
func TestTheReadmeShowsHelloAsItIs(t *testing.T) {
	readme, err := os.ReadFile("../../README.md")
	if err != nil {
		t.Fatal(err)
	}
	blocks := regexp.MustCompile("(?s)```go\n(.*?)```").FindSubmatch(readme)
	if blocks == nil {
		t.Fatal("README.md has no go block")
	}
	source, err := os.ReadFile("main.go")
	if err != nil {
		t.Fatal(err)
	}
	if string(blocks[1]) != string(source) {
		t.Fatal("README.md's go block is not examples/hello/main.go")
	}
}

func TestHelloAnswersEachClick(t *testing.T) {
	runtime.LockOSThread()
	app, err := erk.NewApp(erk.Config{Width: 360, Height: 160, Flags: erk.AppHeadless | erk.AppEmbeddedFonts})
	if err != nil {
		t.Fatal(err)
	}
	defer app.Destroy()
	if err := mount(app); err != nil {
		t.Fatal(err)
	}
	if err := app.Tick(0); err != nil {
		t.Fatal(err)
	}
	text := func() string {
		out, _ := app.Find("#out")
		text, err := app.Text(out)
		if err != nil {
			t.Fatal(err)
		}
		return text
	}
	if got := text(); got != "Henüz gönderilmedi." {
		t.Fatal(got)
	}
	send, _ := app.Find("#send")
	box, err := app.Box(send)
	if err != nil {
		t.Fatal(err)
	}
	for _, want := range []string{"1 kez gönderildi.", "2 kez gönderildi."} {
		if err := app.Click(box.X+box.Width/2, box.Y+box.Height/2); err != nil {
			t.Fatal(err)
		}
		if err := app.Tick(0); err != nil {
			t.Fatal(err)
		}
		if got := text(); got != want {
			t.Fatal(got)
		}
	}
}
