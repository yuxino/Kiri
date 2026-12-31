// OverlayWindow — capture overlay: mode selector, window hover, region
// selection, annotation toolbar, OCR, and recording options. Port of
// SelectionOverlayController.swift.

import React, { useCallback, useEffect, useLayoutEffect, useMemo, useRef, useState } from "react";
import { invoke } from "@tauri-apps/api/core";
import { getCurrentWindow } from "@tauri-apps/api/window";
import {
  api,
  DEFAULT_RECORDING_OPTIONS,
  onCaptureModeChanged,
  type CaptureContextDto,
  type CaptureDestination,
  type CaptureModeChangedDto,
  type GifQuality,
  type PlatformCapabilitiesDto,
  type PreparedOcrRequestDto,
  type QrScanDto,
  type RecordingOptions,
} from "../lib/ipc";
import { t } from "../i18n";
import { captureActionForEvent, captureToolTitle, DEFAULT_CAPTURE_KEYS, type CaptureKeys } from "../lib/capture-keys.js";
import { useCaptureKeys } from "../lib/useCaptureKeys";
import RecordingMicrophoneSelect from "./RecordingMicrophoneSelect";
import { Keyboard, Mic, MousePointer2, MousePointerClick, Volume2 } from "lucide-react";
import { isTextComposition } from "../annotation/text-composition.js";
import type { Point, Rect } from "../annotation/geom";
import {
  ALL_HANDLES,
  clampPoint,
  contains,
  handlePoint,
  hitTestHandle,
  intersection,
  isValidSelection,
  maxX,
  maxY,
  minX,
  minY,
  normalized,
  resized,
  standardized,
} from "../annotation/geom";
import {
  nextCalloutNumber,
  type AnnotationMark,
  type AppearanceSettings,
  type Tool,
} from "../annotation/model";
import { useAnnotationAppearance } from "../annotation/useAnnotationAppearance";
import {AnnotationStyleControls} from "../annotation/AnnotationStyleControls";
import AnnotationCanvas, { type AnnotationCanvasHandle } from "../annotation/AnnotationCanvas";
import { AnnotationInteractionLock } from "../annotation/interaction-lock.js";
import { KiriIcon, type IconName } from "../components/KiriIcons";
import { AnnotationToolbarButton } from "../components/AnnotationToolbarButton";
import { QrOverlay } from "../qr/QrOverlay";
import { OcrResultPanel } from "../ocr/OcrResultPanel";
import { RemoteOcrConsent } from "../ocr/RemoteOcrConsent";
import { kiriResourceUrl } from "../lib/kiri-resource-url.js";
import { captureToolOptionsLayout, captureToolbarPosition, recordingPanelLayout } from "./toolbar-layout.js";
import { CaptureSizeControls } from "./CaptureSizeControls";
import { resizeCapturePixels } from "./capture-size.js";
import { CaptureColorPicker, useCaptureColorPicker } from "./CaptureColorPicker";
import "./capture-tool-options.css";

function recordingStartError(error: unknown): string {
  const message = String(error);
  for (const known of [
    "The selected microphone is unavailable. Choose another microphone and try again.",
    "Microphone access is off. Enable Kiri in System Settings to record your microphone.",
  ]) if (message.includes(known)) return known;
  return "Could not start screen recording.";
}

function scrollingStartError(error: unknown): string {
  const message = String(error);
  for (const known of [
    "Leave room outside the selection for scrolling capture controls.",
    "Select a scrolling area fully inside one application window.",
    "Finish the current scrolling capture first.",
    "Scrolling capture is unavailable in this desktop session.",
    "Could not register Escape for scrolling capture.",
    "Scrolling capture requires Windows 10 version 2004 or later.",
    "Scrolling capture requires desktop composition to exclude its controls.",
    "Could not exclude Kiri controls from scrolling capture.",
    "Could not create scrolling capture controls.",
    "Could not start the scrolling capture stream.",
  ]) if (message.includes(known)) return known;
  return "Could not start scrolling capture. Try again.";
}

type Phase =
  | "mode-select"
  | "selecting"
  | "annotating"
  | "ocr-preparing"
  | "ocr-consent"
  | "ocr-recognizing"
  | "ocr-result"
  | "qr-result"
  | "record-options";

type Mode = "screenshot" | "record" | "ocr";

const ACCENT = "#050505";
const MODE_SELECTOR_DRAG_THRESHOLD = 4;
const FLOATING_CONTROL_MARGIN = 8;
const DEFAULT_HINT_TOP = 102;

type ModeSelectorDrag = {
  pointerId: number;
  captureTarget: Element;
  start: Point;
  origin: Point;
  size: { width: number; height: number };
  moved: boolean;
};

function clampFloatingControl(position: Point, size: { width: number; height: number }, bounds: Rect): Point {
  const minLeft = minX(bounds) + FLOATING_CONTROL_MARGIN;
  const minTop = minY(bounds) + FLOATING_CONTROL_MARGIN;
  const maxLeft = Math.max(minLeft, maxX(bounds) - size.width - FLOATING_CONTROL_MARGIN);
  const maxTop = Math.max(minTop, maxY(bounds) - size.height - FLOATING_CONTROL_MARGIN);
  return {
    x: Math.min(Math.max(position.x, minLeft), maxLeft),
    y: Math.min(Math.max(position.y, minTop), maxTop),
  };
}

// --- window hover candidate (WindowSelectionGeometry.candidate port) ---
function reportFrontend(message: string) {
  void invoke("log_frontend_error", { message }).catch(() => {});
}

function windowCandidate(
  p: Point,
  windowsFrontToBack: Rect[],
  bounds: Rect,
): Rect | null {
  const minimum = 8;
  for (const window of windowsFrontToBack) {
    const visible = intersection(standardized(window), bounds);
    if (
      visible.width >= minimum &&
      visible.height >= minimum &&
      contains(visible, p)
    ) {
      return visible;
    }
  }
  return null;
}

