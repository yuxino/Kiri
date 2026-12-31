import { useCallback, useEffect, useRef, useState, type KeyboardEvent, type ReactNode } from "react";
import { RotateCcw, X } from "lucide-react";
import { api, onCaptureKeysChanged, onShortcutRecorded } from "../lib/ipc";
import {
  CAPTURE_KEYS, captureKeyConflict, captureKeyFromEvent, DEFAULT_CAPTURE_KEYS, resolveCaptureKeys,
  type CaptureKeyAction, type CaptureKeyOverrides,
} from "../lib/capture-keys.js";
import { toolbarShortcut } from "../components/AnnotationToolbarButton";
import { fmt, t } from "../i18n";

const TITLES: Record<CaptureKeyAction, string> = {
  select: "Select", pen: "Pen", rectangle: "Rectangle", line: "Line", arrow: "Arrow", text: "Text",
  label: "Label bubble", callout: "Numbered callout", mosaic: "Mosaic", watermark: "Watermark",
  crop: "Crop saved image", finish: "Finish screenshot / save image", copyOnly: "Copy without saving",
};

// Detect the platform as the rest of the shortcuts page does.
const keyLabel = (key: string) => toolbarShortcut(key, /Macintosh|Mac OS X/i.test(navigator.userAgent)).label;

