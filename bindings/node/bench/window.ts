// The README example's window (examples/counter.ts), for the host
// languages' memory measurement (M6.6, tests/hosts/memory.ps1): the same
// page, the same mount, the same 360 x 160 window, drawn as asked.
//
//   node bench/window.ts          # on the GPU where there is one
//   node bench/window.ts --cpu    # on the CPU
//   node bench/window.ts --gl     # through OpenGL
//   node bench/window.ts --bare   # the runtime alone: no Erk, waits
//   bun bench/window.ts [...]     # the same in Bun
//
// `--bare` never loads the package: it is the runtime's own share,
// measured with the same wait as the window.

const mode = process.argv[2] ?? "";
if (!["", "--cpu", "--gl", "--bare"].includes(mode)) {
  console.error("usage: window.ts [--cpu | --gl | --bare]");
  process.exit(2);
}

if (mode === "--bare") {
  setTimeout(() => {}, 3_600_000);
} else {
  const { App } = await import("erk-engine");
  const { mount } = await import("../examples/counter.ts");
  using app = new App({
    width: 360,
    height: 160,
    title: "Merhaba Erk",
    cpu: mode === "--cpu",
    gl: mode === "--gl",
  });
  mount(app);
  app.enableDevTools(); // F12, as the example
  await app.run();
}
