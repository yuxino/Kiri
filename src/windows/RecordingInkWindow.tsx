import { useEffect, useRef } from "react";
import { COLOR_HEX } from "../annotation/model";
import { connectRecordingInk, type InkState } from "../lib/recording-ink";

const lifetime = 3000;
const fade = 300;
type Stroke = { path: Path2D; color: InkState["color"]; expires: number };
type Draft = Stroke & {
  pointer: number;
  tool: Exclude<InkState["tool"], "mouse">;
  continuous: boolean;
  x: number;
  y: number;
};

function extend(mark: Draft, event: PointerEvent) {
  const { clientX: x, clientY: y } = event;
  if (mark.tool === "pen") {
    mark.path.lineTo(x, y);
    return;
  }
  const dx = x - mark.x, dy = y - mark.y;
  const path = mark.path = new Path2D();
  if (mark.tool === "rectangle") {
    path.rect(mark.x, mark.y, dx, dy);
  } else {
    path.moveTo(mark.x, mark.y);
    path.lineTo(x, y);
    const angle = Math.atan2(dy, dx);
    const length = Math.min(17, Math.hypot(dx, dy) * 0.5);
    for (const side of [-0.5, 0.5]) {
      path.moveTo(x, y);
      path.lineTo(x - length * Math.cos(angle + side), y - length * Math.sin(angle + side));
    }
  }
}

