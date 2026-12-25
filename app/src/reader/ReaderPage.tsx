import { useEffect, useState } from "react";

import { useCore } from "../core/CoreContext";
import type { Side, Translation } from "../core/types";
import { Button } from "../shared/Button";
import { PixelIcon } from "../shared/PixelIcon";
import { Segments } from "../shared/Segments";
import { useFinishedFile } from "../shared/useFinishedFile";
import { DocumentPane, type Place } from "./DocumentPane";
import type { IReadableDocument } from "./IReadableDocument";
import { openDocument } from "./openDocument";
import styles from "./ReaderPage.module.css";

type Opened = { side: Side; document: IReadableDocument };

const ZOOMS = [0.5, 0.75, 1, 1.25, 1.5, 2, 3];
const PARTS: Record<string, string> = { PDF: "Page", PowerPoint: "Slide" };

/** What was chosen last, for as long as the app runs. */
let isSideBySide = true;

/** The finished document in the window, alone or beside its original. */
export function ReaderPage({
  translation,
  onLeave,
}: {
  translation: Translation;
  onLeave: () => void;
}) {
  const [both, setBoth] = useState(isSideBySide);
  const [zoom, setZoom] = useState(1);
  const [parts, setParts] = useState(0);
  const [moved, setMoved] = useState<(Place & { side: Side }) | null>(null);
  const file = useFinishedFile(translation);
  const translated = useDocument(translation, "translated", true);
  const original = useDocument(translation, "original", both);
  const { fileType, name } = translation;

  const choose = (side: boolean) => {
    isSideBySide = side;
    setBoth(side);
  };
  const step = (by: number) => setZoom((now) => ZOOMS[ZOOMS.indexOf(now) + by] ?? now);
  const pane = (side: Side, { document, problem }: ReturnType<typeof useDocument>) => {
    const label = side === "original" ? "Original" : "Translation";
    if (problem) {
      return (
        <div className={styles.empty} role="region" aria-label={label}>
          <p>{problem}</p>
          <Button onClick={file.open}>Open the translation in its own app</Button>
        </div>
      );
    }
    if (!document) return <div className={styles.empty} aria-busy="true" aria-label={label} />;
    return (
      <DocumentPane
        key={side}
        document={document}
        label={label}
        zoom={zoom}
        place={moved}
        isPlaceOwn={moved?.side === side}
        {...(side === "translated" ? { onShown: setParts } : {})}
        onMove={(place) => setMoved({ ...place, side })}
      />
    );
  };
  const part = PARTS[fileType];

  return (
    <main className={styles.page}>
      <header className={styles.head}>
        <Button look="quietLink" onClick={onLeave}>
          <PixelIcon name="back" />
          Back
        </Button>
        <h1>{name}</h1>
        {part && parts > 0 && (
          <span className="small">
            {part} {Math.min(parts, Math.max(1, moved?.part ?? 1))} of {parts}
          </span>
        )}
        <Segments
          label="What is shown"
          value={both ? "both" : "translated"}
          choices={[
            { value: "translated", name: "Translation" },
            { value: "both", name: "Side by side" },
          ]}
          onChange={(shown) => choose(shown === "both")}
        />
        <div className={styles.sizes} role="group" aria-label="Size">
          <button
            type="button"
            aria-label="Smaller"
            disabled={zoom === ZOOMS[0]}
            onClick={() => step(-1)}
          >
            −
          </button>
          <button type="button" onClick={() => setZoom(1)} aria-label="Usual size">
            {Math.round(zoom * 100)}%
          </button>
          <button
            type="button"
            aria-label="Larger"
            disabled={zoom === ZOOMS.at(-1)}
            onClick={() => step(1)}
          >
            +
          </button>
        </div>
        <Button onClick={file.open}>Open in its app</Button>
      </header>
      <div className={styles.panes}>
        {both && pane("original", original)}
        {pane("translated", translated)}
      </div>
    </main>
  );
}

function useDocument(
  { id, fileType }: Translation,
  side: Side,
  isWanted: boolean,
): { document: IReadableDocument | null; problem: string | null } {
  const core = useCore();
  const [opened, setOpened] = useState<Opened | null>(null);
  const [problem, setProblem] = useState<string | null>(null);
  useEffect(() => {
    if (!isWanted) return;
    let isLeft = false;
    let document: IReadableDocument | null = null;
    core
      .document(id, side)
      .then((content) => openDocument(fileType, new Uint8Array(content)))
      .then((ready) => {
        if (isLeft) {
          ready.close();
          return;
        }
        document = ready;
        setOpened({ side, document: ready });
      })
      .catch((error: unknown) => {
        if (isLeft) return;
        const why = error instanceof Error && error.message.endsWith(".") ? error.message : null;
        setProblem(why ?? "This file cannot be shown here.");
      });
    return () => {
      isLeft = true;
      setOpened(null);
      setProblem(null);
      document?.close();
    };
  }, [core, id, fileType, side, isWanted]);
  return { document: opened?.document ?? null, problem };
}
