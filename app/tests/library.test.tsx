import { act, screen, waitFor, within } from "@testing-library/react";
import { expect, test } from "vitest";

import type { Translation } from "../src/core/types";
import { openWindow, PAPER } from "./window";

const INTERRUPTED = {
  state: "stopped",
  doing: null,
  stop: {
    why: "The app stopped while it was running.",
    whatToDo: "Resume to go on from where it stopped.",
    action: "resume",
    wasAskedFor: false,
  },
} satisfies Partial<Translation>;

/** The library with as many translations as there are changes to them. */
async function openLibrary(changes: Partial<Translation>[]) {
  const opened = await openWindow(async (core) => {
    const files = changes.map(() => PAPER.path);
    await core.start({ files, from: "de", into: "zh", model: "local", pageReading: "accurate" });
    changes.forEach((changed, index) => {
      core.change(`t${index + 1}`, { name: `${index + 1}.pdf`, ...changed });
    });
  });
  await opened.user.click(screen.getByRole("button", { name: "Library" }));
  await screen.findByRole("list");
  return opened;
}

const names = () =>
  within(screen.getByRole("list"))
    .getAllByText(/^\d\.pdf$/)
    .map((name) => name.textContent);

test("what runs stands first, then what waits in its order, then the newest", async () => {
  await openLibrary([
    { state: "done", doing: null },
    INTERRUPTED,
    { state: "running" },
    { state: "waiting", doing: "waiting" },
    { state: "waiting", doing: "waiting" },
  ]);
  expect(names()).toEqual(["3.pdf", "4.pdf", "5.pdf", "2.pdf", "1.pdf"]);
});

test("what was interrupted together goes on together, in the order in which it was started", async () => {
  const paused = { ...INTERRUPTED, stop: { ...INTERRUPTED.stop, wasAskedFor: true } };
  const { core, user } = await openLibrary([INTERRUPTED, INTERRUPTED, paused]);

  expect(screen.getByRole("region", { name: "Interrupted" })).toHaveTextContent(
    "2 documents were interrupted.",
  );
  await user.click(screen.getByRole("button", { name: "Resume all" }));
  await waitFor(() => expect(core.calls).toEqual(["resume t1 local", "resume t2 local"]));
  await waitFor(() => expect(screen.queryByText(/were interrupted/)).not.toBeInTheDocument());
});

test("one that was interrupted is opened by itself, and a finished one can be taken off", async () => {
  const { core, user } = await openLibrary([INTERRUPTED, { state: "done", doing: null }]);

  expect(screen.queryByRole("button", { name: "Resume all" })).not.toBeInTheDocument();
  await user.click(screen.getByRole("button", { name: /^Remove 2\.pdf/ }));
  await waitFor(() => expect(names()).toEqual(["1.pdf"]));
  expect(core.calls).toEqual(["remove t2"]);
  act(() => core.change("t1", { state: "running", settled: 6, stop: null }));
  expect(await screen.findByText("40%", { selector: "li *" })).toBeVisible();
  act(() => core.change("t1", { doing: "writing", settled: 15 }));
  expect(await screen.findAllByText("finishing")).toHaveLength(2);
});
