import { act, screen } from "@testing-library/react";
import { expect, test } from "vitest";

import { openWindow, PAPER } from "./window";

test("files opened with the app are ready to be translated, wherever the user is", async () => {
  const { core, user } = await openWindow();
  await user.click(screen.getByRole("button", { name: "Settings" }));

  act(() => core.handOver([PAPER.path]));

  expect(await screen.findByRole("heading", { name: "paper.pdf" })).toBeVisible();
  // Taken once: they do not come back after the user has left the page.
  await user.click(screen.getByRole("button", { name: "Library" }));
  await user.click(screen.getByRole("button", { name: "Translate" }));
  expect(screen.queryByRole("heading", { name: "paper.pdf" })).toBeNull();
});

test("a click on a notification of the system shows the translation it was about", async () => {
  const { core } = await openWindow(async (prepared) => {
    await prepared.start({
      files: [PAPER.path],
      from: "de",
      into: "zh",
      model: "local",
      pageReading: "accurate",
    });
  });
  const id = core.saved[0]?.translation.id ?? "";

  act(() => core.showFromOutside(id));

  expect(await screen.findByRole("heading", { name: "paper.pdf" })).toBeVisible();
  expect(screen.getByRole("progressbar")).toBeVisible();
});
