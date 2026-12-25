import { useCore } from "../core/CoreContext";
import { useNotificationsAllowed, useSettings } from "../core/queries";
import { Button } from "../shared/Button";
import { Switch } from "../shared/Switch";
import { useToldChange } from "../shared/useToldChange";
import { Row } from "./Row";
import styles from "./SettingsPage.module.css";

const NAME = "Notify when a translation is done";

/** They need two yeses: the user's here and the system's, which only the user can give again after a no. */
export function Notifications() {
  const core = useCore();
  const { data } = useSettings();
  const { data: areAllowed } = useNotificationsAllowed();
  const turn = useToldChange(core.switchNotifications);
  if (!data || areAllowed === undefined) return null;
  return (
    <Row
      name={NAME}
      control={
        <Switch
          label={NAME}
          isOn={data.notifications && areAllowed === true}
          onChange={(on) => turn.mutate(on)}
        />
      }
    >
      {areAllowed === false && data.notifications && (
        <div className={styles.blocked}>
          <p>Your system blocks notifications.</p>
          <Button onClick={() => void core.showNotificationSettings()}>Open System Settings</Button>
        </div>
      )}
    </Row>
  );
}
