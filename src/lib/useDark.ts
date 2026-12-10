import { useSyncExternalStore } from "react";

const query = window.matchMedia("(prefers-color-scheme: dark)");

/** Whether the dark theme is shown, from Windows or the app's settings. */
export const useDark = () =>
  useSyncExternalStore(
    (f) => {
      query.addEventListener("change", f);
      return () => query.removeEventListener("change", f);
    },
    () => query.matches,
  );
