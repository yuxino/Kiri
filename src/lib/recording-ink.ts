import { invoke } from "@tauri-apps/api/core";
import { listen } from "@tauri-apps/api/event";

export type InkState = {
  sessionId: string;
  ready: boolean;
  tool: "mouse" | "pen" | "arrow" | "rectangle";
  color: "cherry" | "yellow" | "blue" | "mint";
  continuous: boolean;
  hasMarks: boolean;
  revision: number;
  clearId: number;
  undoId: number;
};

export type InkUpdate = Partial<Pick<InkState, "tool" | "continuous" | "color">> & {
  action?: "undo" | "clear";
};

// The control panel and ink window share only tool state and action counters.
// Paths never cross IPC. Replies and events may arrive out of order.
export function connectRecordingInk(
  sessionId: string,
  target: "recording-ink" | "control-panel",
  receive: (state: InkState) => void,
  failed: () => void,
) {
  let disposed = false;
  let revision = -1;
  function accept(next: InkState) {
    if (disposed || next?.sessionId !== sessionId || next.revision <= revision) return;
    revision = next.revision;
    receive(next);
  }
  const unlisten = listen<InkState>("recording-ink-state", ({ payload }) => accept(payload), { target });
  void unlisten.then(async () => {
    if (disposed) return;
    const command = target === "recording-ink" ? "recording_ink_ready" : "get_recording_ink";
    accept(await invoke<InkState>(command, { sessionId }));
  }).catch(() => { if (!disposed && revision < 0) failed(); });

  return {
    async set(update: InkUpdate) {
      accept(await invoke<InkState>("set_recording_ink", { sessionId, ...update }));
    },
    async report(hasMarks: boolean, release: boolean) {
      accept(await invoke<InkState>("report_recording_ink", { sessionId, revision, hasMarks, release }));
    },
    dispose() {
      disposed = true;
      void unlisten.then(stop => stop()).catch(() => {});
    },
  };
}
