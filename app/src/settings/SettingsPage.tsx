import { useSettings } from "../core/queries";
import { Problem } from "../shared/Problem";
import { Appearance } from "./Appearance";
import { FinderAction } from "./FinderAction";
import { FinishedFiles } from "./FinishedFiles";
import { Licences } from "./Licences";
import { Models } from "./Models";
import { Notifications } from "./Notifications";
import { Group } from "./Row";
import { ScanReading } from "./ScanReading";
import styles from "./SettingsPage.module.css";
import { Warnings } from "./Warnings";
import { Words } from "./Words";

/** Every setting works at once and is saved by itself, but for a model of the user's own, whose parts belong together. */
export function SettingsPage() {
  const { error } = useSettings();
  return (
    <main className={styles.page}>
      <h1 className="visually-hidden">Settings</h1>
      {error ? <Problem error={error} /> : <All />}
    </main>
  );
}

function All() {
  return (
    <>
      <Group title="General">
        <Appearance />
        <Notifications />
        <FinishedFiles />
        <ScanReading />
        <FinderAction />
      </Group>
      <Models />
      <Words />
      <Warnings />
      <Group title="About">
        <Licences />
      </Group>
    </>
  );
}
