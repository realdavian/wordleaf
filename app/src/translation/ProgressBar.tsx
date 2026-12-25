import type { TextState } from "../core/types";
import styles from "./ProgressBar.module.css";

const CELLS = 32;
const SIGNS: Record<TextState, string> = {
  done: "#",
  worthChecking: "!",
  keptOriginal: "o",
  working: "=",
  waiting: ".",
};

/** The document from its beginning to its end as a line of signs, so that it shows where the work is. */
export function ProgressBar({ states, label }: { states: TextState[]; label: string }) {
  const settled = states.filter((state) => state !== "waiting" && state !== "working").length;
  return (
    <span
      role="progressbar"
      aria-label="Progress"
      aria-valuemin={0}
      aria-valuemax={states.length}
      aria-valuenow={settled}
      aria-valuetext={label}
      className={styles.bar}
    >
      <span aria-hidden="true">
        [
        {cells(states).map((state, index) => (
          <span key={index} className={styles[state]}>
            {SIGNS[state]}
          </span>
        ))}
        ]
      </span>
    </span>
  );
}

/** For work that is one piece: this much of it is done. */
export function barOfShare(share: number, isRunning: boolean): TextState[] {
  const done = Math.floor(share * CELLS);
  return Array.from({ length: CELLS }, (_, cell) => {
    if (cell < done) return "done";
    return isRunning && cell === done ? "working" : "waiting";
  });
}

/** Each cell stands for an equal share of the texts. What needs the user's eye shows before anything else. */
export function cells(states: TextState[]): TextState[] {
  if (states.length === 0) return Array.from({ length: CELLS }, () => "waiting");
  return Array.from({ length: CELLS }, (_, cell) => {
    const from = Math.floor((cell * states.length) / CELLS);
    const to = Math.max(from + 1, Math.floor(((cell + 1) * states.length) / CELLS));
    const share = states.slice(from, to);
    if (share.includes("keptOriginal")) return "keptOriginal";
    if (share.every((state) => state === "waiting")) return "waiting";
    if (share.some((state) => state === "waiting" || state === "working")) return "working";
    return share.includes("worthChecking") ? "worthChecking" : "done";
  });
}
