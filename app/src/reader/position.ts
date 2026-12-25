/**
 * A place in a document: a part of it, and how far into that part, from 0 to 1. What is above the first part of the
 * document and below its last one are parts of their own here.
 */
export type Position = { part: number; into: number };

type Box = { top: number; height: number };

/** The parts with what is above and below them, in a column that begins at `top` and is `height` high. */
export function withEnds(parts: Box[], { top, height }: Box): Box[] {
  const first = parts[0] ?? { top: top + height, height: 0 };
  const last = parts.at(-1) ?? first;
  const end = last.top + last.height;
  return [
    { top, height: first.top - top },
    ...parts,
    { top: end, height: Math.max(0, top + height - end) },
  ];
}

/** The place that is at `line`, both measured from the same point. */
export function positionAt(boxes: Box[], line: number): Position {
  let part = 0;
  for (const [index, box] of boxes.entries()) {
    if (box.top > line) break;
    part = index;
  }
  const box = boxes[part];
  if (!box || box.height <= 0) return { part, into: 0 };
  return { part, into: Math.min(1, Math.max(0, (line - box.top) / box.height)) };
}

/**
 * The same place in the other version of the document. When a version has more parts than the other, places are matched
 * by how far they are into the whole.
 */
export function matching({ part, into }: Position, parts: number, others: number): Position {
  if (parts === others || parts === 0 || others === 0) return { part, into };
  const place = ((part + into) / parts) * others;
  const other = Math.min(others - 1, Math.floor(place));
  return { part: other, into: Math.min(1, place - other) };
}
