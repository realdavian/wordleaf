import { useEffect, useRef, useState } from "react";

import { useCore } from "../core/CoreContext";
import { useGlossary, useLanguagesFrom, useSettings } from "../core/queries";
import type { Language } from "../core/types";
import { firstKnown, systemLanguages } from "../shared/languages";
import { Select } from "../shared/Select";
import { useToldChange } from "../shared/useToldChange";
import { Group, Row } from "./Row";
import styles from "./SettingsPage.module.css";

/** So long after the last letter what was typed is saved, in milliseconds. */
const PAUSE = 1000;

/** The user's own words for terms, for one language at a time. */
export function Words() {
  const { data: settings } = useSettings();
  // Every language the app knows: words can be written before there is a model for it.
  const { data: languages = [] } = useLanguagesFrom();
  const [chosen, setChosen] = useState<string | null>(null);
  const wishes = [settings?.lastInto ?? null, ...systemLanguages(), "en"];
  const into = chosen ?? firstKnown(wishes, languages);
  const language = languages.find(({ code }) => code === into);
  return (
    <Group title="Your words">
      <Row
        name="Terms for translations into"
        control={
          <div className={styles.menu}>
            <Select
              label="Terms for translations into"
              isLabelHidden
              value={into ?? ""}
              onChange={setChosen}
              choices={languages.map(({ code, name }) => ({ value: code, name }))}
            />
          </div>
        }
      >
        {language && <WordsField key={language.code} language={language} />}
      </Row>
    </Group>
  );
}

type Saving = { text: string; isLeft: boolean };

/** Saves by itself: in a pause of the typing, and when the user leaves it, which is told. */
function WordsField({ language: { code, name } }: { language: Language }) {
  const core = useCore();
  const { data: saved } = useGlossary(code);
  const [typed, setTyped] = useState<string | null>(null);
  const before = useRef<string | null>(null);
  const unsaved = useRef<string | null>(null);
  const { mutate: save } = useToldChange(
    async ({ text }: Saving) => {
      await core.saveGlossary(code, text);
      if (unsaved.current === text) unsaved.current = null;
    },
    (_, { isLeft }) => (isLeft ? `Your words for ${name} are saved.` : null),
  );
  useEffect(() => {
    if (typed === null || unsaved.current === null) return;
    const timer = setTimeout(() => save({ text: typed, isLeft: false }), PAUSE);
    return () => clearTimeout(timer);
  }, [typed, save]);
  useEffect(
    // The page can go before the field is left, as when a file is opened with the app.
    () => () => {
      if (unsaved.current !== null) save({ text: unsaved.current, isLeft: true });
    },
    [save],
  );
  if (saved === undefined) return null;
  const text = typed ?? saved;
  return (
    <textarea
      className={styles.words}
      aria-label={`Your words for ${name}`}
      value={text}
      spellCheck={false}
      placeholder={"pump = Pumpe\nWordleaf = Wordleaf"}
      onFocus={() => {
        before.current = text;
      }}
      onChange={(event) => {
        unsaved.current = event.target.value;
        setTyped(event.target.value);
      }}
      onBlur={() => {
        if (before.current !== null && before.current !== text) save({ text, isLeft: true });
        before.current = null;
      }}
    />
  );
}
