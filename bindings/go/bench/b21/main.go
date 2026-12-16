// B21 from Go (M6 plan, "Ölçüm: B21"): B1's page built by the host, as
// examples/c/b21.c builds it, with the same 32 000 changes: by single
// calls of App's methods, and by one Apply of the batch, made inside the
// time. Each way runs 3 times to warm up, then runs times (20 by default),
// and prints the median and the 95th percentile; the page is checked after
// every run.
//
//	go run ./bench/b21 [runs]
package main

import (
	"fmt"
	"os"
	"slices"
	"strconv"
	"time"

	erk "github.com/eywatronics/erk-engine/bindings/go"
)

const (
	rows    = 2000
	changes = rows * 16
	warmUp  = 3
	// The last row's first text, written out: not made by text, which a
	// mistake there would change too.
	lastText = "satır 1999"
	page     = "<style>body { margin: 0; font-family: 'Noto Sans'; font-size: 12px } " +
		".row { display: flex; gap: 4px } .on { color: #dc2626 }</style><body>"
)

var words = [3]string{"bir", "iki", "üç"}

func text(i, j int) string {
	if j == 0 {
		return "satır " + strconv.Itoa(i)
	}
	return words[j-1]
}

func byCalls(app *erk.App) error {
	body, err := app.Find("body")
	if err != nil {
		return err
	}
	for i := range rows {
		row, err := app.CreateElement("div")
		if err == nil {
			err = app.SetAttr(row, "class", "row")
		}
		if err == nil {
			err = app.Append(body, row)
		}
		for j := 0; j < 4 && err == nil; j++ {
			var span erk.NodeID
			span, err = app.CreateElement("span")
			if err == nil {
				err = app.SetText(span, text(i, j))
			}
			if err == nil {
				err = app.Append(row, span)
			}
			if err == nil && j == 0 {
				err = app.SetAttr(span, "id", "s"+strconv.Itoa(i))
			}
		}
		if err != nil {
			return err
		}
	}
	return nil
}

func byApply(app *erk.App) error {
	body, err := app.Find("body")
	if err != nil {
		return err
	}
	batch := make([]erk.Mutation, 0, changes)
	for i := range rows {
		row := erk.NewNode + erk.NodeID(len(batch))
		batch = append(batch,
			erk.Mutation{Kind: erk.MutationCreateElement, Value: "div"},
			erk.Mutation{Kind: erk.MutationSetAttr, Node: row, Name: "class", Value: "row"},
			erk.Mutation{Kind: erk.MutationAppend, Node: row, Parent: body})
		for j := range 4 {
			span := erk.NewNode + erk.NodeID(len(batch))
			batch = append(batch,
				erk.Mutation{Kind: erk.MutationCreateElement, Value: "span"},
				erk.Mutation{Kind: erk.MutationSetText, Node: span, Value: text(i, j)},
				erk.Mutation{Kind: erk.MutationAppend, Node: span, Parent: row})
			if j == 0 {
				batch = append(batch, erk.Mutation{Kind: erk.MutationSetAttr, Node: span, Name: "id", Value: "s" + strconv.Itoa(i)})
			}
		}
	}
	_, err = app.Apply(batch)
	return err
}

// check is that the page is B1's.
func check(app *erk.App) error {
	all, err := app.QueryAll(erk.NodeNone, ".row")
	if err != nil {
		return err
	}
	spans, err := app.QueryAll(erk.NodeNone, ".row > span")
	if err != nil {
		return err
	}
	last, err := app.Find("#s1999")
	if err != nil {
		return err
	}
	got, err := app.Text(last)
	if err != nil {
		return err
	}
	if len(all) != rows || len(spans) != 4*rows || got != lastText {
		return fmt.Errorf("not B1's page: %d rows, %d spans, last text %q", len(all), len(spans), got)
	}
	return nil
}

func measure(app *erk.App, name string, build func(*erk.App) error, runs int) error {
	times := make([]float64, 0, runs)
	for run := range warmUp + runs {
		if err := app.LoadHTML(page); err != nil {
			return err
		}
		start := time.Now()
		err := build(app)
		took := float64(time.Since(start).Nanoseconds()) / 1e6
		if err != nil {
			return err
		}
		if err := check(app); err != nil {
			return err
		}
		if run >= warmUp {
			times = append(times, took)
		}
	}
	slices.Sort(times)
	median := times[runs/2]
	p95 := times[(runs*95+99)/100-1]
	fmt.Printf("B21 Go %-6s median %8.2f ms  p95 %8.2f ms  %6.0f ns a change  (%d runs)\n",
		name, median, p95, median*1e6/changes, runs)
	return nil
}

func main() {
	runs := 20
	if len(os.Args) > 1 {
		n, err := strconv.Atoi(os.Args[1])
		if err != nil || n < 1 {
			fmt.Fprintln(os.Stderr, "usage: b21 [runs]")
			os.Exit(2)
		}
		runs = n
	}
	app, err := erk.NewApp(erk.Config{Width: 800, Height: 600, Flags: erk.AppHeadless | erk.AppEmbeddedFonts})
	if err != nil {
		fmt.Fprintln(os.Stderr, err)
		os.Exit(1)
	}
	defer app.Destroy()
	for _, way := range []struct {
		name  string
		build func(*erk.App) error
	}{{"calls", byCalls}, {"apply", byApply}} {
		if err := measure(app, way.name, way.build, runs); err != nil {
			fmt.Fprintln(os.Stderr, way.name+":", err)
			os.Exit(1)
		}
	}
}
