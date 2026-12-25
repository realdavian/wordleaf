import styles from "./Switch.module.css";

type Props = {
  /** What it switches. */
  label: string;
  isOn: boolean;
  onChange: (on: boolean) => void;
  disabled?: boolean;
};

/** For what is either on or off and works at once. */
export function Switch({ label, isOn, onChange, disabled = false }: Props) {
  return (
    <button
      type="button"
      role="switch"
      className={styles.switch}
      aria-checked={isOn}
      aria-label={label}
      disabled={disabled}
      onClick={() => onChange(!isOn)}
    >
      <span className={styles.knob} />
    </button>
  );
}
