import "./keys.css";

// Passive keystroke overlay drawn over the recording region. Like the click
// ripple, this window is not excluded from capture, so the keys shown on
// screen appear in the exported video. It never takes focus and never blocks
// input: the native window is created unfocused and click-through.
//
// Event contract with the backend (`ensure_key_monitor` in src-tauri):
// event `keys-press`, payload `{ combo: string }`. Only the already formatted
// keycap label crosses IPC; the overlay keeps it in memory until it hides.

import { useEffect, useState } from "react";
import { listen } from "@tauri-apps/api/event";

interface KeyPressEvent {
  combo: string;
}

interface ShownCombo {
  id: number;
  combo: string;
}

/** How long one key combination stays on screen after the last key press. */
const VISIBLE_MS = 1600;

let nextId = 1;

export function KeysWindow() {
  const [shown, setShown] = useState<ShownCombo | null>(null);

  useEffect(() => {
    let timer: ReturnType<typeof setTimeout> | undefined;
    const unlisten = listen<KeyPressEvent>("keys-press", (event) => {
      const combo = event.payload?.combo;
      if (typeof combo !== "string" || combo.length === 0) return;
      setShown({ id: nextId++, combo });
      // Each press restarts the display window, so a quick sequence of
      // shortcuts stays readable instead of flickering out between keys.
      if (timer !== undefined) clearTimeout(timer);
      timer = setTimeout(() => setShown(null), VISIBLE_MS);
    }, { target: "keys" });
    return () => {
      void unlisten.then((fn) => fn());
      if (timer !== undefined) clearTimeout(timer);
    };
  }, []);

  return (
    <div className="kiri-keys" aria-hidden="true">
      {shown !== null && (
        // Remounting per press restarts the short fade-in.
        <div key={shown.id} className="kiri-keys__combo" data-testid="keys-combo">
          {shown.combo}
        </div>
      )}
    </div>
  );
}
