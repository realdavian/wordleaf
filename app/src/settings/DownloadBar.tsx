import styles from "./DownloadBar.module.css";

type Props = {
  /** How much is here, from 0 to 1. */
  share: number;
  isRunning: boolean;
  /** The same in words. */
  label: string;
};

/** How much of a file is here. A document has a bar of signs instead, as each of them says how one part of it went. */
export function DownloadBar({ share, isRunning, label }: Props) {
  const percent = Math.floor(100 * share);
  return (
    <div
      role="progressbar"
      aria-label="Download"
      aria-valuemin={0}
      aria-valuemax={100}
      aria-valuenow={percent}
      aria-valuetext={label}
      className={isRunning ? styles.bar : `${styles.bar} ${styles.paused}`}
    >
      <div className={styles.fetched} style={{ width: `${100 * share}%` }} />
    </div>
  );
}
