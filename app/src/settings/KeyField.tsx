import { useMutation } from "@tanstack/react-query";
import { type ReactNode, type Ref, useState } from "react";

import { useCore } from "../core/CoreContext";
import type { OwnService } from "../core/types";
import { PixelIcon } from "../shared/PixelIcon";
import { Problem } from "../shared/Problem";
import { Field } from "./Field";
import styles from "./SettingsPage.module.css";

/** While the engine has not yet looked at a key that an earlier version of the app has saved. */
const UNKNOWN = "•".repeat(16);

/** The key of a provider. Of a saved one it shows how it begins and ends, and all of it when the user asks. */
export function KeyField({
  field,
  typed,
  onChange,
  onLeave,
  saved,
  placeholder,
  beside,
}: {
  field: Ref<HTMLInputElement>;
  /** What the user has typed. It takes the place of the saved one. */
  typed: string;
  onChange: (typed: string, isWhole: boolean) => void;
  onLeave: () => void;
  /** The provider whose saved key is used as long as nothing is typed. */
  saved: OwnService | null;
  placeholder: string;
  beside?: ReactNode;
}) {
  const core = useCore();
  const [isTypedShown, setTypedShown] = useState(false);
  const [isInside, setInside] = useState(false);
  // It is kept no longer than it is shown.
  const whole = useMutation({ mutationFn: core.ownServiceKey, gcTime: 0 });

  const isTyped = typed !== "";
  const hint = saved ? (saved.keyHint ?? UNKNOWN) : null;
  const wholeKey = saved && !isTyped ? whole.data : undefined;
  const isHintShown = saved !== null && !isTyped && !isInside;
  const isShown = isTyped ? isTypedShown : wholeKey !== undefined;
  const toggle = () => {
    if (isTyped) setTypedShown(!isTypedShown);
    else if (isShown) whole.reset();
    else if (saved) whole.mutate(saved.id);
  };
  return (
    <>
      <Field
        label="Key"
        field={field}
        className={styles.key ?? ""}
        // Room for a new key as soon as the user is in the field.
        value={isTyped ? typed : (wholeKey ?? (isInside ? "" : (hint ?? "")))}
        placeholder={hint ?? placeholder}
        isHidden={!isTypedShown && !isHintShown && wholeKey === undefined}
        onChange={(value, isWhole) => {
          if (wholeKey !== undefined) {
            whole.reset();
            setTypedShown(true);
          }
          onChange(value, isWhole);
        }}
        onEnter={() => setInside(true)}
        onLeave={() => {
          setInside(false);
          onLeave();
        }}
        beside={beside}
        inside={
          (isTyped || saved) && (
            <button
              type="button"
              className={styles.eye}
              aria-label={isShown ? "Hide the key" : "Show the key"}
              onClick={toggle}
              disabled={whole.isPending}
            >
              <PixelIcon name={isShown ? "hide" : "show"} />
            </button>
          )
        }
      />
      <Problem error={saved && !isTyped ? whole.error : null} />
    </>
  );
}
