import { type ReactNode, useId } from "react";

import { PixelIcon } from "./PixelIcon";
import styles from "./Select.module.css";

type Choice = {
  value: string;
  name: string;
  disabled?: boolean;
  /** Choices of one group stand together under its name. */
  group?: string;
};

type Props = {
  label: string;
  value: string;
  choices: Choice[];
  onChange: (value: string) => void;
  /** For a place that says already what it is for. */
  isLabelHidden?: boolean;
};

/** The system's own menu, so that typing a letter, the keyboard and screen readers work as everywhere. */
export function Select({ label, value, choices, onChange, isLabelHidden = false }: Props) {
  const id = useId();
  return (
    <div className={styles.field}>
      <label className={isLabelHidden ? "visually-hidden" : "label"} htmlFor={id}>
        {label}
      </label>
      <span className={styles.frame}>
        <select
          id={id}
          className={styles.select}
          value={value}
          onChange={(event) => onChange(event.target.value)}
        >
          {value === "" && (
            <option value="" disabled>
              Choose…
            </option>
          )}
          {inGroups(choices)}
        </select>
        <span className={styles.arrow}>
          <PixelIcon name="down" size={12} />
        </span>
      </span>
    </div>
  );
}

function inGroups(choices: Choice[]): ReactNode {
  const groups = [...new Set(choices.map(({ group }) => group))];
  return groups.map((group) => {
    const options = choices
      .filter((choice) => choice.group === group)
      .map(({ value, name, disabled = false }) => (
        <option key={value} value={value} disabled={disabled}>
          {name}
        </option>
      ));
    return group === undefined ? (
      options
    ) : (
      <optgroup key={group} label={group}>
        {options}
      </optgroup>
    );
  });
}
