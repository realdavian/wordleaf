import { invoke } from "@tauri-apps/api/core";
import { listen } from "@tauri-apps/api/event";
import { getCurrentWebview } from "@tauri-apps/api/webview";
import { open, save } from "@tauri-apps/plugin-dialog";

import type { ICore } from "./ICore";
import type { News } from "./types";

/** The file types by the endings of their names, as the system's window for choosing files wants them. */
const DOCUMENTS = [
  {
    name: "Documents",
    extensions: [
      ...["pdf", "docx", "docm", "dotx", "dotm"],
      ...["pptx", "pptm", "ppsx", "ppsm", "potx", "potm"],
      ...["md", "markdown", "mdown", "mkd", "mkdn"],
    ],
  },
];

/** The engine in the app. */
export class TauriCore implements ICore {
  chooseFiles = async () => {
    const chosen = await open({ multiple: true, filters: DOCUMENTS });
    return chosen ?? [];
  };
  onDrop = (dropped: (files: string[]) => void, isOver: (over: boolean) => void) =>
    stopping(
      getCurrentWebview().onDragDropEvent(({ payload }) => {
        if (payload.type === "enter") isOver(true);
        if (payload.type === "leave" || payload.type === "drop") isOver(false);
        if (payload.type === "drop") dropped(payload.paths);
      }),
    );
  onOpened = (opened: (files: string[]) => void) => {
    const fetch = () =>
      void ask<string[]>("take_opened_files").then((files) => {
        if (files.length > 0) opened(files);
      });
    // Listening first, so that none is missed in between.
    const listening = listen("files-opened", fetch);
    void listening.then(fetch);
    return stopping(listening);
  };
  onShow = (show: (id: string) => void) =>
    stopping(listen<string>("show-translation", ({ payload }) => show(payload)));
  onEnded = (ended: (news: News) => void) =>
    stopping(listen<News>("all-ended", ({ payload }) => ended(payload)));
  lookAt: ICore["lookAt"] = (files) => ask("look_at", { files });
  firstSheet: ICore["firstSheet"] = (file) => ask("first_sheet", { file });

  models: ICore["models"] = () => ask("models");
  languagesInto: ICore["languagesInto"] = (model) => ask("languages_into", { model });
  languagesFrom: ICore["languagesFrom"] = () => ask("languages_from");
  estimate: ICore["estimate"] = (files, model) => ask("estimate", { files, model });

  start: ICore["start"] = (request) => ask("start", { request });
  translations: ICore["translations"] = () => ask("translations");
  progress: ICore["progress"] = (id) => ask("progress", { id });
  report: ICore["report"] = (id) => ask("report", { id });
  onChange = (changed: (id: string) => void) =>
    stopping(listen<string>("translation-changed", ({ payload }) => changed(payload)));

  pause: ICore["pause"] = (id) => ask("pause", { id });
  continuing: ICore["continuing"] = (id, model) => ask("continuing", { id, model });
  resume: ICore["resume"] = (id, model, redo) => ask("resume", { id, model, redo });
  remove: ICore["remove"] = (id) => ask("remove", { id });
  document: ICore["document"] = (id, side) => ask("document", { id, side });
  open: ICore["open"] = (id) => ask("open", { id });
  showInFolder: ICore["showInFolder"] = (id) => ask("show_in_folder", { id });
  saveCopy = async (id: string) => {
    const to = await save({ defaultPath: await ask<string>("name_for_a_copy", { id }) });
    if (to === null) return false;
    await ask("save_copy", { id, to });
    return true;
  };

  localModel: ICore["localModel"] = () => ask("local_model");
  downloadLocalModel: ICore["downloadLocalModel"] = () => ask("download_local_model");
  pauseLocalModelDownload: ICore["pauseLocalModelDownload"] = () =>
    ask("pause_local_model_download");
  discardLocalModelDownload: ICore["discardLocalModelDownload"] = () =>
    ask("discard_local_model_download");
  onLocalModelChange = (changed: () => void) =>
    stopping(listen("local-model-changed", () => changed()));
  onLocalModelEnded = (ended: (news: News) => void) =>
    stopping(listen<News>("local-model-ended", ({ payload }) => ended(payload)));
  knownServices: ICore["knownServices"] = () => ask("known_services");
  openKeyPage: ICore["openKeyPage"] = (service) => ask("open_key_page", { service });
  openLicences: ICore["openLicences"] = () => ask("open_licences");
  ownServices: ICore["ownServices"] = () => ask("own_services");
  ownServiceKey: ICore["ownServiceKey"] = (id) => ask("own_service_key", { id });
  modelsAt: ICore["modelsAt"] = (id, address, key) => ask("models_at", { id, address, key });
  checkOwnService: ICore["checkOwnService"] = (entry) => ask("check_own_service", { entry });
  saveOwnService: ICore["saveOwnService"] = (entry) => ask("save_own_service", { entry });
  removeOwnService: ICore["removeOwnService"] = (id) => ask("remove_own_service", { id });
  glossary: ICore["glossary"] = (into) => ask("glossary", { into });
  saveGlossary: ICore["saveGlossary"] = (into, text) => ask("save_glossary", { into, text });
  settings: ICore["settings"] = () => ask("settings");
  saveAppearance: ICore["saveAppearance"] = (appearance) => ask("save_appearance", { appearance });
  saveTextRecogniser: ICore["saveTextRecogniser"] = (id) => ask("save_text_recogniser", { id });
  chooseFolder = () => open({ directory: true });
  saveOutputFolder: ICore["saveOutputFolder"] = (folder) => ask("save_output_folder", { folder });
  savePreset: ICore["savePreset"] = (into, model) => ask("save_preset", { into, model });
  notificationsAllowed: ICore["notificationsAllowed"] = () => ask("notifications_allowed");
  switchNotifications: ICore["switchNotifications"] = (on) => ask("switch_notifications", { on });
  showNotificationSettings: ICore["showNotificationSettings"] = () =>
    ask("show_notification_settings");
  finderAction: ICore["finderAction"] = () => ask("finder_action");
  switchFinderAction: ICore["switchFinderAction"] = (on) => ask("switch_finder_action", { on });
  switchWarning: ICore["switchWarning"] = (warning, on) => ask("switch_warning", { warning, on });
}

/** Asks the engine. It refuses with a sentence for the user. */
async function ask<Answer>(command: string, given?: Record<string, unknown>): Promise<Answer> {
  try {
    return await invoke<Answer>(command, given);
  } catch (problem) {
    throw new Error(typeof problem === "string" ? problem : "Something unexpected went wrong.", {
      cause: problem,
    });
  }
}

/** Ends a subscription, also one that is still being made. */
function stopping(subscribed: Promise<() => void>): () => void {
  return () => {
    void subscribed.then((stop) => stop());
  };
}
