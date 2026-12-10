import { useCallback, useEffect, useState } from "react";
import { commands } from "../bindings";
import type { AvailableUpdate } from "./types";

const DAY_MS = 24 * 60 * 60 * 1000;

/** Looks for a new version now and once a day while `enabled`. */
export function useUpdate(enabled: boolean) {
  const [update, setUpdate] = useState<AvailableUpdate | null>(null);
  const check = useCallback(async () => {
    const found = await commands.checkForUpdate();
    setUpdate(found);
    return found;
  }, []);
  useEffect(() => {
    if (!enabled) return;
    // Being offline is fine; the settings can check again and show why it fails.
    const quietly = () => void check().catch(() => {});
    quietly();
    const timer = setInterval(quietly, DAY_MS);
    return () => clearInterval(timer);
  }, [enabled, check]);
  return { update, check };
}
