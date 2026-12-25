import { screen, waitFor, within } from "@testing-library/react";
import { expect, test } from "vitest";

import { EXAMPLE, openWindow } from "./window";

const DEEPSEEK = "https://api.deepseek.com";

async function openForm(prepare?: Parameters<typeof openWindow>[0], button = "Add a provider…") {
  const window = await openWindow(prepare);
  await window.user.click(screen.getByRole("button", { name: "Settings" }));
  await window.user.click(await screen.findByRole("button", { name: button }));
  await screen.findByRole("option", { name: "DeepSeek" });
  return window;
}
const provider = () => screen.getByLabelText("Provider");
const address = () => screen.getByLabelText("Address");
const key = () => screen.getByLabelText("Key");
const save = () => screen.getByRole("button", { name: "Save" });

test("a provider from the list needs only a key and the choice of its models", async () => {
  const { core, user } = await openForm();
  expect(provider()).toHaveDisplayValue("Choose…");

  await user.selectOptions(provider(), "DeepSeek");
  expect(address()).toHaveValue(DEEPSEEK);
  expect(key()).toHaveFocus();
  expect(key()).toHaveAttribute("type", "password");
  expect(core.calls).toEqual([]);
  await user.paste("sk-example");

  // What was pasted is complete, so its models are asked for at once, and only once.
  await user.click(await screen.findByRole("checkbox", { name: "All 2" }));
  expect(screen.getByText("2 chosen")).toBeVisible();
  await user.click(save());

  const row = within(await screen.findByRole("group", { name: "DeepSeek" }));
  expect(row.getByText("deepseek-flash, deepseek-v4-pro")).toBeVisible();
  expect(core.calls).toEqual([
    "models at api.deepseek.com with sk-example",
    "check deepseek-flash deepseek-v4-pro",
    "save DeepSeek",
  ]);
  expect(screen.getByRole("status", { name: "What has just happened" })).toBeEmptyDOMElement();
});

test("the provider follows the address while it is typed, without asking anybody", async () => {
  const { core, user } = await openForm();
  await user.type(address(), "https://api.example.com/v1");
  expect(provider()).toHaveDisplayValue("Custom");
  await user.clear(address());
  await user.type(address(), "https://api.deepseek.com");
  expect(provider()).toHaveDisplayValue("DeepSeek");
  await user.type(address(), ".example.com");
  expect(provider()).toHaveDisplayValue("Custom");
  await user.clear(address());
  await user.type(address(), "https://ws-1.ap-southeast-1.maas.aliyuncs.com/compatible-mode/v1");
  expect(provider()).toHaveDisplayValue("Qwen (Alibaba Cloud)");
  expect(core.calls).toEqual([]);

  // What people leave out is added when they leave the field.
  await user.clear(address());
  await user.type(address(), "api.openai.com");
  await user.tab();
  expect(address()).toHaveValue("https://api.openai.com/v1");
  expect(provider()).toHaveDisplayValue("OpenAI");
  await user.click(screen.getByRole("button", { name: "Get a key" }));
  expect(core.calls).toEqual(["key page of OpenAI"]);
});

test("a typed key is never sent to another provider than the one it was typed for", async () => {
  const { core, user } = await openForm();
  await user.type(address(), DEEPSEEK);
  await user.type(key(), "sk-example");
  await user.clear(address());
  await user.type(address(), "https://api.example.com/v1");
  await user.tab();

  expect(key()).toHaveValue("");
  expect(await screen.findByText("api.example.com needs a key.")).toBeVisible();
  await user.selectOptions(provider(), "DeepSeek");
  expect(core.calls).toEqual([
    "models at api.deepseek.com with sk-example",
    "models at api.example.com",
  ]);
});

test("pressing Enter in a changed address does not send the key of the provider before", async () => {
  const { core, user } = await openForm();
  await user.selectOptions(provider(), "DeepSeek");
  await user.paste("sk-example");
  await user.click(await screen.findByRole("checkbox", { name: "deepseek-flash" }));
  await user.clear(address());
  await user.type(address(), "https://api.example.com/v1{Enter}");

  await screen.findByText("api.example.com needs a key.");
  expect(key()).toHaveValue("");
  expect(core.calls).toEqual([
    "models at api.deepseek.com with sk-example",
    "models at api.example.com",
  ]);
});

test("a refused key is said where the models would be, and the right one brings them", async () => {
  const { user } = await openForm();
  await user.selectOptions(provider(), "DeepSeek");
  await user.paste("sk-wrong");
  expect(await screen.findByText("api.deepseek.com refused the key.")).toBeVisible();
  expect(save()).toBeDisabled();

  await user.clear(key());
  await user.paste("sk-right");
  expect(await screen.findByRole("checkbox", { name: "deepseek-flash" })).toBeVisible();
});

test("a program on this computer needs no key, and a model can be added by its name", async () => {
  const { core, user } = await openForm();
  await user.selectOptions(provider(), "Ollama");
  expect(await screen.findByText("It has no models yet.")).toBeVisible();
  expect(key()).toHaveAttribute("placeholder", "Not needed");

  await user.type(screen.getByLabelText(/^Search for a model/), "qwen3:8b{Enter}");
  expect(screen.getByRole("checkbox", { name: "qwen3:8b" })).toBeChecked();
  await user.click(save());
  await screen.findByRole("group", { name: "Ollama" });
  expect(core.own[0]).toMatchObject({ models: ["qwen3:8b"], hasKey: false });
});

