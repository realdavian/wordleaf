import { useMutation, useQuery, useQueryClient } from "@tanstack/react-query";
import { useEffect } from "react";

import { useCore } from "./CoreContext";

/** What was asked of the engine is kept here and asked again when the engine says that it has changed. */

export function useTranslations() {
  const core = useCore();
  return useQuery({ queryKey: ["translations"], queryFn: core.translations });
}

export function useProgress(id: string) {
  const core = useCore();
  return useQuery({ queryKey: ["progress", id], queryFn: () => core.progress(id) });
}

export function useReport(id: string) {
  const core = useCore();
  return useQuery({ queryKey: ["report", id], queryFn: () => core.report(id) });
}

export function useModels() {
  const core = useCore();
  return useQuery({ queryKey: ["models"], queryFn: core.models });
}

export function useLanguagesInto(model: string | null) {
  const core = useCore();
  return useQuery({
    queryKey: ["languagesInto", model],
    queryFn: () => core.languagesInto(model ?? ""),
    enabled: model !== null,
  });
}

export function useLanguagesFrom() {
  const core = useCore();
  return useQuery({ queryKey: ["languagesFrom"], queryFn: core.languagesFrom });
}

export function useEstimate(files: string[], model: string | null) {
  const core = useCore();
  return useQuery({
    queryKey: ["estimate", files, model],
    queryFn: () => core.estimate(files, model ?? ""),
    enabled: model !== null,
  });
}

export function useSettings() {
  const core = useCore();
  return useQuery({ queryKey: ["settings"], queryFn: core.settings });
}

export function useNotificationsAllowed() {
  const core = useCore();
  return useQuery({
    queryKey: ["notificationsAllowed"],
    queryFn: core.notificationsAllowed,
    // The user changes it outside the app, which is not told.
    refetchInterval: ({ state }) => (state.data === true ? false : 2000),
  });
}

export function useFinderAction() {
  const core = useCore();
  return useQuery({ queryKey: ["finderAction"], queryFn: core.finderAction });
}

export function useKnownServices() {
  const core = useCore();
  return useQuery({
    queryKey: ["knownServices"],
    queryFn: core.knownServices,
    staleTime: Infinity,
  });
}

export function useOwnServices() {
  const core = useCore();
  return useQuery({ queryKey: ["ownServices"], queryFn: core.ownServices });
}

export function useLocalModel() {
  const core = useCore();
  return useQuery({ queryKey: ["localModel"], queryFn: core.localModel });
}

export function useGlossary(into: string) {
  const core = useCore();
  return useQuery({ queryKey: ["glossary", into], queryFn: () => core.glossary(into) });
}

/** Something that changes what the engine holds. Everything that was asked is asked again afterwards. */
export function useChange<Given, Answer>(change: (given: Given) => Promise<Answer>) {
  const queries = useQueryClient();
  return useMutation({
    mutationFn: change,
    onSettled: () => queries.invalidateQueries(),
  });
}

/** Keeps what is shown of the translations and of the model on this computer in step with the engine. */
export function useChangesFromTheEngine() {
  const core = useCore();
  const queries = useQueryClient();
  useEffect(
    () =>
      core.onChange((id) => {
        void queries.invalidateQueries({ queryKey: ["translations"] });
        void queries.invalidateQueries({ queryKey: ["progress", id] });
        void queries.invalidateQueries({ queryKey: ["report", id] });
      }),
    [core, queries],
  );
  useEffect(
    () =>
      core.onLocalModelChange(() => {
        void queries.invalidateQueries({ queryKey: ["localModel"] });
        void queries.invalidateQueries({ queryKey: ["models"] });
      }),
    [core, queries],
  );
}
