import { screen, waitFor } from "@testing-library/react";
import { expect, test } from "vitest";

import { openMarkdown } from "../src/reader/markdownDocument";
import { matching, positionAt, withEnds } from "../src/reader/position";
import { openWindow, PAPER } from "./window";

async function openDone(fileType = "Markdown") {
  const window = await openWindow(async (core) => {
    core.files = [{ ...PAPER, name: "notes.md", fileType }];
    await core.start({
      files: [PAPER.path],
      from: "en",
      into: "de",
      model: "local",
      pageReading: "accurate",
    });
    const id = core.saved[0]?.translation.id ?? "";
    core.change(id, { state: "done", doing: null, settled: 15, output: "/docs/notes.md" });
  });
  await window.user.click(await screen.findByRole("button", { name: /notes\.md/ }));
  await window.user.click(await screen.findByRole("button", { name: "View" }));
  return window;
}

const shownIn = (name: string) => screen.queryByRole("region", { name })?.shadowRoot?.textContent;

test("a finished document is shown beside its original, or alone", async () => {
  const { core, user } = await openDone();

  await waitFor(() => expect(shownIn("Translation")).toContain("Etwas Text."));
  await waitFor(() => expect(shownIn("Original")).toContain("Some text."));

  await user.click(screen.getByRole("radio", { name: "Translation" }));
  expect(screen.queryByRole("region", { name: "Original" })).toBeNull();
  expect(shownIn("Translation")).toContain("Etwas Text.");
  // The one that stays is not read again.
  expect(core.calls.filter((call) => call.endsWith("translated"))).toHaveLength(1);

  await user.click(screen.getByRole("radio", { name: "Side by side" }));
  await waitFor(() => expect(shownIn("Original")).toContain("Some text."));
  await user.click(screen.getByRole("button", { name: "Back" }));
  expect(await screen.findByRole("button", { name: "View" })).toBeVisible();
});

test("a file that cannot be shown says so and can be opened in its own app", async () => {
  const { user, core } = await openDone("Something else");
  const problems = await screen.findAllByText("Files of this type cannot be shown here.");
  expect(problems).toHaveLength(2);
  await user.click(screen.getByRole("button", { name: "Open in its app" }));
  expect(core.calls.some((call) => call.startsWith("open "))).toBe(true);
});

test("nothing in a Markdown file is taken as HTML, and links lead nowhere", () => {
  const text = [
    "# One *two*",
    "<img src=x onerror=alert(1)>",
    "[a link](https://example.com) and `code`",
    "- [x] done\n- open",
    "| a | b |\n|---|---|\n| 1 | 2 |",
  ].join("\n\n");
  const column = document.createElement("div");
  const parts = openMarkdown(new TextEncoder().encode(text)).show(column, 600);

  expect(parts.map((part) => part.tagName)).toEqual(["H1", "PRE", "P", "UL", "TABLE"]);
  expect(column.querySelector("img")).toBeNull();
  expect(column.querySelector("a")?.hasAttribute("href")).toBe(false);
  expect(column.textContent).toContain("onerror=alert(1)");
  expect(column.querySelectorAll("th, td")).toHaveLength(4);
});

test("a link in a document does not take the window to another page, not even one in a drawing", async () => {
  await openDone();
  const pane = await screen.findByRole("region", { name: "Translation" });
  const drawing = document.createElementNS("http://www.w3.org/2000/svg", "svg");
  const links = [
    document.createElement("a"),
    drawing.appendChild(document.createElementNS("http://www.w3.org/2000/svg", "a")),
  ];
  for (const link of links) {
    link.setAttribute("href", "https://example.com");
    const word = link.appendChild(document.createElement("span"));
    pane.shadowRoot?.append(link instanceof SVGElement ? drawing : link);
    const click = new MouseEvent("click", { bubbles: true, cancelable: true, composed: true });
    word.dispatchEvent(click);
    expect(click.defaultPrevented).toBe(true);
  }
});

test("both versions are kept at the same place", () => {
  const boxes = [
    { top: -300, height: 200 },
    { top: -80, height: 200 },
    { top: 140, height: 200 },
  ];
  expect(positionAt(boxes, 20)).toEqual({ part: 1, into: 0.5 });
  // Between two parts it is at the end of the first.
  expect(positionAt(boxes, 130)).toEqual({ part: 1, into: 1 });
  expect(positionAt([], 20)).toEqual({ part: 0, into: 0 });
  // The margin above the first part is a place too, so that both begin at their top.
  const all = withEnds(boxes.slice(1), { top: -100, height: 500 });
  expect(all[0]).toEqual({ top: -100, height: 20 });
  expect(all.at(-1)).toEqual({ top: 340, height: 60 });
  expect(withEnds([], { top: 0, height: 50 })).toHaveLength(2);

  expect(matching({ part: 1, into: 0.5 }, 3, 3)).toEqual({ part: 1, into: 0.5 });
  expect(matching({ part: 5, into: 0 }, 10, 5)).toEqual({ part: 2, into: 0.5 });
  expect(matching({ part: 9, into: 1 }, 10, 5)).toEqual({ part: 4, into: 1 });
});
