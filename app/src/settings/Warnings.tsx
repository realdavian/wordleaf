import { useCore } from "../core/CoreContext";
import { useSettings } from "../core/queries";
import type { Warning } from "../core/types";
import { Switch } from "../shared/Switch";
import { useToldChange } from "../shared/useToldChange";
import { Group, Row } from "./Row";

const WARNINGS: { warning: Warning; name: string }[] = [
  { warning: "anotherModel", name: "Before going on with another model" },
  { warning: "removeUnfinished", name: "Before removing an unfinished translation" },
];

export function Warnings() {
  const core = useCore();
  const { data } = useSettings();
  const turn = useToldChange(({ warning, on }: { warning: Warning; on: boolean }) =>
    core.switchWarning(warning, on),
  );
  if (!data) return null;
  return (
    <Group title="Warnings">
      {WARNINGS.map(({ warning, name }) => (
        <Row
          key={warning}
          name={name}
          control={
            <Switch
              label={name}
              isOn={!data.hiddenWarnings.includes(warning)}
              onChange={(on) => turn.mutate({ warning, on })}
            />
          }
        />
      ))}
    </Group>
  );
}
