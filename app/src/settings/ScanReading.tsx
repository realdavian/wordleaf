import { useCore } from "../core/CoreContext";
import { useSettings } from "../core/queries";
import { InfoTip } from "../shared/InfoTip";
import { Select } from "../shared/Select";
import { useToldChange } from "../shared/useToldChange";
import { Row } from "./Row";
import styles from "./SettingsPage.module.css";

const NAME = "Read scans with";

/** What reads text in pictures. Where there is only one, there is nothing to set. */
export function ScanReading() {
  const core = useCore();
  const { data } = useSettings();
  const save = useToldChange(core.saveTextRecogniser);
  if (!data || data.textRecogniser === null || data.textRecognisers.length < 2) return null;
  return (
    <Row
      name={NAME}
      info={
        <InfoTip label="How Apple Vision and PaddleOCR differ">
          <p>Apple Vision is faster.</p>
          <p>PaddleOCR reads more languages.</p>
        </InfoTip>
      }
      control={
        <div className={styles.menu}>
          <Select
            label={NAME}
            isLabelHidden
            value={data.textRecogniser}
            onChange={(id) => save.mutate(id)}
            choices={data.textRecognisers.map(({ id, name }) => ({ value: id, name }))}
          />
        </div>
      }
    />
  );
}
