import { screen, waitFor, within } from "@testing-library/react";
import { expect, test } from "vitest";

import { EXAMPLE, FLASH, openWindow } from "./window";

/** What was told in passing. */
const toasts = () => screen.getByRole("status", { name: "What has just happened" });
const setting = async (name: string) => within(await screen.findByRole("group", { name }));

async function openSettings(prepare?: Parameters<typeof openWindow>[0]) {
  const window = await openWindow(prepare);
  await window.user.click(screen.getByRole("button", { name: "Settings" }));
  return window;
}

test("words are saved for one language when the user leaves the field", async () => {
  const { core, user } = await openSettings();
  await user.selectOptions(
    await screen.findByRole("combobox", { name: "Terms for translations into" }),
    "de",
  );
  await user.type(await screen.findByLabelText("Your words for German"), "hose = Schlauch");
  expect(core.glossaries.get("de")).toBeUndefined();
  await user.tab();

  await waitFor(() => expect(toasts()).toHaveTextContent("Your words for German are saved."));
  expect(core.glossaries.get("de")).toBe("hose = Schlauch");
  expect(core.calls).toEqual(["glossary de"]);
});

test("words are saved in a pause too, and leaving a field unchanged tells nothing", async () => {
  const { core, user } = await openSettings();
  await user.type(await screen.findByLabelText("Your words for Chinese"), "pump");
  await waitFor(() => expect(core.glossaries.get("zh")).toBe("pump"), { timeout: 2000 });
  expect(toasts()).toBeEmptyDOMElement();
  await user.tab();
  await waitFor(() => expect(toasts()).toHaveTextContent("Your words for Chinese are saved."));

  core.calls = [];
  await user.click(screen.getByLabelText("Your words for Chinese"));
  await user.tab();
  expect(core.calls).toEqual([]);
});

test("words that could not be saved stay in the field", async () => {
  const { user } = await openSettings((core) => {
    core.saveGlossary = () => Promise.reject(new Error("The disk is full."));
  });
  await user.type(await screen.findByLabelText("Your words for Chinese"), "pump");
  await user.tab();
  expect(await screen.findByText("The disk is full.")).toBeVisible();
  expect(screen.getByLabelText("Your words for Chinese")).toHaveValue("pump");
});

test("each warning is switched by itself", async () => {
  const { core, user } = await openSettings((core) => core.switchWarning("anotherModel", false));
  const another = await screen.findByRole("switch", { name: /another model/ });
  expect(another).not.toBeChecked();
  expect(screen.getByRole("switch", { name: /unfinished/ })).toBeChecked();

  await user.click(another);
  await waitFor(() => expect(another).toBeChecked());
  await user.click(screen.getByRole("switch", { name: /unfinished/ }));
  await waitFor(() => expect(core.kept.hiddenWarnings).toEqual(["removeUnfinished"]));
});

test("the app follows the system's look until the user chooses another", async () => {
  const { core, user } = await openSettings();
  expect(await screen.findByRole("radio", { name: "System" })).toBeChecked();
  await user.click(screen.getByRole("radio", { name: "Dark" }));

  await waitFor(() => expect(screen.getByRole("radio", { name: "Dark" })).toBeChecked());
  // It shows by itself.
  expect(toasts()).toBeEmptyDOMElement();
  expect(core.calls).toEqual(["appearance dark"]);
});

test("scans are read with what the user chooses, where there is a choice", async () => {
  const { core, user } = await openSettings();
  const menu = await screen.findByRole("combobox", { name: "Read scans with" });
  expect(menu).toHaveValue("recognise-text");
  await user.selectOptions(menu, "PaddleOCR (more languages)");
  await waitFor(() => expect(menu).toHaveValue("recognise-text-paddleocr"));
  expect(core.calls).toEqual(["text recogniser recognise-text-paddleocr"]);
  expect(toasts()).toBeEmptyDOMElement();
});

test("without a choice of what reads scans there is no menu", async () => {
  await openSettings((core) => {
    core.kept = { ...core.kept, textRecognisers: core.kept.textRecognisers.slice(1) };
  });
  await screen.findByRole("group", { name: "Save finished files" });
  expect(screen.queryByRole("combobox", { name: "Read scans with" })).toBeNull();
});

