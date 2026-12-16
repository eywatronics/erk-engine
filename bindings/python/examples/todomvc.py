"""TodoMVC with a Python host (M6.2): the Rust example's page
(crates/erk/examples/todomvc/todos.rs), and its logic in Python. Python
keeps the list and changes the document to match it; the new task's text
is built from key events, as the Rust one does. Its headless frame is
pixel for pixel the Rust example's golden image (tests/test_examples.py).

    python todomvc.py
"""

import erk

PAGE = """<!DOCTYPE html>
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
</html>"""

# What the new-task field shows while nothing is typed.
PLACEHOLDER = "Ne yapılacak?"


class Todo:
    def __init__(self, title, row):
        self.title = title
        self.done = False
        self.row = row


class Todos:
    """The list, and the page that shows it."""

    def __init__(self, app):
        app.load_html(PAGE)
        self.app = app
        self.todos = []
        self.draft = ""
        self.filter = "all"
        self.field = app.query(".new-todo")
        self.list = app.query(".todo-list")
        self.count = app.query(".todo-count")
        self.footer = app.query(".footer")
        self.clear = app.query(".clear-completed")
        self.filters = {name: app.query(f"#{name}") for name in ("all", "active", "completed")}

        self.field.on("keydown", self.key)
        self.clear.on("click", lambda event: self.clear_completed())
        for name, link in self.filters.items():
            link.on("click", lambda event, name=name: self.show(name))

    def key(self, event):
        """A key typed into the new-task field."""
        if event.key == erk.KEY_CHARACTER:
            if event.modifiers & (erk.MOD_CONTROL | erk.MOD_META):
                return
            self.draft += event.text
        elif event.key == erk.KEY_SPACE:
            self.draft += " "
        elif event.key == erk.KEY_BACKSPACE:
            self.draft = self.draft[:-1]
        elif event.key == erk.KEY_ESCAPE:
            self.draft = ""
        elif event.key == erk.KEY_ENTER:
            title = self.draft.strip()
            if title:
                self.draft = ""
                self.add(title)
        else:
            return
        self.show_draft()

    def show_draft(self):
        self.field.classes.toggle("placeholder", not self.draft)
        self.field.text = self.draft or PLACEHOLDER

    def add(self, title):
        """A task, and its row built in one transaction."""
        app = self.app
        with app.transaction():
            row = app.create("li")
            row.classes.add("todo")
            toggle = row.append(app.create("div"))
            toggle.classes.add("toggle")
            label = row.append(app.create("span"))
            label.classes.add("label")
            label.text = title
            destroy = row.append(app.create("button"))
            destroy.classes.add("destroy")
            destroy.text = "×"
            self.list.append(row)
        todo = Todo(title, row)
        self.todos.append(todo)
        # The row's subscriptions end with it: removing it is all a removal
        # takes.
        toggle.on("click", lambda event: self.toggle(todo))
        destroy.on("click", lambda event: self.destroy(todo))
        self.show_counts()

    def toggle(self, todo):
        todo.done = not todo.done
        todo.row.classes.toggle("completed", todo.done)
        self.show_counts()

    def destroy(self, todo):
        self.todos.remove(todo)
        todo.row.remove()
        self.show_counts()

    def clear_completed(self):
        for todo in self.todos:
            if todo.done:
                todo.row.remove()
        self.todos = [todo for todo in self.todos if not todo.done]
        self.show_counts()

    def show(self, name):
        self.filter = name
        for which in ("active", "completed"):
            self.list.classes.toggle(f"filter-{which}", name == which)
        for which, link in self.filters.items():
            link.classes.toggle("selected", name == which)

    def show_counts(self):
        """The counter, and the footer and its button only when they apply."""
        left = sum(1 for todo in self.todos if not todo.done)
        self.count.text = f"{left} görev kaldı"
        shown(self.footer, bool(self.todos))
        shown(self.clear, any(todo.done for todo in self.todos))


def shown(element, show):
    if show:
        element.attrs.pop("hidden", None)
    else:
        element.attrs["hidden"] = ""


if __name__ == "__main__":
    with erk.App(width=520, height=560, title="Erk — TodoMVC") as app:
        Todos(app)
        app.run()
