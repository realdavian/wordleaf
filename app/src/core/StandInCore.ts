import type { ICore } from "./ICore";
import type {
  Appearance,
  Continuing,
  KnownService,
  Language,
  LocalModelState,
  LookedAtFile,
  Model,
  ModelDownload,
  News,
  OwnService,
  OwnServiceEntry,
  Progress,
  ReportedText,
  Settings,
  Side,
  Sheet,
  StartRequest,
  TextState,
  Translation,
  Warning,
} from "./types";

const LANGUAGES: Language[] = [
  { code: "ar", name: "Arabic" },
  { code: "zh", name: "Chinese" },
  { code: "en", name: "English" },
  { code: "fr", name: "French" },
  { code: "de", name: "German" },
  { code: "ja", name: "Japanese" },
  { code: "es", name: "Spanish" },
];

const known = (name: string, address: string, hasKeyPage = true): KnownService => ({
  name,
  address,
  places: [new URL(address).host],
  hasKeyPage,
});

const KNOWN: KnownService[] = [
  known("Anthropic", "https://api.anthropic.com/v1"),
  known("DeepSeek", "https://api.deepseek.com"),
  known("Google Gemini", "https://generativelanguage.googleapis.com/v1beta/openai"),
  known("OpenAI", "https://api.openai.com/v1"),
  known("OpenRouter", "https://openrouter.ai/api/v1"),
  {
    ...known("Qwen (Alibaba Cloud)", "https://dashscope-intl.aliyuncs.com/compatible-mode/v1"),
    places: ["dashscope-intl.aliyuncs.com", ".ap-southeast-1.maas.aliyuncs.com"],
  },
  known("Ollama", "http://localhost:11434/v1", false),
];

const NOT_HERE = "The model is not on this computer yet. Download it in Settings.";
const LOCAL: Model = { id: "local", name: "Hy-MT3 1.8B", sendsTo: null, unavailable: null };

export type Saved = { translation: Translation; progress: Progress; report: ReportedText[] };

/** Stands in for the engine in a browser and in tests: it keeps everything in memory and translates nothing. */
const hintOf = (key: string) =>
  key.length < 20 ? "•".repeat(16) : `${key.slice(0, 3)}${"•".repeat(16)}${key.slice(-4)}`;

export class StandInCore implements ICore {
  files: LookedAtFile[] = [];
  refused: { path: string; name: string; why: string }[] = [];
  saved: Saved[] = [];
  own: OwnService[] = [];
  /** By the id of the service. */
  readonly keys = new Map<string, string>();
  /** By the host that has them. */
  modelsOf = new Map([["api.deepseek.com", ["deepseek-flash", "deepseek-v4-pro"]]]);
  /** The model for this computer as long as it is not here. */
  download: ModelDownload | null = null;
  /** What does not work with a service while it is being set up. */
  trouble: string | null = null;
  glossaries = new Map<string, string>();
  kept: Settings = {
    hiddenWarnings: [],
    lastInto: "zh",
    lastModel: null,
    lastPageReading: "accurate",
    outputFolder: null,
    presetInto: null,
    presetModel: null,
    appearance: "system",
    notifications: true,
    textRecognisers: [
      { id: "recognise-text", name: "Apple Vision (faster)" },
      { id: "recognise-text-paddleocr", name: "PaddleOCR (more languages)" },
    ],
    textRecogniser: "recognise-text",
  };
  contents = {
    original: "# A heading\n\nSome text.",
    translated: "# Ein Titel\n\nEtwas Text.",
  };
  /** By the path of the file. */
  firstSheets = new Map<string, Uint8Array>();
  isInFinder: boolean | null = false;
  areNotificationsAllowed: boolean | null = null;
  /** What the user answers when the system asks about them. */
  allowsNotifications = true;
  /** Whether finished files are still where they were put. */
  isFileThere = true;
  folder: string | null = "/Users/me/Translated";
  continuingAnswer: Continuing = { madeBy: [], left: 0, differs: false };
  /** The calls that change something, in order. */
  calls: string[] = [];
  /** Hands files over, or asks for a translation, as from outside the window. */
  handOver: (files: string[]) => void = () => undefined;
  showFromOutside: (id: string) => void = () => undefined;
  end: (news: News) => void = () => undefined;
  localModelEnded: (news: News) => void = () => undefined;
  private localModelChanged: () => void = () => undefined;
  private listeners = new Set<(id: string) => void>();
  private timers = new Map<string, ReturnType<typeof setInterval>>();

