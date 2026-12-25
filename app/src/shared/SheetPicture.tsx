import { memo } from "react";

import type { TextState } from "../core/types";
import styles from "./SheetPicture.module.css";

const WIDTH = 100;
const HEIGHT = 131;
/** A slide is wider than it is high. */
const HEIGHT_OF_SLIDE = 60;
const MARGIN = 11;
/** How many letters fill a line of the drawing. */
const LETTERS = 85;

type Props = { texts: number[]; states: TextState[]; isWide?: boolean };

/**
 * A small picture of a page in which every group of lines is one real text of the document, as long as the text is. It
 * gets dark when the text is translated.
 */
export const SheetPicture = memo(
  function SheetPicture({ texts, states, isWide = false }: Props) {
    const height = isWide ? HEIGHT_OF_SLIDE : HEIGHT;
    const drawn = drawing(texts, states, height);
    return (
      <svg className={styles.sheet} viewBox={`0 0 ${WIDTH} ${height}`} aria-hidden="true">
        {[...drawn].map(([state, path]) => (
          <path key={state} className={styles[state]} d={path} />
        ))}
      </svg>
    );
  },
  (before, after) =>
    before.texts === after.texts &&
    before.states.length === after.states.length &&
    before.states.every((state, index) => state === after.states[index]),
);

/** One path for each state that occurs. */
export function drawing(
  texts: number[],
  states: TextState[],
  sheet = HEIGHT,
): Map<TextState, string> {
  const room = sheet - 2 * MARGIN;
  const linesOf = (letters: number) => Math.max(1, Math.ceil(letters / LETTERS));
  const rows = texts.reduce((sum, letters) => sum + linesOf(letters) + 0.7, 0);
  const pitch = Math.min(5.4, room / Math.max(rows, 1));
  const height = Math.max(pitch * 0.46, 0.35);

  const paths = new Map<TextState, string>();
  let top = MARGIN;
  texts.forEach((letters, index) => {
    const state = states[index] ?? "waiting";
    const lines = linesOf(letters);
    let path = paths.get(state) ?? "";
    for (let line = 0; line < lines; line += 1) {
      const filled = line < lines - 1 ? 1 : Math.max(0.12, (letters - line * LETTERS) / LETTERS);
      const width = filled * (WIDTH - 2 * MARGIN);
      path += `M${MARGIN} ${round(top)}h${round(width)}v${round(height)}h${round(-width)}z`;
      top += pitch;
    }
    top += pitch * 0.7;
    paths.set(state, path);
  });
  return paths;
}

function round(value: number): number {
  return Math.round(value * 100) / 100;
}
