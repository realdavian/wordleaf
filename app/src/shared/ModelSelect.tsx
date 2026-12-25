import type { Model } from "../core/types";
import { Select } from "./Select";

type Props = {
  label: string;
  models: Model[];
  value: string | null;
  onChange: (id: string) => void;
};

/** Every model there is, each with its provider. One that cannot be used at the moment cannot be chosen. */
export function ModelSelect({ label, models, value, onChange }: Props) {
  return (
    <Select
      label={label}
      value={value ?? ""}
      onChange={onChange}
      choices={models.map(({ id, name, unavailable }) => ({
        value: id,
        name,
        disabled: unavailable !== null,
      }))}
    />
  );
}
