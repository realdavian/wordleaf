import { act, screen, waitFor, within } from "@testing-library/react";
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
  await user.selectOptions(menu, "PaddleOCR");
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

test("the system's own question is not followed by another one", async () => {
  const { core, user } = await openSettings((core) => {
    core.allowsNotifications = false;
  });
  const notifications = (await setting("Notify when a translation is done")).getByRole("switch");
  await user.click(notifications);
  expect(core.calls).toEqual(["notifications on"]);
  expect(notifications).not.toBeChecked();
  expect(screen.queryByRole("dialog")).toBeNull();
});

test("where the system blocks notifications, switching them on leads to where it is changed", async () => {
  const { core, user } = await openSettings((core) => {
    core.areNotificationsAllowed = false;
  });
  const row = await setting("Notify when a translation is done");
  const notifications = row.getByRole("switch");
  // Nothing is said about it before the user wants them.
  expect(row.queryByText(/System Settings/)).toBeNull();

  await user.click(notifications);
  const question = () => within(screen.getByRole("dialog", { name: /Allow notifications/ }));
  expect(question().queryByRole("checkbox")).toBeNull();
  await user.click(question().getByRole("button", { name: "Cancel" }));
  expect(screen.queryByRole("dialog")).toBeNull();
  expect(notifications).not.toBeChecked();
  expect(core.calls).toEqual([]);

  await user.click(notifications);
  await user.click(question().getByRole("button", { name: "Open System Settings" }));
  expect(screen.queryByRole("dialog")).toBeNull();
  expect(core.calls).toEqual(["notifications on", "notification settings"]);
  expect(notifications).not.toBeChecked();

  // The user allows them there, and comes back.
  core.areNotificationsAllowed = true;
  await waitFor(() => expect(notifications).toBeChecked(), { timeout: 4000 });
  expect(toasts()).toBeEmptyDOMElement();
});

test("how the two readers of scans differ shows on hover and with the keyboard", async () => {
  const { user } = await openSettings();
  const row = await setting("Read scans with");
  const sign = row.getByRole("button", { name: "How Apple Vision and PaddleOCR differ" });
  expect(row.queryByRole("tooltip")).toBeNull();

  await user.hover(sign);
  expect(row.getByRole("tooltip")).toHaveTextContent("Apple Vision is faster.");
  await user.unhover(sign);
  expect(row.queryByRole("tooltip")).toBeNull();

  act(() => sign.focus());
  expect(sign).toHaveAccessibleDescription(/PaddleOCR reads more languages/);
  await user.keyboard("{Escape}");
  expect(row.queryByRole("tooltip")).toBeNull();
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
