// Content-sized recording controls anchored to the current capture region.
import { useEffect, useRef, useState } from "react";
import { ArrowUpRight, Check, Eraser, GripVertical, Infinity as RepeatInk, MousePointer2, Pencil, Square, Undo2 } from "lucide-react";
import { COLOR_HEX, COLOR_LABELS } from "../annotation/model";
import { connectRecordingInk, type InkState, type InkUpdate } from "../lib/recording-ink";
import { api, onRecordingState, onShortcutSettingsChanged, type RecordingState, type ShortcutAction, type ShortcutSettingDto } from "../lib/ipc";
import { t } from "../i18n";
import { KiriIcon } from "../components/KiriIcons";
import { useRecordingControlsLayout } from "./useRecordingControlsLayout";
import "./recording-ink.css";

const tools = [
  ["mouse", MousePointer2, "Mouse"], ["pen", Pencil, "Pen"],
  ["arrow", ArrowUpRight, "Arrow"], ["rectangle", Square, "Rectangle"],
] as const;

export function ControlPanelWindow() {
  const [state, setState] = useState<RecordingState | null>(null);
  const [shortcuts, setShortcuts] = useState<ShortcutSettingDto[]>([]);
  const sessionId = new URLSearchParams(window.location.search).get("session") ?? "";
  const { surface, movable, ...dragHandlers } = useRecordingControlsLayout(sessionId);

  useEffect(() => {
    let disposed = false;
    let receivedEvent = false;
    const unlisten = onRecordingState((next) => {
      receivedEvent = true;
      if (!disposed) setState(next);
    });
    // The starting event can precede this lazy-loaded WebView. Subscribe first,
    // then hydrate; never replace a newer event with a stale snapshot.
    void unlisten.then(async () => {
      if (disposed) return;
      const snapshot = await api.getRecordingState();
      if (!disposed && !receivedEvent) setState(snapshot);
    }).catch(() => {});
    return () => {
      disposed = true;
      void unlisten.then((dispose) => dispose()).catch(() => {});
    };
  }, []);

  useEffect(() => {
    let disposed = false;
    let receivedEvent = false;
    const unlisten = onShortcutSettingsChanged((next) => {
      receivedEvent = true;
      if (!disposed) setShortcuts(next);
    });
    void unlisten.then(async () => {
      if (disposed) return;
      const snapshot = await api.getShortcutSettings();
      if (!disposed && !receivedEvent) setShortcuts(snapshot);
    }).catch(() => {});
    return () => {
      disposed = true;
      void unlisten.then((dispose) => dispose()).catch(() => {});
    };
  }, []);

  const [ink, setInk] = useState<InkState | null>(null);
  const [expanded, setExpanded] = useState(false);
  const [failed, setFailed] = useState(false);
  const [showHint, setShowHint] = useState(true);
  const client = useRef<ReturnType<typeof connectRecordingInk> | null>(null);
  const lastTool = useRef<Exclude<InkState["tool"], "mouse">>("pen");
  useEffect(() => {
    if (!sessionId) return;
    const connection = connectRecordingInk(sessionId, "control-panel", next => {
      setInk(next);
      setFailed(false);
      if (!next.ready) setExpanded(false);
      else if (next.tool !== "mouse") {
        lastTool.current = next.tool;
        setExpanded(true);
      }
    }, () => setInk(null));
    client.current = connection;
    return () => {
      connection.dispose();
      client.current = null;
    };
  }, [sessionId]);

  const busy = Boolean(state?.isStarting || state?.isTransitioning || state?.isFinalizing);
  const paused = Boolean(state?.isPaused);
  const hasSession = Boolean(state?.isRecording || state?.isPaused);
  const canStop = Boolean(state?.isStarting || hasSession);
  const pauseLabel = paused ? t("Resume Recording") : t("Pause Recording");
  const shortcutTitle = (label: string, action: ShortcutAction) => {
    const shortcut = !busy && hasSession
      ? shortcuts.find((entry) => entry.action === action && entry.status === "enabled")?.label
      : null;
    return shortcut ? `${label} · ${shortcut}` : label;
  };

  const canDraw = !busy && !paused && !!state?.isRecording && !!ink?.ready;
  const open = expanded && canDraw;
  useEffect(() => {
    if (!canDraw) setExpanded(false);
  }, [canDraw]);
  useEffect(() => {
    if (!open || !showHint) return;
    const timer = setTimeout(() => setShowHint(false), 5000);
    return () => clearTimeout(timer);
  }, [open, showHint]);

  function update(patch: InkUpdate, close = false) {
    if (!canDraw) return;
    const current = client.current;
    void current?.set(patch).then(() => {
      if (current !== client.current) return;
      setFailed(false);
      if (close) {
        setExpanded(false);
        setShowHint(false);
      }
    }).catch(() => {
      if (current === client.current) setFailed(true);
    });
  }

  function toggle() {
    if (open) {
      update({ tool: "mouse", continuous: false }, true);
    } else {
      update({ tool: "pen", continuous: false });
    }
  }

  return (
    <div ref={surface} className="kiri-record-controls-window" data-fixed={movable ? undefined : ""}
      data-ink={ink?.ready || failed || undefined}>
      <div className="kiri-record-controls" data-paused={paused || undefined} {...(movable ? dragHandlers : {})}>
        <span className="kiri-record-controls__grip" aria-hidden="true">
          <GripVertical size={16} />
        </span>
        <button
          type="button"
          className="kiri-record-control-button"
          title={busy ? t("Preparing recording") : shortcutTitle(pauseLabel, "recordingPauseResume")}
          aria-label={pauseLabel}
          aria-pressed={paused}
          disabled={busy || !hasSession}
          onClick={() => {
            if (paused) void api.resumeRecording().catch(() => {});
            else void api.pauseRecording().catch(() => {});
          }}
        >
          {busy
            ? <span className="kiri-record-controls__spinner" aria-hidden="true" />
            : <KiriIcon name={paused ? "play.fill" : "pause.fill"} size={17} />}
        </button>
        <span
          className="kiri-record-controls__time"
          role="timer"
          title={paused ? t("Paused") : undefined}
        >
          {state?.elapsedLabel ?? "00:00"}
        </span>
        {ink?.ready && <>
          <button type="button" className="kiri-record-control-button kiri-ink-trigger"
            title={shortcutTitle(t("Annotate"), "recordingDraw")} aria-label={t("Annotate")}
            aria-expanded={open} aria-pressed={canDraw && ink.tool !== "mouse"}
            disabled={!canDraw} onClick={toggle}>
            <Pencil size={16} />
            <span className="kiri-record-control-button__label">{t("Annotate")}</span>
          </button>
          <button type="button" className="kiri-record-control-button kiri-ink-clear"
            title={shortcutTitle(t("Clear Recording Annotations"), "recordingClear")}
            aria-label={t("Clear Recording Annotations")} disabled={!canDraw || (!ink.hasMarks && ink.tool === "mouse" && !ink.continuous)}
            onClick={() => update({ action: "clear" })}>
            <Eraser size={17} />
          </button>
        </>}
        <span className="kiri-record-controls__divider" aria-hidden="true" />
        <button
          type="button"
          className="kiri-record-control-button kiri-record-control-button--stop"
          title={state?.isStarting ? t("Cancel") : shortcutTitle(t("Stop and Save Recording"), "recordingStop")}
          aria-label={state?.isStarting ? t("Cancel") : t("Stop and Save Recording")}
          disabled={Boolean(state?.isTransitioning || state?.isFinalizing || !canStop)}
          onClick={() => void api.stopRecording().catch(() => {})}
        >
          <KiriIcon name="stop.fill" size={12} />
          <span className="kiri-record-control-button__label">{state?.isStarting ? t("Cancel") : t("Stop Recording")}</span>
        </button>
      </div>
      {open && ink && (
        <div className="kiri-ink-palette">
          <div className="kiri-ink-tools" role="group" aria-label={t("Annotations")}>
            {tools.map(([tool, Icon, label]) => (
              <button key={tool} type="button" className="kiri-record-control-button"
                title={t(label)} aria-label={t(label)} aria-pressed={ink.tool === tool}
                onClick={() => update(tool === "mouse" ? { tool, continuous: false } : { tool })}>
                <Icon size={16} />
              </button>
            ))}
            <span className="kiri-record-controls__divider" aria-hidden="true" />
            {(["cherry", "yellow", "blue", "mint"] as const).map(color => (
              <button key={color} type="button" className="kiri-record-control-button kiri-ink-color"
                title={t(COLOR_LABELS[color])} aria-label={t(COLOR_LABELS[color])} aria-pressed={ink.color === color}
                onClick={() => update({ color })}>
                <span style={{ background: COLOR_HEX[color] }}>
                  {ink.color === color && <Check size={13} strokeWidth={3} />}
                </span>
              </button>
            ))}
            <span className="kiri-record-controls__divider" aria-hidden="true" />
            <button type="button" className="kiri-record-control-button kiri-ink-repeat"
              title={t("Keep drawing")} aria-label={t("Keep drawing")} aria-pressed={ink.continuous}
              onClick={() => update({ continuous: !ink.continuous, tool: lastTool.current })}>
              <RepeatInk size={18} />
              <span>{t("Keep drawing")}</span>
            </button>
            <button type="button" className="kiri-record-control-button" title={t("Undo")}
              aria-label={t("Undo")} disabled={!ink.hasMarks} onClick={() => update({ action: "undo" })}>
              <Undo2 size={16} />
            </button>
          </div>
          {failed && <div className="kiri-ink-hint" role="alert">{t("Recording annotations unavailable")}</div>}
          {showHint && !failed && <div className="kiri-ink-hint" role="status">
            {t("Strokes are recorded. Clearing only affects future frames.")}
          </div>}
        </div>
      )}
      {failed && !open && <div className="kiri-ink-hint" role="alert">{t("Recording annotations unavailable")}</div>}
    </div>
  );
}
