import type { IReadableDocument } from "./IReadableDocument";

/** Opens a file by the name of its type. What draws it is loaded only when it is needed. */
export async function openDocument(
  fileType: string,
  content: Uint8Array,
): Promise<IReadableDocument> {
  switch (fileType) {
    case "PDF":
      return (await import("./pdfDocument")).openPdf(content);
    case "Word":
      return (await import("./wordDocument")).openWord(content);
    case "PowerPoint":
      return (await import("./slidesDocument")).openSlides(content);
    case "Markdown":
      return (await import("./markdownDocument")).openMarkdown(content);
    default:
      throw new Error("Files of this type cannot be shown here.");
  }
}
