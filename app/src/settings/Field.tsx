import { type ReactNode, type Ref, useId } from "react";

import styles from "./SettingsPage.module.css";

/** A text field with its label above it. */
export function Field({
  label,
  field,
  value,
  onChange,
  onEnter,
  onLeave,
  placeholder,
  isHidden = false,
  className = "",
  beside,
  inside,
}: {
  label: string;
  field?: Ref<HTMLInputElement>;
  value: string;
  /** `isWhole` when it was pasted, so that nothing more is to be expected. */
  onChange: (value: string, isWhole: boolean) => void;
  onEnter?: () => void;
  onLeave?: () => void;
  placeholder: string;
  /** Shows dots instead of the letters. */
  isHidden?: boolean;
  className?: string;
  /** At the right of the label. */
  beside?: ReactNode;
  /** Within the field, at its right end. */
  inside?: ReactNode;
}) {
  const id = useId();
  return (
    <div className={styles.field}>
      <div className={styles.fieldHead}>
        <label className="label" htmlFor={id}>
          {label}
        </label>
        {beside}
      </div>
      <div className={styles.fieldBody}>
        <input
          ref={field}
          id={id}
          className={className}
          type={isHidden ? "password" : "text"}
          value={value}
          placeholder={placeholder}
          autoComplete="off"
          autoCorrect="off"
          autoCapitalize="off"
          spellCheck={false}
          onChange={(event) => {
            const { inputType } = event.nativeEvent as InputEvent;
            onChange(event.target.value, inputType === "insertFromPaste");
          }}
          onFocus={onEnter}
          onBlur={onLeave}
        />
        {inside}
      </div>
    </div>
  );
}
