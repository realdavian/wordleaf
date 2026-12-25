import { act, screen, waitFor, within } from "@testing-library/react";
import { expect, test } from "vitest";

import type { StandInCore } from "../src/core/StandInCore";
import type { ModelDownload } from "../src/core/types";
import { barOfShare } from "../src/translation/ProgressBar";
import { EXAMPLE, openWindow } from "./window";

const NOT_HERE: ModelDownload = {
  size: 1_465_000_000,
  fetched: 0,
  isRunning: false,
  secondsLeft: null,
  problem: null,
};
const without = (core: StandInCore) => {
  core.download = { ...NOT_HERE };
};
const NAME = "Hy-MT3 1.8B";
const model = async () => within(await screen.findByRole("group", { name: NAME }));
const toasts = () => screen.getByRole("status", { name: "What has just happened" });

test("without any model the first page offers to fetch one, until it is here", async () => {
  const { core, user } = await openWindow(without);

  expect((await model()).getByText("Translates on this computer · 1.5 GB")).toBeVisible();
  await user.click((await model()).getByRole("button", { name: "Download" }));
  expect(core.calls).toEqual(["download"]);

  act(() => core.changeDownload({ fetched: 420_000_000, secondsLeft: 170 }));
  const words = "420 MB of 1.5 GB, about 3 minutes left";
  expect(await (await model()).findByText(words)).toBeVisible();
  expect(screen.getByRole("progressbar")).toHaveAttribute("aria-valuetext", words);
  // Wherever the user goes, it is in sight.
  await user.click(screen.getByRole("button", { name: "Library" }));
  await user.click(screen.getByRole("button", { name: `${NAME} 28%` }));
  expect(screen.getByRole("heading", { name: "General" })).toBeVisible();

  act(() => {
    core.changeDownload(null);
    core.localModelEnded({ title: `${NAME} is ready`, body: "", isGood: true, translation: null });
  });
  await waitFor(() => expect(toasts()).toHaveTextContent(`${NAME} is ready.`));
  await waitFor(() => expect(screen.getByText("On this computer")).toBeVisible());
  await user.click(screen.getByRole("button", { name: "Translate" }));
  expect(await screen.findByRole("button", { name: "choose a file" })).toBeVisible();
  expect(screen.queryByRole("group", { name: NAME })).toBeNull();
});

test("a document that is dropped before there is a model waits for one", async () => {
  const { core, user } = await openWindow(without);
  await user.click(await screen.findByRole("button", { name: "choose a file" }));
  expect(await screen.findByRole("heading", { name: "paper.pdf" })).toBeVisible();
  const begin = screen.getAllByRole("button", { name: "Translate" }).at(-1);
  expect(begin).toBeDisabled();
  await user.selectOptions(screen.getByRole("combobox", { name: "Into" }), "fr");
  await user.click((await model()).getByRole("button", { name: "Download" }));
  act(() => core.changeDownload(null));
  await waitFor(() => expect(begin).toBeEnabled());
  expect(screen.getByRole("combobox", { name: "Translate with" })).toHaveValue("local");
  expect(screen.getByRole("combobox", { name: "Into" })).toHaveValue("fr");
});

test("a download is paused, goes on, and can be removed", async () => {
  const { core, user } = await openWindow((core) => {
    core.download = { ...NOT_HERE, fetched: 700_000_000, isRunning: true };
  });
  await user.click(screen.getByRole("button", { name: "Settings" }));
  await user.click(await (await model()).findByRole("button", { name: "Pause" }));
  await user.click(await (await model()).findByRole("button", { name: "Continue" }));
  await user.click(await (await model()).findByRole("button", { name: "Pause" }));
  await user.click(await (await model()).findByRole("button", { name: "Remove" }));
  expect(await (await model()).findByRole("button", { name: "Download" })).toBeVisible();
  expect(core.calls).toEqual(["pause download", "download", "pause download", "discard download"]);
});

test("why it has stopped is said once, and stays with the model", async () => {
  const why = "huggingface.co cannot be reached. Check the internet connection.";
  const news = { title: `${NAME} is not here yet`, body: why, isGood: false, translation: null };
  const { core, user } = await openWindow(without);
  await user.click(screen.getByRole("button", { name: "Library" }));
  act(() => {
    core.changeDownload({ fetched: 1_000_000, problem: why });
    core.localModelEnded(news);
  });
  await user.click(await within(toasts()).findByRole("button", { name: "Show" }));
  expect(await (await model()).findByRole("alert")).toHaveTextContent(why);
  expect(toasts()).toBeEmptyDOMElement();
  act(() => core.localModelEnded(news));
  expect(toasts()).toBeEmptyDOMElement();
});

test("with a provider the first page stays as it is", async () => {
  await openWindow(async (core) => {
    without(core);
    await core.saveOwnService(EXAMPLE);
  });
  expect(await screen.findByRole("button", { name: "choose a file" })).toBeVisible();
  await waitFor(() => expect(screen.queryByRole("group", { name: NAME })).toBeNull());
});

test("the bar shows how much is here and where the work is", () => {
  const signs = (share: number, isRunning: boolean) =>
    barOfShare(share, isRunning).map((state) => state[0]);
  expect(signs(0.5, true).join("")).toBe(`${"d".repeat(16)}${"w".repeat(16)}`);
  expect(barOfShare(0.5, true)[16]).toBe("working");
  expect(barOfShare(0.5, false)[16]).toBe("waiting");
  expect(barOfShare(1, true).every((state) => state === "done")).toBe(true);
});
