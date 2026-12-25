import { parseAsync, renderDocument } from "docx-preview";

import type { IReadableDocument } from "./IReadableDocument";

const PAGE = "docx";

export async function openWord(content: Uint8Array): Promise<IReadableDocument> {
  const options = {
    className: PAGE,
    inWrapper: false,
    // Web pages within a document are not shown: they could load things.
    renderAltChunks: false,
    useBase64URL: true,
    experimental: true,
  };
  const nodes = await renderDocument(await parseAsync(content, options), options);
  const elements = nodes.filter((node) => node instanceof HTMLElement);
  // The window allows no style written into a page, so the document's own becomes a sheet of styles.
  const written = elements.filter((element) => element instanceof HTMLStyleElement);
  const styles = written.map((element) => {
    const sheet = new CSSStyleSheet();
    sheet.replaceSync(element.textContent);
    return sheet;
  });
  const pages = elements.filter((element) => !(element instanceof HTMLStyleElement));
  return {
    show: (column, width) => {
      const root = column.getRootNode();
      if (root instanceof ShadowRoot) {
        const others = root.adoptedStyleSheets.filter((sheet) => !styles.includes(sheet));
        root.adoptedStyleSheets = [...others, ...styles];
      }
      const all = document.createElement("div");
      all.className = "pages";
      all.append(...pages);
      column.replaceChildren(all);
      all.style.zoom = "1";
      const widest = Math.max(1, ...pages.map((page) => page.offsetWidth));
      all.style.zoom = String(width / widest);
      const paragraphs = [...all.querySelectorAll<HTMLElement>(`.${PAGE} p`)];
      return paragraphs.length > 0 ? paragraphs : pages;
    },
    close: () => undefined,
  };
}