export function OverlayWindow() {
  const [context, setContext] = useState<CaptureContextDto | null>(null);
  const [frozenSrc, setFrozenSrc] = useState<string>("");
  const [phase, setPhase] = useState<Phase>("mode-select");
  const [mode, setMode] = useState<Mode>("screenshot");
  const [peerMode, setPeerMode] = useState<CaptureModeChangedDto | null>(null);
  const [selection, setSelection] = useState<Rect | null>(null);
  const [annotatedRegion, setAnnotatedRegion] = useState<Rect | null>(null);
  const [sizeControlsOpen, setSizeControlsOpen] = useState(false);
  const [hoverWindow, setHoverWindow] = useState<Rect | null>(null);
  const [drag, setDrag] = useState<{ start: Point; current: Point; moved: boolean } | null>(null);
  const [resizeHandle, setResizeHandle] = useState<string | null>(null);
  const [moveDrag, setMoveDrag] = useState<{ start: Point; original: Rect } | null>(null);
  const [tool, setTool] = useState<Tool>("select");
  const [selectedMark, setSelectedMark] = useState<AnnotationMark | null>(null);
  const [selectedMarkEditing, setSelectedMarkEditing] = useState(false);
  const [annotationError, setAnnotationError] = useState<string | null>(null);
  const [calloutNumber, setCalloutNumber] = useState(1);
  const [hasAnnotations, setHasAnnotations] = useState(false);
  const hasAnnotationContentRef = useRef(false);
  const onAnnotationSelection = useCallback((mark: AnnotationMark | null, editing: boolean) => {
    setSelectedMark(mark);
    setSelectedMarkEditing(editing);
  }, []);
  const onAnnotationDocument = useCallback((marks: AnnotationMark[]) => {
    setCalloutNumber(nextCalloutNumber(marks));
  }, []);
  const [appearance, setAppearance] = useAnnotationAppearance();
  const [canUndo, setCanUndo] = useState(false);
  const [canRedo, setCanRedo] = useState(false);
  const [qrScan, setQrScan] = useState<QrScanDto | null>(null);
  const [qrFailed, setQrFailed] = useState(false);
  const qrRequestRef = useRef<string | null>(null);
  const qrReturnPhaseRef = useRef<"selecting" | "annotating">("selecting");
  const [ocrText, setOcrText] = useState("");
  const [ocrSaved, setOcrSaved] = useState(false);
  const [ocrError, setOcrError] = useState<string | null>(null);
  const [preparedOcr, setPreparedOcr] = useState<PreparedOcrRequestDto | null>(null);
  const [remoteOcrFailed, setRemoteOcrFailed] = useState(false);
  const [recordSelectionRevision, setRecordSelectionRevision] = useState(0);
  const [recordOptions, setRecordOptions] = useState<RecordingOptions>(DEFAULT_RECORDING_OPTIONS);
  const [micSupported, setMicSupported] = useState(true);
  const [platformCaps, setPlatformCaps] = useState<PlatformCapabilitiesDto>({
    scrollingCapture: false,
    recording: true,
    localOcr: true,
    systemAudio: true,
    microphone: true,
    clickHighlights: true,
    keystrokeDisplay: true,
    videoEditing: true,
    videoSpeedEditing: false,
    videoEffectsEditing: false,
    videoAnnotationsEditing: false,
    videoExportPresets: false,
    manualUpdates: false,
  });
  // Saved GIF quality: only used to describe what the GIF mode will record.
  const [gifQuality, setGifQuality] = useState<GifQuality>("high");
  const [modeSelectorPosition, setModeSelectorPosition] = useState<Point | null>(null);
  const [modeSelectorDragging, setModeSelectorDragging] = useState(false);
  const [modeSelectorBounds, setModeSelectorBounds] = useState<Rect | null>(null);
  const canvasRef = useRef<AnnotationCanvasHandle>(null);
  const selectionPointerStartRef = useRef<Point | null>(null);
  const selectionClickMovedRef = useRef(false);
  const doubleClickCanFinishRef = useRef(false);
  const imageRef = useRef<HTMLImageElement>(null);
  const modeSelectorRef = useRef<HTMLDivElement>(null);
  const modeSelectorDragRef = useRef<ModeSelectorDrag | null>(null);
  const suppressModeSelectorClickRef = useRef(false);
  const completionLock = useMemo(() => new AnnotationInteractionLock(), []);
  const [completing, setCompleting] = useState(false);
  const modeRef = useRef<Mode>("screenshot");
  const preparedOcrRef = useRef<PreparedOcrRequestDto | null>(null);
  const ocrGenerationRef = useRef(0);
  modeRef.current = mode;
  const captureKeys = useCaptureKeys();

  // Load context on mount.
  useEffect(() => {
    let disposed = false;
    let failed = false;
    let frozenBlobUrl: string | null = null;
    const abortOverlay = (message: string) => {
      if (disposed || failed) return;
      failed = true;
      reportFrontend(message);
      void api.cancelCapture().catch(() => getCurrentWindow().close());
    };
    const captureToken = new URLSearchParams(window.location.search).get("captureToken");
    if (!captureToken || !/^[a-f0-9]{32}$/.test(captureToken)) {
      abortOverlay("overlay capture token is missing or invalid");
      return () => {
        disposed = true;
      };
    }
    const frozenCaptureUrl = kiriResourceUrl("capture", ["frozen", `${captureToken}.png`]);
    (window as unknown as { __kiriOverlay: boolean }).__kiriOverlay = true;
    // Subscribe before fetching the initial mode so a peer switching while
    // this WebView loads cannot fall between the snapshot and subscription.
    let unlisten: (() => void) | undefined;
    onCaptureModeChanged(getCurrentWindow().label, payload => {
      if (!disposed) setPeerMode(payload);
    })
      .then(stop => {
        if (disposed) stop();
        else unlisten = stop;
      })
      .catch(() => {})
      .then(() => disposed || failed ? undefined : api.startCapture())
      .then((ctx) => {
        if (disposed || !ctx) return;
        const initialMode = ctx.initialMode ?? "screenshot";
        modeRef.current = initialMode;
        setMode(initialMode);
        setContext(ctx);
      })
      .catch((error) => {
        void invoke("log_frontend_error", {
          message: `overlay startCapture rejected: ${String(error)}`,
        }).catch(() => {});
        // Permission or capture failure: close the overlay so the library
        // window's error banner (emitted by the backend) is visible.
        void getCurrentWindow().close();
      });
    api.getRecordingOptions().then((options) => setRecordOptions(options)).catch(() => {});
    api.micSupported().then((supported) => setMicSupported(supported)).catch(() => {});
    api.platformCapabilities().then((caps) => {
      setPlatformCaps(caps);
      setMicSupported(caps.microphone);
    }).catch(() => {});
    api.getGifQuality().then((quality) => {
      if (!disposed) setGifQuality(quality);
    }).catch(() => {});
    // Load the frozen capture through a blob URL: canvas operations on the
    // custom-scheme image would taint the canvas and break PNG export.
    fetch(frozenCaptureUrl)
      .then((response) => {
        if (!response.ok) throw new Error("frozen capture unavailable");
        return response.blob();
      })
      .then((blob) => {
        if (disposed) return;
        const img = new Image();
        img.onerror = () => abortOverlay("overlay could not decode the frozen capture");
        frozenBlobUrl = URL.createObjectURL(blob);
        img.src = frozenBlobUrl;
        setFrozenSrc(img.src);
      })
      .catch((error) =>
        abortOverlay(`overlay could not load the frozen capture: ${String(error)}`),
      );
    return () => {
      disposed = true;
      unlisten?.();
      if (frozenBlobUrl) URL.revokeObjectURL(frozenBlobUrl);
    };
  }, []);

  const bounds: Rect = context
    ? { x: 0, y: 0, width: context.displayWidth, height: context.displayHeight }
    : { x: 0, y: 0, width: window.innerWidth, height: window.innerHeight };

  const colorPicker = useCaptureColorPicker(
    !!context && mode === "screenshot" && (phase === "mode-select" || phase === "selecting") &&
      !completing && !drag && !resizeHandle && !moveDrag && !modeSelectorDragging,
    imageRef, bounds, api.copyCaptureColor,
  );

  useLayoutEffect(() => {
    const selector = modeSelectorRef.current;
    if (!selector) { setModeSelectorBounds(null); return; }
    const measure = () => {
      const rect = selector.getBoundingClientRect();
      setModeSelectorBounds(previous => previous && previous.x === rect.left && previous.y === rect.top &&
        previous.width === rect.width && previous.height === rect.height ? previous :
        { x: rect.left, y: rect.top, width: rect.width, height: rect.height });
    };
    measure();
    const observer = new ResizeObserver(measure);
    observer.observe(selector);
    return () => observer.disconnect();
  }, [modeSelectorPosition, bounds.width, bounds.height, phase]);

  const modeSelectorPointerDown = (event: React.PointerEvent<HTMLDivElement>) => {
    if (
      completionLock.locked ||
      event.button !== 0 ||
      !event.isPrimary ||
      modeSelectorDragRef.current
    ) {
      return;
    }
    event.stopPropagation();
    const selector = modeSelectorRef.current;
    if (!selector) return;
    const rect = selector.getBoundingClientRect();
    const captureTarget = event.target instanceof Element ? event.target : event.currentTarget;
    suppressModeSelectorClickRef.current = false;
    modeSelectorDragRef.current = {
      pointerId: event.pointerId,
      captureTarget,
      start: { x: event.clientX, y: event.clientY },
      origin: { x: rect.left, y: rect.top },
      size: { width: rect.width, height: rect.height },
      moved: false,
    };
    captureTarget.setPointerCapture(event.pointerId);
  };

  const modeSelectorPointerMove = (event: React.PointerEvent<HTMLDivElement>) => {
    event.stopPropagation();
    const gesture = modeSelectorDragRef.current;
    if (!gesture || gesture.pointerId !== event.pointerId) return;
    if (completionLock.locked) return;
    const dx = event.clientX - gesture.start.x;
    const dy = event.clientY - gesture.start.y;
    if (!gesture.moved && Math.hypot(dx, dy) < MODE_SELECTOR_DRAG_THRESHOLD) return;
    event.preventDefault();
    if (!gesture.moved) {
      gesture.moved = true;
      setModeSelectorDragging(true);
    }
    setModeSelectorPosition(
      clampFloatingControl(
        { x: gesture.origin.x + dx, y: gesture.origin.y + dy },
        gesture.size,
        bounds,
      ),
    );
  };

  const finishModeSelectorDrag = (event: React.PointerEvent<HTMLDivElement>) => {
    event.stopPropagation();
    const gesture = modeSelectorDragRef.current;
    if (!gesture || gesture.pointerId !== event.pointerId) return;
    if (gesture.captureTarget.hasPointerCapture(event.pointerId)) {
      gesture.captureTarget.releasePointerCapture(event.pointerId);
    }
    modeSelectorDragRef.current = null;
    setModeSelectorDragging(false);
    if (gesture.moved) {
      suppressModeSelectorClickRef.current = true;
      window.setTimeout(() => {
        suppressModeSelectorClickRef.current = false;
      }, 0);
    }
  };

  const cancelModeSelectorDrag = (event: React.PointerEvent<HTMLDivElement>) => {
    event.stopPropagation();
    const gesture = modeSelectorDragRef.current;
    if (!gesture || gesture.pointerId !== event.pointerId) return;
    modeSelectorDragRef.current = null;
    setModeSelectorDragging(false);
  };

  useEffect(() => {
    setModeSelectorPosition((current) => {
      const selector = modeSelectorRef.current;
      if (!current || !selector) return current;
      const next = clampFloatingControl(
        current,
        { width: selector.offsetWidth, height: selector.offsetHeight },
        bounds,
      );
      return next.x === current.x && next.y === current.y ? current : next;
    });
  }, [bounds.x, bounds.y, bounds.width, bounds.height]);

  const discardPreparedOcr = useCallback(() => {
    ocrGenerationRef.current += 1;
    const pending = preparedOcrRef.current;
    preparedOcrRef.current = null;
    setPreparedOcr(null);
    setRemoteOcrFailed(false);
    if (pending) void api.cancelPreparedOcr(pending.requestId).catch(() => {});
  }, []);

  const discardQr = useCallback(() => {
    const id = qrRequestRef.current;
    qrRequestRef.current = null;
    setQrScan(null); setQrFailed(false);
    if (id) void api.cancelQr(id).catch(() => {});
  }, []);
  const runQr = useCallback(async (selection: Rect) => {
    discardQr();
    canvasRef.current?.commitTextEditing();
    qrReturnPhaseRef.current = phaseRef.current === "annotating" ? "annotating" : "selecting";
    const id = crypto.randomUUID();
    qrRequestRef.current = id;
    setPhase("qr-result");
    try {
      const result = await api.scanQr(id, selection, null);
      if (qrRequestRef.current === id) setQrScan(result);
    } catch {
      if (qrRequestRef.current === id) setQrFailed(true);
    }
  }, [discardQr]);
  const closeQr = useCallback(() => {
    discardQr();
    setPhase(qrReturnPhaseRef.current);
  }, [discardQr]);
  useEffect(() => () => { const id = qrRequestRef.current; qrRequestRef.current = null; if (id) void api.cancelQr(id).catch(() => {}); }, []);

  const cancel = useCallback(() => {
    discardPreparedOcr();
    discardQr();
    void api.cancelCapture().catch(() => {});
  }, [discardPreparedOcr, discardQr]);

  const complete = useCallback(
    async (destination: CaptureDestination = "save") => {
      if (!completionLock.acquire()) return;
      const modeSelectorGesture = modeSelectorDragRef.current;
      if (modeSelectorGesture) {
        if (modeSelectorGesture.captureTarget.hasPointerCapture(modeSelectorGesture.pointerId)) {
          modeSelectorGesture.captureTarget.releasePointerCapture(modeSelectorGesture.pointerId);
        }
        modeSelectorDragRef.current = null;
        setModeSelectorDragging(false);
      }
      setCompleting(true);
      setAnnotationError(null);
      const failureMessage = destination === "copy-only"
        ? "Couldn't copy the screenshot. Try again."
        : "Couldn't save the screenshot. Try again.";
      let confirmed = false;
      try {
        const canvas = canvasRef.current;
        if (!canvas) {
          reportFrontend("complete: annotation canvas not mounted");
          return;
        }
        if (!selection) {
          reportFrontend("complete: annotation selection not available");
          return;
        }
        const result = await canvas.exportResult();
        if (!result) {
          // Keep a more specific validation error reported by the canvas.
          setAnnotationError(error => error ?? failureMessage);
          reportFrontend("complete: exportResult returned no data");
          return;
        }
        await api.confirmCapture(result.png, { selection, document: result.document }, destination);
        confirmed = true;
        // The backend confirmation is synchronous. Close this owner WebView
        // only after its IPC response has arrived; dispatching a backend
        // close while WebView2 is still waiting can deadlock the Windows UI
        // thread and strand both the resident process and the next launch.
        await getCurrentWindow().close();
      } catch (error) {
        reportFrontend(`confirm_capture rejected: ${String(error)}`);
        if (!confirmed) setAnnotationError(failureMessage);
      } finally {
        completionLock.release();
        setCompleting(false);
      }
    },
    [completionLock, selection],
  );

  const startScrollCapture = useCallback(async () => {
    if (!selection || !context?.captureId || !platformCaps.scrollingCapture ||
        hasAnnotationContentRef.current || selectedMarkEditing || !completionLock.acquire()) return;
    setCompleting(true);
    setAnnotationError(null);
    try {
      await api.startScrollCapture(context.captureId, selection);
    } catch (error) {
      reportFrontend(`start_scroll_capture rejected: ${String(error)}`);
      setAnnotationError(scrollingStartError(error));
    } finally {
      completionLock.release();
      setCompleting(false);
    }
  }, [completionLock, context?.captureId, platformCaps.scrollingCapture, selectedMarkEditing, selection]);

  const recognizePreparedLocal = useCallback(async () => {
    const pending = preparedOcrRef.current;
    if (!pending) return;
    const generation = ocrGenerationRef.current;
    setRemoteOcrFailed(false);
    setPhase("ocr-recognizing");
    try {
      const text = await api.recognizePreparedOcrLocal(pending.requestId);
      if (generation !== ocrGenerationRef.current) return;
      preparedOcrRef.current = null;
      setPreparedOcr(null);
      setOcrError(null);
      setOcrText(text.text);
      setOcrSaved(text.saved);
      setPhase("ocr-result");
    } catch (error) {
      if (generation !== ocrGenerationRef.current) return;
      reportFrontend(`recognize_prepared_ocr_local rejected: ${String(error)}`);
      preparedOcrRef.current = null;
      setPreparedOcr(null);
      void api.cancelPreparedOcr(pending.requestId).catch(() => {});
      setOcrError("Text Recognition Failed");
      setOcrText("");
      setPhase("ocr-result");
    }
  }, []);

  const recognizePreparedRemote = useCallback(async () => {
    const pending = preparedOcrRef.current;
    const profile = pending?.profile;
    if (!pending || !profile || pending.engine.kind !== "profile") return;
    const generation = ocrGenerationRef.current;
    setRemoteOcrFailed(false);
    setPhase("ocr-recognizing");
    try {
      const text = await api.recognizePreparedOcrRemote(
        pending.requestId,
        profile.id,
        profile.revision,
      );
      if (generation !== ocrGenerationRef.current) return;
      preparedOcrRef.current = null;
      setPreparedOcr(null);
      setOcrError(null);
      setOcrText(text.text);
      setOcrSaved(text.saved);
      setPhase("ocr-result");
    } catch {
      if (generation !== ocrGenerationRef.current) return;
      // Keep the same prepared image available for an explicit Retry or the
      // local-only action. A failed remote request is never retried silently.
      setRemoteOcrFailed(true);
      setPhase("ocr-consent");
    }
  }, []);

  const runOcr = useCallback(
    async (sel: Rect) => {
      const generation = ocrGenerationRef.current + 1;
      ocrGenerationRef.current = generation;
      const previous = preparedOcrRef.current;
      preparedOcrRef.current = null;
      setPreparedOcr(null);
      setRemoteOcrFailed(false);
      setOcrError(null);
      setOcrText("");
      setPhase("ocr-preparing");
      if (previous) void api.cancelPreparedOcr(previous.requestId).catch(() => {});

      try {
        const prepared = await api.prepareOcrRequest({
          x: sel.x,
          y: sel.y,
          width: sel.width,
          height: sel.height,
        });
        if (generation !== ocrGenerationRef.current) {
          void api.cancelPreparedOcr(prepared.requestId).catch(() => {});
          return;
        }

        preparedOcrRef.current = prepared;
        setPreparedOcr(prepared);
        if (prepared.engine.kind === "local") {
          void recognizePreparedLocal();
          return;
        }

        const profile = prepared.profile;
        if (
          !profile ||
          !profile.hasApiKey ||
          profile.id !== prepared.engine.profileId
        ) {
          preparedOcrRef.current = null;
          setPreparedOcr(null);
          void api.cancelPreparedOcr(prepared.requestId).catch(() => {});
          setOcrError(profile && !profile.hasApiKey ? "Add an API key before selecting this profile" : "Text Recognition Failed");
          setPhase("ocr-result");
          return;
        }
        setPhase("ocr-consent");
      } catch (error) {
        if (generation !== ocrGenerationRef.current) return;
        reportFrontend(`prepare_ocr_request rejected: ${String(error)}`);
        setOcrError(String(error) === "The OCR image exceeds the size limit." ? "The OCR image exceeds the size limit." : "Text Recognition Failed");
        setOcrText("");
        setPhase("ocr-result");
      }
    },
    [recognizePreparedLocal],
  );

  useEffect(
    () => () => {
      ocrGenerationRef.current += 1;
      const pending = preparedOcrRef.current;
      preparedOcrRef.current = null;
      if (pending) void api.cancelPreparedOcr(pending.requestId).catch(() => {});
    },
    [],
  );

  // Fields and active HUD gestures own Escape before the capture does.
  useEffect(() => {
    const onEscape = (e: KeyboardEvent) => {
      if (e.key !== "Escape") return;
      if (isTextComposition(e)) return;
      if (document.querySelector('.kiri-record-options__microphone[aria-expanded="true"]')) return;
      if (document.querySelector('.kiri-capture-toolbar button[data-dragging="true"]')) return;
      if (e.target instanceof Element && e.target.closest(".kiri-capture-dimension-input")) return;
      if (e.target instanceof Element && e.target.closest(".kiri-callout-description textarea")) return;
      if (e.target instanceof Element && e.target.closest(
        ".kiri-capture-tool-options input, .kiri-capture-tool-options textarea, .kiri-capture-tool-options select, .kiri-capture-options-move, .kiri-capture-toolbar-move",
      )) return;
      e.preventDefault();
      e.stopImmediatePropagation();
      if (completionLock.locked) return;
      if (phaseRef.current === "qr-result") { closeQr(); return; }
      if (phaseRef.current === "annotating" && canvasRef.current?.cancelTextEditing()) return;
      cancel();
    };
    window.addEventListener("keydown", onEscape, true);
    return () => window.removeEventListener("keydown", onEscape, true);
  }, [cancel, closeQr, completionLock]);

  // --- keyboard ---
  useEffect(() => {
    const onKeyDown = (e: KeyboardEvent) => {
      if (isTextComposition(e)) return;
      if (completionLock.locked) {
        e.preventDefault();
        e.stopPropagation();
        return;
      }
      // QR and OCR results are selectable, and their buttons keep native keyboard
      // behavior. Annotation shortcuts must not intercept this reading phase.
      if (phaseRef.current === "qr-result" || phaseRef.current === "ocr-result") return;
      if (e.defaultPrevented) return;
      if (e.target instanceof Element && e.target.closest("input, textarea, select, [contenteditable]")) return;
      if (colorPicker.onCopyKeyDown(e)) return;
      const mod = e.metaKey || e.ctrlKey;
      if (!mod && !e.altKey && (e.key === "Delete" || e.key === "Backspace")) {
        if (phaseRef.current === "annotating") {
          e.preventDefault();
          canvasRef.current?.deleteSelection();
        }
        return;
      }
      if (mod && e.key.toLowerCase() === "z") {
        e.preventDefault();
        if (e.shiftKey) canvasRef.current?.redo();
        else canvasRef.current?.undo();
        return;
      }
      if (mod && e.key.toLowerCase() === "c") {
        e.preventDefault();
        if (phaseRef.current === "annotating") void complete();
        return;
      }
      if (e.key === "Enter" || e.key === "Return") {
        // Holding Enter after a text editor closes must not also finish capture.
        if (e.repeat) return;
        const ph = phaseRef.current;
        if (ph === "ocr-consent") {
          // Privacy default: Return never sends an image to a remote provider.
          // It recognizes this one prepared image locally instead.
          e.preventDefault();
          void recognizePreparedLocal();
          return;
        }
        // Outside consent, focused controls retain their native activation.
        // Consent always keeps Return as an explicit local recognition action.
        if (e.target instanceof Element && e.target.closest("button, a, select, input")) return;
        if (ph === "record-options" && selectionRef.current) {
          // Spec (recording §2.2): Start Recording is bound to Return.
          setAnnotationError(null);
          void api.startRecordingFlow(selectionRef.current, recordOptionsRef.current).catch(error => setAnnotationError(recordingStartError(error)));
          return;
        }
        if (ph === "selecting" && selectionRef.current && isValidSelection(selectionRef.current, 3)) {
          // Spec §5.2: Return with a valid selection confirms per mode.
          // Screenshot confirmation follows the configurable keys below.
          if (modeRef.current === "record") {
            setPhase("record-options");
            return;
          }
          if (modeRef.current === "ocr") {
            void runOcr(selectionRef.current);
            return;
          }
        }
      }
      if (modeRef.current === "screenshot") {
        const enter = e.key === "Enter" || e.key === "Return";
        // Ctrl, Alt or Command with the default Enter has always saved too.
        const action = enter && (mod || e.altKey)
          ? captureKeys.finish === "Enter" ? "finish" : null
          : captureActionForEvent(captureKeys, e, "capture");
        if (action === "finish" || action === "copyOnly") {
          const ph = phaseRef.current;
          if (ph !== "annotating" && !(ph === "selecting" && selectionRef.current &&
              isValidSelection(selectionRef.current, 3))) return;
          e.preventDefault();
          if (!e.repeat) void complete(action === "finish" ? "save" : "copy-only");
          return;
        }
        if (action && action !== "crop" && phaseRef.current !== "mode-select") {
          const next: Tool = action;
          // Spec §6.6: switching tools commits any in-flight text edit.
          canvasRef.current?.commitTextEditing();
          canvasRef.current?.finishAppearanceAdjustment();
          if (next !== "select") canvasRef.current?.clearSelection();
          if (next !== "select" && phaseRef.current === "selecting" && selectionRef.current) {
            // A drawing tool locks the region; Select keeps it adjustable.
            setPhase("annotating");
            setTool(next);
          } else {
            setTool(next);
          }
          if (next === "watermark") canvasRef.current?.editWatermark();
        }
      }
    };
    window.addEventListener("keydown", onKeyDown);
    return () => window.removeEventListener("keydown", onKeyDown);
  }, [captureKeys, complete, completionLock, recognizePreparedLocal, runOcr, colorPicker.onCopyKeyDown]);

  const phaseRef = useRef<Phase>("mode-select");
  phaseRef.current = phase;
  const selectionRef = useRef<Rect | null>(null);
  selectionRef.current = selection;
  const hoverWindowRef = useRef<Rect | null>(null);
  const recordOptionsRef = useRef<RecordingOptions>(recordOptions);
  recordOptionsRef.current = recordOptions;

  // --- pointer interactions ---
  const toPoint = useCallback(
    (e: React.PointerEvent): Point => ({ x: e.clientX, y: e.clientY }),
    [],
  );

  const selectAnotherOcrRegion = useCallback(() => {
    setOcrText("");
    setOcrError(null);
    setPhase("selecting");
    phaseRef.current = "selecting";
    setSelection(null);
    selectionRef.current = null;
  }, []);

  const onPointerDown = useCallback(
    (e: React.PointerEvent) => {
      if (e.button !== 0) return;
      selectionPointerStartRef.current = toPoint(e);
      selectionClickMovedRef.current = false;
      // Alongside the explicit reselect action, keep direct redrawing:
      // clicking/dragging in blank space starts a new selection which
      // re-runs recognition on release. phaseRef must be updated
      // synchronously so the same pointer-down proceeds into the drag
      // start below (setPhase alone is async and would return early).
      if (phaseRef.current === "ocr-result") {
        selectAnotherOcrRegion();
      }
      if (
        phaseRef.current !== "mode-select" &&
        phaseRef.current !== "selecting" &&
        phaseRef.current !== "record-options"
      ) return;
      const p = clampPoint(toPoint(e), bounds);
      if (
        (phaseRef.current === "selecting" || phaseRef.current === "record-options") &&
        selectionRef.current
      ) {
        // Handle or move the existing selection.
        const handle = hitTestHandle(p, selectionRef.current, 10);
        if (handle) {
          setResizeHandle(handle);
          setDrag({ start: p, current: p, moved: false });
          return;
        }
        if (contains(selectionRef.current, p)) {
          setMoveDrag({ start: p, original: { ...selectionRef.current } });
          return;
        }
      }
      setDrag({ start: p, current: p, moved: false });
    },
    [toPoint, bounds, selectAnotherOcrRegion],
  );

  const onPointerMove = useCallback(
    (e: React.PointerEvent) => {
      const start = selectionPointerStartRef.current;
      if (start && Math.hypot(e.clientX - start.x, e.clientY - start.y) >= 3) {
        selectionClickMovedRef.current = true;
      }
      const p = clampPoint(toPoint(e), bounds);
      const interactive =
        phaseRef.current === "mode-select" ||
        phaseRef.current === "selecting" ||
        phaseRef.current === "record-options" ||
        (phaseRef.current === "ocr-result" && !!drag);
      if (!interactive) return;
      // Hover outline while not dragging. OCR mode never hovers windows
      // (spec §2.1: hoveredWindowSelection is always nil for .ocr).
      if (!drag && !resizeHandle && !moveDrag) {
        const candidate =
          modeRef.current !== "ocr" && context
            ? windowCandidate(p, context.windowRects, bounds)
            : null;
        if (candidate !== hoverWindowRef.current) {
          hoverWindowRef.current = candidate;
          setHoverWindow(candidate);
        }
        return;
      }
      setHoverWindow(null);
      if (resizeHandle && drag && selectionRef.current) {
        const resizedRect = resized(selectionRef.current, resizeHandle as never, p, bounds, 16);
        setSelection(resizedRect);
        setDrag({ ...drag, current: p, moved: true });
        return;
      }
      if (moveDrag) {
        const by = { x: p.x - moveDrag.start.x, y: p.y - moveDrag.start.y };
        const movedRect = {
          x: Math.min(Math.max(moveDrag.original.x + by.x, minX(bounds)), maxX(bounds) - moveDrag.original.width),
          y: Math.min(Math.max(moveDrag.original.y + by.y, minY(bounds)), maxY(bounds) - moveDrag.original.height),
          width: moveDrag.original.width,
          height: moveDrag.original.height,
        };
        setSelection(movedRect);
        return;
      }
      if (drag) {
        const moved = Math.hypot(p.x - drag.start.x, p.y - drag.start.y) >= 3;
        if (moved) {
          setSelection(normalized(drag.start, p));
          setDrag({ ...drag, current: p, moved: true });
        } else {
          setDrag({ ...drag, current: p });
        }
      }
    },
    [toPoint, bounds, context, drag, resizeHandle, moveDrag],
  );

  const onPointerUp = useCallback(
    (e: React.PointerEvent) => {
      if (e.button !== 0) return;
      const start = selectionPointerStartRef.current;
      if (start && Math.hypot(e.clientX - start.x, e.clientY - start.y) >= 3) {
        selectionClickMovedRef.current = true;
      }
      selectionPointerStartRef.current = null;
      const p = clampPoint(toPoint(e), bounds);
      if (resizeHandle || moveDrag) {
        setResizeHandle(null);
        setMoveDrag(null);
        setDrag(null);
        return;
      }
      if (drag) {
        const moved = Math.hypot(p.x - drag.start.x, p.y - drag.start.y) >= 3;
        const committedSelection = normalized(drag.start, p);
        if (!moved && context && modeRef.current !== "ocr") {
          const candidate = windowCandidate(p, context.windowRects, bounds);
          if (candidate) {
            setSelection(candidate);
            selectionRef.current = candidate;
            afterSelection(candidate);
          }
        } else if (moved && isValidSelection(committedSelection, 3)) {
          // Commit the release endpoint, not a partial/stale pointer-move render.
          // A plain click never starts OCR, and dragging cannot prepare a crop.
          setSelection(committedSelection);
          selectionRef.current = committedSelection;
          afterSelection(committedSelection);
        }
        setDrag(null);
      }
    },
    [toPoint, bounds, context, drag, resizeHandle, moveDrag],
  );

  function afterSelection(sel: Rect) {
    setSizeControlsOpen(false);
    if (modeRef.current === "screenshot") {
      // Spec §7.1: once a region is chosen, the toolbar appears immediately
      // but the region stays adjustable (phase stays .selecting, the
      // annotation canvas stays hidden). Picking a tool (or its shortcut)
      // is what locks the region into .annotating.
      setPhase("selecting");
      phaseRef.current = "selecting";
      setTool("select");
    } else if (modeRef.current === "ocr") {
      setPhase("ocr-preparing");
      void runOcr(sel);
    } else {
      setRecordSelectionRevision(value => value + 1);
      setPhase("record-options");
    }
  }

  // Peer changes reuse the selection, but cannot start OCR or echo the change.
  const switchMode = useCallback(
    (next: Mode, fromPeer = false) => {
      if (completionLock.locked) return;
      const region = selectionRef.current;
      if (next === modeRef.current) {
        // A peer may have selected OCR without recognizing this crop.
        if (!fromPeer && next === "ocr" && phaseRef.current === "selecting" &&
            !selectionPointerStartRef.current && region && isValidSelection(region, 3)) {
          void runOcr(region);
        }
        return;
      }
      if (modeRef.current === "screenshot") {
        const canvas = canvasRef.current;
        if (phaseRef.current !== "qr-result") {
          canvas?.finishAppearanceAdjustment();
          if (canvas && !canvas.commitTextEditing()) return;
        }
        const hadCanvas = phaseRef.current === "annotating" ||
          (phaseRef.current === "qr-result" && qrReturnPhaseRef.current === "annotating");
        setAnnotatedRegion(hadCanvas ? region : null);
      }
      discardPreparedOcr();
      discardQr();
      modeRef.current = next;
      setMode(next);
      setSizeControlsOpen(false);
      setPhase("selecting");
      setDrag(null);
      setResizeHandle(null);
      setMoveDrag(null);
      setHoverWindow(null);
      hoverWindowRef.current = null;
      setOcrText("");
      setOcrError(null);
      setAnnotationError(null);
      setTool("select");
      if (!region || !isValidSelection(region, 3)) {
        setSelection(null);
      } else if (next === "record") {
        setPhase("record-options");
      } else if (next === "screenshot" && region === annotatedRegion) {
        setPhase("annotating");
      } else if (!fromPeer && next === "ocr") {
        void runOcr(region);
      }
      if (!fromPeer && context?.captureId) {
        void api.syncCaptureMode(context.captureId, next).catch(() => {});
      }
    },
    [annotatedRegion, completionLock, context?.captureId, discardPreparedOcr, discardQr, runOcr],
  );

  useLayoutEffect(() => {
    if (!context?.captureId || !peerMode) return;
    setPeerMode(null);
    if (peerMode.captureId === context.captureId) switchMode(peerMode.mode, true);
  }, [context?.captureId, peerMode, switchMode]);

  // --- render ---
  const selectingRect = drag && drag.moved && !resizeHandle ? normalized(drag.start, drag.current) : null;
  const displayRect = selection ?? selectingRect;
  const showSelectionDetails = mode !== "ocr" || phase === "mode-select" || phase === "selecting";
  const activeDimRect = displayRect ?? hoverWindow;
  const annotating = phase === "annotating";
  const canResizeSelection = (mode === "screenshot" && phase === "selecting") ||
    (mode === "record" && (phase === "selecting" || phase === "record-options"));
  const showSizeControls = sizeControlsOpen && canResizeSelection;

  return (
    <div
      className="overlay-root kiri-dark"
      aria-busy={completing}
      data-interaction-disabled={completing || undefined}
      inert={completing}
      style={{
        position: "fixed",
        left: 0,
        top: 0,
        // Match selection and export coordinates even when the native
        // full-screen WebView allocation differs from the captured display.
        width: bounds.width,
        height: bounds.height,
        // While the frozen capture is still loading, stay translucent so the
        // live screen shows through; the window becomes opaque once the
        // frozen image is ready (mirroring the original's freeze behavior).
        background: frozenSrc ? "#141414" : "transparent",
        overflow: "hidden",
        cursor:
          completing
            ? "progress"
            : phase === "selecting" || phase === "record-options"
            ? "crosshair"
            : "default",
      }}
      onPointerDown={completing || phase === "annotating" ? undefined : onPointerDown}
      onPointerDownCapture={colorPicker.clear}
      onPointerMoveCapture={colorPicker.onPointerMove}
      onPointerLeave={colorPicker.clear}
      onFocusCapture={colorPicker.clear}
      onPointerMove={completing || phase === "annotating" ? undefined : onPointerMove}
      onPointerUp={completing || phase === "annotating" ? undefined : onPointerUp}
      onClick={(event) => {
        const point = { x: event.clientX, y: event.clientY };
        const region = selectionRef.current;
        const eligible = event.target === event.currentTarget &&
          modeRef.current === "screenshot" && phaseRef.current === "selecting" &&
          !selectionClickMovedRef.current && !!region && isValidSelection(region, 3) &&
          contains(region, point) && !hitTestHandle(point, region, 10);
        doubleClickCanFinishRef.current = event.detail === 1
          ? eligible : doubleClickCanFinishRef.current && eligible;
      }}
      onDoubleClick={(event) => {
        if (event.target !== event.currentTarget || !doubleClickCanFinishRef.current ||
          completionLock.locked || modeRef.current !== "screenshot" || phaseRef.current !== "selecting") return;
        event.preventDefault();
        void complete();
      }}
      onContextMenu={(e) => {
        // Inputs own their native editing menu; controls must not turn a
        // secondary click into discarding the capture's annotation canvas.
        if (e.defaultPrevented || (e.target instanceof Element && e.target.closest(
          "input, textarea, select, [contenteditable], button, a, .kiri-hud, .kiri-record-options, .kiri-choice-menu",
        ))) return;
        // Step out of the current operation without discarding completed
        // annotations. Escape and Cancel still explicitly leave capture.
        e.preventDefault();
        if (completionLock.locked) return;
        if (phase === "qr-result") {
          closeQr();
        } else if (phase === "annotating") {
          const canvas = canvasRef.current;
          if (selectedMarkEditing) {
            canvas?.commitTextEditing();
            return;
          }
          if (canvas?.cancelInteraction()) return;
          canvas?.finishAppearanceAdjustment();
          canvas?.clearSelection();
          setTool("select");
        } else if (mode === "screenshot" && phase === "selecting" && selection) {
          setDrag(null);
          setMoveDrag(null);
          setResizeHandle(null);
          selectionPointerStartRef.current = null;
          selectionClickMovedRef.current = true;
          doubleClickCanFinishRef.current = false;
          selectionRef.current = null;
          setSelection(null);
        } else {
          cancel();
        }
      }}
    >
      {context && frozenSrc && (
        <img
          ref={imageRef}
          src={frozenSrc}
          alt=""
          draggable={false}
          style={{ position: "absolute", inset: 0, width: "100%", height: "100%", pointerEvents: "none" }}
        />
      )}

      {colorPicker.sample && <CaptureColorPicker sample={colorPicker.sample} feedback={colorPicker.feedback} bounds={bounds} />}

      {/* Dim overlay */}
      {!activeDimRect && (
        <div
          style={{
            position: "absolute",
            inset: 0,
            background: "rgba(0,0,0,0.25)",
            pointerEvents: "none",
          }}
        />
      )}
      {/* Hover dim (spec: hover dims to 0.34, selection dims to 0.48) */}
      {activeDimRect && (
        <div style={{ position: "absolute", inset: 0, pointerEvents: "none" }}>
          <div
            style={{
              position: "absolute",
              left: activeDimRect.x,
              top: activeDimRect.y,
              width: activeDimRect.width,
              height: activeDimRect.height,
              boxShadow: "0 0 0 9999px rgba(0,0,0," + (displayRect ? "0.48" : "0.34") + ")",
            }}
          />
        </div>
      )}

      {/* Window hover outline: black edge stays legible against the white frozen-screen keyline. */}
      {hoverWindow && !displayRect && (
        <div
          style={{
            position: "absolute",
            left: hoverWindow.x,
            top: hoverWindow.y,
            width: hoverWindow.width,
            height: hoverWindow.height,
            border: `2px solid ${ACCENT}e6`,
            pointerEvents: "none",
          }}
        />
      )}

      {/* Selection outline: white outer keyline + black inner keyline. */}
      {displayRect && phase !== "annotating" && phase !== "qr-result" && (
        <>
          <div
            style={{
              position: "absolute",
              left: displayRect.x,
              top: displayRect.y,
              width: displayRect.width,
              height: displayRect.height,
              border: "3px solid rgba(255,255,255,0.92)",
              boxSizing: "border-box",
              pointerEvents: "none",
            }}
          />
          <div
            style={{
              position: "absolute",
              left: displayRect.x,
              top: displayRect.y,
              width: displayRect.width,
              height: displayRect.height,
              border: `1.5px solid ${ACCENT}`,
              boxSizing: "border-box",
              pointerEvents: "none",
            }}
          />
          {showSelectionDetails && <SelectionHandles rect={displayRect} />}
          {showSelectionDetails && !showSizeControls && <SizeBadge
            rect={displayRect}
            bounds={bounds}
            pixelScale={context?.scale ?? 1}
          />}
        </>
      )}

      {displayRect && showSizeControls && <CaptureSizeControls
        rect={displayRect} bounds={bounds} scale={context?.scale ?? 1}
        interactive={!!selection && !drag && !moveDrag && !resizeHandle && !completing}
        onChange={(axis, pixels) => {
          if (!selectionRef.current || !canResizeSelection || completionLock.locked) return;
          const next = resizeCapturePixels(selectionRef.current, bounds, context?.scale ?? 1, axis, pixels);
          selectionRef.current = next;
          setSelection(next);
        }}
      />}

      {/* Selection border while annotating: heavier white + black keylines. */}
      {displayRect && phase === "annotating" && (
        <>
          <div
            style={{
              position: "absolute",
              left: displayRect.x,
              top: displayRect.y,
              width: displayRect.width,
              height: displayRect.height,
              border: "4px solid rgba(255,255,255,0.92)",
              boxSizing: "border-box",
              pointerEvents: "none",
              zIndex: 5,
            }}
          />
          <div
            style={{
              position: "absolute",
              left: displayRect.x,
              top: displayRect.y,
              width: displayRect.width,
              height: displayRect.height,
              border: `2px solid ${ACCENT}`,
              boxSizing: "border-box",
              pointerEvents: "none",
              zIndex: 5,
            }}
          />
        </>
      )}

      {/* Annotation canvas — mounted (hidden) as soon as a region is chosen
          (spec §7.1: the canvas exists but is hidden until a tool is picked),
          so Done/Return export works without picking a tool. Preserve the
          document across mode changes only for the original selection object.
          Moving, resizing or replacing the crop creates a new object. */}
      {selection &&
        isValidSelection(selection, 3) &&
        (mode === "screenshot" || selection === annotatedRegion) && (
        <div
          style={{
            position: "absolute",
            left: selection.x,
            top: selection.y,
            width: selection.width,
            height: selection.height,
            visibility: annotating ? "visible" : "hidden",
            pointerEvents: annotating ? "auto" : "none",
          }}
        >
          <AnnotationCanvas
            ref={canvasRef}
            image={imageRef.current}
            displaySize={
              context
                ? { width: context.displayWidth, height: context.displayHeight }
                : undefined
            }
            region={{ x: selection.x, y: selection.y, width: selection.width, height: selection.height }}
            interactionDisabled={completing || mode !== "screenshot" || phase === "qr-result"}
            interactionLock={completionLock}
            tool={tool}
            appearance={appearance}
            mosaicShape={appearance.mosaicShape}
            onError={setAnnotationError}
            calloutNumber={calloutNumber}
            onSelectionInfo={onAnnotationSelection}
            onDocumentChange={onAnnotationDocument}
            onHistoryChange={(u, r, hasContent) => {
              hasAnnotationContentRef.current = hasContent;
              setHasAnnotations(hasContent);
              setCanUndo(u);
              setCanRedo(r);
            }}
            onCancel={cancel}
            onFinishOnBlankDoubleClick={mode === "screenshot" ? () => void complete() : undefined}
          />
        </div>
      )}

      {/* Keep mode switching available while selecting and viewing OCR results. */}
      {phase !== "qr-result" && (
        <>
          <div
            ref={modeSelectorRef}
            className="kiri-hud kiri-mode-select"
            data-dragging={modeSelectorDragging || undefined}
            style={
              modeSelectorPosition
                ? {
                    zIndex: 8,
                    left: modeSelectorPosition.x,
                    top: modeSelectorPosition.y,
                    transform: "none",
                  }
                : { zIndex: 8 }
            }
            onPointerDown={modeSelectorPointerDown}
            onPointerMove={modeSelectorPointerMove}
            onPointerUp={finishModeSelectorDrag}
            onPointerCancel={cancelModeSelectorDrag}
            onLostPointerCapture={cancelModeSelectorDrag}
            onClickCapture={(event) => {
              if (!suppressModeSelectorClickRef.current) return;
              event.preventDefault();
              event.stopPropagation();
              suppressModeSelectorClickRef.current = false;
            }}
          >
            <ModeButton
              active={mode === "screenshot"}
              icon="camera.viewfinder"
              label={t("Screenshot")}
              onClick={() => switchMode("screenshot")}
            />
            <ModeButton
              active={mode === "record"}
              icon="record.circle"
              label={t("Record")}
              onClick={() => switchMode("record")}
            />
            <ModeButton
              active={mode === "ocr"}
              icon="text.viewfinder"
              label={t("OCR")}
              onClick={() => switchMode("ocr")}
            />
          </div>
          {phase !== "ocr-result" && !selection && (mode !== "ocr" || !drag?.moved) && (
            <HintLabel
              text={
                mode === "screenshot"
                  ? t("Drag to choose a capture area   ·   Click a window   ·   Esc to cancel")
                  : mode === "record"
                    ? t("Drag to choose a recording area   ·   Click a window   ·   Esc to cancel")
                    : t("Drag to choose text to recognize   ·   Esc to cancel")
              }
              top={DEFAULT_HINT_TOP}
            />
          )}
        </>
      )}

      {phase === "qr-result" && selection && <QrOverlay scan={qrScan} failed={qrFailed} selection={selection} bounds={bounds} scale={context?.scale ?? 1} onClose={closeQr} onOpened={() => {
        // Wait for the opening IPC response before closing its owner WebView.
        // The backend already ended the capture and hid this overlay.
        void getCurrentWindow().close().catch(error => reportFrontend(`QR window close rejected: ${String(error)}`));
      }}/>}

      {/* OCR states */}
      {phase === "ocr-preparing" && <HintLabel text={t("Preparing Text…")} top={DEFAULT_HINT_TOP} />}
      {phase === "ocr-recognizing" && <HintLabel text={t("Recognizing Text…")} top={DEFAULT_HINT_TOP} />}

      {/* Drag hint while creating a region (spec §3.2.5: shown when no
          toolbar exists yet and the user is dragging). */}
      {phase === "selecting" && drag && drag.moved && (!selection || (mode === "ocr" && !resizeHandle && !moveDrag)) && (
        <HintLabel
          text={
            mode === "screenshot"
              ? t("Release to show tools")
              : mode === "record"
                ? t("Release for recording settings")
                : t("Release to recognize text")
          }
          top={DEFAULT_HINT_TOP}
        />
      )}
      {phase === "ocr-result" && (
        <OcrResultPanel
          text={ocrText}
          saved={ocrSaved}
          error={ocrError}
          anchor={selection ?? { x: 0, y: 0, width: bounds.width, height: 0 }}
          bounds={bounds}
          modeSelectorBounds={modeSelectorBounds}
          onCopy={() => context?.captureId
            ? api.copyText(context.captureId, ocrText)
            : Promise.reject(new Error("No active capture session."))}
          onReselect={selectAnotherOcrRegion}
          onClose={selectAnotherOcrRegion}
        />
      )}
      {phase === "ocr-consent" && preparedOcr?.profile && (
        <RemoteOcrConsent
          prepared={preparedOcr}
          anchor={selection ?? { x: 0, y: 0, width: bounds.width, height: 0 }}
          bounds={bounds}
          modeSelectorBounds={modeSelectorBounds}
          failed={remoteOcrFailed}
          onCancel={cancel}
          onUseLocal={() => void recognizePreparedLocal()}
          onSend={() => void recognizePreparedRemote()}
        />
      )}

      {/* Recording options */}
      {phase === "record-options" && selection && (
        <RecordOptionsPanel
          key={recordSelectionRevision}
          selectionAdjusting={!!drag || !!resizeHandle || !!moveDrag}
          anchor={selection}
          bounds={bounds}
          modeSelectorBounds={modeSelectorBounds}
          options={recordOptions}
          micSupported={micSupported && platformCaps.microphone}
          systemAudioSupported={platformCaps.systemAudio}
          clickHighlightsSupported={platformCaps.clickHighlights}
          keystrokeDisplaySupported={platformCaps.keystrokeDisplay}
          gifQuality={gifQuality}
          trayRecordingControls={platformCaps.manualUpdates}
          sizeControlsOpen={sizeControlsOpen}
          onChange={(next) => {
            // Spec (recording §3): persist each toggle change immediately.
            setAnnotationError(null);
            setRecordOptions(next);
            void api.setRecordingOptions(next).catch(() => {});
          }}
          onStart={() => {
            setAnnotationError(null);
            void api.startRecordingFlow(selection, recordOptions).catch(error => setAnnotationError(recordingStartError(error)));
          }}
          onCancel={cancel}
        />
      )}

      {/* Toolbar — appears as soon as a region is chosen (spec §7.1); the
          region stays adjustable until a tool is picked, which locks it. */}
      {mode === "screenshot" && selection && (annotating || phase === "selecting") && (
        <Toolbar
          captureKeys={captureKeys}
          selection={selection}
          bounds={bounds}
          modeSelectorBounds={modeSelectorBounds}
          tool={tool}
          setTool={(next) => {
            canvasRef.current?.finishAppearanceAdjustment();
            if (next === "watermark") {
              if (phase === "selecting") setPhase("annotating");
              setTool(next);
              canvasRef.current?.editWatermark();
              return;
            }
            canvasRef.current?.commitTextEditing();
            if (next !== "select") canvasRef.current?.clearSelection();
            if (next !== "select" && phase === "selecting") setPhase("annotating");
            setTool(next);
          }}
          appearance={appearance}
          setAppearance={setAppearance}
          selectedMark={selectedMark}
          renderStyleControls={panelChrome => <AnnotationStyleControls panelChrome={panelChrome} tool={tool} selected={selectedMark} appearance={appearance}
            disabled={completing} nextNumber={calloutNumber} onNextNumber={setCalloutNumber}
            onCalloutEdit={(patch, transient) => canvasRef.current?.updateSelectedCallout(patch, transient)}
            onChange={(patch, transient) => { setAnnotationError(null); setAppearance({...appearance, ...patch}); canvasRef.current?.updateSelectionAppearance(patch, transient); }}
            onFinish={() => canvasRef.current?.finishAppearanceAdjustment()}
            onDelete={() => canvasRef.current?.deleteSelection()}
            onEditText={() => canvasRef.current?.editSelectedText()} onEditWatermark={() => canvasRef.current?.editWatermark()}/>}
          canUndo={canUndo}
          canRedo={canRedo}
          canSetSize={phase === "selecting"}
          sizeControlsOpen={sizeControlsOpen}
          onToggleSize={() => setSizeControlsOpen(open => !open)}
          disabled={completing}
          onUndo={() => canvasRef.current?.undo()}
          onRedo={() => canvasRef.current?.redo()}
          onDone={() => void complete()}
          onPin={() => void complete("pin")}
          onCopyOnly={() => void complete("copy-only")}
          onScrollCapture={() => void startScrollCapture()}
          scrollCaptureUnavailable={!platformCaps.scrollingCapture
            ? "Scrolling capture is unavailable on this desktop."
            : hasAnnotations || selectedMarkEditing ? "Remove annotations before starting scrolling capture." : undefined}
          onOcr={() => switchMode("ocr")}
          onQr={() => { if (selectionRef.current && !completionLock.locked) void runQr(selectionRef.current); }}
          onCancel={cancel}
        />
      )}

      {annotationError && <div role="alert" className="kiri-annotation-error" style={{bottom: 12}}
        onPointerDown={event => event.stopPropagation()}><span>{t(annotationError)}</span>
        <button type="button" className="kiri-annotation-error-dismiss" aria-label={t("Close")} onClick={() => setAnnotationError(null)}>×</button></div>}


    </div>
  );
}

