package main

import (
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
	app, err := erk.NewApp(erk.Config{Width: 360, Height: 160, Title: "Merhaba Erk"})
	if err != nil {
		log.Fatal(err)
	}
	defer app.Destroy()
	if err := mount(app); err != nil {
		log.Fatal(err)
	}
	if err := app.EnableDevTools(); err != nil { // F12
		log.Fatal(err)
	}
	if err := app.Run(); err != nil {
		log.Fatal(err)
	}
}