/** Keys that only act inside Kiri's screenshot overlay and image editor. */
export function CaptureKeysSettings({ setShortcutEditing, children }: {
  /** Pauses global shortcuts, in order with the global shortcut fields. */
  setShortcutEditing(editing: boolean): Promise<void>;
  children?: ReactNode;
}) {
  const [overrides, setOverrides] = useState<CaptureKeyOverrides | null>(null);
  const [loadError, setLoadError] = useState(false);
  const [editing, setEditing] = useState<CaptureKeyAction | null>(null);
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState<{ action: CaptureKeyAction; message: string } | null>(null);
  const alive = useRef(false);
  const saving = useRef(false);
  const version = useRef(0);
  // The requested field, set before native code has paused global shortcuts.
  const target = useRef<CaptureKeyAction | null>(null);
  const generation = useRef(0);

  const stopEditing = useCallback(() => {
    ++generation.current;
    setEditing(null);
    if (!target.current) return;
    target.current = null;
    void setShortcutEditing(false).catch(() => {});
  }, [setShortcutEditing]);

  const load = useCallback(async () => {
    const request = ++version.current;
    setLoadError(false);
    try {
      const next = await api.getCaptureKeys();
      if (alive.current && request === version.current) setOverrides(next);
    } catch {
      if (alive.current && request === version.current) setLoadError(true);
    }
  }, []);

  useEffect(() => {
    alive.current = true;
    const subscription = onCaptureKeysChanged(next => {
      if (!alive.current) return;
      ++version.current;
      setLoadError(false);
      setOverrides(next);
    });
    void subscription.catch(() => {});
    // Native code owns a registered global shortcut and reports it here instead
    // of sending a key press. It would never reach a capture, so refuse it.
    const recorded = onShortcutRecorded(({ action: globalAction }) => {
      const action = target.current;
      if (!action || !alive.current) return;
      stopEditing();
      setError({ action, message: globalAction ? "This shortcut is already assigned to another action."
        : "This key is not supported as a shortcut." });
    });
    void recorded.catch(() => {});
    void load();
    window.addEventListener("blur", stopEditing);
    return () => {
      alive.current = false;
      stopEditing();
      window.removeEventListener("blur", stopEditing);
      void subscription.then(dispose => dispose()).catch(() => {});
      void recorded.then(dispose => dispose()).catch(() => {});
    };
  }, [load, stopEditing]);

  const beginEditing = async (action: CaptureKeyAction, button: HTMLButtonElement) => {
    if (target.current === action) { stopEditing(); return; }
    button.focus();
    setError(null);
    const request = ++generation.current;
    target.current = action;
    try {
      await setShortcutEditing(true);
      if (alive.current && request === generation.current) setEditing(action);
    } catch {
      if (!alive.current || request !== generation.current) return;
      target.current = null;
      setError({ action, message: "Could not change the shortcut." });
    }
  };

  const change = async (action: CaptureKeyAction, key: string | null) => {
    if (!overrides || saving.current) return;
    stopEditing();
    setError(null);
    const keys = resolveCaptureKeys(overrides);
    if (key === keys[action]) return;
    if (key && captureKeyConflict(keys, action, key)) {
      setError({ action, message: "This shortcut is already assigned to another action." });
      return;
    }
    const next = { ...overrides };
    // Store only differences, so untouched actions keep following defaults.
    if (key === DEFAULT_CAPTURE_KEYS[action]) delete next[action];
    else next[action] = key;
    saving.current = true;
    setBusy(true);
    try {
      await api.setCaptureKeys(next);
      ++version.current;
      if (alive.current) setOverrides(next);
    } catch (failure) {
      if (alive.current) setError({ action, message: String(failure) });
    } finally {
      saving.current = false;
      if (alive.current) setBusy(false);
    }
  };

  const recordKey = (event: KeyboardEvent<HTMLButtonElement>, action: CaptureKeyAction) => {
    if (editing !== action) return;
    if (event.repeat || event.nativeEvent.isComposing || event.nativeEvent.keyCode === 229 || event.key === "Process"
      || /^(Control|Shift|Alt|Meta|AltGraph|Fn|CapsLock)$/.test(event.key)) return;
    const modified = event.ctrlKey || event.altKey || event.metaKey;
    if (event.key === "Tab" && !modified) { stopEditing(); return; }
    event.preventDefault();
    event.stopPropagation();
    if (event.key === "Escape" && !modified && !event.shiftKey) { stopEditing(); setError(null); return; }
    const key = captureKeyFromEvent(event);
    if (key) void change(action, key);
    else setError({ action, message: "This key is not supported as a shortcut." });
  };

  const keys = resolveCaptureKeys(overrides);
  return <section className="kiri-settings-section kiri-shortcut-section" aria-labelledby="capture-keys-title">
    <div className="kiri-settings-section__heading"><div>
      <h2 id="capture-keys-title">{t("Capture and image editing")}</h2>
      <p id="capture-keys-instruction">{t("Click a shortcut to change it.")}</p>
    </div></div>
    {!overrides ? <div className="kiri-settings-card kiri-settings-empty-state" role={loadError ? "alert" : "status"}>
      <span>{t(loadError ? "Couldn't load shortcuts." : "Loading shortcuts…")}</span>
      {loadError && <button className="kiri-button kiri-button--secondary" type="button" onClick={() => void load()}>{t("Retry")}</button>}
    </div> : <div className="kiri-capture-keys">
      {CAPTURE_KEYS.map(({ action }) => {
        const title = t(TITLES[action]);
        const label = keys[action] ? keyLabel(keys[action]) : null;
        const defaultLabel = keyLabel(DEFAULT_CAPTURE_KEYS[action]!);
        const isEditing = editing === action;
        const rowError = error?.action === action ? error.message : null;
        return <div className="kiri-capture-key" key={action} data-capture-key={action}>
          <span className="kiri-capture-key__title">{title}</span>
          <div className="kiri-capture-key__controls" onBlur={event => {
            if (target.current === action && !event.currentTarget.contains(event.relatedTarget)) stopEditing();
          }}>
            <span className="kiri-shortcut-reset-slot">
              {keys[action] !== DEFAULT_CAPTURE_KEYS[action] && <button type="button" className="kiri-shortcut-reset" disabled={busy || isEditing}
                aria-label={fmt("Restore default shortcut for %@", title)} title={`${t("Restore Default")} · ${defaultLabel}`}
                onClick={() => void change(action, DEFAULT_CAPTURE_KEYS[action])}><RotateCcw size={14} aria-hidden="true" /></button>}
            </span>
            <div className="kiri-shortcut-field" data-editing={isEditing || undefined} data-unset={!label || undefined}>
              <button type="button" className="kiri-shortcut-recorder" disabled={busy} aria-pressed={isEditing}
                aria-label={fmt("Edit shortcut for %@: %@", title, label ?? t("Not set"))}
                aria-describedby={`capture-keys-instruction${rowError ? ` capture-key-error-${action}` : ""}`}
                onClick={event => void beginEditing(action, event.currentTarget)}
                onKeyDown={event => recordKey(event, action)}
                // Space clicks a button on keyup, which would restart or end recording.
                onKeyUp={event => { if (isEditing && event.key === " ") event.preventDefault(); }}>
                {isEditing ? <span className="kiri-shortcut-listening">{t("Press shortcut…")}</span>
                  : label ? <span className="kiri-shortcut-chord" aria-hidden="true">{label}</span>
                    : <span className="kiri-shortcut-unset">{t("Set shortcut")}</span>}
              </button>
              {isEditing ? <button key="cancel" type="button" className="kiri-shortcut-cancel" aria-label={t("Cancel")} title={t("Cancel")}
                onPointerDown={event => event.preventDefault()} onClick={() => { stopEditing(); setError(null); }}>Esc</button>
                : label ? <button key="clear" type="button" className="kiri-shortcut-clear" disabled={busy}
                  aria-label={fmt("Clear shortcut for %@", title)} title={fmt("Clear shortcut for %@", title)}
                  onClick={() => void change(action, null)}><X size={12} aria-hidden="true" /></button>
                  : <span className="kiri-shortcut-clear-placeholder" aria-hidden="true" />}
            </div>
          </div>
          {rowError && <p className="kiri-capture-key__error kiri-shortcut-status--error" id={`capture-key-error-${action}`} role="alert">{t(rowError)}</p>}
        </div>;
      })}
    </div>}
    {children}
  </section>;
}