// ---------------------------------------------------------------------------

function ModeButton(props: {
  active: boolean;
  icon: IconName;
  label: string;
  onClick(): void;
}) {
  return (
    <button
      type="button"
      onClick={props.onClick}
      className="kiri-mode-btn"
      data-active={props.active || undefined}
    >
      <span style={{ display: "flex", alignItems: "center", gap: 5 }}>
        <KiriIcon name={props.icon} size={14} />
        {props.label}
      </span>
    </button>
  );
}

function HintLabel(props: { text: string; top: number }) {
  return (
    <div
      style={{
        position: "absolute",
        left: "50%",
        top: props.top,
        transform: "translateX(-50%)",
        background: "rgba(8,8,8,0.86)",
        backdropFilter: "blur(12px)",
        WebkitBackdropFilter: "blur(12px)",
        border: "1px solid rgba(255,255,255,0.24)",
        borderRadius: "999px",
        color: "#fff",
        padding: "6px 11px",
        font: "550 11px var(--kiri-font-ui)",
        letterSpacing: "0.005em",
        whiteSpace: "pre",
        pointerEvents: "none",
        zIndex: 12,
        boxShadow: "0 8px 20px rgba(0,0,0,0.16)",
      }}
    >
      {props.text}
    </div>
  );
}

export function SelectionHandles(props: { rect: Rect }) {
  const { rect } = props;
  return (
    <>
      {ALL_HANDLES.map((handle) => {
        const p = handlePoint(handle, rect);
        return (
          // White outer circle with a black core remains visible over both
          // light and dark capture content.
          <div
            key={handle}
            style={{
              position: "absolute",
              left: p.x - 5,
              top: p.y - 5,
              width: 10,
              height: 10,
              borderRadius: "50%",
              background: "#fff",
              display: "flex",
              alignItems: "center",
              justifyContent: "center",
              boxShadow: "0 0 2px rgba(0,0,0,0.3)",
              pointerEvents: "none",
            }}
          >
            <div
              style={{
                width: 6,
                height: 6,
                borderRadius: "50%",
                background: ACCENT,
              }}
            />
          </div>
        );
      })}
    </>
  );
}

