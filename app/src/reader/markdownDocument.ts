import type { Nodes, RootContent, TableRow } from "mdast";
import { fromMarkdown } from "mdast-util-from-markdown";
import { gfmFromMarkdown } from "mdast-util-gfm";
import { gfm } from "micromark-extension-gfm";

import type { IReadableDocument } from "./IReadableDocument";

/** The width at which the letters have their usual size. */
const USUAL_WIDTH = 620;

export function openMarkdown(content: Uint8Array): IReadableDocument {
  const tree = fromMarkdown(new TextDecoder().decode(content), {
    extensions: [gfm()],
    mdastExtensions: [gfmFromMarkdown()],
  });
  const blocks = tree.children.map(drawn).filter((node) => node instanceof HTMLElement);
  return {
    show: (column, width) => {
      const page = document.createElement("article");
      page.className = "text";
      page.style.width = `${width}px`;
      page.style.fontSize = `${Math.max(0.75, width / USUAL_WIDTH)}em`;
      page.append(...blocks);
      column.replaceChildren(page);
      return blocks;
    },
    close: () => undefined,
  };
}

/** Everything is made as an element or as plain text, and nothing of the file is taken as HTML. */
function drawn(node: Nodes): Node {
  switch (node.type) {
    case "text":
      return document.createTextNode(node.value);
    case "paragraph":
      return element("p", node);
    case "heading":
      return element(`h${node.depth}`, node);
    case "emphasis":
      return element("em", node);
    case "strong":
      return element("strong", node);
    case "delete":
      return element("del", node);
    case "blockquote":
      return element("blockquote", node);
    case "link":
    case "linkReference":
      return element("a", node);
    case "list":
      return element(node.ordered ? "ol" : "ul", node);
    case "listItem": {
      const item = element("li", node);
      if (typeof node.checked === "boolean") item.prepend(node.checked ? "☑ " : "☐ ");
      return item;
    }
    case "inlineCode":
      return written("code", node.value);
    case "code": {
      const box = document.createElement("pre");
      box.append(written("code", node.value));
      return box;
    }
    case "break":
      return document.createElement("br");
    case "thematicBreak":
      return document.createElement("hr");
    case "image":
    case "imageReference":
      return written("span", node.alt ? `[${node.alt}]` : "[picture]", "aside");
    case "table":
      return table(node.children);
    case "html":
      return written("pre", node.value, "aside");
    case "footnoteReference":
      return written("sup", node.label ?? node.identifier);
    case "footnoteDefinition":
      return element("p", node);
    default:
      return "children" in node
        ? element("span", node)
        : written("span", "value" in node ? node.value : "", "aside");
  }
}

function element(name: string, node: { children: (RootContent | Nodes)[] }): HTMLElement {
  const made = document.createElement(name);
  made.append(...node.children.map(drawn));
  return made;
}

function written(name: string, text: string, look = ""): HTMLElement {
  const made = document.createElement(name);
  made.className = look;
  made.textContent = text;
  return made;
}

function table(rows: TableRow[]): HTMLElement {
  const made = document.createElement("table");
  rows.forEach((row, index) => {
    const line = document.createElement("tr");
    line.append(...row.children.map((cell) => element(index === 0 ? "th" : "td", cell)));
    made.append(line);
  });
  return made;
}
