import { useState } from "react";

import { useCore } from "../core/CoreContext";
import {
  useChange,
  useEstimate,
  useLanguagesFrom,
  useLanguagesInto,
  useLocalModel,
  useModels,
  useSettings,
} from "../core/queries";
import type { Language, LookedAt, LookedAtFile, Model, PageReading } from "../core/types";
import { FirstSheet } from "../reader/FirstSheet";
import { Button } from "../shared/Button";
import { PixelIcon } from "../shared/PixelIcon";
import { Problem } from "../shared/Problem";
import { firstKnown, systemLanguages } from "../shared/languages";
import { ModelSelect } from "../shared/ModelSelect";
import { Segments } from "../shared/Segments";
import { Select } from "../shared/Select";
import { SheetPicture } from "../shared/SheetPicture";
import { useShortcut } from "../shared/useShortcut";
import { count, dollars } from "../shared/words";
import { FirstModel } from "./FirstModel";
import styles from "./ReadyForm.module.css";
import { Refused } from "./TranslatePage";

type Props = {
  looked: LookedAt;
  isOver: boolean;
  onAdd: () => void;
  onRemove: (path: string) => void;
  onStarted: (ids: string[]) => void;
  onSettings: () => void;
};

const READINGS: { value: PageReading; name: string }[] = [
  { value: "accurate", name: "Accurate" },
  { value: "fast", name: "Fast" },
];

export function ReadyForm({ looked, isOver, onAdd, onRemove, onStarted, onSettings }: Props) {
  const core = useCore();
  const { files } = looked;
  const { data: models = [] } = useModels();
  const { data: settings } = useSettings();
  const { data: languagesFrom = [] } = useLanguagesFrom();

  // What the user has chosen here; until then the best guess stands.
  const [chosenModel, setModel] = useState<string | null>(null);
  const [chosenFrom, setFrom] = useState<string | null>(null);
  const [chosenInto, setInto] = useState<string | null>(null);
  const [chosenReading, setReading] = useState<PageReading | null>(null);

  const canBeUsed = (id: string | null | undefined) =>
    models.some((model) => model.id === id && model.unavailable === null);
  const model =
    [chosenModel, settings?.lastModel].find(canBeUsed) ??
    models.find((known) => known.unavailable === null)?.id ??
    null;
  // Until one can be used, the languages of the first one stand for its own.
  const { data: languagesInto = [] } = useLanguagesInto(model ?? models[0]?.id ?? null);
  const detected = files[0]?.language ?? null;
  const from = chosenFrom ?? detected ?? "en";
  const wishes = [chosenInto, settings?.lastInto ?? null, ...systemLanguages()];
  const into = intoOf(wishes, from, languagesInto);

  const pageReading = chosenReading ?? settings?.lastPageReading ?? "accurate";

  const paths = files.map((file) => file.path);
  const { data: estimate } = useEstimate(paths, model);
  const { mutate: start, isPending, error } = useChange(core.start);
  const begin = () => {
    if (model === null || into === null) return;
    start({ files: paths, from, into, model, pageReading }, { onSuccess: onStarted });
  };
  useShortcut("Enter", begin);
  const chosen = models.find((known) => known.id === model);
  const { data: local } = useLocalModel();
  const canFetchOne = model === null && local?.download != null;

  return (
    <main className={`${styles.page} ${isOver ? styles.over : ""}`}>
      <div className={styles.columns}>
        <Files files={files} onRemove={onRemove} onAdd={onAdd} />
        <form
          className={styles.form}
          onSubmit={(event) => {
            event.preventDefault();
            begin();
          }}
        >
          <h1>{files.length === 1 ? files[0]?.name : count(files.length, "document")}</h1>
          <Refused looked={looked} />
          <div className={styles.languages}>
            <Select
              label="From"
              value={from}
              onChange={setFrom}
              choices={languagesFrom.map(({ code, name }) => ({
                value: code,
                name: code === detected ? `${name} (detected)` : name,
              }))}
            />
            <span className={styles.arrow}>
              <PixelIcon name="arrow" />
            </span>
            <Select
              label="Into"
              value={into ?? ""}
              onChange={setInto}
              choices={languagesInto
                .filter(({ code }) => code !== from)
                .map(({ code, name }) => ({ value: code, name }))}
            />
          </div>
          {canFetchOne ? (
            <FirstModel onSettings={onSettings} />
          ) : (
            <div className={styles.how}>
              <div className={styles.model}>
                <ModelSelect
                  label="Translate with"
                  models={models}
                  value={model}
                  onChange={setModel}
                />
                <div className={styles.underModel}>
                  <span className="small">{chosen ? placeOf(chosen) : models[0]?.unavailable}</span>
                  <Button look="quietLink" onClick={onSettings}>
                    Add a provider
                  </Button>
                </div>
              </div>
              {files.some((file) => file.hasReadingChoice) && (
                <Segments
                  isInForm
                  label="Read PDF pages"
                  value={pageReading}
                  choices={READINGS}
                  onChange={setReading}
                />
              )}
            </div>
          )}
          <Problem error={error} />
          <div className={styles.start}>
            <span className="small">{costOf(chosen, estimate?.dollars ?? null)}</span>
            <Button
              look="main"
              isLarge
              type="submit"
              disabled={isPending || model === null || into === null}
            >
              {isPending ? "Starting…" : "Translate"}
            </Button>
          </div>
        </form>
      </div>
    </main>
  );
}

