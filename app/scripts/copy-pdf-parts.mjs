// Puts the parts that PDF.js loads while it works among the files of the window.
import { cpSync, rmSync } from "node:fs";
import { fileURLToPath } from "node:url";

const from = fileURLToPath(new URL("../node_modules/pdfjs-dist/", import.meta.url));
const to = fileURLToPath(new URL("../public/pdf/", import.meta.url));
rmSync(to, { recursive: true, force: true });
for (const part of ["cmaps", "standard_fonts", "wasm", "iccs"]) {
  // It also has a part that runs scripts found in a PDF. None are run here.
  cpSync(from + part, to + part, { recursive: true, filter: (file) => !/quickjs/i.test(file) });
}
