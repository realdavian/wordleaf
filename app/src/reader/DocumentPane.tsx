import { useCallback, useEffect, useLayoutEffect, useRef, useState } from "react";

import styles from "./DocumentPane.module.css";
import type { IReadableDocument } from "./IReadableDocument";
import look from "./paneLook.css?inline";
import { matching, type Position, positionAt, withEnds } from "./position";

/** Where a pane is, with how many parts its document has, its two ends included. */
export type Place = Position & { parts: number };

type Props = {
  document: IReadableDocument;
  label: string;
  /** 1 fills the width, up to that of a page. */
  zoom: number;
  /** Where the user has moved one of the panes to. */
  place: Place | null;
  /** Whether it was this one. Otherwise this one follows. */
  isPlaceOwn: boolean;
  /** Called when the document is there, with how many parts it has. */
  onShown?: (parts: number) => void;
  /** Called when the user moves this pane. */
  onMove: (place: Place) => void;
};

/** The line in the pane whose place is kept the same: a little below its upper edge. */
const LINE = 24;
const MARGIN = 20;
/** A page is not wider than this until the user makes it larger. */
const WIDEST = 880;

/**
 * Shows one document in a shadow tree of its own, so that how a document looks and how the window looks have no effect on
 * each other.
 */
export function DocumentPane({
  document: shown,
  label,
  zoom,
  place,
  isPlaceOwn,
  onShown,
  onMove,
}: Props) {
  const host = useRef<HTMLDivElement>(null);
  const column = useRef<HTMLDivElement | null>(null);
  const parts = useRef<HTMLElement[]>([]);
  /** Where this pane was put by the program. What scrolls there is not the user. */
  const wasPut = useRef<number | null>(null);
  const last = useRef<Position>({ part: 0, into: 0 });
  /** Until it has been at the place where the user was when it was opened. */
  const isNew = useRef(true);
  const [width, setWidth] = useState(0);

  useLayoutEffect(() => {
    const pane = host.current;
    if (!pane) return;
    if (!pane.shadowRoot) {
      const root = pane.attachShadow({ mode: "open" });
      const sheet = new CSSStyleSheet();
      sheet.replaceSync(look);
      root.adoptedStyleSheets = [sheet];
      const made = window.document.createElement("div");
      made.className = "column";
      root.append(made);
      column.current = made;
    }
    const measure = () => setWidth(Math.max(0, pane.clientWidth - 2 * MARGIN));
    measure();
    const observer = new ResizeObserver(measure);
    observer.observe(pane);
    return () => observer.disconnect();
  }, []);

  const boxes = useCallback(() => {
    const pane = host.current;
    if (!pane) return [];
    const top = pane.getBoundingClientRect().top;
    const places = parts.current.map((part) => {
      const box = part.getBoundingClientRect();
      return { top: box.top - top, height: box.height };
    });
    return withEnds(places, { top: -pane.scrollTop, height: pane.scrollHeight });
  }, []);

  const goTo = useCallback(
    ({ part, into }: Position) => {
      const pane = host.current;
      const box = boxes()[part];
      if (!pane || !box) return;
      pane.scrollTop += box.top + into * box.height - LINE;
      wasPut.current = pane.scrollTop;
      last.current = { part, into };
    },
    [boxes],
  );

  // Drawn again for another width, at the same place as before.
  useLayoutEffect(() => {
    if (!column.current || width === 0) return;
    parts.current = shown.show(column.current, Math.round(Math.min(width, WIDEST) * zoom));
    if (last.current.part > 0 || last.current.into > 0) goTo(last.current);
  }, [shown, width, zoom, goTo]);

  useEffect(() => {
    if (width > 0) onShown?.(parts.current.length);
  }, [shown, width, onShown]);

  useEffect(() => {
    if (width === 0) return;
    if (place && (!isPlaceOwn || isNew.current)) {
      goTo(matching(place, place.parts, parts.current.length + 2));
    }
    isNew.current = false;
  }, [place, isPlaceOwn, width, goTo]);

  const moved = () => {
    const pane = host.current;
    if (!pane) return;
    if (wasPut.current !== null && Math.abs(pane.scrollTop - wasPut.current) <= 1) {
      wasPut.current = null;
      return;
    }
    wasPut.current = null;
    last.current = positionAt(boxes(), LINE);
    onMove({ ...last.current, parts: parts.current.length + 2 });
  };

  return (
    <div
      ref={host}
      className={styles.pane}
      role="region"
      aria-label={label}
      // Reached with the keyboard too, so that it can be scrolled with it.
      // eslint-disable-next-line jsx-a11y/no-noninteractive-tabindex
      tabIndex={0}
      onScroll={moved}
      // A link in a document would take the whole window to another page.
      onClickCapture={(event) => {
        const path = event.nativeEvent.composedPath();
        // By its name, because a link within a drawing (SVG) is another kind of element.
        const isLink = (target: EventTarget) =>
          target instanceof Element && target.matches("a, area");
        if (path.some(isLink)) event.preventDefault();
      }}
    />
  );
}
