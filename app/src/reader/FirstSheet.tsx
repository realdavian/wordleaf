import { type ReactNode, useEffect, useRef, useState } from "react";

import { useCore } from "../core/CoreContext";
import type { LookedAtFile } from "../core/types";
import styles from "./FirstSheet.module.css";
import type { IReadableDocument } from "./IReadableDocument";
import { openDocument } from "./openDocument";
import look from "./paneLook.css?inline";

/** What draws Word files draws all pages at once, which takes too long for a book. */
const MOST_TEXTS = 800;

type Shown = { picture: string } | { document: IReadableDocument };

/** The first page or slide of a file as it is. `children` is shown until it is there, and when it cannot be drawn. */
export function FirstSheet({
  file: { path, fileType, texts, name },
  children,
}: {
  file: LookedAtFile;
  children: (isComing: boolean) => ReactNode;
}) {
  const core = useCore();
  const [shown, setShown] = useState<Shown | null>(null);
  const isTooLong = fileType === "Word" && texts > MOST_TEXTS;
  const [hasFailed, setHasFailed] = useState(isTooLong);

  useEffect(() => {
    if (isTooLong) return;
    const leaving = new AbortController();
    const isLeft = () => leaving.signal.aborted;
    const show = async () => {
      const content = await core.firstSheet(path);
      if (isLeft()) return;
      const made = await drawable(fileType, content);
      if (isLeft()) {
        giveBack(made);
        return;
      }
      leaving.signal.addEventListener("abort", () => giveBack(made));
      setShown(made);
    };
    show().catch(() => {
      if (!isLeft()) setHasFailed(true);
    });
    return () => leaving.abort();
  }, [core, path, fileType, isTooLong]);

  if (hasFailed || !shown) return children(!hasFailed);
  const label = `First ${fileType === "PowerPoint" ? "slide" : "page"} of ${name}`;
  if ("picture" in shown) {
    return (
      <img
        className={styles.sheet}
        src={shown.picture}
        alt={label}
        onError={() => setHasFailed(true)}
      />
    );
  }
  return (
    <DrawnSheet document={shown.document} label={label} onFailure={() => setHasFailed(true)} />
  );
}

async function drawable(fileType: string, content: ArrayBuffer): Promise<Shown> {
  if (fileType !== "PDF") {
    return { document: await openDocument(fileType, new Uint8Array(content)) };
  }
  return { picture: URL.createObjectURL(new Blob([content], { type: "image/png" })) };
}

function giveBack(shown: Shown) {
  if ("picture" in shown) URL.revokeObjectURL(shown.picture);
  else shown.document.close();
}

/** In a shadow tree of its own, as in the pane that shows whole documents. */
function DrawnSheet({
  document: shown,
  label,
  onFailure,
}: {
  document: IReadableDocument;
  label: string;
  onFailure: () => void;
}) {
  const host = useRef<HTMLDivElement>(null);

  useEffect(() => {
    const box = host.current;
    if (!box) return;
    const root = box.shadowRoot ?? box.attachShadow({ mode: "open" });
    const sheet = new CSSStyleSheet();
    sheet.replaceSync(look);
    root.adoptedStyleSheets = [sheet];
    const column = window.document.createElement("div");
    column.className = "column only-first";
    root.replaceChildren(column);
    try {
      shown.show(column, box.clientWidth);
    } catch {
      onFailure();
    }
    // `onFailure` is another function each time, but does the same.
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [shown]);

  return (
    <div ref={host} className={`${styles.sheet} ${styles.drawn}`} role="img" aria-label={label} />
  );
}
