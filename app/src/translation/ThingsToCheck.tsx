import type { ReportedText } from "../core/types";
import { count } from "../shared/words";
import styles from "./ThingsToCheck.module.css";

const GROUPS = [
  { outcome: "keptOriginal", one: "text kept its original", many: "texts kept their original" },
  { outcome: "worthChecking", one: "text worth checking", many: "texts worth checking" },
  { outcome: "lostFormatting", one: "text lost formatting", many: "texts lost formatting" },
] as const;

/** The same as in the line of signs that shows how far the document is. */
const SIGNS = { keptOriginal: "o", worthChecking: "!", lostFormatting: "~" };

/** Every text of which there is something to tell, with its place and the reason. */
export function ThingsToCheck({ report, isDone }: { report: ReportedText[]; isDone: boolean }) {
  if (report.length === 0) return null;
  return (
    <section aria-label="Things to check" className={styles.part}>
      {GROUPS.map(({ outcome, one, many }) => {
        const texts = report.filter((text) => text.outcome === outcome);
        if (texts.length === 0) return null;
        return (
          <details key={outcome} data-outcome={outcome} open={isDone && texts.length <= 5}>
            <summary>
              <span className={styles.sign} aria-hidden="true">
                {SIGNS[outcome]}
              </span>{" "}
              {count(texts.length, one, many)}
            </summary>
            <ul>
              {texts.map((text, index) => (
                <li key={index}>
                  <span className="small">{text.place}</span>
                  <span>{text.reason}</span>
                </li>
              ))}
            </ul>
          </details>
        );
      })}
    </section>
  );
}