function SizeBadge(props: { rect: Rect; bounds: Rect; pixelScale: number }) {
  const { rect, bounds } = props;
  const pixelScale =
    Number.isFinite(props.pixelScale) && props.pixelScale > 0 ? props.pixelScale : 1;
  // Selection geometry is expressed in display points, while the exact-size
  // controls and exported capture use physical pixels. Keep the badge in the
  // same unit so a 200 × 300 px request does not appear as 100 × 150 on a
  // Retina display.
  const pixelWidth = Math.round(rect.width * pixelScale);
  const pixelHeight = Math.round(rect.height * pixelScale);
  const label = `${pixelWidth} × ${pixelHeight}`;
  // Spec §3.2.3: badge sits 6pt above the selection, x clamped to
  // [6, bounds.maxX - badgeWidth - 6]; if it would clip the top edge,
  // it moves inside the selection's top instead.
  const width = Math.max(48, label.length * 7 + 16);
  const height = 22;
  const rawX = rect.x;
  const left = Math.min(Math.max(6, rawX), Math.max(6, bounds.width - width - 6));
  const outside = rect.y - height - 6;
  const top = outside >= 6 ? outside : rect.y + 6;
  return (
    <div
      style={{
        position: "absolute",
        left,
        top,
        width,
        height,
        background: "rgba(0,0,0,0.76)",
        border: "1px solid rgba(255,255,255,0.16)",
        borderRadius: height / 2,
        color: "#fff",
        display: "flex",
        alignItems: "center",
        justifyContent: "center",
        font: "500 11px ui-monospace, SFMono-Regular, Menlo, monospace",
        pointerEvents: "none",
        boxSizing: "border-box",
      }}
    >
      {label}
    </div>
  );
}