  /** `pace` is how long a text takes, in milliseconds; 0 leaves every translation where it is. */
  constructor(private pace = 0) {}

  chooseFiles = () => Promise.resolve(this.files.map((file) => file.path));
  onDrop = () => () => undefined;
  onOpened = (opened: (files: string[]) => void) => {
    this.handOver = opened;
    return () => undefined;
  };
  onShow = (show: (id: string) => void) => {
    this.showFromOutside = show;
    return () => undefined;
  };
  onEnded = (ended: (news: News) => void) => {
    this.end = ended;
    return () => undefined;
  };
  lookAt = (files: string[]) =>
    Promise.resolve({
      files: this.files.filter((file) => files.includes(file.path)),
      refused: this.refused,
    });

  firstSheet = (file: string) => {
    const content = this.firstSheets.get(file);
    return content
      ? Promise.resolve(new Uint8Array(content).buffer)
      : Promise.reject(new Error("The file cannot be read."));
  };

  document = (id: string, side: Side) => {
    this.calls.push(`document ${this.find(id).translation.name} ${side}`);
    return Promise.resolve(new TextEncoder().encode(this.contents[side]).buffer);
  };

  models = () => {
    const own = this.own.flatMap((service) =>
      service.models.map((model) => ({
        id: `${service.id}/${model}`,
        name: `${service.name} / ${model}`,
        sendsTo: service.address.startsWith("http:") ? null : new URL(service.address).host,
        unavailable: null,
      })),
    );
    const local = { ...LOCAL, unavailable: this.download === null ? null : NOT_HERE };
    return Promise.resolve([local, ...own]);
  };
  languagesInto = () => Promise.resolve(LANGUAGES);
  languagesFrom = () => Promise.resolve(LANGUAGES);
  estimate = (_: string[], model: string) =>
    Promise.resolve({ dollars: model === "local" ? null : 0.02 });

  start = async (request: StartRequest) => {
    this.calls.push(
      `start ${request.files.length} ${request.from}-${request.into} ${request.model}` +
        (request.pageReading === "fast" ? " fast" : ""),
    );
    this.kept = { ...this.kept, lastPageReading: request.pageReading };
    const models = await this.models();
    const model = models.find((known) => known.id === request.model) ?? LOCAL;
    return request.files.map((path) => {
      const file = this.files.find((known) => known.path === path);
      const id = `t${this.saved.length + 1}`;
      const sheets = sheetsOf(file);
      const texts = sheets.reduce((sum, sheet) => sum + sheet.texts.length, 0);
      this.saved.push({
        translation: {
          id,
          name: file?.name ?? path,
          fileType: file?.fileType ?? "PDF",
          from: languageOf(request.from),
          into: languageOf(request.into),
          model,
          state: "running",
          doing: "translating",
          texts,
          settled: 0,
          keptOriginal: 0,
          worthChecking: 0,
          startedAt: Date.now() / 1000,
          secondsLeft: null,
          stop: null,
          output: null,
        },
        progress: { sheets, states: Array.from({ length: texts }, () => "waiting") },
        report: [],
      });
      this.run(id);
      return id;
    });
  };

  translations = () => Promise.resolve(this.saved.map((saved) => ({ ...saved.translation })));
  progress = (id: string) => {
    const { sheets, states } = this.find(id).progress;
    return Promise.resolve({ sheets, states: [...states] });
  };
  report = (id: string) => Promise.resolve(this.find(id).report);
  onChange = (changed: (id: string) => void) => {
    this.listeners.add(changed);
    return () => this.listeners.delete(changed);
  };

  pause = (id: string) => {
    this.calls.push(`pause ${id}`);
    this.stopRunning(id);
    this.change(id, {
      state: "stopped",
      doing: null,
      stop: {
        why: "It was paused.",
        whatToDo: "Resume to go on from where it stopped.",
        action: "resume",
        wasAskedFor: true,
      },
    });
    return Promise.resolve();
  };
  continuing = () => Promise.resolve(this.continuingAnswer);
  resume = async (id: string, model: string, redo: boolean) => {
    this.calls.push(`resume ${id} ${model}${redo ? " redo" : ""}`);
    const found = (await this.models()).find((known) => known.id === model) ?? LOCAL;
    this.change(id, { state: "running", doing: "translating", stop: null, model: found });
    this.run(id);
  };
  remove = (id: string) => {
    this.calls.push(`remove ${id}`);
    this.stopRunning(id);
    this.saved = this.saved.filter((saved) => saved.translation.id !== id);
    this.tell(id);
    return Promise.resolve();
  };
  open = async (id: string) => {
    await this.note(`open ${id}`);
    return this.isFileThere;
  };
  showInFolder = async (id: string) => {
    await this.note(`show ${id}`);
    return this.isFileThere;
  };
  saveCopy = async (id: string) => {
    await this.note(`copy ${id}`);
    this.isFileThere = true;
    return true;
  };

