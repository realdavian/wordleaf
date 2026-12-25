/** A document that is open for reading. Each type of file has its own way to be drawn. */
export interface IReadableDocument {
  /**
   * Draws itself into the column, `width` pixels wide, in place of what is there. Gives its parts in their order: pages,
   * slides or paragraphs. The same part of the original and of the translation has the same number, so that both can be
   * kept side by side.
   */
  show: (column: HTMLElement, width: number) => HTMLElement[];
  /** Gives back what it holds. It is not shown again afterwards. */
  close: () => void;
}
