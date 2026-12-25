import { useMutation, useQueryClient } from "@tanstack/react-query";
import { useEffect, useRef, useState } from "react";

import { useCore } from "../core/CoreContext";
import { useChange, useKnownServices, useOwnServices } from "../core/queries";
import type { KnownService, OwnService, OwnServiceEntry } from "../core/types";
import { Button } from "../shared/Button";
import { Problem } from "../shared/Problem";
import { Select } from "../shared/Select";
import { useToldChange } from "../shared/useToldChange";
import { Field } from "./Field";
import { KeyField } from "./KeyField";
import { ModelPicker } from "./ModelPicker";
import { completed, placeOf, serviceAt } from "./serviceAddress";
import styles from "./SettingsPage.module.css";

const CUSTOM = "custom";

/** Sets up a provider: a new one, or one that is there already. */
export function ServiceForm({
  service,
  onClose,
}: {
  service: OwnService | null;
  onClose: () => void;
}) {
  const core = useCore();
  const queries = useQueryClient();
  const { data: known = [] } = useKnownServices();
  const { data: own = [] } = useOwnServices();
  const [name, setName] = useState(service?.name ?? "");
  const [address, setAddress] = useState(service?.address ?? "");
  const [key, setKey] = useState("");
  const [models, setModels] = useState(service?.models ?? []);
  const [isCustom, setCustom] = useState(false);
  const addressField = useRef<HTMLInputElement>(null);
  const keyField = useRef<HTMLInputElement>(null);

  // The address says which provider it is, also while it is being typed.
  const provider = serviceAt(known, address);
  const isKeySaved = service !== null && service.hasKey && isSamePlace(address, service.address);

  const look = useMutation({
    mutationFn: (asked: { address: string; key: string }) =>
      core.modelsAt(service?.id ?? null, asked.address, asked.key || null),
    onSuccess: () => {
      // The engine has looked at the saved key for this, so it knows how it begins and ends from now on.
      if (service?.hasKey && service.keyHint === null)
        void queries.invalidateQueries({ queryKey: ["ownServices"] });
    },
  });
  const lookedFor = useRef("");
  /** The place that the typed key is meant for. It is never sent to another one. */
  const keyIsFor = useRef<string | null>(null);
  const isKeyForAnother = (address: string) =>
    keyIsFor.current !== null && keyIsFor.current !== placeOf(address);

  /** Asks for the models as soon as there is what it takes, and never twice for the same. */
  const lookAt = (address: string, key: string) => {
    const at = serviceAt(known, address);
    const hasKey = key !== "" || (service?.hasKey && isSamePlace(address, service.address));
    const wanted = JSON.stringify([address, key]);
    if (placeOf(address) === null || wanted === lookedFor.current) return;
    if (!hasKey && at?.hasKeyPage) return;
    lookedFor.current = wanted;
    look.mutate({ address, key });
  };
  const forget = () => {
    lookedFor.current = "";
    look.reset();
  };

  const check = useMutation({ mutationFn: core.checkOwnService });
  const save = useChange(core.saveOwnService);
  const remove = useToldChange(core.removeOwnService);
  const isOpen = useRef(true);
  useEffect(() => {
    isOpen.current = true;
    return () => {
      isOpen.current = false;
    };
  }, []);

  // The whole form stays in sight, also when the models have come and made it longer.
  const form = useRef<HTMLFormElement>(null);
  useEffect(() => form.current?.scrollIntoView({ block: "nearest" }), [look.data, look.error]);

  // One that is there already shows at once what else its provider has.
  const begin = useRef(() => lookAt(address, ""));
  useEffect(() => begin.current(), []);

  const choose = (chosen: string) => {
    const service = known.find((one) => one.name === chosen);
    const to = service?.address ?? "";
    setCustom(chosen === CUSTOM);
    setAddress(to);
    // Neither fits another provider.
    setModels([]);
    setKey("");
    forget();
    check.reset();
    lookAt(to, "");
    if (to === "") addressField.current?.focus();
    if (service?.hasKeyPage) keyField.current?.focus();
  };
  const changeAddress = (typed: string, isWhole: boolean) => {
    const whole = isWhole ? completed(typed, known) : typed;
    setAddress(whole);
    check.reset();
    if (!isSamePlace(whole, address)) forget();
    if (isWhole) leaveAddress(whole);
  };
  const leaveAddress = (typed: string) => {
    const whole = completed(typed, known);
    setAddress(whole);
    const fitting = isKeyForAnother(whole) ? "" : key.trim();
    if (fitting === "") setKey("");
    keyIsFor.current = placeOf(whole);
    lookAt(whole, fitting);
  };
  const changeKey = (typed: string, isWhole: boolean) => {
    setKey(typed);
    check.reset();
    keyIsFor.current = placeOf(address);
    if (isWhole) lookAt(address, typed.trim());
  };

  const entry: OwnServiceEntry = {
    id: service?.id ?? null,
    name: name.trim(),
    address: completed(address, known),
    models,
    key: key.trim() || null,
  };
  const saveIt = () => save.mutate(entry, { onSuccess: onClose });
  const checkAndSave = () =>
    check.mutate(entry, {
      onSuccess: (why) => {
        // The user may have closed the form in the meantime.
        if (why === null && isOpen.current) saveIt();
      },
    });

  const isBusy = check.isPending || save.isPending;
  const isTakenByAnother = ({ address }: KnownService) =>
    own.some((other) => other.id !== service?.id && isSamePlace(other.address, address));
  return (
    <form
      ref={form}
      className={styles.form}
      aria-label={service?.name ?? "New provider"}
      onSubmit={(event) => {
        event.preventDefault();
        // Enter in the address does not leave the field, so the key may still be the one of the provider before.
        if (key !== "" && isKeyForAnother(entry.address)) leaveAddress(address);
        else checkAndSave();
      }}
    >
      <div className={styles.pair}>
        <Select
          label="Provider"
          value={provider?.name ?? (isCustom || address.trim() !== "" ? CUSTOM : "")}
          onChange={choose}
          choices={[
            ...known.map((one) => ({
              value: one.name,
              name: one.name,
              group: one.hasKeyPage ? "Cloud" : "On this computer",
              disabled: isTakenByAnother(one),
            })),
            { value: CUSTOM, name: "Custom", group: "Other" },
          ]}
        />
        <Field
          label="Name in the app"
          value={name}
          onChange={setName}
          placeholder={provider?.name ?? placeOf(address) ?? ""}
        />
      </div>
      <Field
        label="Address"
        field={addressField}
        value={address}
        onChange={changeAddress}
        onLeave={() => leaveAddress(address)}
        placeholder="https://api.example.com/v1"
      />
      <KeyField
        field={keyField}
        typed={key}
        onChange={changeKey}
        onLeave={() => lookAt(address.trim(), key.trim())}
        saved={isKeySaved ? service : null}
        placeholder={provider?.hasKeyPage === false ? "Not needed" : ""}
        beside={
          provider?.hasKeyPage && (
            <Button look="quietLink" onClick={() => void core.openKeyPage(provider.name)}>
              Get a key
            </Button>
          )
        }
      />
      <ModelPicker
        chosen={models}
        onChange={(chosen) => {
          setModels(chosen);
          check.reset();
        }}
        offered={look.data ?? (look.isError ? [] : null)}
        isProblem={look.isError}
        hint={hintFor(look, placeOf(address) !== null, isCustom)}
      />
      {check.data ? (
        <Problem error={new Error(check.data)} />
      ) : (
        <Problem error={check.error ?? save.error} />
      )}
      <div className={styles.buttons}>
        {service && (
          <Button
            look="quietLink"
            className={styles.remove ?? ""}
            onClick={() => remove.mutate(service.id, { onSuccess: onClose })}
          >
            Remove this provider
          </Button>
        )}
        <Button onClick={onClose}>Cancel</Button>
        {check.data && (
          <Button onClick={saveIt} disabled={isBusy}>
            Save anyway
          </Button>
        )}
        <Button
          look="main"
          type="submit"
          disabled={isBusy || address.trim() === "" || models.length === 0}
        >
          {check.isPending ? "Checking…" : check.data ? "Try again" : "Save"}
        </Button>
      </div>
    </form>
  );
}

function hintFor(
  look: { isPending: boolean; error: Error | null; data: string[] | undefined },
  hasAddress: boolean,
  isCustom: boolean,
): string | null {
  if (look.isPending) return "Looking for its models…";
  if (look.error) return look.error.message;
  if (look.data) return look.data.length === 0 ? "It has no models yet." : null;
  if (hasAddress) return "Enter the key to choose from its models.";
  return isCustom ? "Enter the address first." : "Choose a provider first.";
}

function isSamePlace(one: string, other: string): boolean {
  const place = placeOf(one);
  return place !== null && place === placeOf(other);
}
