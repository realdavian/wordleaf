import styles from "./Problem.module.css";

/** What went wrong with something the user has just asked for. */
export function Problem({ error }: { error: Error | null }) {
  if (!error) return null;
  return (
    <p role="alert" className={styles.problem}>
      {error.message}
    </p>
  );
}
