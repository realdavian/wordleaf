import { useState } from "react";

import { useLocalModel, useOwnServices } from "../core/queries";
import { Button } from "../shared/Button";
import { count } from "../shared/words";
import { LocalModelRow } from "./LocalModelRow";
import { Group, Row } from "./Row";
import { ServiceForm } from "./ServiceForm";
import styles from "./SettingsPage.module.css";

const NEW = "new";

/** The model on this computer, and the providers that the user has set up. */
export function Models() {
  const { data: local } = useLocalModel();
  const { data: services = [] } = useOwnServices();
  const [edited, setEdited] = useState<string | null>(null);
  const close = () => setEdited(null);
  return (
    <Group title="Models">
      {local && <LocalModelRow local={local} />}
      {services.map((service) =>
        edited === service.id ? (
          <ServiceForm key={service.id} service={service} onClose={close} />
        ) : (
          <Row
            key={service.id}
            name={service.name}
            about={
              service.models.length > 3
                ? count(service.models.length, "model")
                : service.models.join(", ")
            }
            control={
              <Button onClick={() => setEdited(service.id)} aria-label={`Edit ${service.name}`}>
                Edit…
              </Button>
            }
          />
        ),
      )}
      {edited === NEW ? (
        <ServiceForm key={NEW} service={null} onClose={close} />
      ) : (
        <div className={styles.add}>
          <Button onClick={() => setEdited(NEW)}>Add a provider…</Button>
        </div>
      )}
    </Group>
  );
}
