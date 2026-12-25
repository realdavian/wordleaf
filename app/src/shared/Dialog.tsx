import { type ReactNode, useEffect, useId, useRef, useState } from "react";

import styles from "./Dialog.module.css";

type Props = {
  title: string;
  children: ReactNode;
  onClose: () => void;
  /** Not when it answers something that the user has just done. */
  canBeHidden?: boolean;
  /** Gets whether the user wants never to see this again. */
  buttons: (hidden: boolean) => ReactNode;
};

/** A question with a decision to make. One that comes by itself can always be told not to come again. */
export function Dialog({ title, children, onClose, canBeHidden = true, buttons }: Props) {
  const dialog = useRef<HTMLDialogElement>(null);
  const titleId = useId();
  const [hidden, setHidden] = useState(false);

  useEffect(() => {
    dialog.current?.showModal();
    dialog.current?.querySelector<HTMLElement>("[data-first]")?.focus();
  }, []);

  return (
    <dialog
      ref={dialog}
      className={styles.dialog}
      aria-labelledby={titleId}
      onCancel={(event) => {
        event.preventDefault();
        onClose();
      }}
    >
      <h2 id={titleId} className={styles.title}>
        {title}
      </h2>
      <div className={styles.content}>
        {children}
        {canBeHidden && (
          <label className={styles.hide}>
            <input
              type="checkbox"
              checked={hidden}
              onChange={(event) => setHidden(event.target.checked)}
            />
            Don’t show this again
          </label>
        )}
      </div>
      <div className={styles.buttons}>{buttons(hidden)}</div>
    </dialog>
  );
}
