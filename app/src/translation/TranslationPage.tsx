import { useCore } from "../core/CoreContext";
import { useProgress, useReport, useTranslations } from "../core/queries";
import type { TextState, Translation } from "../core/types";
import { Sprout } from "../mascot/Sprout";
import { Button } from "../shared/Button";
import { PixelIcon } from "../shared/PixelIcon";
import { useFinishedFile } from "../shared/useFinishedFile";
import { useToldChange } from "../shared/useToldChange";
import { count, timeLeft } from "../shared/words";
import { barOfShare, ProgressBar } from "./ProgressBar";
import { SheetGrid } from "./SheetGrid";
import { StoppedPart } from "./StoppedPart";
import { ThingsToCheck } from "./ThingsToCheck";
import styles from "./TranslationPage.module.css";

type Props = {
  id: string;
  onRead: () => void;
  onLeave: () => void;
  onSettings: () => void;
};

/** One document: while it is translated, when it stands still, and when it is done. */
export function TranslationPage({ id, onRead, onLeave, onSettings }: Props) {
  const { data: translations } = useTranslations();
  const { data: progress } = useProgress(id);
  const { data: report = [] } = useReport(id);
  const translation = translations?.find((known) => known.id === id);

  if (!translations) return <main className={styles.page} aria-busy="true" />;
  if (!translation) {
    return (
      <main className={styles.page}>
        <h1>This translation is no longer there.</h1>
        <Button onClick={onLeave}>Go to the library</Button>
      </main>
    );
  }
  // The pages with their texts are there only when the document has been read.
  const isBeforeTexts = translation.state === "running" && progress?.sheets.length === 0;
  return (
    <main className={styles.page}>
      <header className={styles.head}>
        <div className={styles.about}>
          <div className={styles.names}>
            <h1>{translation.name}</h1>
            <span className="small">
              {translation.from.name} → {translation.into.name} · {translation.model.name}
            </span>
          </div>
          <div className={styles.progress}>
            <ProgressBar
              states={isBeforeTexts ? shareOf(translation) : (progress?.states ?? [])}
              label={sentence(translation)}
            />
            <span className={styles.sentence}>{sentence(translation)}</span>
          </div>
        </div>
        <Actions translation={translation} onRead={onRead} />
      </header>
      {translation.state === "stopped" && (
        <StoppedPart translation={translation} onLeave={onLeave} onSettings={onSettings} />
      )}
      <div className={styles.content}>
        <ThingsToCheck report={report} isDone={translation.state === "done"} />
        {isBeforeTexts && (
          <div className={styles.mascot}>
            <Sprout />
          </div>
        )}
        {progress && !isBeforeTexts && (
          <SheetGrid
            progress={progress}
            fileType={translation.fileType}
            isRunning={translation.state === "running"}
          />
        )}
      </div>
    </main>
  );
}

/** While the pages are looked at or read, `texts` counts pages. */
function shareOf({ texts, settled }: Translation): TextState[] {
  return texts > 0 ? barOfShare(settled / texts, true) : [];
}

/** How it stands, in a sentence. */
export function sentence(translation: Translation): string {
  const { state, doing, texts, settled, keptOriginal, secondsLeft } = translation;
  const translated = settled - keptOriginal;
  if (state === "done") {
    if (texts === 0) return "Done. No text was found to translate.";
    if (keptOriginal === 0) return `Done. ${count(texts, "text")} translated.`;
    return `Done. ${translated.toLocaleString("en")} of ${count(texts, "text")} translated.`;
  }
  const soFar = `${settled.toLocaleString("en")} of ${count(texts, "text")}`;
  if (state === "stopped") return texts === 0 ? "Not started yet" : soFar;
  switch (doing) {
    case "reading":
      return "Reading the document…";
    case "readingPictures":
      return texts === 0
        ? "Reading the scanned pages…"
        : `Reading the scanned pages, ${settled.toLocaleString("en")} of ${count(texts, "page")}`;
    case "lookingAtPages":
      return texts === 0
        ? "Looking at the pages…"
        : `Looking at the pages, ${settled.toLocaleString("en")} of ${texts.toLocaleString("en")}`;
    case "writing":
      return "Putting the translation in its place…";
    case "awaitingTheModel":
      return `${soFar} · waiting for the model’s first answer`;
    case "translating":
      return secondsLeft === null ? soFar : `${soFar} · ${timeLeft(secondsLeft)}`;
    default:
      return "Waiting for the document before it";
  }
}

function Actions({ translation, onRead }: { translation: Translation; onRead: () => void }) {
  const core = useCore();
  const pause = useToldChange(core.pause);
  const file = useFinishedFile(translation);
  const { id, state } = translation;

  return (
    <div className={styles.actions}>
      {state === "running" || state === "waiting" ? (
        <Button onClick={() => pause.mutate(id)} disabled={pause.isPending}>
          <PixelIcon name="pause" />
          Pause
        </Button>
      ) : state === "done" ? (
        <>
          <Button onClick={file.saveCopy}>Save a copy…</Button>
          <Button onClick={file.showInFolder}>Show in folder</Button>
          <Button onClick={file.open}>Open</Button>
          <Button look="main" onClick={onRead}>
            View
          </Button>
        </>
      ) : null}
    </div>
  );
}
