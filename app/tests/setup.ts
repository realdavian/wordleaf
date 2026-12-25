import "@testing-library/jest-dom/vitest";

import { cleanup } from "@testing-library/react";
import { afterEach } from "vitest";

afterEach(cleanup);

// The test's browser knows dialogs only as elements that are open or not.
HTMLDialogElement.prototype.showModal = function () {
  this.open = true;
};

// Nothing is asked of the system, such as whether there may be motion.
window.matchMedia = (media) =>
  Object.assign(new EventTarget(), {
    media,
    matches: false,
    onchange: null,
    addListener: () => undefined,
    removeListener: () => undefined,
  });

// It has no layout either: everything is as wide as this, and nothing changes its size.
Object.defineProperty(HTMLElement.prototype, "clientWidth", { value: 640 });
window.ResizeObserver = class {
  observe() {
    return undefined;
  }
  unobserve() {
    return undefined;
  }
  disconnect() {
    return undefined;
  }
};

// Nor does it make addresses for contents that are only in memory.
URL.createObjectURL = () => "blob:picture";
URL.revokeObjectURL = () => undefined;

// jsdom lays nothing out, so there is nothing to scroll.
Element.prototype.scrollIntoView = () => undefined;
