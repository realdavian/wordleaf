import type {
  Appearance,
  Continuing,
  Estimate,
  KnownService,
  Language,
  LocalModelState,
  LookedAt,
  Model,
  News,
  OwnService,
  OwnServiceEntry,
  Progress,
  ReportedText,
  Settings,
  Side,
  StartRequest,
  Translation,
  Warning,
} from "./types";

/**
 * Everything the window asks of the engine. A request that fails rejects with an `Error` whose message is a sentence for
 * the user.
 */
export interface ICore {
  /** Shows the system's window for choosing files. */
  chooseFiles: () => Promise<string[]>;
  /** Calls back with the files that are dropped on the window, and with whether some are held over it. */
  onDrop: (dropped: (files: string[]) => void, isOver: (over: boolean) => void) => () => void;
  /** Calls back with files that were opened with the app from outside, also with those from before this was asked. */
  onOpened: (opened: (files: string[]) => void) => () => void;
  /** Calls back with the translation that the user wants to see, after a click on a notification of the system. */
  onShow: (show: (id: string) => void) => () => void;
  /** Calls back when the last translation has ended while the user is looking at the window. */
  onEnded: (ended: (news: News) => void) => () => void;
  lookAt: (files: string[]) => Promise<LookedAt>;
  /** What the first sheet of a file is shown with: of a PDF its first page as a picture (PNG), of others the file itself. */
  firstSheet: (file: string) => Promise<ArrayBuffer>;

  models: () => Promise<Model[]>;
  languagesInto: (model: string) => Promise<Language[]>;
  languagesFrom: () => Promise<Language[]>;
  estimate: (files: string[], model: string) => Promise<Estimate>;

  /** Starts one translation for each file and answers with their ids. */
  start: (request: StartRequest) => Promise<string[]>;
  translations: () => Promise<Translation[]>;
  progress: (id: string) => Promise<Progress>;
  report: (id: string) => Promise<ReportedText[]>;
  /** Calls back when something of a translation has changed. */
  onChange: (changed: (id: string) => void) => () => void;

  pause: (id: string) => Promise<void>;
  continuing: (id: string, model: string) => Promise<Continuing>;
  /** `redo` also translates again what another model has translated. */
  resume: (id: string, model: string, redo: boolean) => Promise<void>;
  /** Removes it with everything the app has saved of it. A finished file stays where it is. */
  remove: (id: string) => Promise<void>;
  /** The content of the original or of the finished file. Both are kept with the translation. */
  document: (id: string, side: Side) => Promise<ArrayBuffer>;
  /** Opens the finished file in its own app. Answers `false` when it is no longer where it was. */
  open: (id: string) => Promise<boolean>;
  /** Answers `false` when the finished file is no longer where it was. */
  showInFolder: (id: string) => Promise<boolean>;
  /** Asks where to, and answers whether a copy was saved. */
  saveCopy: (id: string) => Promise<boolean>;

  localModel: () => Promise<LocalModelState>;
  /** Fetches the model for this computer, or goes on where that was stopped. Answers at once. */
  downloadLocalModel: () => Promise<void>;
  /** What was fetched stays. */
  pauseLocalModelDownload: () => Promise<void>;
  /** Stops it and removes what was fetched. */
  discardLocalModelDownload: () => Promise<void>;
  /** Calls back when something about the model for this computer has changed. */
  onLocalModelChange: (changed: () => void) => () => void;
  /** Calls back when its download has ended by itself while the user is looking at the window. */
  onLocalModelEnded: (ended: (news: News) => void) => () => void;
  /** The services whose addresses the app knows. */
  knownServices: () => Promise<KnownService[]>;
  /** Opens the page in the browser where a known service gives out keys. */
  openKeyPage: (service: string) => Promise<void>;
  /** Opens the licences of the app, and of everything that it is made with, in the app for texts. */
  openLicences: () => Promise<void>;
  ownServices: () => Promise<OwnService[]>;
  /** The whole key of a service, for the user who asks to see it. */
  ownServiceKey: (id: string) => Promise<string>;
  /**
   * The models that answer at an address. Without a key the saved one of the service with this id is used, if it is for
   * the same address.
   */
  modelsAt: (id: string | null, address: string, key: string | null) => Promise<string[]>;
  /**
   * Tries a service with one small translation. Answers why it does not work at the moment, or `null` when it does, and
   * rejects when it cannot be saved like this.
   */
  checkOwnService: (entry: OwnServiceEntry) => Promise<string | null>;
  saveOwnService: (entry: OwnServiceEntry) => Promise<string>;
  removeOwnService: (id: string) => Promise<void>;
  /** The user's own words for terms, one in each line. */
  glossary: (into: string) => Promise<string>;
  saveGlossary: (into: string, text: string) => Promise<void>;
  settings: () => Promise<Settings>;
  /** Light, dark or as the system is, for the whole app at once. */
  saveAppearance: (appearance: Appearance) => Promise<void>;
  /** What reads text in pictures from now on, by its id. */
  saveTextRecogniser: (id: string) => Promise<void>;
  /** Shows the system's window for choosing a folder. `null` when the user has chosen none. */
  chooseFolder: () => Promise<string | null>;
  /** `null` puts finished files beside their originals. */
  saveOutputFolder: (folder: string | null) => Promise<void>;
  /** What files are translated into and with that are handed over from outside. */
  savePreset: (into: string, model: string) => Promise<void>;
  /** Whether the system shows the app's notifications. `null` when the user has not been asked yet. */
  notificationsAllowed: () => Promise<boolean | null>;
  /** Answers whether they are on now: when they are switched on for the first time, the system asks the user. */
  switchNotifications: (on: boolean) => Promise<boolean>;
  /** Shows the page of the system where the user can allow them after a no. */
  showNotificationSettings: () => Promise<void>;
  /** Whether the action is in Finder's menu. `null` where there is no Finder. */
  finderAction: () => Promise<boolean | null>;
  switchFinderAction: (on: boolean) => Promise<void>;
  /** Whether this warning is shown from now on. */
  switchWarning: (warning: Warning, on: boolean) => Promise<void>;
}
