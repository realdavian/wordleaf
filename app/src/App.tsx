import { useEffect, useState } from "react";

import styles from "./App.module.css";
import { useCore } from "./core/CoreContext";
import { useChangesFromTheEngine, useLocalModel, useTranslations } from "./core/queries";
import { LibraryPage, progressInWords } from "./library/LibraryPage";
import { ReaderPage } from "./reader/ReaderPage";
import { SettingsPage } from "./settings/SettingsPage";
import { ErrorBoundary } from "./shared/ErrorBoundary";
import { type IconName, PixelIcon } from "./shared/PixelIcon";
import { Toasts, useToast } from "./shared/Toasts";
import { TranslatePage } from "./translate/TranslatePage";
import { TranslationPage } from "./translation/TranslationPage";

type Section = "translate" | "library" | "settings";
type Place = { section: Section; translation: string | null; isReading?: boolean };

const SECTIONS: { section: Section; name: string; icon: IconName }[] = [
  { section: "translate", name: "Translate", icon: "translate" },
  { section: "library", name: "Library", icon: "library" },
  { section: "settings", name: "Settings", icon: "settings" },
];

export function App() {
  return (
    <Toasts>
      <Window />
    </Toasts>
  );
}

function Window() {
  const [place, setPlace] = useState<Place>({ section: "translate", translation: null });
  useChangesFromTheEngine();
  const show = (section: Section) => setPlace({ section, translation: null });
  const showTranslation = (translation: string) => setPlace({ section: "library", translation });

  const core = useCore();
  const [opened, setOpened] = useState<string[]>([]);
  useEffect(
    () =>
      core.onOpened((files) => {
        setPlace({ section: "translate", translation: null });
        setOpened(files);
      }),
    [core],
  );
  useEffect(
    () => core.onShow((translation) => setPlace({ section: "library", translation })),
    [core],
  );
  const toast = useToast();
  useEffect(
    () =>
      core.onEnded(({ title, body, isGood, translation }) => {
        // The page of this translation shows it already.
        if (translation !== null && translation === place.translation) return;
        toast({
          text: isGood ? `${title}.` : `${title}. ${body}`,
          isProblem: !isGood,
          action: { name: "Show", run: () => setPlace({ section: "library", translation }) },
        });
      }),
    [core, toast, place.translation],
  );

  useEffect(
    () =>
      core.onLocalModelEnded(({ title, body, isGood }) => {
        if (isGood) toast({ text: `${title}.` });
        // The settings show it already.
        else if (place.section !== "settings")
          toast({
            text: `${title}. ${body}`,
            isProblem: true,
            action: {
              name: "Show",
              run: () => setPlace({ section: "settings", translation: null }),
            },
          });
      }),
    [core, toast, place.section],
  );

  return (
    <div className={styles.window}>
      <header className={styles.header} data-tauri-drag-region>
        <nav aria-label="Sections" className={styles.sections}>
          {SECTIONS.map(({ section, name, icon }) => (
            <button
              key={section}
              type="button"
              className={styles.section}
              aria-current={place.section === section ? "page" : undefined}
              onClick={() => show(section)}
            >
              <PixelIcon name={icon} />
              {name}
            </button>
          ))}
        </nav>
        <Running onOpen={showTranslation} onSettings={() => show("settings")} />
      </header>
      <ErrorBoundary key={`${place.section} ${place.translation ?? ""}`}>
        {place.translation !== null && place.isReading ? (
          <Reading id={place.translation} onLeave={showTranslation} />
        ) : place.translation !== null ? (
          <TranslationPage
            id={place.translation}
            onRead={() => setPlace({ ...place, isReading: true })}
            onLeave={() => show("library")}
            onSettings={() => show("settings")}
          />
        ) : place.section === "translate" ? (
          <TranslatePage
            opened={opened}
            onOpenedTaken={() => setOpened([])}
            onStarted={(ids) => {
              const only = ids.length === 1 ? ids[0] : undefined;
              if (only) showTranslation(only);
              else show("library");
            }}
            onOpen={showTranslation}
            onSettings={() => show("settings")}
          />
        ) : place.section === "library" ? (
          <LibraryPage onOpen={showTranslation} onNew={() => show("translate")} />
        ) : (
          <SettingsPage />
        )}
      </ErrorBoundary>
    </div>
  );
}

function Reading({ id, onLeave }: { id: string; onLeave: (id: string) => void }) {
  const { data } = useTranslations();
  const translation = data?.find((known) => known.id === id);
  return translation ? <ReaderPage translation={translation} onLeave={() => onLeave(id)} /> : null;
}

/** What is being translated or fetched, from wherever the user is. */
function Running({ onOpen, onSettings }: { onOpen: (id: string) => void; onSettings: () => void }) {
  const { data } = useTranslations();
  const { data: local } = useLocalModel();
  const running = data?.find((translation) => translation.state === "running");
  const download = local?.download;
  const [name, progress, open] = running
    ? [running.name, progressInWords(running), () => onOpen(running.id)]
    : local && download?.isRunning
      ? [local.name, `${Math.floor((100 * download.fetched) / download.size)}%`, onSettings]
      : [];
  if (open === undefined) return null;
  return (
    <button
      type="button"
      className={styles.running}
      aria-label={`${name} ${progress}`}
      onClick={open}
    >
      <span className={styles.dot} aria-hidden="true" />
      <span className={styles.runningName}>{name}</span>
      <span>{progress}</span>
    </button>
  );
}
