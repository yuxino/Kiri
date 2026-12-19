import { useCallback, useEffect, useRef, useState } from "react";
import { ChoiceSelect } from "../components/ChoiceSelect";
import { api, type GifQuality } from "../lib/ipc";
import { t } from "../i18n";

const OPTIONS: { value: GifQuality; label: string; description: string }[] = [
  { value: "high", label: "High quality", description: "Sharpest frames, largest files." },
  { value: "medium", label: "Medium quality", description: "Balanced size and sharpness." },
  { value: "low", label: "Low quality", description: "Smallest files for quick sharing." },
];

/** Saved GIF size/quality level. Exports read the saved value, not this row. */
export function GifQualityRow() {
  const [quality, setQuality] = useState<GifQuality | null>(null);
  const [loading, setLoading] = useState(true);
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState<string | null>(null);
  const mounted = useRef(false);
  const generation = useRef(0);
  const changing = useRef(false);

  const load = useCallback(async () => {
    if (changing.current) return;
    const request = ++generation.current;
    setLoading(true);
    setError(null);
    try {
      const next = await api.getGifQuality();
      if (mounted.current && request === generation.current) setQuality(next);
    } catch {
      if (mounted.current && request === generation.current) setError("Couldn't load the GIF quality.");
    } finally {
      if (mounted.current && request === generation.current) setLoading(false);
    }
  }, []);

  useEffect(() => {
    mounted.current = true;
    void load();
    return () => { mounted.current = false; ++generation.current; };
  }, [load]);

  const change = async (next: GifQuality) => {
    if (!quality || loading || changing.current || next === quality) return;
    changing.current = true;
    ++generation.current;
    setBusy(true);
    setError(null);
    try {
      const saved = await api.setGifQuality(next);
      if (mounted.current) setQuality(saved);
    } catch {
      if (mounted.current) setError("Couldn't save the GIF quality.");
    } finally {
      changing.current = false;
      if (mounted.current) setBusy(false);
    }
  };

  return (
    <div className="kiri-settings-card kiri-gif-quality-row" aria-busy={loading || busy}>
      <div>
        <strong>{t("GIF quality")}</strong>
        <span>{t("Lower quality makes smaller GIFs for recordings and conversions.")}</span>
        {error && <span role="alert">{t(error)}</span>}
      </div>
      {error && !quality ? (
        <button type="button" className="kiri-button kiri-button--secondary" disabled={loading} onClick={() => void load()}>{t("Retry")}</button>
      ) : (
        <ChoiceSelect
          className="kiri-language-select"
          menuClassName="kiri-language-menu"
          menuMinWidth={220}
          label={t("GIF quality")}
          value={quality ?? "high"}
          disabled={loading || busy || !quality}
          onChange={(next) => { if (next !== quality) void change(next); }}
          options={OPTIONS.map((option) => ({ value: option.value, label: t(option.label), description: t(option.description) }))}
        />
      )}
    </div>
  );
}