/** The first wish that the model knows and that is not the language of the document itself. */
export function intoOf(
  wishes: (string | null)[],
  from: string,
  languages: Language[],
): string | null {
  return firstKnown(
    [...wishes, "en"],
    languages.filter(({ code }) => code !== from),
  );
}

function costOf(model: Model | undefined, price: number | null): string {
  if (!model || model.sendsTo === null) return "";
  return price === null ? "price unknown" : dollars(price);
}

function placeOf(model: Model): string {
  return model.sendsTo === null ? "on this computer" : `sent to ${model.sendsTo}`;
}

function Files({
  files,
  onRemove,
  onAdd,
}: {
  files: LookedAtFile[];
  onRemove: (path: string) => void;
  onAdd: () => void;
}) {
  const first = files[0];
  if (!first) return null;
  return (
    <section aria-label="Documents" className={styles.files}>
      {files.length === 1 ? (
        <>
          <FirstSheet key={first.path} file={first}>
            {(isComing) => (
              <SheetPicture
                texts={first.firstSheet}
                states={first.firstSheet.map(() => (isComing ? "waiting" : "done"))}
                isWide={first.fileType === "PowerPoint"}
              />
            )}
          </FirstSheet>
          <span className="small">{sizeOf(first)}</span>
        </>
      ) : (
        <ul className={styles.list}>
          {files.map((file) => (
            <li key={file.path}>
              <span className={styles.fileName}>{file.name}</span>
              <span className="small">{sizeOf(file)}</span>
              <button
                type="button"
                className={styles.removeOne}
                aria-label={`Take ${file.name} off the list`}
                onClick={() => onRemove(file.path)}
              >
                <PixelIcon name="remove" size={12} />
              </button>
            </li>
          ))}
        </ul>
      )}
      <div className={styles.links}>
        <Button look="quietLink" onClick={onAdd}>
          Add more
        </Button>
        {files.length === 1 && (
          <Button look="quietLink" onClick={() => onRemove(first.path)}>
            Remove
          </Button>
        )}
      </div>
    </section>
  );
}

/** How much there is to translate. Scanned pages take longer. */
export function sizeOf({ pages, picturePages, texts }: LookedAtFile): string {
  if (!pages) return count(texts, "text");
  const all = count(pages.count, pages.are === "pages" ? "page" : "slide");
  return picturePages > 0 ? `${all}, ${picturePages.toLocaleString("en")} scanned` : all;
}
