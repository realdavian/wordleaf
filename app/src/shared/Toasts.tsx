import {
  createContext,
  type ReactNode,
  useCallback,
  useContext,
  useEffect,
  useMemo,
  useRef,
  useState,
} from "react";

import { Button } from "./Button";
import { PixelIcon } from "./PixelIcon";
import styles from "./Toasts.module.css";

export type Toast = {
  /** What has happened, in a sentence. */
  text: string;
  /** Something went wrong or needs the user. It stays longer. */
  isProblem?: boolean;
  /** The one thing the user may want to do now. */
  action?: { name: string; run: () => void };
};

type Shown = Toast & { number: number };

/** More than these would cover the page. The oldest one goes. */
const MOST = 3;
/** In milliseconds: long enough to read it, and to reach its button. */
const STAYS = { done: 3500, withAction: 8000, problem: 10_000 };

const ToastContext = createContext<((toast: Toast) => void) | null>(null);

/**
 * Tells the user in passing what they cannot see: that something failed, was saved out of sight, or has ended after a
 * while. What has to be corrected stands in its place.
 */
export function useToast() {
  const tell = useContext(ToastContext);
  if (!tell) throw new Error("There is no place for toasts here.");
  return tell;
}

export function Toasts({ children }: { children: ReactNode }) {
  const [shown, setShown] = useState<Shown[]>([]);
  const last = useRef(0);
  const tell = useCallback((toast: Toast) => {
    last.current += 1;
    const number = last.current;
    // Each word of success takes the place of the one before it.
    const stays = (before: Shown) =>
      before.text !== toast.text && (before.isProblem === true || before.action !== undefined);
    setShown((all) => [...all.filter(stays), { ...toast, number }].slice(-MOST));
  }, []);
  const close = useCallback(
    (number: number) => setShown((all) => all.filter((toast) => toast.number !== number)),
    [],
  );
  const list = useMemo(
    () =>
      shown.map((toast) => (
        <OneToast key={toast.number} toast={toast} onClose={() => close(toast.number)} />
      )),
    [shown, close],
  );
  return (
    <ToastContext value={tell}>
      {children}
      <div className={styles.toasts} role="status" aria-label="What has just happened">
        {list}
      </div>
    </ToastContext>
  );
}

function OneToast({ toast, onClose }: { toast: Shown; onClose: () => void }) {
  const { text, isProblem = false, action } = toast;
  const [isRead, setIsRead] = useState(false);
  const close = useRef(onClose);
  useEffect(() => {
    close.current = onClose;
  });
  useEffect(() => {
    // It does not go while the pointer or the keyboard is on it.
    if (isRead) return;
    const stays = isProblem ? STAYS.problem : action ? STAYS.withAction : STAYS.done;
    const timer = setTimeout(() => close.current(), stays);
    return () => clearTimeout(timer);
  }, [isRead, isProblem, action]);
  return (
    <div
      className={styles.toast}
      role={isProblem ? "alert" : undefined}
      data-problem={isProblem}
      onPointerEnter={() => setIsRead(true)}
      onPointerLeave={() => setIsRead(false)}
      onFocus={() => setIsRead(true)}
      onBlur={() => setIsRead(false)}
    >
      <span className={styles.icon}>
        <PixelIcon name={isProblem ? "attention" : "done"} />
      </span>
      <p>{text}</p>
      {action && (
        <Button
          look="link"
          onClick={() => {
            onClose();
            action.run();
          }}
        >
          {action.name}
        </Button>
      )}
      {(isProblem || action) && (
        <button type="button" className={styles.close} aria-label="Close" onClick={onClose}>
          <PixelIcon name="remove" size={11} />
        </button>
      )}
    </div>
  );
}
