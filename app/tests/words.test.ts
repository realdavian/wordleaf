import { expect, test } from "vitest";

import type { Language, TextState } from "../src/core/types";
import { count, day, dollars, timeLeft } from "../src/shared/words";
import { systemLanguages } from "../src/shared/languages";
import { intoOf, sizeOf } from "../src/translate/ReadyForm";
import { PAPER } from "./window";
import { stateOf } from "../src/translation/SheetGrid";

test("numbers and times are said as people say them", () => {
  expect(count(1, "text")).toBe("1 text");
  expect(count(1200, "text")).toBe("1,200 texts");
  expect(dollars(0.004)).toBe("less than $0.01");
  expect(dollars(0.123)).toBe("at most about $0.12");
  expect(timeLeft(20)).toBe("less than a minute left");
  expect(timeLeft(290)).toBe("about 5 minutes left");
  expect(timeLeft(7_300)).toBe("about 2 hours left");
});

test("a document is as long as its pages, or its texts when it has none", () => {
  const pages = { count: 15, are: "pages" as const };
  expect(sizeOf({ ...PAPER, pages, picturePages: 0 })).toBe("15 pages");
  expect(sizeOf({ ...PAPER, pages, picturePages: 2 })).toBe("15 pages, 2 scanned");
  expect(sizeOf({ ...PAPER, pages: null, texts: 1 })).toBe("1 text");
});

test("a day is named by how near it is", () => {
  const now = new Date(2026, 11, 24, 9);
  const at = (...date: [number, number, number, number]) => new Date(...date).getTime() / 1000;
  expect(day(at(2026, 11, 24, 0), now)).toBe("today");
  expect(day(at(2026, 11, 23, 23), now)).toBe("yesterday");
  expect(day(at(2026, 10, 3, 12), now)).toBe("3 Nov");
  expect(day(at(2025, 10, 3, 12), now)).toBe("3 Nov 2025");
});

test("the language to translate into is never the document's own", () => {
  const languages: Language[] = ["de", "en", "zh"].map((code) => ({ code, name: code }));
  expect(intoOf([null, "zh"], "en", languages)).toBe("zh");
  expect(intoOf([null, "zh"], "zh", languages)).toBe("en");
  // The user chooses, instead of the first one in the alphabet.
  expect(intoOf([null, null], "en", languages)).toBeNull();
  expect(intoOf(["xx"], "de", [])).toBeNull();
});

test("the languages of the system are known by the names of the engine", () => {
  const names = ["en-GB", "zh-Hans-MY", "zh-TW", "zh-Hant-HK", "pt-BR"];
  expect(systemLanguages(names)).toEqual(["en", "zh", "zh-Hant", "zh-Hant", "pt"]);
});

test("a sheet says the most important thing about its texts", () => {
  const said = (states: TextState[], isRunning = true) => stateOf(states, isRunning).words;
  expect(said([])).toBe("stays as it is");
  expect(said(["waiting", "waiting"])).toBe("waiting");
  expect(said(["done", "waiting"])).toBe("translating");
  expect(said(["done", "waiting"], false)).toBe("begun");
  expect(said(["done", "keptOriginal", "worthChecking"])).toBe("1 original");
  expect(said(["done", "worthChecking"])).toBe("1 to check");
  expect(said(["done"])).toBe("done");
});
