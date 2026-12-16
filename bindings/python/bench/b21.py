"""B21 from Python (M6 plan, "Ölçüm: B21"): B1's page built by the host,
as examples/c/b21.c builds it, with the same 32 000 changes.

Three ways: single calls through the objects a host writes with
(`app.create`, `el.text`, `el.attrs`, `el.append`); single calls through
`erk.lowlevel`, the binding's floor; and one `lowlevel.apply` of the
batch, made inside the time. Each runs 3 times to warm up, then `runs`
times (20 by default), and prints the median and the 95th percentile;
the page is checked after every run.

    python bench/b21.py [runs]     # from the staged binding
"""

import os
import sys
import time

sys.path.insert(0, os.path.dirname(os.path.dirname(os.path.abspath(__file__))))

import erk  # noqa: E402
import erk.lowlevel as ll  # noqa: E402

ROWS = 2000
CHANGES = ROWS * 16
WARM_UP = 3
PAGE = (
    "<style>body { margin: 0; font-family: 'Noto Sans'; font-size: 12px } "
    ".row { display: flex; gap: 4px } .on { color: #dc2626 }</style><body>"
)
WORDS = ("bir", "iki", "üç")


def by_objects(app: erk.App) -> None:
    body = app.query("body")
    for i in range(ROWS):
        row = app.create("div")
        row.attrs["class"] = "row"
        body.append(row)
        for j in range(4):
            span = app.create("span")
            span.text = f"satır {i}" if j == 0 else WORDS[j - 1]
            row.append(span)
            if j == 0:
                span.attrs["id"] = f"s{i}"


def by_calls(app: erk.App) -> None:
    handle = app.handle
    body = ll.query(handle, ll.NODE_NONE, "body")
    for i in range(ROWS):
        row = ll.node_create(handle, "div")
        ll.node_set_attr(handle, row, "class", "row")
        ll.node_append(handle, body, row)
        for j in range(4):
            span = ll.node_create(handle, "span")
            ll.node_set_text(handle, span, f"satır {i}" if j == 0 else WORDS[j - 1])
            ll.node_append(handle, row, span)
            if j == 0:
                ll.node_set_attr(handle, span, "id", f"s{i}")


def by_apply(app: erk.App) -> None:
    body = ll.query(app.handle, ll.NODE_NONE, "body")
    batch = []
    add = batch.append
    for i in range(ROWS):
        row = ll.NEW_NODE + len(batch)
        add(ll.Mutation(ll.MUTATION_CREATE_ELEMENT, value="div"))
        add(ll.Mutation(ll.MUTATION_SET_ATTR, node=row, name="class", value="row"))
        add(ll.Mutation(ll.MUTATION_APPEND, node=row, parent=body))
        for j in range(4):
            span = ll.NEW_NODE + len(batch)
            add(ll.Mutation(ll.MUTATION_CREATE_ELEMENT, value="span"))
            text = f"satır {i}" if j == 0 else WORDS[j - 1]
            add(ll.Mutation(ll.MUTATION_SET_TEXT, node=span, value=text))
            add(ll.Mutation(ll.MUTATION_APPEND, node=span, parent=row))
            if j == 0:
                add(ll.Mutation(ll.MUTATION_SET_ATTR, node=span, name="id", value=f"s{i}"))
    ll.apply(app.handle, batch)


def check(app: erk.App) -> None:
    rows, spans = len(app.query_all(".row")), len(app.query_all(".row > span"))
    last = app.query("#s1999")
    if rows != ROWS or spans != 4 * ROWS or last is None or last.text != f"satır {ROWS - 1}":
        raise SystemExit(f"not B1's page: {rows} rows, {spans} spans")


def measure(app: erk.App, name: str, build, runs: int) -> None:
    times = []
    for run in range(WARM_UP + runs):
        app.load_html(PAGE)
        start = time.perf_counter()
        build(app)
        took = (time.perf_counter() - start) * 1e3
        check(app)
        if run >= WARM_UP:
            times.append(took)
    times.sort()
    median = times[runs // 2]
    p95 = times[(runs * 95 + 99) // 100 - 1]
    print(
        f"B21 Python {name:<8} median {median:8.2f} ms  p95 {p95:8.2f} ms  "
        f"{median * 1e6 / CHANGES:6.0f} ns a change  ({runs} runs)",
        flush=True,
    )


def main() -> None:
    runs = int(sys.argv[1]) if len(sys.argv) > 1 else 20
    if runs < 1:
        raise SystemExit("usage: b21.py [runs]")
    with erk.App(800, 600, headless=True, embedded_fonts=True) as app:
        measure(app, "objects", by_objects, runs)
        measure(app, "calls", by_calls, runs)
        measure(app, "apply", by_apply, runs)


if __name__ == "__main__":
    main()
