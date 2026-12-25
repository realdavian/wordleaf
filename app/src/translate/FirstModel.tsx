import { useLocalModel, useModels } from "../core/queries";
import { LocalModelRow } from "../settings/LocalModelRow";
import { Button } from "../shared/Button";
import styles from "./FirstModel.module.css";

/** As long as no model can translate: the one for this computer to fetch, or the way to another one. */
export function FirstModel({ onSettings }: { onSettings: () => void }) {
  const { data: models } = useModels();
  const { data: local } = useLocalModel();
  if (!models || !local?.download) return null;
  if (models.some((model) => model.unavailable === null)) return null;
  return (
    <section aria-label="A model to translate with" className={styles.box}>
      <LocalModelRow local={local} />
      <div className={styles.other}>
        <Button look="quietLink" onClick={onSettings}>
          Use a provider instead
        </Button>
      </div>
    </section>
  );
}
