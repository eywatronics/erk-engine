// TodoMVC with a TypeScript host (M6.5): the Rust example's page
// (crates/erk/examples/todomvc/todos.rs), and its logic in TypeScript.
// TypeScript keeps the list and changes the document to match it; the new
// task's text is built from key events, as the Rust one does. Its headless
// frame is pixel for pixel the Rust example's golden image
// (test/examples.test.ts). The same file runs in Node.js and in Bun.
//
//   node examples/todomvc.ts
//   bun examples/todomvc.ts

import {
  App,
  type Element,
  type Event,
  KEY_BACKSPACE,
  KEY_CHARACTER,
  KEY_ENTER,
  KEY_ESCAPE,
  KEY_SPACE,
  MOD_CONTROL,
  MOD_META,
} from "erk-engine";

const PAGE = `<!DOCTYPE html>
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
</html>`;

/** What the new-task field shows while nothing is typed. */
const PLACEHOLDER = "Ne yapılacak?";

export type Filter = "all" | "active" | "completed";
const FILTERS: readonly Filter[] = ["all", "active", "completed"];

export interface Todo {
  title: string;
  done: boolean;
  row: Element;
}

function find(app: App, selector: string): Element {
  const element = app.query(selector);
  if (!element) {
    throw new Error(`the page has no ${selector}`);
  }
  return element;
}

/** The list, and the page that shows it. */
export class Todos {
  todos: Todo[] = [];
  filter: Filter = "all";
  #draft = "";
  readonly #app: App;
  readonly #field: Element;
  readonly #list: Element;
  readonly #count: Element;
  readonly #footer: Element;
  readonly #clear: Element;
  readonly #filters: ReadonlyMap<Filter, Element>;

  constructor(app: App) {
    app.loadHtml(PAGE);
    this.#app = app;
    this.#field = find(app, ".new-todo");
    this.#list = find(app, ".todo-list");
    this.#count = find(app, ".todo-count");
    this.#footer = find(app, ".footer");
    this.#clear = find(app, ".clear-completed");
    this.#filters = new Map(FILTERS.map((name) => [name, find(app, `#${name}`)]));

    this.#field.on("keydown", (event) => this.#key(event));
    this.#clear.on("click", () => this.#clearCompleted());
    for (const [name, link] of this.#filters) {
      link.on("click", () => this.#show(name));
    }
  }

  /** A key typed into the new-task field. */
  #key(event: Event): void {
    if (event.key === KEY_CHARACTER) {
      if (event.modifiers & (MOD_CONTROL | MOD_META)) {
        return;
      }
      this.#draft += event.text;
    } else if (event.key === KEY_SPACE) {
      this.#draft += " ";
    } else if (event.key === KEY_BACKSPACE) {
      // By code point, as Python's and Rust's strings are cut.
      this.#draft = Array.from(this.#draft).slice(0, -1).join("");
    } else if (event.key === KEY_ESCAPE) {
      this.#draft = "";
    } else if (event.key === KEY_ENTER) {
      const title = this.#draft.trim();
      if (title) {
        this.#draft = "";
        this.#add(title);
      }
    } else {
      return;
    }
    this.#showDraft();
  }

  #showDraft(): void {
    this.#field.classList.toggle("placeholder", !this.#draft);
    this.#field.text = this.#draft || PLACEHOLDER;
  }

  /** A task, and its row built in one transaction. */
  #add(title: string): void {
    const app = this.#app;
    const { row, toggle, destroy } = app.transaction(() => {
      const row = app.create("li");
      row.classList.add("todo");
      const toggle = row.append(app.create("div"));
      toggle.classList.add("toggle");
      const label = row.append(app.create("span"));
      label.classList.add("label");
      label.text = title;
      const destroy = row.append(app.create("button"));
      destroy.classList.add("destroy");
      destroy.text = "×";
      this.#list.append(row);
      return { row, toggle, destroy };
    });
    const todo: Todo = { title, done: false, row };
    this.todos.push(todo);
    // The row's subscriptions end with it: removing it is all a removal
    // takes.
    toggle.on("click", () => this.#toggle(todo));
    destroy.on("click", () => this.#destroy(todo));
    this.#showCounts();
  }

  #toggle(todo: Todo): void {
    todo.done = !todo.done;
    todo.row.classList.toggle("completed", todo.done);
    this.#showCounts();
  }

  #destroy(todo: Todo): void {
    this.todos = this.todos.filter((other) => other !== todo);
    todo.row.remove();
    this.#showCounts();
  }

  #clearCompleted(): void {
    for (const todo of this.todos) {
      if (todo.done) {
        todo.row.remove();
      }
    }
    this.todos = this.todos.filter((todo) => !todo.done);
    this.#showCounts();
  }

  #show(name: Filter): void {
    this.filter = name;
    for (const which of ["active", "completed"] as const) {
      this.#list.classList.toggle(`filter-${which}`, name === which);
    }
    for (const [which, link] of this.#filters) {
      link.classList.toggle("selected", name === which);
    }
  }

  /** The counter, and the footer and its button only when they apply. */
  #showCounts(): void {
    const left = this.todos.filter((todo) => !todo.done).length;
    this.#count.text = `${left} görev kaldı`;
    shown(this.#footer, this.todos.length > 0);
    shown(this.#clear, this.todos.some((todo) => todo.done));
  }
}

function shown(element: Element, show: boolean): void {
  if (show) {
    element.removeAttribute("hidden");
  } else {
    element.setAttribute("hidden", "");
  }
}

if (import.meta.main) {
  using app = new App({ width: 520, height: 560, title: "Erk — TodoMVC" });
  new Todos(app);
  await app.run();
}
