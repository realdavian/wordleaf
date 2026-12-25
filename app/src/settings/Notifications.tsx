import { useState } from "react";

import { useCore } from "../core/CoreContext";
import { useNotificationsAllowed, useSettings } from "../core/queries";
import { Button } from "../shared/Button";
import { Dialog } from "../shared/Dialog";
import { Switch } from "../shared/Switch";
import { useToldChange } from "../shared/useToldChange";
import { Row } from "./Row";

const NAME = "Notify when a translation is done";

/** They need two yeses: the user's here and the system's, which only the user can give again after a no. */
export function Notifications() {
  const core = useCore();
  const { data } = useSettings();
  const { data: areAllowed } = useNotificationsAllowed();
  const [isBlocked, setIsBlocked] = useState(false);
  const turn = useToldChange(async (on: boolean) => {
    if (on && (await core.notificationsAllowed()) === false) setIsBlocked(true);
    else await core.switchNotifications(on);
  });
  // Switched on here already, so that the system's yes is all that is missing.
  const goToSystem = useToldChange(async () => {
    setIsBlocked(false);
    await core.switchNotifications(true);
    await core.showNotificationSettings();
  });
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
      {isBlocked && (
        <Dialog
          title="Allow notifications for Wordleaf"
          canBeHidden={false}
          onClose={() => setIsBlocked(false)}
          buttons={() => (
            <>
              <Button onClick={() => setIsBlocked(false)}>Cancel</Button>
              <Button look="main" data-first onClick={() => goToSystem.mutate(undefined)}>
                Open System Settings
              </Button>
            </>
          )}
        >
          <p>macOS blocks them. Turn on “Allow notifications” in System Settings.</p>
        </Dialog>
      )}
    </Row>
  );
}