export function RecordOptionsPanel(props: {
  anchor: Rect;
  bounds: Rect;
  modeSelectorBounds?: Rect | null;
  selectionAdjusting?: boolean;
  options: RecordingOptions;
  micSupported: boolean;
  systemAudioSupported: boolean;
  clickHighlightsSupported: boolean;
  keystrokeDisplaySupported: boolean;
  gifQuality: GifQuality;
  trayRecordingControls: boolean;
  sizeControlsOpen: boolean;
  onChange(options: RecordingOptions): void;
  onStart(): void;
  onCancel(): void;
}) {
  const { anchor, bounds, modeSelectorBounds, selectionAdjusting, options, micSupported,
    systemAudioSupported, clickHighlightsSupported, keystrokeDisplaySupported, gifQuality, trayRecordingControls,
    sizeControlsOpen, onChange, onStart, onCancel } = props;
  const panelRef = useRef<HTMLDivElement>(null);
  const scrollRef = useRef<HTMLDivElement>(null);
  const [measuredHeight, setMeasuredHeight] = useState(140);
  const settledAnchor = useRef(anchor);
  // Keep the panel stationary and pass pointer input through while the region
  // is being moved/resized. Re-anchor once on release, not on every drag frame.
  if (!selectionAdjusting) settledAnchor.current = anchor;
  const measurePanel = () => {
    const element = panelRef.current;
    if (!element) return;
    const scroll = scrollRef.current;
    const hiddenContent = Math.max(0, (element.scrollHeight ?? 0) - (element.clientHeight ?? 0))
      + (scroll ? Math.max(0, scroll.scrollHeight - scroll.clientHeight) : 0);
    const height = Math.ceil(element.getBoundingClientRect().height + hiddenContent);
    setMeasuredHeight(current => current === height ? current : height);
  };
  useLayoutEffect(measurePanel);
  useLayoutEffect(() => {
    const element = panelRef.current;
    if (!element) return;
    const observer = new ResizeObserver(measurePanel);
    observer.observe(element);
    const content = scrollRef.current?.firstElementChild;
    if (content) observer.observe(content);
    return () => observer.disconnect();
  }, []);
  const gifOutput = options.outputFormat === "gif";
  // The GIF mode tooltip describes the saved quality, which the export reads.
  const gifTitle = t(gifQuality === "low" ? "GIF · 8 fps · 360 px long edge · No audio"
    : gifQuality === "medium" ? "GIF · 10 fps · 540 px long edge · No audio"
    : "GIF · 12 fps · 720 px long edge · No audio");
  const toggle = (key: "capturesSystemAudio" | "capturesMicrophone" | "showsCursor" | "highlightsClicks" | "showsKeystrokes") => {
    const next = { ...options, usesCountdown: true, [key]: !options[key] };
    if (key === "showsCursor" && !next.showsCursor) next.highlightsClicks = false;
    onChange(next);
  };
  const layout = recordingPanelLayout(settledAnchor.current, bounds,
    { width: 336, height: measuredHeight }, modeSelectorBounds, sizeControlsOpen);
  const unavailable = t("Unavailable on this platform");
  return (
    <div ref={panelRef} className="kiri-record-options" role="region" aria-label={t("Record Region")}
      data-adjusting={selectionAdjusting || undefined}
      data-constrained={layout.maxHeight < 128 || undefined}
      style={{ left: layout.left, top: layout.top, width: layout.width, maxHeight: layout.maxHeight }}
      onPointerDown={event => event.stopPropagation()}
      onPointerMove={event => event.stopPropagation()}
      onPointerUp={event => event.stopPropagation()}>
      <div className="kiri-record-options__header">
        <div className="kiri-record-options__format-row">
          <div className="kiri-record-options__formats" role="group" aria-label={t("Recording format")}>
            {(["mp4", "gif"] as const).map(format => (
              <button key={format} type="button" className="kiri-record-options__format"
                aria-pressed={options.outputFormat === format}
                title={format === "gif" ? gifTitle : t("MP4 · 30 fps · Saved locally")}
                onClick={() => onChange({ ...options, usesCountdown: true, outputFormat: format })}>
                {t(format === "mp4" ? "MP4" : "GIF")}
              </button>
            ))}
          </div>
        </div>
        <button type="button" className="kiri-record-options__start" onClick={onStart}>
          <span className="kiri-record-options__record-dot" aria-hidden="true" />
          {gifOutput ? t("Start GIF Recording") : t("Start Recording")}
        </button>
        <button type="button" className="kiri-record-options__icon" aria-label={t("Cancel")} title={t("Cancel")}
          onClick={onCancel}><KiriIcon name="xmark" size={16} /></button>
      </div>
      <div ref={scrollRef} className="kiri-record-options__scroll">
        <div className="kiri-record-options__body">
          <div className="kiri-record-options__inputs">
            {gifOutput ? (
              <div className="kiri-record-options__gif" role="status">{gifTitle}</div>
            ) : (
              <>
                <RecordInput label={t("System audio")} checked={systemAudioSupported && options.capturesSystemAudio}
                  disabled={!systemAudioSupported} title={!systemAudioSupported ? unavailable : undefined}
                  onToggle={() => toggle("capturesSystemAudio")} icon={<Volume2 size={17} />} />
                <RecordInput label={t("Microphone")} checked={micSupported && options.capturesMicrophone}
                  disabled={!micSupported} title={!micSupported ? unavailable : undefined}
                  onToggle={() => toggle("capturesMicrophone")} icon={<Mic size={17} />}
                  accessory={<RecordingMicrophoneSelect options={options} disabled={!micSupported} onChange={onChange} />} />
              </>
            )}
            <RecordInput label={t("Pointer")} checked={options.showsCursor}
              onToggle={() => toggle("showsCursor")} icon={<MousePointer2 size={17} />} />
            <RecordInput label={t("Click highlight")} checked={options.showsCursor && clickHighlightsSupported && options.highlightsClicks}
              disabled={!options.showsCursor || !clickHighlightsSupported}
              title={!clickHighlightsSupported ? unavailable : !options.showsCursor ? t("Enable pointer to highlight clicks") : undefined}
              onToggle={() => toggle("highlightsClicks")} icon={<MousePointerClick size={17} />} />
            <RecordInput label={t("Keystrokes")} checked={keystrokeDisplaySupported && options.showsKeystrokes}
              wide
              detail={keystrokeDisplaySupported && options.showsKeystrokes ? t("Keys will appear in the recording.") : undefined}
              disabled={!keystrokeDisplaySupported}
              title={!keystrokeDisplaySupported ? unavailable : undefined}
              onToggle={() => toggle("showsKeystrokes")} icon={<Keyboard size={17} />} />
          </div>
          {trayRecordingControls && <p className="kiri-record-options__tray">{t("Use the tray menu to pause, resume, or stop recording.")}</p>}
        </div>
      </div>
    </div>
  );
}

