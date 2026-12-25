import { act, screen, waitFor, within } from "@testing-library/react";
import { expect, test } from "vitest";

import type { StandInCore } from "../src/core/StandInCore";
import type { Translation } from "../src/core/types";
import { barOfShare } from "../src/translation/ProgressBar";
import { EXAMPLE, FLASH, openWindow, PAPER } from "./window";

/** One translation that stands as told, opened from the library. */
async function openTranslation(
  changes: Partial<Translation>,
  prepare?: (core: StandInCore) => unknown,
) {
  const opened = await openWindow(async (core) => {
    await core.saveOwnService(EXAMPLE);
    await core.start({
      files: [PAPER.path],
      from: "de",
      into: "zh",
      model: "local",
      pageReading: "accurate",
    });
    core.change("t1", changes);
    await prepare?.(core);
  });
  await opened.user.click(screen.getByRole("button", { name: "Library" }));
  // What is running is shown at the top of the window too.
  const library = within(await screen.findByRole("main"));
  await opened.user.click(await library.findByRole("button", { name: /^paper\.pdf/ }));
  return opened;
}

const NO_CREDIT = {
  state: "stopped",
  doing: null,
  settled: 7,
  stop: {
    why: "The provider’s account has no credit left.",
    whatToDo: "Add credit with the provider, then resume.",
    action: "addCredit",
    wasAskedFor: false,
  },
} satisfies Partial<Translation>;

const ANOTHER = { madeBy: [{ model: "Hy-MT3 1.8B", texts: 7 }], left: 8, differs: true };

test("it is paused without a question", async () => {
  const { core, user } = await openTranslation({ settled: 3 });

  await user.click(await screen.findByRole("button", { name: "Pause" }));
  expect(await screen.findByText("It was paused.")).toBeVisible();
  expect(core.calls).toEqual(["pause t1"]);
});

test("the window follows the engine", async () => {
  const { core } = await openTranslation({ settled: 3, secondsLeft: 300 });
  expect((await screen.findAllByText("3 of 15 texts · about 5 minutes left"))[0]).toBeVisible();

  act(() => core.change("t1", { state: "done", doing: null, settled: 15, output: "/docs/p.pdf" }));
  expect((await screen.findAllByText("Done. 15 texts translated."))[0]).toBeVisible();
  expect(screen.getByRole("button", { name: "Open" })).toBeVisible();
});

test("a stop says why and what to do, and going on with the same model asks nothing", async () => {
  const { core, user } = await openTranslation(NO_CREDIT);

  expect(await screen.findByText(NO_CREDIT.stop.why)).toBeVisible();
  expect(screen.getByText(NO_CREDIT.stop.whatToDo)).toBeVisible();
  await user.click(screen.getByRole("button", { name: "Resume" }));
  await waitFor(() => expect(core.calls).toEqual(["resume t1 local"]));
});

test("another model is asked about once, and never again when the user says so", async () => {
  const { core, user } = await openTranslation(NO_CREDIT, (prepared) => {
    prepared.continuingAnswer = ANOTHER;
  });

  await user.selectOptions(await screen.findByLabelText("Go on with"), FLASH);
  await user.click(screen.getByRole("button", { name: "Resume" }));
  const question = await screen.findByRole("dialog", { name: "Go on with another model?" });
  expect(question).toHaveTextContent("Hy-MT3 1.8B has translated 7 texts");
  expect(question).toHaveTextContent("Example / flash would translate the other 8");
  expect(core.calls).toEqual([]);

  await user.click(screen.getByLabelText("Don’t show this again"));
  await user.click(screen.getByRole("button", { name: "Go on with the rest" }));
  await waitFor(() =>
    expect(core.calls).toEqual(["warning anotherModel off", `resume t1 ${FLASH}`]),
  );

  act(() => core.change("t1", NO_CREDIT));
  await user.click(await screen.findByRole("button", { name: "Resume" }));
  await waitFor(() => expect(core.calls).toHaveLength(3));
  expect(screen.queryByRole("dialog")).not.toBeInTheDocument();
});

test("with another model everything can be translated again", async () => {
  const { core, user } = await openTranslation(NO_CREDIT, (prepared) => {
    prepared.continuingAnswer = ANOTHER;
  });

  await user.selectOptions(await screen.findByLabelText("Go on with"), FLASH);
  await user.click(screen.getByRole("button", { name: "Resume" }));
  await user.click(await screen.findByRole("button", { name: "Translate everything again" }));
  await waitFor(() => expect(core.calls).toEqual([`resume t1 ${FLASH} redo`]));
});

test("an unfinished translation is removed only after a question", async () => {
  const { core, user } = await openTranslation(NO_CREDIT);

  await user.click(await screen.findByRole("button", { name: "Remove this translation" }));
  expect(await screen.findByRole("dialog")).toHaveTextContent("7 texts translated so far");
  await user.click(screen.getByRole("button", { name: "Keep it" }));
  expect(core.calls).toEqual([]);

  await user.click(screen.getByRole("button", { name: "Remove this translation" }));
  await user.click(await screen.findByRole("button", { name: "Remove" }));
  expect(await screen.findByRole("heading", { name: "No translations yet" })).toBeVisible();
  expect(core.calls).toEqual(["remove t1"]);
});

test("texts that kept their original are listed with their place and the reason", async () => {
  await openTranslation({ state: "done", doing: null, settled: 15, keptOriginal: 1 }, (core) => {
    const saved = core.saved[0];
    saved?.report.push({ place: "page 2", outcome: "keptOriginal", reason: "No answer came." });
  });

  const part = await screen.findByRole("region", { name: "Things to check" });
  expect(part).toHaveTextContent("1 text kept its original");
  expect(part).toHaveTextContent("page 2No answer came.");
  expect(screen.getAllByText("Done. 14 of 15 texts translated.")[0]).toBeVisible();
});

test("while the pages are looked at the mascot reads in the place where they will be", async () => {
  const { core } = await openTranslation(
    { doing: "lookingAtPages", texts: 8, settled: 2 },
    (prepared) => {
      const saved = prepared.saved[0];
      if (saved) saved.progress = { sheets: [], states: [] };
    },
  );

  expect(await screen.findByText("Looking at the pages, 2 of 8")).toBeVisible();
  expect(await screen.findByTestId("mascot")).toBeInTheDocument();
  expect(screen.getByRole("progressbar")).toHaveTextContent(/^\[#{8}=\.{23}\]$/);

  act(() => {
    const saved = core.saved[0];
    if (saved) saved.progress = { sheets: [{ name: "1", texts: [40] }], states: ["waiting"] };
    core.change("t1", { doing: "translating", texts: 1, settled: 0 });
  });
  expect(await screen.findByRole("listitem", { name: "Page 1: waiting" })).toBeVisible();
  expect(screen.queryByTestId("mascot")).not.toBeInTheDocument();
});

test("before the parts are known, the bar shows how much of the work is done", () => {
  expect(barOfShare(0.5).slice(15, 18)).toEqual(["done", "working", "waiting"]);
  expect(barOfShare(1).every((state) => state === "done")).toBe(true);
});
