// The README example's window (examples/hello), for the host languages'
// memory measurement (M6.6, tests/hosts/memory.ps1): the same page, the
// same mount, the same 360 x 160 window, drawn as asked. The example is a
// main package and cannot be imported: its page and mount are copied here,
// and main_test.go checks the page is still the example's.
//
//	go run ./bench/window          # on the GPU where there is one
//	go run ./bench/window -cpu     # on the CPU
//	go run ./bench/window -gl      # through OpenGL
//
// Go alone, with cgo and without Erk, is ./bench/bare.
package main

import (
	"flag"
	"fmt"
	"log"

	erk "github.com/eywatronics/erk-engine/bindings/go"
)

const page = `
<body style="font-family: sans-serif; margin: 24px">
  <button id="send">Gönder</button>
  <p id="out">Henüz gönderilmedi.</p>
</body>
`

func mount(app *erk.App) error {
	if err := app.LoadHTML(page); err != nil {
		return err
	}
	out, err := app.Find("#out")
	if err != nil {
		return err
	}
	clicks := 0
	_, err = app.OnClick("#send", func(erk.Event) {
		clicks++
		app.SetText(out, fmt.Sprintf("%d kez gönderildi.", clicks))
	})
	return err
}

func main() {
	cpu := flag.Bool("cpu", false, "draw on the CPU")
	gl := flag.Bool("gl", false, "draw through OpenGL")
	flag.Parse()
	var flags uint32
	if *cpu {
		flags |= erk.AppCPU
	}
	if *gl {
		flags |= erk.AppGL
	}
	app, err := erk.NewApp(erk.Config{Width: 360, Height: 160, Title: "Merhaba Erk", Flags: flags})
	if err != nil {
		log.Fatal(err)
	}
	defer app.Destroy()
	if err := mount(app); err != nil {
		log.Fatal(err)
	}
	if err := app.EnableDevTools(); err != nil { // F12, as the example
		log.Fatal(err)
	}
	if err := app.Run(); err != nil {
		log.Fatal(err)
	}
}