function RecordInput(props: { label: string; wide?: boolean; detail?: string; checked: boolean; disabled?: boolean; title?: string;
  onToggle(): void; icon: React.ReactNode; accessory?: React.ReactNode }) {
  return <div className="kiri-record-options__input-group" data-wide={props.wide || undefined} data-accessory={!!props.accessory || undefined}>
    <button type="button" className="kiri-record-options__input" role="switch" aria-checked={props.checked}
      disabled={props.disabled} title={props.title ?? props.label} onClick={props.onToggle}>
      <span className="kiri-record-options__input-icon" aria-hidden="true">{props.icon}</span>
      <span className="kiri-record-options__input-label">{props.label}</span>
      {props.detail && <span className="kiri-record-options__detail">{props.detail}</span>}
      <span className="kiri-record-options__input-toggle" aria-hidden="true" />
    </button>
    {props.accessory}
  </div>;
}

interface ToolbarProps {
  /** Defaults to the preset keys. */
  captureKeys?: CaptureKeys;
  selection: Rect;
  bounds: Rect;
  modeSelectorBounds?: Rect | null;
  tool: Tool;
  setTool(tool: Tool): void;
  appearance: AppearanceSettings;
  setAppearance(a: AppearanceSettings): void;
  selectedMark?: AnnotationMark | null;
  styleControls?: React.ReactNode;
  renderStyleControls?(panelChrome: React.ReactNode): React.ReactNode;
  labelControls?: React.ReactNode;
  showLabelControls?: boolean;
  selectedLabelId?: number;
  calloutControls?: React.ReactNode;
  showCalloutControls?: boolean;
  selectedCalloutId?: number;
  canUndo: boolean;
  canRedo: boolean;
  canSetSize: boolean;
  sizeControlsOpen: boolean;
  onToggleSize(): void;
  disabled: boolean;
  onUndo(): void;
  onRedo(): void;
  onDone(): void;
  onCopyOnly(): void;
  onPin(): void;
  onOcr(): void;
  onQr(): void;
  onScrollCapture?(): void;
  scrollCaptureUnavailable?: string;
  onCancel(): void;
  onTextFontBegin?(): void;
  onTextFontLive?(value: number): void;
  onTextFontEnd?(): void;
}

