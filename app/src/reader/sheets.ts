export type SheetSize = { width: number; height: number };

/** Draws one sheet, and gives what takes it away again. */
export type DrawSheet = (index: number, into: HTMLElement, scale: number) => () => void;

/** How far before it comes into sight a sheet is drawn, as a share of what is in sight. */
const AHEAD = "75% 0px";

/**
 * Shows sheets below one another. Only those in sight are drawn, so that a document of a thousand pages takes no more
 * memory than a short one.
 */
export class SheetColumn {
  private observer: IntersectionObserver | null = null;
  private drawn = new Map<Element, () => void>();

  constructor(
    private sizes: SheetSize[],
    private draw: DrawSheet,
  ) {}

  show(column: HTMLElement, width: number): HTMLElement[] {
    this.clear();
    // Sheets of one document that differ in size keep their proportions to each other.
    const widest = Math.max(1, ...this.sizes.map((size) => size.width));
    const scale = width / widest;
    const elements = this.sizes.map((size): HTMLElement => {
      const element = document.createElement("div");
      element.className = "sheet";
      element.style.width = `${size.width * scale}px`;
      element.style.height = `${size.height * scale}px`;
      return element;
    });
    column.replaceChildren(...elements);
    this.observer = new IntersectionObserver(
      (entries) => {
        for (const { target, isIntersecting } of entries) {
          if (!isIntersecting) this.takeAway(target);
          else if (!this.drawn.has(target)) {
            const element = target as HTMLElement;
            this.drawn.set(element, this.draw(elements.indexOf(element), element, scale));
          }
        }
      },
      { root: scrollerOf(column), rootMargin: AHEAD },
    );
    for (const element of elements) this.observer.observe(element);
    return elements;
  }

  clear() {
    this.observer?.disconnect();
    this.observer = null;
    for (const element of [...this.drawn.keys()]) this.takeAway(element);
  }

  private takeAway(element: Element) {
    this.drawn.get(element)?.();
    this.drawn.delete(element);
    element.replaceChildren();
  }
}

/** The column is in a shadow tree, whose host is what scrolls. */
function scrollerOf(column: HTMLElement): HTMLElement | null {
  const root = column.getRootNode();
  return root instanceof ShadowRoot ? (root.host as HTMLElement) : null;
}
