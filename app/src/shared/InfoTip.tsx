import { type ReactNode, useEffect, useId, useState } from "react";

import styles from "./InfoTip.module.css";
import { PixelIcon } from "./PixelIcon";

type Props = {
  /** What it tells about. */
  label: string;
  children: ReactNode;
};

/** A sign that shows more when the pointer or the keyboard is on it. */
export function InfoTip({ label, children }: Props) {
  const id = useId();
  const [isOpen, setIsOpen] = useState(false);

  useEffect(() => {
    if (!isOpen) return;
    const close = (event: KeyboardEvent) => {
      if (event.key === "Escape") setIsOpen(false);
    };
    document.addEventListener("keydown", close);
    return () => document.removeEventListener("keydown", close);
  }, [isOpen]);

  return (
    <div
      className={styles.place}
      onMouseEnter={() => setIsOpen(true)}
      onMouseLeave={() => setIsOpen(false)}
    >
      <button
        type="button"
        className={styles.sign}
        aria-label={label}
        aria-describedby={isOpen ? id : undefined}
        onFocus={() => setIsOpen(true)}
        onBlur={() => setIsOpen(false)}
      >
        <PixelIcon name="info" size={14} />
      </button>
      {isOpen && (
        <div className={styles.reach}>
          <div role="tooltip" id={id} className={styles.tip}>
            {children}
          </div>
        </div>
      )}
    </div>
  );
}
