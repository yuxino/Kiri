// Isolated visual QA for the recording setup panel: real component, styles and
// dictionaries, no native capture and no user library.
import React, { useState } from "react";
import { createRoot } from "react-dom/client";
import { RecordOptionsPanel } from "../../src/windows/OverlayWindow";
import { DEFAULT_RECORDING_OPTIONS, type GifQuality, type RecordingOptions } from "../../src/lib/ipc";
import { isLanguage, loadLanguage, t } from "../../src/i18n";
import "../../src/styles/design-system.css";

const params = new URLSearchParams(location.search);
const language = params.get("lang") || "zh-Hans";
if (isLanguage(language)) await loadLanguage(language);
const bounds = { x: 0, y: 0, width: 1180, height: 760 };
const anchor = { x: 180, y: 150, width: 620, height: 380 };

function Harness() {
  const [options, setOptions] = useState<RecordingOptions>({ ...DEFAULT_RECORDING_OPTIONS, usesCountdown: true });
  const [quality, setQuality] = useState<GifQuality>((params.get("gif") as GifQuality) || "high");
  return <main style={{ width: "100vw", height: "100vh", background: "#dfe6ec", position: "relative" }}>
    <div style={{ position: "absolute", left: anchor.x, top: anchor.y, width: anchor.width, height: anchor.height,
      border: "1.5px solid #111", outline: "2px solid #fff", boxSizing: "border-box", background: "#f7f7f5" }} />
    <RecordOptionsPanel anchor={anchor} bounds={bounds} options={options} onChange={setOptions}
      micSupported={true} systemAudioSupported={true} clickHighlightsSupported={true} keystrokeDisplaySupported={true}
      gifQuality={quality} trayRecordingControls={false} sizeControlsOpen={false}
      onToggleSize={() => {}} onStart={() => {}} onCancel={() => {}} />
    <nav style={{ position: "absolute", left: 16, bottom: 16, display: "flex", gap: 8, alignItems: "center", fontSize: 12 }}>
      <span>GIF quality fixture:</span>
      {(["high", "medium", "low"] as GifQuality[]).map(value =>
        <button key={value} data-qa-quality={value} onClick={() => setQuality(value)}
          style={{ fontWeight: value === quality ? 700 : 400 }}>{value}</button>)}
      <span style={{ marginLeft: 16 }}>{t("GIF quality")} · {quality}</span>
    </nav>
  </main>;
}
createRoot(document.getElementById("root")!).render(<Harness />);
