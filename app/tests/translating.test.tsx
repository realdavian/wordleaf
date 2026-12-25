import { fireEvent, screen, waitFor, within } from "@testing-library/react";
import { expect, test } from "vitest";

import { EXAMPLE, FLASH, openWindow, PAPER, SLIDES } from "./window";

/** Not the one of the same name at the top, which leads to this page. */
const startButton = () =>
  within(screen.getByRole("main")).getByRole("button", { name: "Translate" });

test("a document is chosen and translated with what was chosen the last time", async () => {
  const { core, user } = await openWindow();

  await user.click(await screen.findByRole("button", { name: "choose a file" }));
  expect(await screen.findByRole("heading", { name: "paper.pdf" })).toBeVisible();
  expect(await screen.findByLabelText("From")).toHaveValue("de");
  await waitFor(() => expect(screen.getByLabelText("Into")).toHaveValue("zh"));
  expect(screen.getByRole("option", { name: "German (detected)" })).toBeInTheDocument();

  await user.click(startButton());
  await waitFor(() => expect(core.calls).toEqual(["start 1 de-zh local"]));
  expect(await screen.findByRole("heading", { name: "paper.pdf" })).toBeVisible();
  expect(await screen.findByRole("button", { name: "Pause" })).toBeVisible();
  // Every page is there, and says how it stands.
  expect(await screen.findByRole("listitem", { name: "Page 1: waiting" })).toBeVisible();
});

test("the first page of the document is shown, so that the user sees that it is the right one", async () => {
  const { user } = await openWindow((prepared) => {
    prepared.firstSheets.set(PAPER.path, new Uint8Array([1]));
  });

  await user.click(await screen.findByRole("button", { name: "choose a file" }));
  const picture = await screen.findByRole("img", { name: "First page of paper.pdf" });
  expect(picture).toHaveAttribute("src", "blob:picture");

  // A picture that cannot be drawn makes room for the drawing again.
  fireEvent.error(picture);
  expect(screen.queryByRole("img", { name: "First page of paper.pdf" })).not.toBeInTheDocument();
});

test("a document that is not a PDF is drawn by the window itself", async () => {
  const notes = { ...PAPER, path: "/docs/notes.md", name: "notes.md", fileType: "Markdown" };
  const { user } = await openWindow((prepared) => {
    prepared.files = [notes];
    prepared.firstSheets.set(notes.path, new TextEncoder().encode("# A heading"));
  });

  await user.click(await screen.findByRole("button", { name: "choose a file" }));
  const sheet = await screen.findByRole("img", { name: "First page of notes.md" });
  await waitFor(() => expect(sheet.shadowRoot).toHaveTextContent("A heading"));
});

test("a document can be translated also when its first page cannot be shown", async () => {
  const { core, user } = await openWindow();

  await user.click(await screen.findByRole("button", { name: "choose a file" }));
  await waitFor(() => expect(screen.getByLabelText("Into")).toHaveValue("zh"));
  expect(screen.queryByRole("img", { name: /First page/ })).not.toBeInTheDocument();
  await user.click(startButton());
  await waitFor(() => expect(core.calls).toHaveLength(1));
});

test("a model of the user's own says where the text goes and what it costs before the start", async () => {
  const { core, user } = await openWindow((prepared) => prepared.saveOwnService(EXAMPLE));

  await user.click(await screen.findByRole("button", { name: "choose a file" }));
  const menu = await screen.findByLabelText("Translate with");
  await waitFor(() => expect(menu).toHaveDisplayValue("Hy-MT3 1.8B"));
  expect(screen.getByText("on this computer")).toBeVisible();
  await user.selectOptions(menu, "Example / flash");
  expect(screen.getByText("sent to api.example.com")).toBeVisible();
  expect(await screen.findByText("at most about $0.02")).toBeVisible();

  await user.keyboard("{Meta>}{Enter}{/Meta}");
  await waitFor(() => expect(core.calls).toEqual([`start 1 de-zh ${FLASH}`]));
});

test("several documents are started together and listed in the library", async () => {
  const { core, user } = await openWindow((prepared) => prepared.files.push(SLIDES));

  await user.click(await screen.findByRole("button", { name: "choose a file" }));
  expect(await screen.findByRole("heading", { name: "2 documents" })).toBeVisible();
  await user.click(startButton());

  await waitFor(() => expect(core.calls).toEqual(["start 2 de-zh local"]));
  const list = await screen.findByRole("list");
  expect(within(list).getAllByRole("listitem")).toHaveLength(2);
});

test("a file that cannot be translated says why", async () => {
  const { user } = await openWindow((core) => {
    core.files = [];
    core.chooseFiles = () => Promise.resolve(["/docs/old.doc"]);
    core.refused = [{ path: "/docs/old.doc", name: "old.doc", why: "Save it as .docx." }];
  });

  await user.click(await screen.findByRole("button", { name: "choose a file" }));
  expect(await screen.findByRole("alert")).toHaveTextContent("old.doc Save it as .docx.");
});

test("a start that fails says why and stays where it is", async () => {
  const { user } = await openWindow((core) => {
    core.start = () => Promise.reject(new Error("The disk is full."));
  });

  await user.click(await screen.findByRole("button", { name: "choose a file" }));
  await screen.findByRole("heading", { name: PAPER.name });
  await waitFor(() => expect(screen.getByLabelText("Into")).toHaveValue("zh"));
  await user.keyboard("{Meta>}{Enter}{/Meta}");
  expect(await screen.findByText("The disk is full.")).toBeVisible();
  expect(screen.getByRole("heading", { name: PAPER.name })).toBeVisible();
});

test("the pages of a PDF are read accurately unless the user wants it fast, and that is remembered", async () => {
  const { core, user } = await openWindow();

  await user.click(await screen.findByRole("button", { name: "choose a file" }));
  const reading = within(await screen.findByRole("radiogroup", { name: "Read PDF pages" }));
  expect(reading.getByRole("radio", { name: "Accurate" })).toBeChecked();
  await user.click(reading.getByRole("radio", { name: "Fast" }));
  await user.click(startButton());

  await waitFor(() => expect(core.calls).toEqual(["start 1 de-zh local fast"]));
  expect(core.kept.lastPageReading).toBe("fast");
});

test("a file that is no PDF has no such choice", async () => {
  const { user } = await openWindow((core) => (core.files = [SLIDES]));

  await user.click(await screen.findByRole("button", { name: "choose a file" }));
  expect(await screen.findByLabelText("Translate with")).toBeVisible();
  expect(screen.queryByRole("radiogroup")).toBeNull();
});
