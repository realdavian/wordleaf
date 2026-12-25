import type { DrawingName } from "./drawings";

/** What is in the bubble over its head. */
export type Thought = Extract<
  DrawingName,
  "dots1" | "dots2" | "dots3" | "letterA" | "letterWen" | "question" | "bulb" | "heart"
>;

/** How the sprout is at one moment. */
export type Pose = {
  /** Where its eyes look: `x` from 0 to 3, `y` from 0 to 2, from the upper left corner of its glasses. */
  eyes: { x: number; y: number } | "closed" | "happy";
  mouth: "mouth" | "smile" | "wonder";
  leaves: "leaves" | "leavesSwayed" | "leavesUp";
  /** How far its head is down: 1 now and then with its breath, and -1 when it is up for joy. */
  down: -1 | 0 | 1;
  /** Pushes its glasses up with one hand: 1 while the hand is there, 2 when they are up. */
  glasses: 0 | 1 | 2;
  /** How much of the two pages is read, in steps. */
  read: number;
  /** How far the page that is being turned has come, from 1 to 5. */
  turning: 0 | 1 | 2 | 3 | 4 | 5;
  /** How large the bubble is, from 1 to 3. */
  bubble: 0 | 1 | 2 | 3;
  thought: Thought | null;
};

export const LINES = 3;
export const STEPS_IN_A_LINE = 5;
/** On both pages. */
export const STEPS_TO_READ = 2 * LINES * STEPS_IN_A_LINE;

/** Reading, with nothing special about it. It is also what is shown when nothing may move. */
export const AT_REST: Pose = {
  eyes: { x: 1, y: 2 },
  mouth: "mouth",
  leaves: "leaves",
  down: 0,
  glasses: 0,
  read: 0,
  turning: 0,
  bubble: 0,
  thought: null,
};

type Change = Partial<Pose>;
const held = (steps: number, change: Change): Change[] =>
  Array.from({ length: steps }, () => change);

const UP: Change = { eyes: { x: 3, y: 0 } };
const TURNS = [1, 2, 3, 4, 5] as const;

/** The bubble comes up, one thought after another is in it, and it goes away. */
function thinks(thoughts: [Thought, number][], ending: Change[]): Change[] {
  return [
    ...held(2, UP),
    ...held(2, { ...UP, bubble: 1 }),
    ...held(2, { ...UP, bubble: 2 }),
    ...held(2, { ...UP, bubble: 3 }),
    ...thoughts.flatMap(([thought, steps]) =>
      held(steps, { ...UP, mouth: "wonder", bubble: 3, thought }),
    ),
    ...ending,
    { ...UP, bubble: 2 },
    { ...UP, bubble: 1 },
  ];
}

const DOTS: [Thought, number][] = [
  ["dots1", 3],
  ["dots2", 3],
  ["dots3", 4],
];
/** Hops for joy. */
const hops = (change: Change): Change[] =>
  ([-1, -1, 0, 0, -1, -1, 0, 0] as const).map((down) => ({
    eyes: "happy",
    mouth: "smile",
    leaves: down < 0 ? "leavesUp" : "leaves",
    down,
    ...change,
  }));
const pleased = (thought: Thought): Change[] => hops({ bubble: 3, thought });

/** What it does now and then between two pages. */
export const MOMENTS: Change[][] = [
  thinks([["letterA", 7], ...DOTS], pleased("letterWen")),
  thinks([["question", 7], ...DOTS], pleased("bulb")),
  thinks(DOTS, pleased("heart")),
  // Its glasses have slipped down.
  [
    ...held(2, { eyes: { x: 1, y: 1 }, glasses: 1 }),
    ...held(3, { eyes: "closed", glasses: 2 }),
    ...held(2, { eyes: { x: 1, y: 1 }, glasses: 1 }),
  ],
  // It looks up at whoever is watching.
  [
    ...held(4, { eyes: { x: 1, y: 1 } }),
    { eyes: "closed" },
    ...held(2, { eyes: { x: 1, y: 1 } }),
    ...hops({}),
  ],
];

/** Reads and reads. Every page is a little different, so that it does not look like the same film again and again. */
export function* reading(random: () => number = Math.random): Generator<Pose, never> {
  let step = 0;
  let last = -1;
  const pose = (change: Change): Pose => {
    step += 1;
    return {
      ...AT_REST,
      leaves: step % 14 < 7 ? "leaves" : "leavesSwayed",
      down: step % 12 < 6 ? 0 : 1,
      ...change,
    };
  };
  const moment = function* (read: number) {
    // Another one than the last time.
    let next = Math.floor(random() * (MOMENTS.length - 1));
    if (next >= last && last >= 0) next += 1;
    last = next;
    for (const change of MOMENTS[next] ?? []) yield pose({ ...change, read });
  };

  for (;;) {
    for (let read = 0; read < STEPS_TO_READ; read += 1) {
      const isRight = read >= STEPS_TO_READ / 2;
      const into = read % STEPS_IN_A_LINE;
      const x = Math.min(3, Math.floor(into / 2) + (isRight ? 1 : 0));
      // It blinks at the end of a line, but not of each.
      if (into === 0 && random() < 0.3) yield pose({ eyes: "closed", read });
      yield pose({ eyes: { x, y: 2 }, read });
      // At the end of the left page something may come to its mind.
      if (read === STEPS_TO_READ / 2 - 1 && random() < 0.6) yield* moment(read + 1);
    }
    // Sometimes it leafs on over several pages.
    const pages = random() < 0.3 ? 3 : 1;
    for (let page = 0; page < pages; page += 1) {
      const read = page === 0 ? STEPS_TO_READ : 0;
      for (const turning of TURNS) {
        const x = turning < 3 ? 3 : turning === 3 ? 1 : 0;
        yield pose({ eyes: { x, y: 1 }, turning, read: turning > 2 ? 0 : read });
      }
    }
  }
}
