// Node.js (24.2 and later) and Bun say whether a module is the program's
// entry point; the examples compile against no runtime's types.
interface ImportMeta {
  readonly main: boolean;
}