const TOOLS: { tool: Tool; icon: IconName; title: string }[] = [
  { tool: "select", icon: "cursorarrow", title: "Select (V)" },
  { tool: "pen", icon: "pencil.tip", title: "Pen (P)" },
  { tool: "rectangle", icon: "rectangle.dashed", title: "Rectangle (R)" },
  { tool: "line", icon: "line.diagonal", title: "Line (L)" },
  { tool: "arrow", icon: "arrow.up.right", title: "Arrow (A)" },
  { tool: "text", icon: "textformat", title: "Text (T)" },
  { tool: "callout", icon: "number.circle", title: "Numbered callout (N)" },
  { tool: "label", icon: "tag", title: "Label bubble (B)" },
  { tool: "mosaic", icon: "square.grid.3x3.fill", title: "Mosaic (M)" },
  { tool: "watermark", icon: "watermark", title: "Watermark (W)" },
];

const toolbarRowStyle: React.CSSProperties = {
  display: "flex",
  flexWrap: "wrap",
  width: "max-content",
  maxWidth: "100%",
  boxSizing: "border-box",
  alignItems: "center",
  justifyContent: "center",
  gap: 2,
  padding: "6px",
  pointerEvents: "auto",
};

function useToolbarDrag(position: Point, enabled: boolean, onMove: (point: Point) => void) {
  const [dragging, setDragging] = useState(false);
  const drag = useRef<{pointerId: number; target: HTMLButtonElement; start: Point; origin: Point} | null>(null);
  const finish = (event?: React.PointerEvent<HTMLButtonElement>) => {
    const gesture = drag.current;
    if (!gesture || (event && event.pointerId !== gesture.pointerId)) return;
    event?.stopPropagation();
    drag.current = null;
    if (gesture.target.hasPointerCapture(gesture.pointerId)) gesture.target.releasePointerCapture(gesture.pointerId);
    setDragging(false);
  };
  useEffect(() => { if (!enabled) finish(); }, [enabled]);
  useEffect(() => () => {
    const gesture = drag.current;
    drag.current = null;
    if (gesture?.target.hasPointerCapture(gesture.pointerId)) gesture.target.releasePointerCapture(gesture.pointerId);
  }, []);
  useEffect(() => {
    const cancelDragOnEscape = (event: KeyboardEvent) => {
      // Pointer dragging preserves the canvas textarea's focus, so the key's
      // target may be outside the grip. End only this gesture, not that edit.
      if (event.key !== "Escape" || !drag.current || isTextComposition(event)) return;
      event.preventDefault(); event.stopImmediatePropagation();
      finish();
    };
    window.addEventListener("keydown", cancelDragOnEscape, true);
    return () => window.removeEventListener("keydown", cancelDragOnEscape, true);
  }, []);
  return {
    "data-dragging": dragging || undefined,
    onPointerDown(event: React.PointerEvent<HTMLButtonElement>) {
      if (!enabled || event.button !== 0 || !event.isPrimary || drag.current) return;
      event.preventDefault(); event.stopPropagation();
      drag.current = {pointerId: event.pointerId, target: event.currentTarget,
        start: {x: event.clientX, y: event.clientY}, origin: position};
      event.currentTarget.setPointerCapture(event.pointerId);
      setDragging(true);
    },
    onPointerMove(event: React.PointerEvent<HTMLButtonElement>) {
      const gesture = drag.current;
      if (!gesture || gesture.pointerId !== event.pointerId || !enabled) return;
      event.preventDefault(); event.stopPropagation();
      onMove({x: gesture.origin.x + event.clientX - gesture.start.x,
        y: gesture.origin.y + event.clientY - gesture.start.y});
    },
    onPointerUp: finish, onPointerCancel: finish, onLostPointerCapture: finish,
    onKeyDown(event: React.KeyboardEvent<HTMLButtonElement>) {
      event.stopPropagation();
      if (!enabled) return;
      if (event.key === "Escape") { event.preventDefault(); finish(); event.currentTarget.blur(); return; }
      if (event.key === "Enter" || event.key === " ") { event.preventDefault(); return; }
      if (!["ArrowLeft", "ArrowRight", "ArrowUp", "ArrowDown"].includes(event.key)) return;
      event.preventDefault();
      const step = event.shiftKey ? 10 : 2;
      onMove({x: position.x + (event.key === "ArrowLeft" ? -step : event.key === "ArrowRight" ? step : 0),
        y: position.y + (event.key === "ArrowUp" ? -step : event.key === "ArrowDown" ? step : 0)});
    },
  };
}

