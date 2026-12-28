// English keys and sequential %@/%d placeholders are shared with native translations.
// `en.json` compacts to only English aliases (~83 B) at build time because `t()`
// falls back to the English key; non-English dictionaries are code-split and
// loaded on demand so every window does not parse 1.1+ MB of unused locales.
import en from "./en.json";

export const languages = [
  "en", "zh-Hans", "zh-Hant", "ja", "de", "ko", "fr", "ru",
  "es", "pt-BR", "it", "th", "vi", "id", "tr", "pl", "nl", "uk", "ar",
] as const;
export type KiriLanguage = (typeof languages)[number];
export const languageNames: Record<KiriLanguage, string> = {
  en: "English", "zh-Hans": "简体中文", "zh-Hant": "繁體中文", ja: "日本語",
  de: "Deutsch", ko: "한국어", fr: "Français", ru: "Русский",
  es: "Español", "pt-BR": "Português (Brasil)", it: "Italiano", th: "ไทย",
  vi: "Tiếng Việt", id: "Bahasa Indonesia", tr: "Türkçe", pl: "Polski",
  nl: "Nederlands", uk: "Українська", ar: "العربية",
};
export function isLanguage(value: string): value is KiriLanguage {
  return languages.includes(value as KiriLanguage);
}
export function languageForLocale(value: string): KiriLanguage {
  const locale = value.toLowerCase().replaceAll("_", "-");
  if (/^zh(?:-|$)/.test(locale)) {
    const parts = locale.split("-").slice(1);
    if (parts.includes("hant")) return "zh-Hant";
    if (parts.includes("hans")) return "zh-Hans";
    return parts.some((part) => ["tw", "hk", "mo"].includes(part))
      ? "zh-Hant" : "zh-Hans";
  }
  const base = locale.split("-")[0];
  if (base === "pt") return "pt-BR";
  if (base === "in") return "id";
  return isLanguage(base) ? base : "en";
}

type Dictionary = Record<string, string>;
type DictionaryModule = { default: Dictionary };

const LOADERS: Record<Exclude<KiriLanguage, "en">, () => Promise<DictionaryModule>> = {
  "zh-Hans": () => import("./zh-Hans.json"),
  "zh-Hant": () => import("./zh-Hant.json"),
  ja: () => import("./ja.json"),
  de: () => import("./de.json"),
  ko: () => import("./ko.json"),
  fr: () => import("./fr.json"),
  ru: () => import("./ru.json"),
  es: () => import("./es.json"),
  "pt-BR": () => import("./pt-BR.json"),
  it: () => import("./it.json"),
  th: () => import("./th.json"),
  vi: () => import("./vi.json"),
  id: () => import("./id.json"),
  tr: () => import("./tr.json"),
  pl: () => import("./pl.json"),
  nl: () => import("./nl.json"),
  uk: () => import("./uk.json"),
  ar: () => import("./ar.json"),
};

const DICTIONARIES: Partial<Record<KiriLanguage, Dictionary>> = {
  en,
};
const PENDING = new Map<KiriLanguage, Promise<void>>();

function detectLanguage(): KiriLanguage {
  return languageForLocale(navigator.language || "en");
}

let language: KiriLanguage = detectLanguage();
let revision = 0;
function applyDocumentLanguage(value: KiriLanguage) {
  document.documentElement.lang = value;
  document.documentElement.dir = value === "ar" ? "rtl" : "ltr";
}
applyDocumentLanguage(language);
const listeners = new Set<() => void>();

function notifyListeners() {
  revision += 1;
  listeners.forEach((listener) => listener());
}

function ensureDictionary(target: KiriLanguage): Promise<void> {
  if (DICTIONARIES[target]) return Promise.resolve();
  const existing = PENDING.get(target);
  if (existing) return existing;
  if (target === "en") {
    return Promise.resolve();
  }
  const task = LOADERS[target]()
    .then((mod) => {
      DICTIONARIES[target] = (mod && typeof mod.default === "object" ? mod.default : mod) as Dictionary;
      if (language === target) {
        notifyListeners();
      }
    })
    .catch(() => {})
    .finally(() => {
      PENDING.delete(target);
    });
  PENDING.set(target, task);
  return task;
}

if (language !== "en") {
  void ensureDictionary(language);
}

export function setLanguage(next: KiriLanguage) {
  applyDocumentLanguage(next);
  if (language === next) {
    if (!DICTIONARIES[next]) void ensureDictionary(next);
    return;
  }
  language = next;
  // Persistence is handled by the backend (language.json) so the choice is
  // shared across windows and survives relaunches; this just updates the
  // in-memory state for the current window.
  notifyListeners();
  void ensureDictionary(next);
}

/** Load the target dictionary and activate it so `t()` resolves immediately. */
export async function loadLanguage(next: KiriLanguage): Promise<void> {
  await ensureDictionary(next);
  setLanguage(next);
}

/** Preload before the backend broadcasts the change. A rejected preference
 * write must leave the current language and reading direction intact. */
export async function saveLanguage(next: KiriLanguage, persist: (value: KiriLanguage) => Promise<void>) {
  await ensureDictionary(next);
  if (!DICTIONARIES[next]) throw new Error("Language dictionary unavailable");
  const previous = language;
  await persist(next);
  if (language === previous) setLanguage(next);
}

/** Subscribe to language changes and lazy dictionary arrivals. */
export function onLanguageChange(listener: () => void): () => void {
  listeners.add(listener);
  return () => listeners.delete(listener);
}

/** Current language, for UI to render a switcher. */
export function getLanguage(): KiriLanguage {
  return language;
}

/** Monotonic snapshot for `useSyncExternalStore` across language switches and chunk loads. */
export function getLanguageRevision(): number {
  return revision;
}

/** Look up a key; missing translations fall back to the key itself. */
export function t(key: string): string {
  return DICTIONARIES[language]?.[key] ?? key;
}

/**
 * Kiri formatting: `%@` consumes the next argument as a string,
 * `%d` formats the next argument as an integer.
 */
export function fmt(key: string, ...args: (string | number)[]): string {
  const template = t(key);
  let index = 0;
  return template.replace(/%[@d]/g, (token) => {
    const value = args[index++];
    if (value === undefined) return token;
    return token === "%d" ? String(Math.trunc(Number(value))) : String(value);
  });
}

export type PluralCategory = "one" | "few" | "many" | "other";

/** CLDR cardinal categories for the languages Kiri ships. Counts are integers. */
export function pluralCategory(count: number, language: KiriLanguage = getLanguage()): PluralCategory {
  const n = Math.abs(Math.trunc(Number(count)));
  if (!Number.isFinite(n)) return "other";
  const mod10 = n % 10;
  const mod100 = n % 100;
  if (language === "ru" || language === "uk") {
    if (mod10 === 1 && mod100 !== 11) return "one";
    if (mod10 >= 2 && mod10 <= 4 && (mod100 < 12 || mod100 > 14)) return "few";
    return "many";
  }
  if (language === "pl") {
    if (n === 1) return "one";
    if (mod10 >= 2 && mod10 <= 4 && (mod100 < 12 || mod100 > 14)) return "few";
    return "many";
  }
  return n === 1 ? "one" : "other";
}

/** Pick a translated count. `few` and `many` are required so every dictionary stays aligned. */
export function plural(
  count: number,
  forms: { one: string; few: string; many: string; other: string },
): string {
  return fmt(forms[pluralCategory(count)] ?? forms.other, count);
}