// This window is captured. Keep every control, cursor decoration and error
// message in the excluded control panel. Native code owns mouse passthrough.
export function RecordingInkWindow({ sessionId }: { sessionId: string }) {
  const ref = useRef<HTMLCanvasElement>(null);
  useEffect(() => {
    const element = ref.current;
    const context2d = element?.getContext("2d");
    if (!sessionId || !element || !context2d) return;
    const canvas = element, ctx = context2d;
    let state: InkState | null = null;
    let draft: Draft | null = null;
    let marks: Stroke[] = [];
    let frame = 0;
    let timer: ReturnType<typeof setTimeout> | undefined;
    let heartbeat: ReturnType<typeof setInterval> | undefined;
    let releasing = false;
    let disposed = false;

    const active = () => state?.ready && state.tool !== "mouse";
    const client = connectRecordingInk(sessionId, "recording-ink", next => {
      const previous = state;
      state = next;
      if (!next.ready || previous && previous.clearId !== next.clearId) {
        draft = null;
        marks = [];
        paint();
      } else if (previous && next.undoId > previous.undoId) {
        marks = marks.filter(mark => mark.expires > performance.now());
        marks.splice(Math.max(0, marks.length - (next.undoId - previous.undoId)));
        paint();
        if (next.hasMarks !== (marks.length > 0)) report();
      }
      if (!active()) {
        releasing = false;
        if (draft) { draft = null; paint(); }
      }
      if (active() && releasing) report();
      if (!active() && !next.hasMarks) {
        clearInterval(heartbeat);
        heartbeat = undefined;
      } else if (heartbeat === undefined) {
        heartbeat = setInterval(report, 500);
      }
      canvas.style.cursor = active() ? "crosshair" : "default";
    }, () => { /* No ready handshake means native input stays disabled. */ });

    function report() {
      if (!state?.ready || disposed) return;
      // A concurrent palette update can invalidate the original release
      // revision. Keep requesting passthrough until native state confirms it.
      void client.report(marks.length > 0, releasing).catch(() => {
        // Stop renewing the input lease if the native bridge fails.
        clearInterval(heartbeat);
        heartbeat = undefined;
      });
    }

    function schedule() {
      if (!frame) frame = window.requestAnimationFrame(paint);
    }

    function paint() {
      window.cancelAnimationFrame(frame);
      frame = 0;
      clearTimeout(timer);
      const now = performance.now();
      const hadMarks = marks.length > 0;
      marks = marks.filter(mark => mark.expires > now);
      ctx.clearRect(0, 0, canvas.width, canvas.height);
      ctx.lineCap = "round";
      ctx.lineJoin = "round";
      let nextFade = Infinity;
      for (const mark of draft ? [...marks, draft] : marks) {
        ctx.globalAlpha = Math.min(1, (mark.expires - now) / fade);
        ctx.lineWidth = 6;
        ctx.strokeStyle = "rgba(255,255,255,.85)";
        ctx.stroke(mark.path);
        ctx.lineWidth = 4;
        ctx.strokeStyle = COLOR_HEX[mark.color];
        ctx.stroke(mark.path);
        nextFade = Math.min(nextFade, mark.expires - fade);
      }
      if (nextFade <= now) schedule();
      else if (Number.isFinite(nextFade)) timer = setTimeout(schedule, nextFade - now);
      if (hadMarks && !marks.length) report();
    }

    const resize = () => {
      const scale = window.devicePixelRatio || 1;
      canvas.width = Math.round(window.innerWidth * scale);
      canvas.height = Math.round(window.innerHeight * scale);
      ctx.setTransform(scale, 0, 0, scale, 0, 0);
      paint();
    };
    const exit = () => {
      if (!active() || releasing) return;
      releasing = true;
      draft = null;
      report();
      paint();
    };
    const context = (event: MouseEvent) => { event.preventDefault(); exit(); };
    const down = (event: PointerEvent) => {
      if (event.button === 2) { context(event); return; }
      if (event.button !== 0 || draft || releasing || !state?.ready || state.tool === "mouse") return;
      event.preventDefault();
      try { canvas.setPointerCapture(event.pointerId); } catch { exit(); return; }
      const path = new Path2D();
      path.moveTo(event.clientX, event.clientY);
      path.lineTo(event.clientX, event.clientY);
      draft = { path, color: state.color, expires: Infinity, tool: state.tool,
        continuous: state.continuous, pointer: event.pointerId, x: event.clientX, y: event.clientY };
      schedule();
    };
    const move = (event: PointerEvent) => {
      if (!draft || draft.pointer !== event.pointerId) return;
      if (!(event.buttons & 1) || event.buttons & 2) { exit(); return; }
      const samples = event.getCoalescedEvents?.();
      for (const point of samples?.length ? samples : [event]) extend(draft, point);
      schedule();
    };
    const up = (event: PointerEvent) => {
      if (!draft || draft.pointer !== event.pointerId) return;
      extend(draft, event);
      releasing = !draft.continuous;
      if (releasing) draft.expires = performance.now() + lifetime;
      marks.push(draft);
      draft = null;
      report();
      paint();
    };
    const cancel = (event: PointerEvent) => { if (draft?.pointer === event.pointerId) exit(); };

    resize();
    window.addEventListener("resize", resize);
    window.addEventListener("blur", exit);
    canvas.addEventListener("contextmenu", context);
    canvas.addEventListener("pointerdown", down);
    canvas.addEventListener("pointermove", move);
    canvas.addEventListener("pointerup", up);
    canvas.addEventListener("pointercancel", cancel);
    canvas.addEventListener("lostpointercapture", cancel);
    return () => {
      exit();
      disposed = true;
      client.dispose();
      window.cancelAnimationFrame(frame);
      clearTimeout(timer);
      clearInterval(heartbeat);
      window.removeEventListener("resize", resize);
      window.removeEventListener("blur", exit);
      canvas.removeEventListener("contextmenu", context);
      canvas.removeEventListener("pointerdown", down);
      canvas.removeEventListener("pointermove", move);
      canvas.removeEventListener("pointerup", up);
      canvas.removeEventListener("pointercancel", cancel);
      canvas.removeEventListener("lostpointercapture", cancel);
    };
  }, [sessionId]);

  return <canvas ref={ref} aria-hidden="true" style={{ display: "block", width: "100%", height: "100%", touchAction: "none" }} />;
}
