import { useEffect, useId, useRef, useState } from "react";
import { ShieldCheck } from "lucide-react";
import { api, type ElevationStatusDto } from "../lib/ipc";
import { t } from "../i18n";

// Windows only. Elevation is an optional workaround for shortcut failures.
// The action belongs to the Global Shortcuts heading it qualifies; it adds no
// row to the page. Windows still asks for consent, and a declined prompt
// starts Kiri again normally.
export function AdministratorShortcutsAction() {
  const descriptionId = useId();
  const [status, setStatus] = useState<ElevationStatusDto | null>(null);
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState<string | null>(null);
  const pending = useRef(false);

  useEffect(() => {
    let alive = true;
    void api.getElevationStatus()
      .then((next) => { if (alive) setStatus(next); })
      .catch(() => {});
    return () => { alive = false; };
  }, []);

  if (!status?.supported) return null;
  if (status.elevated) {
    const statusLabel = t("Kiri is already running as administrator.");
    return <span className="kiri-shortcuts-admin-status" role="img" aria-label={statusLabel} title={statusLabel}>
      <ShieldCheck size={15} aria-hidden="true" />
    </span>;
  }

  const explanation = t("This may help if shortcuts fail in an administrator window. If you decline the Windows prompt, Kiri restarts normally.");
  const relaunch = async () => {
    if (pending.current) return;
    pending.current = true;
    setBusy(true);
    setError(null);
    try {
      // Success ends this Kiri process; a failure keeps the current window.
      await api.relaunchAsAdministrator();
    } catch (failure) {
      setError(String(failure));
      setBusy(false);
      pending.current = false;
    }
  };

  return <>
    <button type="button" className="kiri-shortcuts-admin-action" disabled={busy}
      aria-describedby={descriptionId} title={explanation} onClick={() => void relaunch()}>
      {t("Relaunch as Administrator")}
    </button>
    <span id={descriptionId} className="kiri-visually-hidden">{explanation}</span>
    {error && <span className="kiri-shortcuts-admin-error" role="alert">{t(error)}</span>}
  </>;
}
