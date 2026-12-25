import type { LookedAtFile, Translation } from "./types";
import { StandInCore } from "./StandInCore";

const PAPER: LookedAtFile = {
  path: "/Users/me/Documents/vaswani-2017-attention.pdf",
  name: "vaswani-2017-attention.pdf",
  fileType: "PDF",
  bytes: 2_100_000,
  pages: { count: 15, are: "pages" },
  picturePages: 2,
  hasReadingChoice: true,
  texts: 412,
  language: "en",
  title: "Attention Is All You Need",
  firstSheet: [340, 60, 30, 980, 30, 420, 610, 380],
};

const SLIDES: LookedAtFile = {
  ...PAPER,
  path: "/Users/me/Documents/learning-standards.pptx",
  name: "learning-standards.pptx",
  fileType: "PowerPoint",
  pages: { count: 48, are: "slides" },
  picturePages: 0,
  hasReadingChoice: false,
  texts: 489,
  title: "Learning Standards",
  firstSheet: [40, 90, 60],
};

const FLASH = "service-1/deepseek-flash";

const MANY = ["claude-opus-5.6", "claude-sonnet-5.6", "gemini-4-neon", "gpt-6-luna", "gpt-6-sol"]
  .concat(["deepseek-v4-pro", "glm-5.3", "kimi-k3.1-pro", "mistral-large", "qwen3.8-max"])
  .map((model) => `example/${model}`);

/** Examples to look at in a browser: `?show=ready`, `running`, `stopped`, `done`, `first` without any model, `fetching`. */
export async function exampleCore(show: string | null): Promise<StandInCore> {
  const core = new StandInCore(show === "still" ? 0 : 60);
  core.files = [PAPER];
  if (show === "several") core.files.push(SLIDES);
  core.modelsOf.set("openrouter.ai", MANY);
  await core.saveOwnService({
    id: null,
    name: "",
    address: "https://api.deepseek.com",
    models: ["deepseek-flash", "deepseek-v4-pro"],
    key: "sk-example-0123456789abcdef9c1a",
  });
  if (show === "new") return core;
  if (show === "first" || show === "fetching") {
    const isRunning = show === "fetching";
    core.own = [];
    core.download = {
      size: 1_465_099_111,
      fetched: isRunning ? 640_000_000 : 0,
      isRunning,
      secondsLeft: isRunning ? 170 : null,
      problem: null,
    };
    return core;
  }

  const day = 86_400;
  const earlier: [string, string, Partial<Translation>][] = [
    [PAPER.path, "ja", { name: "mietvertrag-scan.pdf", startedAt: Date.now() / 1000 - day }],
    [SLIDES.path, "de", { startedAt: Date.now() / 1000 - 3 * day }],
    [PAPER.path, "fr", { name: "survey-results.docx", fileType: "Word" }],
  ];
  const still = new StandInCore(0);
  still.files = [PAPER, SLIDES];
  still.own = core.own;
  for (const [path, into, changes] of earlier) {
    const [id] = await still.start({
      files: [path],
      from: "en",
      into,
      model: FLASH,
      pageReading: "accurate",
    });
    if (!id) continue;
    const saved = still.saved.find((known) => known.translation.id === id);
    if (!saved) continue;
    const { texts } = saved.translation;
    saved.progress.states.fill("done");
    still.change(id, {
      state: "done",
      doing: null,
      settled: texts,
      output: "/Users/me/Documents/file.pdf",
      ...changes,
    });
  }
  const last = still.saved[2];
  if (last) {
    const settled = 61;
    last.progress.states.fill("waiting", settled);
    last.progress.states[12] = "keptOriginal";
    last.progress.states[30] = "worthChecking";
    last.report = [
      {
        place: "page 2, under “Methods”",
        outcome: "keptOriginal",
        reason: "The model gave no translation, so the original is kept.",
      },
      {
        place: "page 4, under “Results”",
        outcome: "worthChecking",
        reason: "The number 3,512 of the original is not in the translation.",
      },
    ];
    Object.assign(last.translation, {
      state: "stopped",
      settled,
      keptOriginal: 1,
      worthChecking: 1,
      output: null,
      stop: {
        why: "The provider’s account has no credit left.",
        whatToDo: "Add credit with the provider, then resume.",
        action: "addCredit",
        wasAskedFor: false,
      },
    } satisfies Partial<Translation>);
    core.continuingAnswer = {
      madeBy: [{ model: "DeepSeek / deepseek-flash", texts: settled }],
      left: last.translation.texts - settled,
      differs: true,
    };
  }
  core.saved = still.saved;
  return core;
}
