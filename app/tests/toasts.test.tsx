import { act, fireEvent, render, screen, waitFor, within } from "@testing-library/react";
import { afterEach, expect, test, vi } from "vitest";

import { type Toast, Toasts, useToast } from "../src/shared/Toasts";
import { openWindow, PAPER } from "./window";

afterEach(() => {
  vi.useRealTimers();
});

function openToasts() {
  let tell: (toast: Toast) => void = () => undefined;
  function Page() {
    tell = useToast();
    return null;
  }
  render(
    <Toasts>
      <Page />
    </Toasts>,
  );
  return (toast: Toast) => act(() => tell(toast));
}

const after = (milliseconds: number) =>
  act(() => {
    vi.advanceTimersByTime(milliseconds);
  });

test("a toast goes by itself, and the next word of success takes its place", () => {
  vi.useFakeTimers();
  const tell = openToasts();
  tell({ text: "One is saved." });
  tell({ text: "Two is saved." });
  expect(screen.queryByText("One is saved.")).toBeNull();
  expect(screen.getByText("Two is saved.")).toBeVisible();
  after(3600);
  expect(screen.queryByText("Two is saved.")).toBeNull();
});

test("a problem stays longer, waits for the pointer, and can be closed", () => {
  vi.useFakeTimers();
  const tell = openToasts();
  tell({ text: "It failed.", isProblem: true });
  tell({ text: "Something is saved." });
  after(5000);
  const problem = screen.getByRole("alert");
  expect(problem).toHaveTextContent("It failed.");
  fireEvent.pointerEnter(problem);
  after(60_000);
  expect(problem).toBeVisible();
  fireEvent.click(within(problem).getByRole("button", { name: "Close" }));
  expect(screen.queryByRole("alert")).toBeNull();
});

test("the same problem again is not shown twice, and never more than three", () => {
  vi.useFakeTimers();
  const tell = openToasts();
  for (const text of ["A.", "A.", "B.", "C.", "D."]) tell({ text, isProblem: true });
  expect(screen.getAllByRole("alert").map((toast) => toast.textContent)).toEqual([
    "B.",
    "C.",
    "D.",
  ]);
});

async function openDone() {
  const window = await openWindow(async (core) => {
    await core.start({
      files: [PAPER.path],
      from: "en",
      into: "de",
      model: "local",
      pageReading: "accurate",
    });
    const id = core.saved[0]?.translation.id ?? "";
    core.change(id, { state: "done", doing: null, settled: 15, output: "/docs/a.translated.pdf" });
  });
  await window.user.click(await screen.findByRole("button", { name: /paper\.pdf/ }));
  return window;
}

test("a finished file that was moved is told, and can be saved again", async () => {
  const { core, user } = await openDone();
  core.isFileThere = false;
  await user.click(await screen.findByRole("button", { name: "Open" }));
  const problem = within(await screen.findByRole("alert"));
  expect(problem.getByText(/“a\.translated\.pdf” was moved or deleted/)).toBeVisible();

  await user.click(problem.getByRole("button", { name: "Save it again…" }));
  expect(await screen.findByText("The copy is saved.")).toBeVisible();
  expect(screen.queryByRole("alert")).toBeNull();
  await user.click(screen.getByRole("button", { name: "Show in folder" }));
  expect(core.calls).toEqual(["open t1", "copy t1", "show t1"]);
  expect(screen.queryByRole("alert")).toBeNull();
});

test("what has ended is told elsewhere in the app, but not on its own page", async () => {
  const { core, user } = await openDone();
  const news = { title: "paper.pdf is translated", body: "Into German.", isGood: true };
  act(() => core.end({ ...news, translation: "t1" }));
  expect(screen.queryByText("paper.pdf is translated.")).toBeNull();

  await user.click(screen.getByRole("button", { name: "Settings" }));
  act(() => core.end({ ...news, translation: "t1" }));
  await user.click(await screen.findByRole("button", { name: "Show" }));
  expect(await screen.findByRole("button", { name: "Save a copy…" })).toBeVisible();

  await user.click(screen.getByRole("button", { name: "Settings" }));
  const why = "The service is out of credit. Top it up, then resume.";
  act(() =>
    core.end({ title: "b.pdf is not finished", body: why, isGood: false, translation: "t2" }),
  );
  await waitFor(() =>
    expect(screen.getByRole("alert")).toHaveTextContent(`b.pdf is not finished. ${why}`),
  );
});
