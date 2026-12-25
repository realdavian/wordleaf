import {
  getDocument,
  GlobalWorkerOptions,
  type PDFPageProxy,
  RenderingCancelledException,
} from "pdfjs-dist/legacy/build/pdf.mjs";
import worker from "pdfjs-dist/legacy/build/pdf.worker.mjs?url";

import type { IReadableDocument } from "./IReadableDocument";
import { SheetColumn } from "./sheets";

GlobalWorkerOptions.workerSrc = worker;

/** What a page is drawn with at most, so that a poster does not fill the memory. */
const MOST_PIXELS = 24_000_000;

export async function openPdf(content: Uint8Array): Promise<IReadableDocument> {
  const loading = getDocument({
    data: content,
    // Parts that come with the app: letters of fonts that are not in the file, and readers for scanned pictures.
    cMapUrl: "/pdf/cmaps/",
    standardFontDataUrl: "/pdf/standard_fonts/",
    wasmUrl: "/pdf/wasm/",
    iccUrl: "/pdf/iccs/",
    enableXfa: false,
  });
  const pdf = await loading.promise;
  const numbers = Array.from({ length: pdf.numPages }, (_, index) => index + 1);
  const pages = await Promise.all(numbers.map((number) => pdf.getPage(number)));
  const column = new SheetColumn(
    pages.map((page) => page.getViewport({ scale: 1 })),
    (index, into, scale) => {
      const page = pages[index];
      return page ? drawPage(page, into, scale) : () => undefined;
    },
  );
  return {
    show: (into, width) => column.show(into, width),
    close: () => {
      column.clear();
      void loading.destroy();
    },
  };
}

function drawPage(page: PDFPageProxy, into: HTMLElement, scale: number): () => void {
  const size = page.getViewport({ scale: 1 });
  const wanted = scale * window.devicePixelRatio;
  const sharpness = Math.min(wanted, Math.sqrt(MOST_PIXELS / (size.width * size.height)));
  const viewport = page.getViewport({ scale: sharpness });
  const canvas = document.createElement("canvas");
  canvas.width = Math.floor(viewport.width);
  canvas.height = Math.floor(viewport.height);
  into.replaceChildren(canvas);
  const drawing = page.render({ canvas, viewport });
  drawing.promise.catch((problem: unknown) => {
    if (!(problem instanceof RenderingCancelledException)) into.dataset["failed"] = "";
  });
  return () => {
    drawing.cancel();
    // Safari keeps the memory of a canvas for a while unless it is made small.
    canvas.width = 0;
    canvas.height = 0;
  };
}
