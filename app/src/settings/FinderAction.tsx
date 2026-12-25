import { useCore } from "../core/CoreContext";
import { useFinderAction, useLanguagesInto, useModels, useSettings } from "../core/queries";
import { firstKnown, systemLanguages } from "../shared/languages";
import { ModelSelect } from "../shared/ModelSelect";
import { Select } from "../shared/Select";
import { Switch } from "../shared/Switch";
import { useToldChange } from "../shared/useToldChange";
import { Row } from "./Row";
import styles from "./SettingsPage.module.css";

type Preset = { into: string; model: string };

const NAME = "Translate from Finder’s right-click menu";

/** The action in Finder's menu, and what it translates into and with. There is none on other systems. */
export function FinderAction() {
  const core = useCore();
  const { data: isOn } = useFinderAction();
  const { data: settings } = useSettings();
  const { data: models = [] } = useModels();
  // Without a choice it is never a model that sends the text away.
  const onThisComputer = models.find((model) => model.sendsTo === null)?.id ?? null;
  const model = settings?.presetModel ?? onThisComputer;
  const { data: languages = [] } = useLanguagesInto(model);
  const save = useToldChange(({ into, model }: Preset) => core.savePreset(into, model));
  const turn = useToldChange(async ({ on, preset }: { on: boolean; preset: Preset | null }) => {
    if (on && preset) await core.savePreset(preset.into, preset.model);
    await core.switchFinderAction(on);
  });
  if (isOn === undefined || isOn === null || !settings) return null;

  const wishes = [settings.presetInto, settings.lastInto, ...systemLanguages(), "en"];
  const into = firstKnown(wishes, languages);
  const preset = into !== null && model !== null ? { into, model } : null;
  const goesTo = models.find((known) => known.id === model)?.sendsTo ?? null;
  return (
    <Row
      name={NAME}
      control={
        <Switch
          label={NAME}
          isOn={isOn}
          disabled={turn.isPending || (!isOn && preset === null)}
          onChange={(on) => turn.mutate({ on, preset })}
        />
      }
    >
      {isOn && (
        <div className={styles.pair}>
          <Select
            label="Translate into"
            value={into ?? ""}
            onChange={(chosen) => model !== null && save.mutate({ into: chosen, model })}
            choices={languages.map(({ code, name }) => ({ value: code, name }))}
          />
          <ModelSelect
            label="With"
            models={models}
            value={model}
            onChange={(chosen) => into !== null && save.mutate({ into, model: chosen })}
          />
        </div>
      )}
      {isOn && goesTo !== null && <p>The text is sent to {goesTo}.</p>}
    </Row>
  );
}
