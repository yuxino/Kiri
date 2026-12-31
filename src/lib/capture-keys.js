// Keys used inside the screenshot overlay and the image editor. Saved
// preferences only contain changes from these defaults, so a new action keeps
// its own default without a migration.
export const CAPTURE_KEYS = [
  { action: "select", key: "V", scopes: ["capture", "editor"] },
  { action: "pen", key: "P", scopes: ["capture", "editor"] },
  { action: "rectangle", key: "R", scopes: ["capture", "editor"] },
  { action: "line", key: "L", scopes: ["capture", "editor"] },
  { action: "arrow", key: "A", scopes: ["capture", "editor"] },
  { action: "text", key: "T", scopes: ["capture", "editor"] },
  { action: "label", key: "B", scopes: ["capture", "editor"] },
  { action: "callout", key: "N", scopes: ["capture", "editor"] },
  { action: "mosaic", key: "M", scopes: ["capture", "editor"] },
  { action: "watermark", key: "W", scopes: ["capture", "editor"] },
  { action: "crop", key: "C", scopes: ["editor"] },
  { action: "finish", key: "Enter", scopes: ["capture", "editor"] },
  { action: "copyOnly", key: "Shift+Enter", scopes: ["capture"] },
];

export const DEFAULT_CAPTURE_KEYS = Object.fromEntries(CAPTURE_KEYS.map(({ action, key }) => [action, key]));

const isLetter = key => key.toLowerCase() !== key.toUpperCase();

/**
 * Name the key an event produces, or null when it cannot be a capture key.
 * Characters follow the active keyboard layout, as the toolbar labels do.
 * Ctrl, Alt and Command stay reserved for fixed commands such as Undo.
 */
export function captureKeyFromEvent(event) {
  if (event.ctrlKey || event.metaKey || event.altKey) return null;
  const key = event.key === "Return" ? "Enter" : event.key;
  const shift = event.shiftKey ? "Shift+" : "";
  if (key === "Enter" || /^F([1-9]|1\d|2[0-4])$/.test(key)) return shift + key;
  if ([...key].length !== 1 || /[\s+\p{C}]/u.test(key)) return null;
  // Shift already selects the character on digit and punctuation keys.
  if (!isLetter(key)) return key;
  const upper = key.toUpperCase();
  return shift + ([...upper].length === 1 ? upper : key);
}

const shareScope = (left, right) => left.scopes.some(scope => right.scopes.includes(scope));

/** Find another action that already uses this key in the same window. */
export function captureKeyConflict(keys, action, key) {
  const target = CAPTURE_KEYS.find(item => item.action === action);
  return CAPTURE_KEYS.find(item => item !== target && shareScope(item, target) && keys[item.action] === key)?.action ?? null;
}

/**
 * Apply saved changes over the defaults. User choices win over the default of
 * another action, which is then left unset instead of answering the same key.
 */
export function resolveCaptureKeys(overrides) {
  const saved = overrides ?? {};
  const keys = Object.fromEntries(CAPTURE_KEYS.map(({ action }) => [action, null]));
  for (const custom of [true, false]) {
    for (const { action, key } of CAPTURE_KEYS) {
      if (Object.hasOwn(saved, action) !== custom) continue;
      const next = custom ? saved[action] : key;
      if (next && !captureKeyConflict(keys, action, next)) keys[action] = next;
    }
  }
  return keys;
}

/** Find the action for a key press in the overlay or the image editor. */
export function captureActionForEvent(keys, event, scope) {
  const pressed = captureKeyFromEvent(event);
  if (!pressed) return null;
  const find = key => CAPTURE_KEYS.find(item => item.scopes.includes(scope) && keys[item.action] === key)?.action ?? null;
  const exact = find(pressed);
  if (exact || !pressed.startsWith("Shift+") || [...pressed].length !== 7) return exact;
  // A held Shift never blocked tool letters. Keep that unless Shift plus the
  // letter has its own action. Finishing needs its exact key, so a cleared or
  // moved copy-only key cannot save a private capture to the library.
  const tool = find(pressed.slice(6));
  return tool === "finish" || tool === "copyOnly" ? null : tool;
}

/** Tool names include their default letter. Drop it once the key changes. */
export function captureToolTitle(title, action, keys) {
  return keys[action] === DEFAULT_CAPTURE_KEYS[action] ? title : title.replace(/\s*[（(][A-Z][）)]/, "").trim();
}
