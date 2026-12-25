import { useChange } from "../core/queries";
import { type Toast, useToast } from "./Toasts";

/**
 * Like `useChange`, and a toast tells when it fails. `done` is for what the user cannot see by looking at the window: a
 * switch that has moved says itself that it worked.
 */
export function useToldChange<Given, Answer>(
  change: (given: Given) => Promise<Answer>,
  done: (answer: Answer, given: Given) => Toast | string | null = () => null,
) {
  const tell = useToast();
  return useChange(async (given: Given) => {
    try {
      const answer = await change(given);
      const said = done(answer, given);
      if (said !== null) tell(typeof said === "string" ? { text: said } : said);
      return answer;
    } catch (problem) {
      const why = problem instanceof Error ? problem.message : "Something unexpected went wrong.";
      tell({ text: why, isProblem: true });
      throw problem;
    }
  });
}
