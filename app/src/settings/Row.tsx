import type { ReactNode } from "react";

import styles from "./Row.module.css";

/** Settings that belong together, one under the other. */
export function Group({ title, children }: { title: string; children: ReactNode }) {
  return (
    <section className={styles.group} aria-label={title}>
      <h2>{title}</h2>
      <div className={styles.rows}>{children}</div>
    </section>
  );
}

type Props = {
  /** Says enough by itself. An explanation under it would be one more thing to read. */
  name: string;
  /** What tells it from others, such as where a model is. */
  about?: string;
  /** What it is set with, at the end of the row. */
  control?: ReactNode;
  /** What belongs to it and needs the whole width. */
  children?: ReactNode;
};

/** One setting: what it is, and what it is set with. */
export function Row({ name, about, control, children }: Props) {
  return (
    <div className={styles.row} role="group" aria-label={name}>
      <div className={styles.head}>
        <div className={styles.words}>
          <h3>{name}</h3>
          {about && <p className={styles.about}>{about}</p>}
        </div>
        {control}
      </div>
      {children}
    </div>
  );
}