  localModel = (): Promise<LocalModelState> => {
    const { download } = this;
    const isHere = download === null;
    return Promise.resolve({
      name: LOCAL.name,
      state: isHere ? "ready" : "missing",
      what: isHere ? "Ready to use." : NOT_HERE,
      download: download && { ...download },
    });
  };
  downloadLocalModel = async () => {
    await this.note("download");
    this.changeDownload({ isRunning: true, problem: null });
  };
  pauseLocalModelDownload = async () => {
    await this.note("pause download");
    this.changeDownload({ isRunning: false, secondsLeft: null });
  };
  discardLocalModelDownload = async () => {
    await this.note("discard download");
    this.changeDownload({ isRunning: false, fetched: 0, secondsLeft: null, problem: null });
  };
  onLocalModelChange = (changed: () => void) => {
    this.localModelChanged = changed;
    return () => undefined;
  };
  onLocalModelEnded = (ended: (news: News) => void) => {
    this.localModelEnded = ended;
    return () => undefined;
  };
  /** Has the download go on, or end when `null` is given. */
  changeDownload = (change: Partial<ModelDownload> | null) => {
    this.download = this.download && change && { ...this.download, ...change };
    this.localModelChanged();
  };
  knownServices = () => Promise.resolve(KNOWN);
  openKeyPage = (service: string) => this.note(`key page of ${service}`);
  openLicences = () => this.note("licences");
  ownServices = () => Promise.resolve([...this.own]);
  ownServiceKey = (id: string) => {
    this.calls.push(`key of ${id}`);
    return Promise.resolve(this.keys.get(id) ?? "");
  };
  modelsAt = (id: string | null, address: string, key: string | null) => {
    const { host } = new URL(address);
    this.calls.push(`models at ${host}${key === null ? "" : ` with ${key}`}`);
    const isKeySaved = this.own.some((service) => service.id === id && service.hasKey);
    if (key === null && !isKeySaved && address.startsWith("https:"))
      return Promise.reject(new Error(`${host} needs a key.`));
    if (key === "sk-wrong") return Promise.reject(new Error(`${host} refused the key.`));
    return Promise.resolve(this.modelsOf.get(host) ?? []);
  };
  checkOwnService = (entry: OwnServiceEntry) => {
    this.calls.push(`check ${entry.models.join(" ")}`);
    return Promise.resolve(this.trouble);
  };
  saveOwnService = (entry: OwnServiceEntry) => {
    const id = entry.id ?? `service-${this.own.length + 1}`;
    const before = this.own.find((service) => service.id === id);
    const { host } = new URL(entry.address);
    const usual = KNOWN.find(({ places }) => places.includes(host))?.name ?? host;
    if (entry.key !== null) this.keys.set(id, entry.key);
    const service: OwnService = {
      id,
      name: entry.name || usual,
      address: entry.address,
      models: entry.models,
      hasKey: entry.key !== null || (before?.hasKey ?? false),
      keyHint: entry.key === null ? (before?.keyHint ?? null) : hintOf(entry.key),
    };
    this.own = before
      ? this.own.map((known) => (known.id === id ? service : known))
      : [...this.own, service];
    this.calls.push(`save ${service.name}`);
    return Promise.resolve(id);
  };
  removeOwnService = (id: string) => {
    this.own = this.own.filter((service) => service.id !== id);
    return this.note(`remove ${id}`);
  };
  glossary = (into: string) => Promise.resolve(this.glossaries.get(into) ?? "");
  saveGlossary = (into: string, text: string) => {
    this.glossaries.set(into, text);
    return this.note(`glossary ${into}`);
  };
  settings = () => Promise.resolve({ ...this.kept });
  switchWarning = (warning: Warning, on: boolean) => {
    const others = this.kept.hiddenWarnings.filter((hidden) => hidden !== warning);
    this.kept = { ...this.kept, hiddenWarnings: on ? others : [...others, warning] };
    return this.note(`warning ${warning} ${on ? "on" : "off"}`);
  };

