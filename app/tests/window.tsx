import { QueryClient, QueryClientProvider } from "@tanstack/react-query";
import { render } from "@testing-library/react";
import userEvent from "@testing-library/user-event";

import { App } from "../src/App";
import { CoreProvider } from "../src/core/CoreContext";
import { StandInCore } from "../src/core/StandInCore";
import type { LookedAtFile, OwnServiceEntry } from "../src/core/types";

export const PAPER: LookedAtFile = {
  path: "/docs/paper.pdf",
  name: "paper.pdf",
  fileType: "PDF",
  bytes: 2_100_000,
  pages: { count: 2, are: "pages" },
  picturePages: 0,
  hasReadingChoice: true,
  texts: 15,
  language: "de",
  title: "Ein Titel",
  firstSheet: [40, 300],
};

export const SLIDES: LookedAtFile = {
  ...PAPER,
  path: "/docs/slides.pptx",
  name: "slides.pptx",
  fileType: "PowerPoint",
  pages: { count: 3, are: "slides" },
  hasReadingChoice: false,
};

export const EXAMPLE: OwnServiceEntry = {
  id: null,
  name: "Example",
  address: "https://api.example.com",
  models: ["flash"],
  key: "sk-example",
};

/** The id of its model once it is saved as the first one. */
export const FLASH = "service-1/flash";

/** The whole window with an engine that stands in. */
export async function openWindow(prepare?: (core: StandInCore) => unknown) {
  const core = new StandInCore();
  core.files = [PAPER];
  await prepare?.(core);
  core.calls = [];
  const queries = new QueryClient({ defaultOptions: { queries: { retry: false } } });
  render(
    <QueryClientProvider client={queries}>
      <CoreProvider value={core}>
        <App />
      </CoreProvider>
    </QueryClientProvider>,
  );
  return { core, user: userEvent.setup() };
}
