import { useId } from "react";

import styles from "./Segments.module.css";

type Props<Value extends string> = {
  label: string;
  value: Value;
  choices: { value: Value; name: string }[];
  onChange: (value: Value) => void;
  /** For a form, where it stands beside menus: with its label above it. */
  isInForm?: boolean;
};

/** For one of a few that can all be seen. The arrow keys go from one to the next. */
export function Segments<Value extends string>({
  label,
  value,
  choices,
  onChange,
  isInForm = false,
}: Props<Value>) {
  const group = useId();
  const segments = (
    <div
      className={`${styles.segments} ${isInForm ? styles.high : ""}`}
      role="radiogroup"
      aria-label={label}
    >
      {choices.map((choice) => (
        <label key={choice.value} className={styles.segment}>
          <input
            type="radio"
            className="visually-hidden"
            name={group}
            checked={choice.value === value}
            onChange={() => onChange(choice.value)}
          />
          {choice.name}
        </label>
      ))}
    </div>
  );
  if (!isInForm) return segments;
  return (
    <div className={styles.field}>
      <span className="label" aria-hidden>
        {label}
      </span>
      {segments}
    </div>
  );
}
