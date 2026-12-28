import { invoke } from "@tauri-apps/api/core";
import { kiriResourceUrl } from "../lib/kiri-resource-url.js";

const stopped = () => new DOMException("Preview request retired", "AbortError");

// A native result carries the opaque source generation and request number.
// A response already queued on the bridge must still be rejected after close.
export function unpackFrame(bytes: ArrayBuffer, version: string, seq: number, targetUs: number) {
  if (!(bytes instanceof ArrayBuffer) || bytes.byteLength < 84) throw stopped();
  const view = new DataView(bytes);
  const int = (i: number) => view.getInt32(i, true);
  const long = (i: number) => Number(view.getBigInt64(i, true));
  if (new TextDecoder().decode(new Uint8Array(bytes, 0, 36)) !== version ||
      long(36) !== seq || long(44) !== targetUs) throw stopped();
  const width = int(76), height = int(80);
  if (width <= 0 || height <= 0 || width > 4096 || height > 4096 ||
      width * height > 4096 * 2160 || 84 + width * height * 4 !== bytes.byteLength) throw stopped();
  const start: [number, number] = [long(52), int(60)];
  const end: [number, number] = [long(64), int(72)];
  return { start, end, width, height, rgba: new Uint8ClampedArray(bytes, 84) };
}

export async function openPreview(assetId: string) {
  if (!/Macintosh/i.test(navigator.userAgent)) return;
  const version = await invoke<string | null>("open_video_preview", { id: assetId });
  if (!version) return;
  const src = kiriResourceUrl("media", [assetId], { v: version });
  let retired = false, sequence = 0;
  return {
    assetId, src, version,
    close() {
      if (retired) return;
      retired = true;
      void invoke("close_video_preview", { version }).catch(() => {});
    },
    async read(targetUs: number, signal: AbortSignal) {
      if (retired || signal.aborted || !Number.isSafeInteger(targetUs) || targetUs < 0) throw stopped();
      const seq = ++sequence;
      const stale = () => retired || signal.aborted || sequence !== seq;
      const cancel = () => { void invoke("cancel_preview_frame", { version, seq }).catch(() => {}); };
      signal.addEventListener("abort", cancel, { once: true });
      try {
        const data = await invoke<ArrayBuffer>("read_preview_frame", { id: assetId, version, seq, targetUs });
        if (stale()) throw stopped();
        const { start, end, width, height, rgba } = unpackFrame(data, version, seq, targetUs);
        const image = await createImageBitmap(new ImageData(rgba, width, height));
        if (stale()) { image.close(); throw stopped(); }
        return { version, targetUs, start, end, image };
      } finally {
        signal.removeEventListener("abort", cancel);
      }
    },
  };
}
