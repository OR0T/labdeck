import { StrictMode } from "react";
import { createRoot } from "react-dom/client";
import "@fontsource/gothic-a1/400.css";
import "@fontsource/gothic-a1/600.css";
import "@fontsource/gothic-a1/800.css";
import "@fontsource/ibm-plex-mono/400.css";
import "@fontsource/ibm-plex-mono/500.css";
import "./tokens.css";
import { recoveredLoads, startAhead } from "./ahead";
import { App } from "./App";
import { keepBackspace } from "./backspace";
import { followDevice } from "./theme";

// Only Safari on an iPhone or iPad says this, of an app opened from the home screen (tokens.css).
if ((navigator as { standalone?: boolean }).standalone) document.documentElement.dataset.homeScreen = "";

followDevice();
keepBackspace();
startAhead();

// A page opened before labdeck was updated asks for parts of the app that the update replaced,
// and Vite says so with this event. The page loads the app as it is now, once for each version
// of it: the same failure after that is a server missing its own parts, not an update.
const RELOADED = "labdeck.reloadedFor";
window.addEventListener("vite:preloadError", ({ payload }) => {
  // Vite reports the error before rejecting import(). Let its catch run first.
  setTimeout(() => {
    if (!recoveredLoads.has(payload)) reloadOnce();
  }, 0);
});

function reloadOnce() {
  try {
    if (sessionStorage.getItem(RELOADED) === import.meta.url) return;
    sessionStorage.setItem(RELOADED, import.meta.url);
  } catch {
    return;
  }
  location.reload();
}

createRoot(document.getElementById("root")!).render(
  <StrictMode>
    <App />
  </StrictMode>,
);
