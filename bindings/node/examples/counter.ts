// A counter with a TypeScript host (M6.5): a button, and a paragraph that
// counts its clicks. The same file runs in Node.js and in Bun.
//
//   node examples/counter.ts
//   bun examples/counter.ts

import { App } from "erk-engine";

const PAGE = `
<body style="font-family: sans-serif; margin: 24px">
  <button id="send">Gönder</button>
  <p id="out">Henüz gönderilmedi.</p>
</body>
`;

/** The page, and the click that counts. */
export function mount(app: App): void {
  app.loadHtml(PAGE);
  const out = app.query("#out");
  const send = app.query("#send");
  if (!out || !send) {
    throw new Error("the page has no #out or #send");
  }
  let clicks = 0;
  send.on("click", () => {
    clicks += 1;
    out.text = `${clicks} kez gönderildi.`;
  });
}

if (import.meta.main) {
  using app = new App({ width: 360, height: 160, title: "Merhaba Erk" });
  mount(app);
  app.enableDevTools(); // F12
  await app.run();
}
