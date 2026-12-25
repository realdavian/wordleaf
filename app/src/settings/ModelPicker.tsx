import { useEffect, useId, useRef, useState } from "react";

import { Button } from "../shared/Button";
import styles from "./ModelPicker.module.css";

type Props = {
  chosen: string[];
  onChange: (chosen: string[]) => void;
  /** What the provider has. `null` as long as it is not known. */
  offered: string[] | null;
  /** Said in place of a list that is not there. */
  hint: string | null;
  /** The hint says that something is wrong. */
  isProblem: boolean;
};

/** The models of a provider, to choose one, some or all of them. One that is not listed can be added by its name. */
export function ModelPicker({ chosen, onChange, offered, hint, isProblem }: Props) {
  const labelId = useId();
  const [search, setSearch] = useState("");

  // What was chosen before stays in sight, also when the provider does not name it.
  const others = chosen.filter((model) => !offered?.includes(model));
  const all = [...others, ...(offered ?? [])];
  const wanted = search.trim();
  const found = all.filter((model) => model.toLowerCase().includes(wanted.toLowerCase()));
  const canAdd = wanted !== "" && !all.includes(wanted);

  const switchTo = (models: string[], on: boolean) => {
    const rest = chosen.filter((model) => !models.includes(model));
    onChange(on ? [...rest, ...models] : rest);
  };
  const add = () => {
    onChange([...chosen, wanted]);
    setSearch("");
  };
  const onlyOne = found.length === 1 ? found[0] : undefined;

  return (
    <div className={styles.field} role="group" aria-labelledby={labelId}>
      <div className={styles.head}>
        <span className="label" id={labelId}>
          Models
        </span>
        {chosen.length > 0 && <span className="small">{chosen.length} chosen</span>}
      </div>
      <div className={styles.box}>
        {hint !== null && (
          <p className={styles.hint} data-problem={isProblem}>
            {hint}
          </p>
        )}
        {(offered !== null || all.length > 0) && (
          <input
            type="text"
            className={styles.search}
            aria-label="Search for a model or add one by its name"
            placeholder="Search, or add by name"
            value={search}
            autoComplete="off"
            autoCorrect="off"
            autoCapitalize="off"
            spellCheck={false}
            onChange={(event) => setSearch(event.target.value)}
            onKeyDown={(event) => {
              if (event.key !== "Enter") return;
              event.preventDefault();
              if (onlyOne !== undefined) switchTo([onlyOne], !chosen.includes(onlyOne));
              else if (canAdd && found.length === 0) add();
            }}
          />
        )}
        {(found.length > 0 || canAdd) && (
          <ul className={styles.list}>
            {found.length > 1 && (
              <li className={styles.all}>
                <Choice
                  name={wanted === "" ? `All ${found.length}` : `All ${found.length} found`}
                  state={stateOf(found, chosen)}
                  onChange={(on) => switchTo(found, on)}
                />
              </li>
            )}
            {found.map((model) => (
              <li key={model}>
                <Choice
                  name={model}
                  state={chosen.includes(model)}
                  onChange={(on) => switchTo([model], on)}
                />
              </li>
            ))}
            {canAdd && (
              <li className={styles.add}>
                <Button look="link" onClick={add}>
                  Add “{wanted}”
                </Button>
              </li>
            )}
          </ul>
        )}
      </div>
    </div>
  );
}

function stateOf(models: string[], chosen: string[]): boolean | "some" {
  const count = models.filter((model) => chosen.includes(model)).length;
  if (count === 0) return false;
  return count === models.length ? true : "some";
}

function Choice({
  name,
  state,
  onChange,
}: {
  name: string;
  state: boolean | "some";
  onChange: (on: boolean) => void;
}) {
  const box = useRef<HTMLInputElement>(null);
  useEffect(() => {
    if (box.current) box.current.indeterminate = state === "some";
  }, [state]);
  return (
    <label className={styles.choice}>
      <input
        ref={box}
        type="checkbox"
        checked={state === true}
        onChange={() => onChange(state !== true)}
      />
      <span>{name}</span>
    </label>
  );
}