test("finished files go to a folder of the user's choice, and back beside the original", async () => {
  const { core, user } = await openSettings();
  const files = await setting("Save finished files");
  const menu = files.getByLabelText("Save finished files");
  expect(menu).toHaveDisplayValue("Beside the original");

  await user.selectOptions(menu, "Choose a folder…");
  await waitFor(() => expect(menu).toHaveDisplayValue("Translated"));
  expect(files.getByTitle("/Users/me/Translated")).toBeVisible();
  await user.selectOptions(menu, "Beside the original");
  await waitFor(() => expect(menu).toHaveDisplayValue("Beside the original"));

  core.folder = null;
  await user.selectOptions(menu, "Choose a folder…");
  expect(menu).toHaveDisplayValue("Beside the original");
  expect(core.calls).toEqual(["folder /Users/me/Translated", "folder beside"]);
  expect(toasts()).toBeEmptyDOMElement();
});

test("the action in Finder is set up with a language and a model, and says where the text goes", async () => {
  const { core, user } = await openSettings((prepared) => prepared.saveOwnService(EXAMPLE));
  const finder = await setting("Translate from Finder’s right-click menu");
  const action = finder.getByRole("switch");
  expect(finder.queryByLabelText("With")).toBeNull();

  await waitFor(() => expect(action).toBeEnabled());
  await user.click(action);
  await waitFor(() => expect(action).toBeChecked());
  // The last language and the model on this computer, until the user chooses.
  expect(finder.getByLabelText("Translate into")).toHaveValue("zh");
  expect(finder.getByLabelText("With")).toHaveValue("local");

  await user.selectOptions(finder.getByLabelText("Translate into"), "de");
  await waitFor(() => expect(finder.getByLabelText("Translate into")).toHaveValue("de"));
  await user.selectOptions(finder.getByLabelText("With"), "Example / flash");
  expect(await finder.findByText("The text is sent to api.example.com.")).toBeVisible();
  await user.click(action);

  await waitFor(() =>
    expect(core.calls).toEqual([
      "preset zh local",
      "finder on",
      "preset de local",
      `preset de ${FLASH}`,
      "finder off",
    ]),
  );
});

test("a system without Finder shows nothing about it", async () => {
  await openSettings((core) => {
    core.isInFinder = null;
  });
  await setting("Save finished files");
  expect(screen.queryByRole("group", { name: /Finder/ })).toBeNull();
});

test("notifications are switched on with the system's yes, and off again", async () => {
  const { core, user } = await openSettings();
  const row = await setting("Notify when a translation is done");
  const notifications = row.getByRole("switch");
  // The system has not asked yet, so it would show none.
  expect(notifications).not.toBeChecked();

  await user.click(notifications);
  await waitFor(() => expect(notifications).toBeChecked());
  await user.click(notifications);
  await waitFor(() => expect(notifications).not.toBeChecked());
  expect(toasts()).toBeEmptyDOMElement();
  expect(core.calls).toEqual(["notifications on", "notifications off"]);
});

test("after the system's no, the settings lead to where it is changed", async () => {
  const { core, user } = await openSettings((core) => {
    core.allowsNotifications = false;
  });
  const row = await setting("Notify when a translation is done");
  await user.click(row.getByRole("switch"));

  expect(await row.findByText(/blocks notifications/)).toBeVisible();
  expect(row.getByRole("switch")).not.toBeChecked();
  await user.click(row.getByRole("button", { name: "Open System Settings" }));
  expect(core.calls).toEqual(["notifications on", "notification settings"]);
  expect(toasts()).toBeEmptyDOMElement();
});

test("settings that cannot be read are said to be so, instead of an empty page", async () => {
  await openSettings((core) => {
    core.settings = () => Promise.reject(new Error("These are open in another copy of the app."));
  });
  expect(await screen.findByRole("alert")).toHaveTextContent("open in another copy of the app");
  expect(screen.queryByRole("heading", { name: "General" })).not.toBeInTheDocument();
});

test("the licences are one click away", async () => {
  const { core, user } = await openSettings();
  await user.click(await screen.findByRole("button", { name: "Show the licences" }));
  expect(core.calls).toContain("licences");
  expect(toasts()).toBeEmptyDOMElement();
});
