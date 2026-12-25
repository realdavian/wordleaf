import { useCallback, useEffect, useState } from "react";

import { useCore } from "../core/CoreContext";
import { useChange, useTranslations } from "../core/queries";
import type { LookedAt } from "../core/types";
import { Button } from "../shared/Button";
import { Problem } from "../shared/Problem";
import { useShortcut } from "../shared/useShortcut";
import { day } from "../shared/words";
import { Background } from "./Background";
import { DropZone } from "./DropZone";
import { FirstModel } from "./FirstModel";
import { ReadyForm } from "./ReadyForm";
import styles from "./TranslatePage.module.css";

type Props = {
  /** Files that were opened with the app from outside. */
  opened: string[];
  onOpenedTaken: () => void;
  onStarted: (ids: string[]) => void;
  onOpen: (id: string) => void;
  onSettings: () => void;
};

const NOTHING: LookedAt = { files: [], refused: [] };

export function TranslatePage({ opened, onOpenedTaken, onStarted, onOpen, onSettings }: Props) {
  const core = useCore();
  const [looked, setLooked] = useState<LookedAt>(NOTHING);
  const [isOver, setIsOver] = useState(false);
  const { mutate: lookAt, isPending, error } = useChange(core.lookAt);

  const add = useCallback(
    (files: string[]) => {
      if (files.length === 0) return;
      lookAt(files, { onSuccess: (more) => setLooked((before) => together(before, more)) });
    },
    [lookAt],
  );
  useEffect(() => core.onDrop(add, setIsOver), [core, add]);
  useEffect(() => {
    if (opened.length === 0) return;
    add(opened);
    onOpenedTaken();
  }, [opened, add, onOpenedTaken]);

  const choose = useCallback(() => {
    void core.chooseFiles().then(add);
  }, [core, add]);
  useShortcut("o", choose);

  if (looked.files.length > 0) {
    return (
      <ReadyForm
        looked={looked}
        isOver={isOver}
        onAdd={choose}
        onRemove={(path) =>
          setLooked(({ files, refused }) => ({
            files: files.filter((file) => file.path !== path),
            refused,
          }))
        }
        onStarted={onStarted}
        onSettings={onSettings}
      />
    );
  }
  return (
    <>
      <Background />
      <main className={styles.page}>
        <h1 className="visually-hidden">Translate a document</h1>
        <DropZone isOver={isOver} isLooking={isPending} onChoose={choose} />
        <div className={styles.below}>
          <Problem error={error} />
          <Refused looked={looked} />
          <FirstModel onSettings={onSettings} />
          <Recent onOpen={onOpen} />
        </div>
      </main>
    </>
  );
}

function together(before: LookedAt, more: LookedAt): LookedAt {
  const isNew = ({ path }: { path: string }) => !before.files.some((file) => file.path === path);
  return { files: [...before.files, ...more.files.filter(isNew)], refused: more.refused };
}

/** The files that cannot be translated, and why. */
export function Refused({ looked }: { looked: LookedAt }) {
  if (looked.refused.length === 0) return null;
  return (
    <ul className={styles.refused} role="alert">
      {looked.refused.map((file) => (
        <li key={file.path}>
          <strong>{file.name}</strong> {file.why}
        </li>
      ))}
    </ul>
  );
}

function Recent({ onOpen }: { onOpen: (id: string) => void }) {
  const { data } = useTranslations();
  const recent = [...(data ?? [])].reverse().slice(0, 3);
  if (recent.length === 0) return null;
  return (
    <section aria-label="Recent" className={styles.recent}>
      <h2 className="label">Recent</h2>
      <ul className={styles.cards}>
        {recent.map((translation) => (
          <li key={translation.id}>
            <Button className={styles.card ?? ""} onClick={() => onOpen(translation.id)}>
              <span className={styles.cardName}>{translation.name}</span>
              <span className="small">
                {`${translation.from.code} → ${translation.into.code}`.toUpperCase()} ·{" "}
                {day(translation.startedAt)}
              </span>
            </Button>
          </li>
        ))}
      </ul>
    </section>
  );
}
