import "@fontsource/ibm-plex-mono/latin-400.css";
import "@fontsource/ibm-plex-mono/latin-500.css";
import "@fontsource/silkscreen/latin-400.css";
import "./styles/theme.css";
import "./styles/base.css";

import { QueryClient, QueryClientProvider } from "@tanstack/react-query";
import { StrictMode } from "react";
import { createRoot } from "react-dom/client";

import { App } from "./App";
import { chosenCore } from "./core/chosenCore";
import { CoreProvider } from "./core/CoreContext";

const queries = new QueryClient({
  // The engine is on this computer: asking again soon after a failure gives the same answer.
  defaultOptions: {
    queries: { retry: false, refetchOnWindowFocus: false, networkMode: "always" },
    mutations: { networkMode: "always" },
  },
});

const root = document.getElementById("root");
if (root) {
  void chosenCore().then((core) => {
    createRoot(root).render(
      <StrictMode>
        <QueryClientProvider client={queries}>
          <CoreProvider value={core}>
            <App />
          </CoreProvider>
        </QueryClientProvider>
      </StrictMode>,
    );
  });
}
