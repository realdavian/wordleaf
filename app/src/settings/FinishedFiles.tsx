import { useCore } from "../core/CoreContext";
import { useSettings } from "../core/queries";
import { Select } from "../shared/Select";
import { useToldChange } from "../shared/useToldChange";
import { Row } from "./Row";
import styles from "./SettingsPage.module.css";

const BESIDE = "beside";
const CHOOSE = "choose";

export function FinishedFiles() {
  const core = useCore();
  const { data } = useSettings();
  const save = useToldChange(async (choice: string) => {
    const folder = choice === CHOOSE ? await core.chooseFolder() : null;
    // The user has closed the system's window without a choice.
    if (choice === CHOOSE && folder === null) return;
    await core.saveOutputFolder(folder);
  });
  if (!data) return null;
  const { outputFolder } = data;
  return (
    <Row
      name="Save finished files"
      control={
        <div className={styles.menu} title={outputFolder ?? undefined}>
          <Select
            label="Save finished files"
            isLabelHidden
            value={outputFolder ?? BESIDE}
            onChange={(choice) => choice !== outputFolder && save.mutate(choice)}
            choices={[
              { value: BESIDE, name: "Beside the original" },
              ...(outputFolder === null
                ? []
                : [{ value: outputFolder, name: lastPart(outputFolder) }]),
              { value: CHOOSE, name: "Choose a folder…" },
            ]}
          />
        </div>
      }
    />
  );
}

function lastPart(folder: string): string {
  return folder.split(/[\\/]/).filter(Boolean).at(-1) ?? folder;
}