export function Toolbar(props: ToolbarProps) {
  const {selection, bounds, tool, setTool, canUndo, canRedo, canSetSize, sizeControlsOpen, onToggleSize,
    disabled, onUndo, onRedo, onDone, onCopyOnly, onPin, onOcr, onQr, onCancel} = props;
  const captureKeys = props.captureKeys ?? DEFAULT_CAPTURE_KEYS;
  const [detailsOpen, setDetailsOpen] = useState(false);
  const detailsHidden = useRef(false);
  useEffect(() => {
    if (!detailsHidden.current) setDetailsOpen(tool !== "select" || props.selectedMark != null || props.selectedCalloutId !== undefined || props.selectedLabelId !== undefined);
  }, [tool, props.selectedMark?.id, props.selectedCalloutId, props.selectedLabelId]);
  const toggleDetails = () => setDetailsOpen(open => {
    detailsHidden.current = open;
    return !open;
  });
  const [optionsPosition, setOptionsPosition] = useState<Point | null>(null);
  const [toolbarPosition, setToolbarPosition] = useState<Point | null>(null);
  const mainRef = useRef<HTMLDivElement>(null);
  const optionsRef = useRef<HTMLDivElement>(null);
  const barRef = useRef<HTMLDivElement>(null);
  const [barSize, setBarSize] = useState({ width: 420, height: 48 });
  const [optionsHeight, setOptionsHeight] = useState(96);
  const [optionsMinimumHeight, setOptionsMinimumHeight] = useState(80);
  const options = props.styleControls ?? (props.showLabelControls ? props.labelControls : props.showCalloutControls ? props.calloutControls : null);
  const showOptions = detailsOpen && !canSetSize && (!!props.renderStyleControls || !!options);
  // A different tool or annotation starts at its first property. Editing the
  // same object's values keeps the user's current scroll position.
  useLayoutEffect(() => {
    if (showOptions && optionsRef.current) optionsRef.current.scrollTop = 0;
  }, [showOptions, tool, props.selectedMark?.id, props.selectedCalloutId, props.selectedLabelId]);
  // Measure each committed row change before paint, and observe later reflows
  // (font loading, translations and viewport wrapping) as well.
  const measureBar = () => {
    const el = mainRef.current;
    if (!el) return;
    setBarSize((previous) => {
      const width = el.offsetWidth;
      const height = el.offsetHeight;
      return width === previous.width && height === previous.height
        ? previous : { width, height };
    });
    const panel = optionsRef.current;
    if (panel) {
      // Scroll height preserves natural content height while the available
      // property area is constrained by the toolbar or the mode selector.
      const height = panel.scrollHeight + panel.offsetHeight - panel.clientHeight;
      setOptionsHeight(height);
      // Keep the complete heading (which can wrap) and at least one property
      // row visible. Measuring the natural content also works while scrolled.
      const fields = panel.querySelector<HTMLElement>(".kiri-annotation-control-fields");
      const firstField = fields?.firstElementChild as HTMLElement | null;
      setOptionsMinimumHeight(fields && firstField
        ? Math.max(80, height - fields.offsetHeight + firstField.offsetHeight) : 80);
    }
  };
  useLayoutEffect(measureBar);
  useLayoutEffect(() => {
    const el = mainRef.current;
    if (!el) return;
    const observer = new ResizeObserver(measureBar);
    observer.observe(el);
    if (optionsRef.current) observer.observe(optionsRef.current);
    return () => observer.disconnect();
  }, [showOptions]);
  // Only the main row determines its anchor. Keep dimension clearance while
  // switching into annotation so choosing a tool does not move that anchor.
  const {left, top} = captureToolbarPosition(selection, bounds, barSize,
    sizeControlsOpen, props.modeSelectorBounds, toolbarPosition);
  const optionsLayout = captureToolOptionsLayout({x: left, y: top, ...barSize}, bounds,
    {width: Math.min(620, barSize.width), height: optionsHeight, minimumHeight: optionsMinimumHeight}, props.modeSelectorBounds,
    optionsPosition);
  const toolbarDrag = useToolbarDrag({x: left, y: top}, !disabled, setToolbarPosition);
  const optionsDrag = useToolbarDrag({x: optionsLayout.left, y: optionsLayout.top}, showOptions && !disabled, setOptionsPosition);
  const dragGlyph = <svg width="14" height="14" viewBox="0 0 14 14" fill="currentColor" aria-hidden="true">
    {[3, 7, 11].flatMap(y => [4, 10].map(x => <circle key={`${x}-${y}`} cx={x} cy={y} r="1"/>))}
  </svg>;
  const panelChrome = <>
    <button type="button" className="kiri-capture-options-move" disabled={disabled}
      aria-label={t("Move tool options")} title={t("Drag to move. Use arrow keys for fine adjustments.")}
      {...optionsDrag}>{dragGlyph}</button>
    <button type="button" className="kiri-capture-options-hide" disabled={disabled}
      aria-label={t("Hide tool options")} title={t("Hide tool options")}
      onPointerDown={event => event.preventDefault()} onKeyDown={event => event.stopPropagation()}
      onClick={event => {
        detailsHidden.current = true;
        setDetailsOpen(false);
        if (document.activeElement === event.currentTarget) mainRef.current?.querySelector<HTMLButtonElement>("button[aria-expanded]")?.focus();
      }}>
      <svg width="14" height="14" viewBox="0 0 14 14" fill="none" stroke="currentColor" strokeWidth="1.5" strokeLinecap="round" strokeLinejoin="round" aria-hidden="true"><path d="m3 9 4-4 4 4"/></svg>
    </button>
  </>;
  const button = ({tool: value, icon, title}: typeof TOOLS[number]) =>
    <ToolButton key={value} icon={icon} title={captureToolTitle(t(title), value, captureKeys)} shortcut={captureKeys[value] ?? undefined} active={tool === value} disabled={disabled} onClick={() => setTool(value)}/>;

  return (
    <>
      <div
        ref={barRef}
        className="kiri-capture-toolbar"
        aria-disabled={disabled}
        onPointerDown={(e) => e.stopPropagation()}
        style={{
          position: "absolute",
          left,
          top,
          display: "flex",
          flexDirection: "column",
          width: "max-content",
          maxWidth: Math.max(0, bounds.width - 16),
          boxSizing: "border-box",
          alignItems: "center",
          gap: 6,
          zIndex: 8,
          pointerEvents: "none",
          boxShadow: "none",
          opacity: disabled ? 0.62 : 1,
          transition: "opacity 0.12s ease-out",
        }}
      >
        <div ref={mainRef} className="kiri-hud kiri-annotation-tool-row" style={toolbarRowStyle}
          onKeyDownCapture={event => {
            // Shift+Enter must not activate a focused Save or Pin button.
            // Text editors and option fields live outside this button row.
            if ((event.key !== "Enter" && event.key !== "Return") || !event.shiftKey ||
                event.metaKey || event.ctrlKey || event.altKey || event.defaultPrevented) return;
            const action = captureActionForEvent(captureKeys, event, "capture");
            if (action !== "copyOnly" && action !== "finish") return;
            event.preventDefault();
            event.stopPropagation();
            if (disabled || event.repeat || isTextComposition(event)) return;
            if (action === "copyOnly") onCopyOnly();
            else onDone();
          }}>
          <div className="kiri-annotation-tool-group">
            <button type="button" className="kiri-capture-toolbar-move" disabled={disabled}
              aria-label={t("Move annotation toolbar")} title={t("Drag to move. Use arrow keys for fine adjustments.")}
              {...toolbarDrag}>{dragGlyph}</button>
            <ToolButton icon="xmark" title={t("Cancel capture · Esc")} shortcut="Escape" onClick={onCancel}/>
          </div>
          <div className="kiri-annotation-tool-group" role="group" aria-label={t("Annotations")}>{TOOLS.map(button)}</div>
          <div className="kiri-annotation-tool-group">
            <ToolButton icon="arrow.uturn.backward" title={t("Undo")} shortcut="Mod+Z" disabled={!canUndo} onClick={onUndo}/>
            <ToolButton icon="arrow.uturn.forward" title={t("Redo")} shortcut="Mod+Shift+Z" disabled={!canRedo} onClick={onRedo}/>
          </div>
          <div className="kiri-annotation-tool-group">
            <ToolButton icon="text.viewfinder" title={t("Recognize Text")} disabled={disabled} onClick={onOcr}/>
            <ToolButton icon="qrcode" title={t("Recognize QR Codes")} disabled={disabled} onClick={onQr}/>
            {props.onScrollCapture && <ToolButton icon="arrows.up.down"
              title={props.scrollCaptureUnavailable ? `${t("Scrolling Screenshot")} · ${t(props.scrollCaptureUnavailable)}` : t("Scrolling Screenshot")}
              disabled={disabled || !!props.scrollCaptureUnavailable} onClick={props.onScrollCapture}/>}
            <ToolButton icon="slider.horizontal.3" title={t(canSetSize ? "Resize selection" : "Tool options")}
              active={canSetSize ? sizeControlsOpen : detailsOpen} expanded={canSetSize ? sizeControlsOpen : detailsOpen}
              onClick={() => canSetSize ? onToggleSize() : toggleDetails()}/>
            <ToolButton icon="pin" title={t("Pin Screenshot on Top")} disabled={disabled} onClick={onPin}/>
            <ToolButton icon="doc.on.doc" title={t("Copy without saving")} shortcut={captureKeys.copyOnly ?? undefined} disabled={disabled} onClick={onCopyOnly}/>
            <ToolButton icon="checkmark" title={t("Copy and save to library")} shortcut={captureKeys.finish ?? undefined} primary disabled={disabled} onClick={onDone}/>
          </div>
        </div>
        {showOptions && <div ref={optionsRef} className="kiri-hud kiri-capture-tool-options"
          style={{position: "absolute", left: optionsLayout.left - left, top: optionsLayout.top - top,
            width: optionsLayout.width, maxHeight: optionsLayout.maxHeight}}>
          {props.renderStyleControls ? props.renderStyleControls(panelChrome) : <><div className="kiri-capture-options-chrome">{panelChrome}</div>{options}</>}
        </div>}
      </div>
    </>
  );
}

const ToolButton = AnnotationToolbarButton;
