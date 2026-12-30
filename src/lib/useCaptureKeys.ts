import { useEffect, useMemo, useState } from "react";
import { api, onCaptureKeysChanged } from "./ipc";
import { resolveCaptureKeys, type CaptureKeyOverrides, type CaptureKeys } from "./capture-keys.js";

/** Saved capture keys, kept current while the window is open. Defaults apply until they load. */
export function useCaptureKeys(): CaptureKeys {
  const [overrides, setOverrides] = useState<CaptureKeyOverrides>({});
  useEffect(() => {
    let disposed = false;
    let changed = false;
    const subscription = onCaptureKeysChanged(next => {
      changed = true;
      if (!disposed) setOverrides(next);
    });
    // Subscribe first so a change made while loading is not lost.
    void subscription.catch(() => {}).then(() => api.getCaptureKeys())
      .then(next => { if (!disposed && !changed) setOverrides(next); })
      .catch(() => {});
    return () => {
      disposed = true;
      void subscription.then(stop => stop()).catch(() => {});
    };
  }, []);
  return useMemo(() => resolveCaptureKeys(overrides), [overrides]);
}
