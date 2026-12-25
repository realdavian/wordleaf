import { isTauri } from "@tauri-apps/api/core";

import type { ICore } from "./ICore";

/** The engine in the app, or a stand-in when the pages are opened in a browser to work on them. */
export async function chosenCore(): Promise<ICore> {
  if (isTauri()) {
    const { TauriCore } = await import("./TauriCore");
    return new TauriCore();
  }
  const { exampleCore } = await import("./exampleCore");
  return exampleCore(new URLSearchParams(location.search).get("show"));
}
