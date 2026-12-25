import { expect, test } from "vitest";

import { DRAWINGS, type DrawingName } from "../src/mascot/drawings";
import { MOMENTS, type Pose, reading, STEPS_TO_READ } from "../src/mascot/scenes";
import { pathsOf } from "../src/mascot/Sprout";

/** The same numbers in every run. */
function chance(seed: number) {
  let state = seed;
  return () => {
    state = (state * 16_807) % 2_147_483_647;
    return state / 2_147_483_647;
  };
}

function poses(count: number, random: () => number): Pose[] {
  const all = reading(random);
  return Array.from({ length: count }, () => all.next().value);
}

test("each part of the sprout is drawn from its rows of letters", () => {
  const { x, y } = DRAWINGS.wonder;
  // Two rows of two pixels in the same colour.
  expect([...pathsOf("wonder")]).toEqual([["G", `M${x} ${y}h2v1h-2zM${x} ${y + 1}h2v1h-2z`]]);
  for (const name of Object.keys(DRAWINGS) as DrawingName[]) {
    expect(pathsOf(name).size, name).toBeGreaterThan(0);
  }
});

test("the sprout reads both pages to their end before it turns the page", () => {
  const all = poses(2000, chance(7));
  const turned = all.flatMap(({ turning }, index) => (turning === 1 ? [index] : []));
  expect(turned.length).toBeGreaterThan(10);
  for (const index of turned) {
    // Or it leafs on right after the page before.
    const { read, turning } = all[index - 1] ?? { read: 0, turning: 0 };
    expect(turning === 5 || read === STEPS_TO_READ - 1).toBe(true);
    expect(all.slice(index, index + 5).map((pose) => pose.turning)).toEqual([1, 2, 3, 4, 5]);
  }
});

test("its eyes follow the lines and stay within its glasses", () => {
  const eyes = poses(2000, chance(3)).flatMap((pose) =>
    typeof pose.eyes === "string" ? [] : [pose.eyes],
  );
  expect(new Set(eyes.map(({ x }) => x))).toEqual(new Set([0, 1, 2, 3]));
  expect(eyes.every(({ x, y }) => x >= 0 && x <= 3 && y >= 0 && y <= 2)).toBe(true);
});

test("it thinks of something now and then, only in an open bubble, and does everything it can", () => {
  const all = poses(6000, chance(11));
  const thoughts = new Set(all.flatMap(({ thought }) => thought ?? []));
  expect(thoughts).toEqual(new Set(MOMENTS.flat().flatMap(({ thought }) => thought ?? [])));
  expect(all.every(({ thought, bubble }) => thought === null || bubble === 3)).toBe(true);
  expect(all.some(({ glasses }) => glasses === 2)).toBe(true);
  // Most of the time it reads.
  expect(all.filter(({ bubble }) => bubble > 0).length).toBeLessThan(all.length / 2);
});
