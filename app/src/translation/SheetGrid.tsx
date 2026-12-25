import { useMemo } from "react";

import type { Progress, Sheet, TextState } from "../core/types";
import { SheetPicture } from "../shared/SheetPicture";
import styles from "./SheetGrid.module.css";

const NAMES: Record<string, string> = { PDF: "Page", PowerPoint: "Slide" };

/** Every sheet of the document, filling in as its texts are translated. */
export function SheetGrid({
  progress,
  fileType,
  isRunning,
}: {
  progress: Progress;
  fileType: string;
  isRunning: boolean;
}) {
  const sheets = useMemo(() => withStates(progress), [progress]);
  const isWide = fileType === "PowerPoint";
  return (
    <ol
      className={`${styles.grid} ${isWide ? styles.wide : ""}`}
      aria-label="Pages of the document"
    >
      {sheets.map(({ sheet, states }) => {
        const said = stateOf(states, isRunning);
        return (
          <li
            key={sheet.name}
            className={styles.item}
            aria-label={`${NAMES[fileType] ?? "Part"} ${sheet.name}: ${said.words}`}
          >
            <SheetPicture texts={sheet.texts} states={states} isWide={isWide} />
            <span className={styles.name} data-look={said.look} aria-hidden="true">
              <span>{sheet.name}</span> {said.isSeen ? "" : said.words}
            </span>
          </li>
        );
      })}
    </ol>
  );
}

function withStates({ sheets, states }: Progress): { sheet: Sheet; states: TextState[] }[] {
  let before = 0;
  return sheets.map((sheet) => {
    const from = before;
    before += sheet.texts.length;
    return { sheet, states: states.slice(from, before) };
  });
}

type Said = {
  words: string;
  look: string;
  /** The picture of the sheet shows it already: all its lines are dark, or all are pale. */
  isSeen?: boolean;
};

/** How a sheet stands. */
export function stateOf(states: TextState[], isRunning: boolean): Said {
  const number = (state: TextState) => states.filter((known) => known === state).length;
  const kept = number("keptOriginal");
  if (states.length === 0) return { words: "stays as it is", look: "quiet" };
  if (number("waiting") === states.length) return { words: "waiting", look: "quiet", isSeen: true };
  if (number("waiting") + number("working") > 0) {
    return isRunning ? { words: "translating", look: "busy" } : { words: "begun", look: "quiet" };
  }
  if (kept === states.length) return { words: "original", look: "original" };
  if (kept > 0) return { words: `${kept} original`, look: "original" };
  const check = number("worthChecking");
  if (check > 0) return { words: `${check} to check`, look: "check" };
  return { words: "done", look: "quiet", isSeen: true };
}
