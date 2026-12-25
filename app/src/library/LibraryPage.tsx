import { useCore } from "../core/CoreContext";
import { useTranslations } from "../core/queries";
import type { Translation } from "../core/types";
import { Button } from "../shared/Button";
import { PixelIcon } from "../shared/PixelIcon";
import { Problem } from "../shared/Problem";
import { useToldChange } from "../shared/useToldChange";
import { count, day } from "../shared/words";
import styles from "./LibraryPage.module.css";

type Props = { onOpen: (id: string) => void; onNew: () => void };

export function LibraryPage({ onOpen, onNew }: Props) {
  const core = useCore();
  const { data, error } = useTranslations();
  const remove = useToldChange(({ id }: Translation) => core.remove(id));
  const translations = inOrder(data ?? []);
  const interrupted = translations.filter(wasInterrupted);
  const resumeAll = useToldChange(async () => {
    for (const { id, model } of [...interrupted].reverse()) {
      await core.resume(id, model.id, false);
    }
  });

  if (data && translations.length === 0) {
    return (
      <main className={styles.empty}>
        <h1>No translations yet</h1>
        <Button look="main" onClick={onNew}>
          Translate a document
        </Button>
      </main>
    );
  }
  return (
    <main className={styles.page}>
      <h1 className="visually-hidden">Library</h1>
      <Problem error={error} />
      {interrupted.length > 1 && (
        <section aria-label="Interrupted" className={styles.interrupted}>
          <p>{count(interrupted.length, "document")} were interrupted.</p>
          <Button
            look="main"
            disabled={resumeAll.isPending}
            onClick={() => resumeAll.mutate(undefined)}
          >
            Resume all
          </Button>
        </section>
      )}
      <ul className={styles.list}>
        {translations.map((translation) => (
          <li key={translation.id} className={styles.row}>
            <button type="button" className={styles.open} onClick={() => onOpen(translation.id)}>
              <span className={styles.name}>{translation.name}</span>
              <span className="small">
                {translation.from.name} → {translation.into.name}
              </span>
              <span className="small">{translation.model.name}</span>
              <span className={styles.state} data-look={lookOf(translation)}>
                {stateInWords(translation)}
              </span>
              <span className="small">{day(translation.startedAt)}</span>
            </button>
            {translation.state === "done" && (
              <button
                type="button"
                className={styles.remove}
                aria-label={`Remove ${translation.name} from the library; the finished file stays`}
                title="Remove from the library. The finished file stays."
                onClick={() => remove.mutate(translation)}
              >
                <PixelIcon name="remove" size={12} />
              </button>
            )}
          </li>
        ))}
      </ul>
    </main>
  );
}

/** What runs, then what waits in the order of its turns, then the others from the newest to the oldest. */
export function inOrder(oldestFirst: Translation[]): Translation[] {
  const are = (state: Translation["state"]) =>
    oldestFirst.filter((translation) => translation.state === state);
  const others = oldestFirst.filter(({ state }) => state === "stopped" || state === "done");
  return [...are("running"), ...are("waiting"), ...others.reverse()];
}

/** Not paused by the user, and nothing has to be done but to go on. */
function wasInterrupted({ state, stop }: Translation): boolean {
  return state === "stopped" && stop?.action === "resume" && !stop.wasAskedFor;
}

/** How far one that runs has come, in a word. */
export function progressInWords({ doing, settled, texts }: Translation): string {
  if (doing === "writing") return "finishing";
  return texts === 0 ? "reading" : `${Math.floor((100 * settled) / texts)}%`;
}

export function stateInWords(translation: Translation): string {
  const { state, keptOriginal, worthChecking, stop } = translation;
  if (state === "waiting") return "waiting";
  if (state === "running") return progressInWords(translation);
  if (state === "stopped") return stop?.wasAskedFor === false ? "needs you" : "paused";
  const toCheck = keptOriginal + worthChecking;
  return toCheck === 0 ? "done" : `done, ${count(toCheck, "text")} to check`;
}

function lookOf({ state, stop }: Translation): string {
  if (state === "stopped") return stop?.wasAskedFor === false ? "attention" : "quiet";
  return state === "running" ? "busy" : "quiet";
}
