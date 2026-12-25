import { useCore } from "../core/CoreContext";
import { useSettings } from "../core/queries";
import type { Appearance as Chosen } from "../core/types";
import { Segments } from "../shared/Segments";
import { useToldChange } from "../shared/useToldChange";
import { Row } from "./Row";

const CHOICES: { value: Chosen; name: string }[] = [
  { value: "system", name: "System" },
  { value: "light", name: "Light" },
  { value: "dark", name: "Dark" },
];

export function Appearance() {
  const core = useCore();
  const { data } = useSettings();
  const save = useToldChange(core.saveAppearance);
  if (!data) return null;
  return (
    <Row
      name="Appearance"
      control={
        <Segments
          label="Appearance"
          value={data.appearance}
          choices={CHOICES}
          onChange={(chosen) => save.mutate(chosen)}
        />
      }
    />
  );
}
