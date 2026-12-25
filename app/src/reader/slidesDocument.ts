import { PptxViewer, RECOMMENDED_ZIP_LIMITS } from "@aiden0z/pptx-renderer";

import type { IReadableDocument } from "./IReadableDocument";
import { SheetColumn } from "./sheets";

export async function openSlides(content: Uint8Array): Promise<IReadableDocument> {
  // It wants a place of its own to draw into; here each slide is drawn into its sheet instead.
  const viewer = new PptxViewer(document.createElement("div"), {
    zipLimits: RECOMMENDED_ZIP_LIMITS,
  });
  await viewer.open(content, { renderMode: "slide", lazySlides: true, lazyMedia: true });
  const size = { width: viewer.slideWidth, height: viewer.slideHeight };
  const column = new SheetColumn(
    Array.from({ length: viewer.slideCount }, () => size),
    (index, into, scale) => {
      try {
        const slide = viewer.renderSlideToContainer(index, into, scale);
        return () => slide?.dispose();
      } catch {
        into.dataset["failed"] = "";
        return () => undefined;
      }
    },
  );
  return {
    show: (into, width) => column.show(into, width),
    close: () => {
      column.clear();
      viewer.destroy();
    },
  };
}
