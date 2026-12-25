import { createContext, useContext } from "react";

import type { ICore } from "./ICore";

const CoreContext = createContext<ICore | null>(null);

export const CoreProvider = CoreContext.Provider;

export function useCore(): ICore {
  const core = useContext(CoreContext);
  if (!core) throw new Error("There is no engine around this part of the window.");
  return core;
}