  saveAppearance = (appearance: Appearance) => {
    this.kept = { ...this.kept, appearance };
    return this.note(`appearance ${appearance}`);
  };
  saveTextRecogniser = (textRecogniser: string) => {
    this.kept = { ...this.kept, textRecogniser };
    return this.note(`text recogniser ${textRecogniser}`);
  };
  chooseFolder = () => Promise.resolve(this.folder);
  saveOutputFolder = (outputFolder: string | null) => {
    this.kept = { ...this.kept, outputFolder };
    return this.note(`folder ${outputFolder ?? "beside"}`);
  };
  savePreset = (presetInto: string, presetModel: string) => {
    this.kept = { ...this.kept, presetInto, presetModel };
    return this.note(`preset ${presetInto} ${presetModel}`);
  };
  notificationsAllowed = () => Promise.resolve(this.areNotificationsAllowed);
  switchNotifications = async (on: boolean) => {
    this.kept = { ...this.kept, notifications: on };
    if (on) this.areNotificationsAllowed ??= this.allowsNotifications;
    await this.note(`notifications ${on ? "on" : "off"}`);
    return on && this.areNotificationsAllowed === true;
  };
  showNotificationSettings = () => this.note("notification settings");
  finderAction = () => Promise.resolve(this.isInFinder);
  switchFinderAction = (on: boolean) => {
    this.isInFinder = on;
    return this.note(`finder ${on ? "on" : "off"}`);
  };

  /** Changes a saved translation as the engine would, and tells the window. */
  change(id: string, changes: Partial<Translation>) {
    Object.assign(this.find(id).translation, changes);
    this.tell(id);
  }

  private note(call: string) {
    this.calls.push(call);
    return Promise.resolve();
  }

  private find(id: string): Saved {
    const saved = this.saved.find((known) => known.translation.id === id);
    if (!saved) throw new Error("This translation is no longer there.");
    return saved;
  }

  private tell(id: string) {
    for (const changed of this.listeners) changed(id);
  }

  private stopRunning(id: string) {
    clearInterval(this.timers.get(id));
    this.timers.delete(id);
  }

  private run(id: string) {
    if (this.pace === 0) return;
    const { progress, report } = this.find(id);
    const atOnce = 6;
    let next = progress.states.findIndex((state) => state === "waiting" || state === "working");
    const step = () => {
      const { states } = progress;
      for (let index = next; index < Math.min(next + atOnce, states.length); index += 1) {
        states[index] = index < next + 2 ? outcomeOf(index) : "working";
        if (states[index] === "keptOriginal") {
          report.push({
            place: `page ${sheetOf(progress.sheets, index)}`,
            outcome: "keptOriginal",
            reason: "The model gave no translation, so the original is kept.",
          });
        }
      }
      next += 2;
      const count = (wanted: TextState) => states.filter((state) => state === wanted).length;
      const settled = states.length - count("waiting") - count("working");
      const isDone = settled === states.length;
      this.change(id, {
        settled,
        keptOriginal: count("keptOriginal"),
        worthChecking: count("worthChecking"),
        secondsLeft: isDone ? null : ((states.length - settled) * this.pace) / 2000,
        ...(isDone && { state: "done", doing: null, output: "/Users/me/Documents/report.pdf" }),
      });
      if (isDone) this.stopRunning(id);
    };
    this.timers.set(id, setInterval(step, this.pace));
  }
}

function outcomeOf(index: number): TextState {
  if (index === 47) return "keptOriginal";
  return index % 61 === 60 ? "worthChecking" : "done";
}

function sheetOf(sheets: Sheet[], index: number): string {
  let before = 0;
  for (const sheet of sheets) {
    before += sheet.texts.length;
    if (index < before) return sheet.name;
  }
  return "";
}

function languageOf(code: string): Language {
  return LANGUAGES.find((language) => language.code === code) ?? { code, name: code };
}

function sheetsOf(file: LookedAtFile | undefined): Sheet[] {
  const count = file?.pages?.count ?? 6;
  const size = (page: number, line: number) => 40 + ((page * 97 + line * 211) % 520);
  return Array.from({ length: count }, (_, page) => ({
    name: String(page + 1),
    texts: Array.from({ length: 5 + ((page * 5) % 6) }, (_, line) =>
      line === 0 ? 30 : size(page, line),
    ),
  }));
}
