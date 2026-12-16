// TodoMVC with a Go host (M6.3): the Rust example's page
// (crates/erk/examples/todomvc/todos.rs), and its logic in Go. Go keeps
// the list and changes the document to match it; the new task's text is
// built from key events, as the Rust one does. Its headless frame is pixel
// for pixel the Rust example's golden image (main_test.go).
//
//	go run ./examples/todomvc
package main

import (
	"errors"
	"fmt"
	"log"
	"slices"
	"strings"

	erk "github.com/eywatronics/erk-engine/bindings/go"
)

const page = `<!DOCTYPE html>
<html lang="tr">
<head>
<style>
  body { margin: 0; background: #f5f5f5; color: #111827; font-family: "Noto Sans", sans-serif; font-size: 16px; }
  .todoapp { width: 460px; margin: 24px auto; }
  h1 { margin: 0 0 12px; text-align: center; font-size: 40px; font-weight: 300; color: #b83f45; }
  .panel { background: #ffffff; border: 1px solid #e5e7eb; border-radius: 6px; box-shadow: 0 2px 6px rgba(0, 0, 0, 0.12); }
  .new-todo { padding: 14px 16px; border-bottom: 1px solid #e5e7eb; min-height: 22px; }
  .new-todo:focus { outline: none; background: #fffbeb; }
  .new-todo.placeholder { color: #9ca3af; font-style: italic; }
  .todo-list { margin: 0; padding: 0; list-style: none; }
  .todo { display: flex; align-items: center; gap: 12px; padding: 10px 16px; border-bottom: 1px solid #f3f4f6; }
  .toggle { width: 22px; height: 22px; border: 2px solid #d1d5db; border-radius: 50%; cursor: pointer; }
  .completed .toggle { border-color: #10b981; background: #10b981; }
  .label { flex: 1; }
  .completed .label { color: #9ca3af; }
  .destroy { border: 0; background: transparent; color: #cc9a9a; font-size: 20px; cursor: pointer; padding: 0 4px; }
  .filter-active .completed, .filter-completed .todo:not(.completed) { display: none; }
  .footer { display: flex; align-items: center; justify-content: space-between; gap: 8px; padding: 10px 16px; color: #6b7280; font-size: 14px; }
  .todo-count, .clear-completed { white-space: nowrap; }
  .filters { display: flex; gap: 4px; margin: 0; padding: 0; list-style: none; }
  .filters a { display: inline-block; padding: 2px 8px; border: 1px solid transparent; border-radius: 4px; color: inherit; text-decoration: none; cursor: pointer; }
  .filters a.selected { border-color: #e8bdbd; }
  .clear-completed { border: 0; background: transparent; color: inherit; font-size: 14px; cursor: pointer; }
  [hidden] { display: none; }
</style>
</head>
<body>
  <section class="todoapp">
    <h1>görevler</h1>
    <div class="panel">
      <div class="new-todo placeholder" tabindex="0">Ne yapılacak?</div>
      <ul class="todo-list"></ul>
      <footer class="footer" hidden>
        <span class="todo-count"></span>
        <ul class="filters">
          <li><a class="selected" id="all">Tümü</a></li>
          <li><a id="active">Yapılacak</a></li>
          <li><a id="completed">Tamamlanan</a></li>
        </ul>
        <button class="clear-completed" hidden>Temizle</button>
      </footer>
    </div>
  </section>
</body>
</html>`

// What the new-task field shows while nothing is typed.
const placeholder = "Ne yapılacak?"

type todo struct {
	title string
	done  bool
	row   erk.NodeID
}

// todos is the list, and the page that shows it.
type todos struct {
	app     *erk.App
	todos   []*todo
	draft   string
	filter  string
	field   erk.NodeID
	list    erk.NodeID
	count   erk.NodeID
	footer  erk.NodeID
	clear   erk.NodeID
	filters map[string]erk.NodeID
	// The first error a callback met, for the host to see after the call.
	err error
}

var filterNames = []string{"all", "active", "completed"}

func mount(app *erk.App) (*todos, error) {
	if err := app.LoadHTML(page); err != nil {
		return nil, err
	}
	t := &todos{app: app, filter: "all", filters: map[string]erk.NodeID{}}
	for _, found := range []struct {
		node     *erk.NodeID
		selector string
	}{
		{&t.field, ".new-todo"}, {&t.list, ".todo-list"}, {&t.count, ".todo-count"},
		{&t.footer, ".footer"}, {&t.clear, ".clear-completed"},
	} {
		node, err := app.Find(found.selector)
		if err != nil {
			return nil, err
		}
		*found.node = node
	}
	if _, err := app.On(t.field, erk.EventKeyDown, t.key); err != nil {
		return nil, err
	}
	if _, err := app.On(t.clear, erk.EventClick, func(erk.Event) { t.do(t.clearCompleted()) }); err != nil {
		return nil, err
	}
	for _, name := range filterNames {
		link, err := app.Find("#" + name)
		if err != nil {
			return nil, err
		}
		t.filters[name] = link
		if _, err := app.On(link, erk.EventClick, func(erk.Event) { t.do(t.show(name)) }); err != nil {
			return nil, err
		}
	}
	return t, nil
}

