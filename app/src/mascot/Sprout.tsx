import { memo, useEffect, useState } from "react";

import { DRAWINGS, type DrawingName } from "./drawings";
import { AT_REST, LINES, type Pose, reading, STEPS_IN_A_LINE } from "./scenes";
import styles from "./Sprout.module.css";

/** The sprout is in the middle, with room for the bubble at its right and as much at its left. */
const LEFT = -18;
const WIDTH = 84;
const HEIGHT = 53;
/** How long each pose is shown, in milliseconds. */
const STEP = 130;

/** Where the lines on the two pages begin, and how long they are. */
const LINE_STARTS = [15, 27];
const FIRST_LINE = 35;
const LINE_LENGTHS = [8, 7, 8, 8, 8, 5];

/** The right hand while it turns a page. */
const TURNING_HAND: [number, number][] = [
  [32, 30],
  [27, 26],
  [22, 25],
  [16, 27],
  [12, 32],
];

/** The app's mascot: a sprout that reads, turns pages and sometimes thinks. It is only for the eye. */
export function Sprout() {
  const [pose, setPose] = useState<Pose>(AT_REST);

  useEffect(() => {
    if (window.matchMedia("(prefers-reduced-motion: reduce)").matches) return;
    const poses = reading();
    const timer = setInterval(() => {
      if (!document.hidden) setPose(poses.next().value);
    }, STEP);
    return () => clearInterval(timer);
  }, []);

  return <SproutPicture pose={pose} />;
}

export function SproutPicture({ pose }: { pose: Pose }) {
  const { eyes, mouth, leaves, down, glasses, read, turning, bubble, thought } = pose;
  const slipped = glasses === 1 ? 1 : 0;
  return (
    <svg
      className={styles.sprout}
      viewBox={`${LEFT} 0 ${WIDTH} ${HEIGHT}`}
      shapeRendering="crispEdges"
      aria-hidden="true"
      data-testid="mascot"
    >
      <Part name="books" />
      <Part name="legs" />
      <g transform={`translate(0 ${down})`}>
        <Part name="stem" />
        <Part name={leaves} />
        <Part name="head" />
        <Part name={mouth} />
        <g transform={`translate(0 ${slipped})`}>
          <Part name="glasses" />
          {typeof eyes === "string" ? (
            <Part name={eyes} />
          ) : (
            <g transform={`translate(${eyes.x} ${eyes.y})`}>
              <Part name="pupils" />
            </g>
          )}
        </g>
      </g>
      <Part name="book" />
      <Lines read={read} />
      <Hand at={[9, 38]} />
      {turning > 0 && <Part name={`turning${turning as 1 | 2 | 3 | 4 | 5}`} />}
      <Hand at={glasses > 0 ? [33, 21 + slipped] : (TURNING_HAND[turning - 1] ?? [35, 38])} />
      {bubble > 0 && <Part name={`bubble${bubble as 1 | 2 | 3}`} />}
      {thought && <Part name={thought} />}
    </svg>
  );
}

/** The lines on the pages. They get dark as they are read, as those of the document do when it is translated. */
function Lines({ read }: { read: number }) {
  return LINE_LENGTHS.map((length, line) => {
    const x = LINE_STARTS[Math.floor(line / LINES)];
    const y = FIRST_LINE + 2 * (line % LINES);
    const steps = Math.min(STEPS_IN_A_LINE, Math.max(0, read - line * STEPS_IN_A_LINE));
    const done = Math.round((length * steps) / STEPS_IN_A_LINE);
    return (
      <g key={line}>
        <path className={styles.l} d={`M${x} ${y}h${length}v1h-${length}z`} />
        {done > 0 && <path className={styles.G} d={`M${x} ${y}h${done}v1h-${done}z`} />}
      </g>
    );
  });
}

function Hand({ at: [x, y] }: { at: [number, number] }) {
  return (
    <g transform={`translate(${x} ${y})`}>
      <Part name="hand" />
    </g>
  );
}

const Part = memo(function Part({ name }: { name: DrawingName }) {
  return [...pathsOf(name)].map(([colour, path]) => (
    <path key={colour} className={styles[colour]} d={path} />
  ));
});

const made = new Map<DrawingName, Map<string, string>>();

/** One path for each colour, made when it is first needed. */
export function pathsOf(name: DrawingName): Map<string, string> {
  const known = made.get(name);
  if (known) return known;
  const paths = new Map<string, string>();
  const { x, y, rows } = DRAWINGS[name];
  rows.forEach((row, down) => {
    for (const { 0: run, index } of row.matchAll(/([^ ])\1*/g)) {
      const colour = run.charAt(0);
      const length = run.length;
      const before = paths.get(colour) ?? "";
      paths.set(colour, `${before}M${x + index} ${y + down}h${length}v1h-${length}z`);
    }
  });
  made.set(name, paths);
  return paths;
}
