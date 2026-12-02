// English keys and sequential %@/%d placeholders are shared with native translations.
import en from "./en.json";
import zhHans from "./zh-Hans.json";
import ja from "./ja.json";
import zhHant from "./zh-Hant.json";
import de from "./de.json";
import ko from "./ko.json";
import fr from "./fr.json";
import ru from "./ru.json";
import es from "./es.json";
import ptBR from "./pt-BR.json";
import it from "./it.json";
import th from "./th.json";
import vi from "./vi.json";
import id from "./id.json";
import tr from "./tr.json";
import pl from "./pl.json";
import nl from "./nl.json";
import uk from "./uk.json";

export const languages = [
  "en", "zh-Hans", "zh-Hant", "ja", "de", "ko", "fr", "ru",
  "es", "pt-BR", "it", "th", "vi", "id", "tr", "pl", "nl", "uk",
] as const;
export type KiriLanguage = (typeof languages)[number];
export const languageNames: Record<KiriLanguage, string> = {
  en: "English", "zh-Hans": "简体中文", "zh-Hant": "繁體中文", ja: "日本語",
  de: "Deutsch", ko: "한국어", fr: "Français", ru: "Русский",
  es: "Español", "pt-BR": "Português (Brasil)", it: "Italiano", th: "ไทย",
  vi: "Tiếng Việt", id: "Bahasa Indonesia", tr: "Türkçe", pl: "Polski",
  nl: "Nederlands", uk: "Українська",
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

const DICTIONARIES: Record<KiriLanguage, Record<string, string>> = {
  en,
  "zh-Hans": zhHans,
  ja,
  "zh-Hant": zhHant,
  de, ko, fr, ru, es, "pt-BR": ptBR, it, th, vi, id, tr, pl, nl, uk,
};

function detectLanguage(): KiriLanguage {
  return languageForLocale(navigator.language || "en");
}

let language: KiriLanguage = detectLanguage();
document.documentElement.lang = language;
const listeners = new Set<() => void>();

export function setLanguage(next: KiriLanguage) {
  document.documentElement.lang = next;
  if (language === next) return;
  language = next;
  // Persistence is handled by the backend (language.json) so the choice is
  // shared across windows and survives relaunches; this just updates the
  // in-memory state for the current window.
  listeners.forEach((listener) => listener());
}

/** Subscribe to language changes (returns an unsubscribe function). */
export function onLanguageChange(listener: () => void): () => void {
  listeners.add(listener);
  return () => listeners.delete(listener);
}

/** Current language, for UI to render a switcher. */
export function getLanguage(): KiriLanguage {
  return language;
}

/** Look up a key; missing translations fall back to the key itself. */
export function t(key: string): string {
  return DICTIONARIES[language][key] ?? key;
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