// do keeps a callback's first error.
func (t *todos) do(err error) {
	if err != nil && t.err == nil {
		t.err = err
	}
}

// key is a key typed into the new-task field.
func (t *todos) key(event erk.Event) {
	switch event.Key {
	case erk.KeyCharacter:
		if event.Modifiers&(erk.ModControl|erk.ModMeta) != 0 {
			return
		}
		t.draft += event.Text
	case erk.KeySpace:
		t.draft += " "
	case erk.KeyBackspace:
		if runes := []rune(t.draft); len(runes) > 0 {
			t.draft = string(runes[:len(runes)-1])
		}
	case erk.KeyEscape:
		t.draft = ""
	case erk.KeyEnter:
		if title := strings.TrimSpace(t.draft); title != "" {
			t.draft = ""
			t.do(t.add(title))
		}
	default:
		return
	}
	t.do(t.showDraft())
}

func (t *todos) toggleClass(node erk.NodeID, class string, on bool) error {
	if on {
		return t.app.AddClass(node, class)
	}
	return t.app.RemoveClass(node, class)
}

func (t *todos) showDraft() error {
	if err := t.toggleClass(t.field, "placeholder", t.draft == ""); err != nil {
		return err
	}
	text := t.draft
	if text == "" {
		text = placeholder
	}
	return t.app.SetText(t.field, text)
}

// add is a task, and its row built in one transaction.
func (t *todos) add(title string) error {
	app := t.app
	var row, toggle, destroy erk.NodeID
	err := app.Transaction(func() (err error) {
		element := func(tag, class string) erk.NodeID {
			if err != nil {
				return erk.NodeNone
			}
			var node erk.NodeID
			if node, err = app.CreateElement(tag); err == nil {
				err = app.AddClass(node, class)
			}
			return node
		}
		row = element("li", "todo")
		toggle = element("div", "toggle")
		label := element("span", "label")
		destroy = element("button", "destroy")
		for _, step := range []func() error{
			func() error { return app.Append(row, toggle) },
			func() error { return app.Append(row, label) },
			func() error { return app.SetText(label, title) },
			func() error { return app.Append(row, destroy) },
			func() error { return app.SetText(destroy, "×") },
			func() error { return app.Append(t.list, row) },
		} {
			if err == nil {
				err = step()
			}
		}
		return err
	})
	if err != nil {
		return err
	}
	item := &todo{title: title, row: row}
	t.todos = append(t.todos, item)
	// The row's subscriptions end with it: removing it is all a removal
	// takes.
	if _, err := app.On(toggle, erk.EventClick, func(erk.Event) { t.do(t.toggle(item)) }); err != nil {
		return err
	}
	if _, err := app.On(destroy, erk.EventClick, func(erk.Event) { t.do(t.destroy(item)) }); err != nil {
		return err
	}
	return t.showCounts()
}

func (t *todos) toggle(item *todo) error {
	item.done = !item.done
	if err := t.toggleClass(item.row, "completed", item.done); err != nil {
		return err
	}
	return t.showCounts()
}

func (t *todos) destroy(item *todo) error {
	t.todos = slices.DeleteFunc(t.todos, func(other *todo) bool { return other == item })
	if err := t.app.Remove(item.row); err != nil {
		return err
	}
	return t.showCounts()
}

func (t *todos) clearCompleted() error {
	for _, item := range t.todos {
		if item.done {
			if err := t.app.Remove(item.row); err != nil {
				return err
			}
		}
	}
	t.todos = slices.DeleteFunc(t.todos, func(item *todo) bool { return item.done })
	return t.showCounts()
}

func (t *todos) show(name string) error {
	t.filter = name
	for _, which := range []string{"active", "completed"} {
		if err := t.toggleClass(t.list, "filter-"+which, name == which); err != nil {
			return err
		}
	}
	for _, which := range filterNames {
		if err := t.toggleClass(t.filters[which], "selected", name == which); err != nil {
			return err
		}
	}
	return nil
}

// showCounts shows the counter, and the footer and its button only when
// they apply.
func (t *todos) showCounts() error {
	left, done := 0, 0
	for _, item := range t.todos {
		if item.done {
			done++
		} else {
			left++
		}
	}
	if err := t.app.SetText(t.count, fmt.Sprintf("%d görev kaldı", left)); err != nil {
		return err
	}
	if err := t.shown(t.footer, len(t.todos) > 0); err != nil {
		return err
	}
	return t.shown(t.clear, done > 0)
}

func (t *todos) shown(node erk.NodeID, show bool) error {
	if show {
		if err := t.app.RemoveAttr(node, "hidden"); err != nil && !errors.Is(err, erk.ErrNotFound) {
			return err
		}
		return nil
	}
	return t.app.SetAttr(node, "hidden", "")
}

func main() {
	app, err := erk.NewApp(erk.Config{Width: 520, Height: 560, Title: "Erk — TodoMVC"})
	if err != nil {
		log.Fatal(err)
	}
	defer app.Destroy()
	list, err := mount(app)
	if err != nil {
		log.Fatal(err)
	}
	if err := app.Run(); err != nil {
		log.Fatal(err)
	}
	if list.err != nil {
		log.Fatal(list.err)
	}
}
