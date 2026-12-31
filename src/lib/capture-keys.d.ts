export type CaptureKeyAction = "select" | "pen" | "rectangle" | "line" | "arrow" | "text" | "label" | "callout"
  | "mosaic" | "watermark" | "crop" | "finish" | "copyOnly";
export type CaptureKeyScope = "capture" | "editor";
export type CaptureKeys = Record<CaptureKeyAction, string | null>;
/** Saved changes only. Null means the user cleared the key. */
export type CaptureKeyOverrides = Partial<CaptureKeys>;
interface KeyPress {
  key: string;
  ctrlKey: boolean;
  metaKey: boolean;
  altKey: boolean;
  shiftKey: boolean;
}
export const CAPTURE_KEYS: ReadonlyArray<{ action: CaptureKeyAction; key: string; scopes: CaptureKeyScope[] }>;
export const DEFAULT_CAPTURE_KEYS: CaptureKeys;
export function captureKeyFromEvent(event: KeyPress): string | null;
export function captureKeyConflict(keys: CaptureKeys, action: CaptureKeyAction, key: string): CaptureKeyAction | null;
export function resolveCaptureKeys(overrides: CaptureKeyOverrides | null | undefined): CaptureKeys;
export function captureActionForEvent(keys: CaptureKeys, event: KeyPress, scope: CaptureKeyScope): CaptureKeyAction | null;
export function captureToolTitle(title: string, action: CaptureKeyAction, keys: CaptureKeys): string;
