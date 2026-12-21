// The TypeScript types, checked by `tsc --noEmit` (tsconfig.json) and
// never run: the API used as a program would, and each `@ts-expect-error`
// a use the types must refuse. A type that let it through fails tsc too.

import {
  App,
  Batch,
  Element,
  ErkError,
  EVENTS,
  KEY_ENTER,
  lowlevel as ll,
  type Event,
  type EventName,
  type Frame,
  type NodeId,
  type Request,
} from "erk-engine";
import { appCreate, type AppHandle, type RawEvent } from "erk-engine/lowlevel";

export function program(): void {
  using app = new App({
    width: 320,
    height: 200,
    headless: true,
    cpu: false,
    gl: false,
    resource: (request: Request) => request.complete(new Uint8Array(0), "image/png"),
    log: (level: number, message: string) => void [level, message],
  });
  app.loadHtml("<button id=b>b</button>");
  const button: Element | null = app.query("#b");
  if (button) {
    const subscription = button.on("click", (event: Event) => {
      const target: Element = event.target;
      const name: EventName | string = event.type;
      event.preventDefault();
      void [target, name];
    });
    subscription.off();
    button.text = "yeni";
    button.classList.toggle("on", true);
    button.style.setProperty("color", "red");
    const attribute: string | null = button.getAttribute("id");
    const id: NodeId = button.id;
    void [attribute, id];
  }
  const all: Element[] = app.queryAll("p");
  const total: number = app.transaction(() => all.length);
  const batch: Batch = app.batch();
  const row: bigint = batch.create("div");
  batch.setAttribute(row, "class", "row").append(app.root, row);
  const made: Element[] = batch.apply();
  app.tick(0n);
  app.tick(5);
  const frame: Frame = app.frame();
  const next: number | null = app.nextTick();
  app.press(KEY_ENTER);
  const ran: Promise<void> = app.run();
  void ran;
  const kind: number = EVENTS.click;
  void [total, made, frame, next, kind];

  try {
    app.query("#gone")?.remove();
  } catch (error) {
    if (error instanceof ErkError) {
      const code: string = error.code;
      const at: number | undefined = error.failedAt;
      void [code, at];
    }
  }

  // @ts-expect-error: query may find nothing.
  const sure: Element = app.query("#b");
  // @ts-expect-error: no such event.
  button?.on("clik", () => {});
  // @ts-expect-error: text is a string.
  if (button) button.text = 5;
  // @ts-expect-error: an id is a bigint, not a number.
  const numeric: number = app.root.id;
  // @ts-expect-error: a batch's ids are bigints.
  batch.append(app.root, "div");
  // @ts-expect-error: pump takes milliseconds or null.
  app.pump("soon");
  void [sure, numeric];

  const handle: AppHandle = appCreate({ width: 10, height: 10, flags: ll.APP_HEADLESS });
  const root: NodeId = ll.documentRoot(handle);
  ll.on(handle, root, ll.EVENT_CLICK, (event: RawEvent) => {
    const target: bigint = event.target;
    void target;
  });
  const created: BigUint64Array = ll.apply(handle, new Uint32Array(0), new BigUint64Array(0), new Int32Array(0), "");
  const abi: 21 = ll.ABI_VERSION;
  // @ts-expect-error: an app handle is not any object.
  ll.loadHtml({}, "x");
  // @ts-expect-error: the kinds are a Uint32Array.
  ll.apply(handle, [1], new BigUint64Array(3), new Int32Array(2), "");
  // @ts-expect-error: the strings are one string, not an array.
  ll.apply(handle, new Uint32Array(1), new BigUint64Array(3), new Int32Array(2), ["div"]);
  ll.appDestroy(handle);
  void [created, abi];
}
