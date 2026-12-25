import { useCore } from "../core/CoreContext";
import type { Translation } from "../core/types";
import type { Toast } from "./Toasts";
import { useToldChange } from "./useToldChange";

/** What can be done with a finished file. When it was moved or deleted, it can be saved again. */
export function useFinishedFile({ id, output }: Translation) {
  const core = useCore();
  const copy = useToldChange(core.saveCopy, (isSaved) => (isSaved ? "The copy is saved." : null));
  const saveCopy = () => copy.mutate(id);
  const unlessThere = (isThere: boolean): Toast | null => {
    if (isThere) return null;
    const name = output?.split(/[\\/]/).at(-1);
    return {
      text: name
        ? `“${name}” was moved or deleted. The app still has the translation.`
        : "The finished file is in no folder yet. The app has the translation.",
      isProblem: true,
      action: { name: name ? "Save it again…" : "Save it…", run: saveCopy },
    };
  };
  const open = useToldChange(core.open, unlessThere);
  const show = useToldChange(core.showInFolder, unlessThere);
  return { open: () => open.mutate(id), showInFolder: () => show.mutate(id), saveCopy };
}
