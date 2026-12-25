import { useState } from "react";

import { useCore } from "../core/CoreContext";
import { useChange, useModels, useSettings } from "../core/queries";
import type { Continuing, Translation, Warning } from "../core/types";
import { Button } from "../shared/Button";
import { Dialog } from "../shared/Dialog";
import { ModelSelect } from "../shared/ModelSelect";
import { PixelIcon } from "../shared/PixelIcon";
import { Problem } from "../shared/Problem";
import { count } from "../shared/words";
import styles from "./StoppedPart.module.css";

type Props = { translation: Translation; onLeave: () => void; onSettings: () => void };

/** Why it stands still, and the ways to go on. */
export function StoppedPart({ translation, onLeave, onSettings }: Props) {
  const core = useCore();
  const { id, stop } = translation;
  const { data: models = [] } = useModels();
  const { data: settings } = useSettings();
  const [chosen, setChosen] = useState(translation.model.id);
  const [question, setQuestion] = useState<"anotherModel" | "remove" | null>(null);
  const [answer, setAnswer] = useState<Continuing | null>(null);

  const ask = useChange((model: string) => core.continuing(id, model));
  const resume = useChange((redo: boolean) => core.resume(id, chosen, redo));
  const hide = useChange((warning: Warning) => core.switchWarning(warning, false));
  const remove = useChange(() => core.remove(id));

  const isHidden = (warning: Warning) => settings?.hiddenWarnings.includes(warning) ?? false;
  const goOn = () => {
    ask.mutate(chosen, {
      onSuccess: (found) => {
        if (!found.differs || isHidden("anotherModel")) {
          resume.mutate(false);
          return;
        }
        setAnswer(found);
        setQuestion("anotherModel");
      },
    });
  };
  const goOnWith = (redo: boolean, hidden: boolean) => {
    if (hidden) hide.mutate("anotherModel");
    setQuestion(null);
    resume.mutate(redo);
  };
  const takeAway = (hidden: boolean) => {
    if (hidden) hide.mutate("removeUnfinished");
    remove.mutate(undefined, { onSuccess: onLeave });
  };

  const name = models.find((model) => model.id === chosen)?.name ?? "this model";
  const canResume = models.some((model) => model.id === chosen && model.unavailable === null);
  return (
    <section
      className={styles.part}
      data-asked-for={stop?.wasAskedFor ?? true}
      aria-label="Not complete"
    >
      <div className={styles.words}>
        <p className={styles.why}>{stop?.why ?? "It is not complete."}</p>
        {stop && !stop.wasAskedFor && <p>{stop.whatToDo}</p>}
      </div>
      <div className={styles.ways}>
        <ModelSelect label="Go on with" models={models} value={chosen} onChange={setChosen} />
        <Button
          look="main"
          onClick={goOn}
          disabled={!canResume || ask.isPending || resume.isPending}
        >
          <PixelIcon name="resume" />
          Resume
        </Button>
      </div>
      <div className={styles.others}>
        {stop?.action === "checkKey" && (
          <Button look="link" onClick={onSettings}>
            Open Settings
          </Button>
        )}
        <Button
          look="quietLink"
          onClick={() => (isHidden("removeUnfinished") ? takeAway(false) : setQuestion("remove"))}
        >
          Remove this translation
        </Button>
      </div>
      <Problem error={ask.error ?? resume.error ?? remove.error} />
      {question === "anotherModel" && answer && (
        <Dialog
          title="Go on with another model?"
          onClose={() => setQuestion(null)}
          buttons={(hidden) => (
            <>
              <Button onClick={() => goOnWith(true, hidden)}>Translate everything again</Button>
              <Button look="main" data-first onClick={() => goOnWith(false, hidden)}>
                Go on with the rest
              </Button>
            </>
          )}
        >
          <p>
            {answer.madeBy
              .map(({ model, texts }) => `${model} has translated ${count(texts, "text")}`)
              .join(", ")}
            . {name} would translate the other {answer.left.toLocaleString("en")}, so style and tone
            may differ within the document.
          </p>
        </Dialog>
      )}
      {question === "remove" && (
        <Dialog
          title="Remove this translation?"
          onClose={() => setQuestion(null)}
          buttons={(hidden) => (
            <>
              <Button data-first onClick={() => setQuestion(null)}>
                Keep it
              </Button>
              <Button look="main" onClick={() => takeAway(hidden)}>
                Remove
              </Button>
            </>
          )}
        >
          <p>The {count(translation.settled, "text")} translated so far would be lost.</p>
        </Dialog>
      )}
    </section>
  );
}
