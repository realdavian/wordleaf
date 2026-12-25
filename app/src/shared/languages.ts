import type { Language } from "../core/types";

/** The languages of the system in the user's order, by the codes of the engine. */
export function systemLanguages(names: readonly string[] = navigator.languages): string[] {
  return names.map((name) => {
    const { language, script } = new Intl.Locale(name).maximize();
    return language === "zh" && script === "Hant" ? "zh-Hant" : language;
  });
}

/** The first wish that there is, or none: a language is never guessed from its place in the alphabet. */
export function firstKnown(wishes: (string | null)[], languages: Language[]): string | null {
  return wishes.find((wish) => languages.some(({ code }) => code === wish)) ?? null;
}