test("among many models the user searches, and takes all that were found", async () => {
  const { core, user } = await openForm((prepared) => {
    prepared.modelsOf.set("openrouter.ai", ["a/large", "a/small", "b/large", "c/tiny"]);
  });
  await user.selectOptions(provider(), "OpenRouter");
  await user.paste("sk-example");
  await user.type(await screen.findByLabelText(/^Search for a model/), "LARGE");
  expect(screen.queryByRole("checkbox", { name: "c/tiny" })).toBeNull();
  await user.click(screen.getByRole("checkbox", { name: "All 2 found" }));
  await user.clear(screen.getByLabelText(/^Search for a model/));
  expect(screen.getByRole("checkbox", { name: "All 4" })).toBePartiallyChecked();
  await user.click(save());
  await waitFor(() => expect(core.own[0]?.models).toEqual(["a/large", "b/large"]));
});

test("what does not work is said before it is saved, and the user decides", async () => {
  const { core, user } = await openForm((prepared) => {
    prepared.trouble = "The account at api.deepseek.com has no credit left.";
  });
  await user.selectOptions(provider(), "DeepSeek");
  await user.paste("sk-example");
  await user.click(await screen.findByRole("checkbox", { name: "deepseek-flash" }));
  await user.click(save());

  expect(await screen.findByRole("alert")).toHaveTextContent("has no credit left");
  expect(core.own).toEqual([]);
  expect(screen.getByRole("button", { name: "Try again" })).toBeEnabled();
  await user.click(screen.getByRole("button", { name: "Save anyway" }));
  await screen.findByRole("group", { name: "DeepSeek" });
  expect(core.own).toHaveLength(1);
});

test("a form that was closed while it was checked saves nothing", async () => {
  let answer: (why: string | null) => void = () => undefined;
  const { core, user } = await openForm((prepared) => {
    prepared.checkOwnService = () => new Promise((resolve) => (answer = resolve));
  });
  await user.selectOptions(provider(), "DeepSeek");
  await user.paste("sk-example");
  await user.click(await screen.findByRole("checkbox", { name: "deepseek-flash" }));
  await user.click(save());
  expect(await screen.findByRole("button", { name: "Checking…" })).toBeDisabled();
  await user.click(screen.getByRole("button", { name: "Cancel" }));
  answer(null);
  await screen.findByRole("button", { name: "Add a provider…" });
  await new Promise((resolve) => setTimeout(resolve, 20));
  expect(core.own).toEqual([]);
});

test("a provider that is there is changed with its saved key, and removed", async () => {
  const { core, user } = await openForm(async (prepared) => {
    prepared.modelsOf.set("api.example.com", ["flash", "large"]);
    await prepared.saveOwnService(EXAMPLE);
  }, "Edit Example");
  expect(key()).toHaveValue("••••••••••••••••");
  expect(screen.getByRole("checkbox", { name: "flash" })).toBeChecked();
  await user.click(await screen.findByRole("checkbox", { name: "large" }));
  await user.click(save());
  await screen.findByText("flash, large");
  expect(core.calls).toEqual(["models at api.example.com", "check flash large", "save Example"]);
  expect(core.own[0]?.hasKey).toBe(true);

  await user.click(screen.getByRole("button", { name: "Edit Example" }));
  await user.click(screen.getByRole("button", { name: "Remove this provider" }));
  await waitFor(() => expect(core.own).toEqual([]));
});

test("a saved key shows how it begins and ends, and all of it when asked", async () => {
  const { core, user } = await openForm(async (prepared) => {
    prepared.modelsOf.set("api.example.com", ["flash"]);
    await prepared.saveOwnService({ ...EXAMPLE, key: "sk-0123456789abcdef9c1a" });
  }, "Edit Example");
  const hint = "sk-••••••••••••••••9c1a";
  expect(key()).toHaveValue(hint);
  await user.click(screen.getByRole("button", { name: "Show the key" }));
  await waitFor(() => expect(key()).toHaveValue("sk-0123456789abcdef9c1a"));
  await user.click(screen.getByRole("button", { name: "Hide the key" }));
  expect(key()).toHaveValue(hint);
  expect(core.calls.filter((call) => call.startsWith("key of"))).toHaveLength(1);

  // Within the field there is room for a new one, and leaving it empty keeps the saved one.
  await user.click(key());
  expect(key()).toHaveValue("");
  expect(key()).toHaveAttribute("placeholder", hint);
  await user.tab();
  expect(key()).toHaveValue(hint);
  await user.click(key());
  await user.paste("sk-another");
  expect(key()).toHaveAttribute("type", "password");
  await user.click(screen.getByRole("button", { name: "Show the key" }));
  expect(key()).toHaveAttribute("type", "text");
  await user.click(save());
  await waitFor(() => expect(core.keys.get("service-1")).toBe("sk-another"));
});

test("a key that the system does not hand out says why", async () => {
  const { user } = await openForm(async (prepared) => {
    await prepared.saveOwnService(EXAMPLE);
    prepared.ownServiceKey = () => Promise.reject(new Error("The key could not be read."));
  }, "Edit Example");
  await user.click(screen.getByRole("button", { name: "Show the key" }));
  expect(await screen.findByText("The key could not be read.")).toBeInTheDocument();
  expect(key()).toHaveValue("••••••••••••••••");
});

test("an address that is refused says why in its place and keeps what was typed", async () => {
  const { user } = await openForm((prepared) => {
    prepared.modelsAt = () => Promise.reject(new Error("This address is not secure."));
    prepared.checkOwnService = () => Promise.reject(new Error("This address is not secure."));
  });
  await user.type(address(), "http://api.example.com");
  await user.tab();
  expect(await screen.findByText("This address is not secure.")).toBeVisible();
  await user.type(screen.getByLabelText(/^Search for a model/), "flash{Enter}");
  await user.click(save());
  expect(await screen.findByRole("alert")).toHaveTextContent("This address is not secure.");
  expect(screen.queryByRole("button", { name: "Save anyway" })).toBeNull();
  expect(address()).toHaveValue("http://api.example.com");
});
