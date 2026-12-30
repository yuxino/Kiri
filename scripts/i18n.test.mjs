import assert from "node:assert/strict";
import { readFileSync, readdirSync } from "node:fs";
import vm from "node:vm";
import test from "node:test";
import ts from "typescript";
import { createLibraryHarness, nodes, settleRequests, testAsset } from "./helpers/library-render-harness.mjs";

const languages = ["en", "zh-Hans", "zh-Hant", "ja", "de", "ko", "fr", "ru",
  "es", "pt-BR", "it", "th", "vi", "id", "tr", "pl", "nl", "uk", "ar"];
const dictionaries = Object.fromEntries(languages.map(language => [language,
  JSON.parse(readFileSync(new URL(`../src/i18n/${language}.json`, import.meta.url))),
]));
function moduleAt(path, document = { documentElement: { lang: "" } }) {
  const source = readFileSync(new URL(path, import.meta.url), "utf8");
  const exports = {};
  const code = ts.transpileModule(source, { compilerOptions: {
    module: ts.ModuleKind.CommonJS, target: ts.ScriptTarget.ES2022,
  } }).outputText;
  vm.runInNewContext(code, { exports, document, navigator: { language: "en" },
    require: path => ({ __esModule: true, default: dictionaries[path.slice(2, -5)] }),
  });
  return exports;
}

test("all nineteen UI dictionaries preserve placeholders and their order", () => {
  assert.deepEqual(readdirSync(new URL("../src/i18n/", import.meta.url))
    .filter(file => file.endsWith(".json")).map(file => file.slice(0, -5)).sort(), [...languages].sort());
  const keys = Object.keys(dictionaries.en);
  const placeholders = text => text.match(/%[@d]|\{\w+\}/g) ?? [];
  for (const language of languages) {
    assert.deepEqual(Object.keys(dictionaries[language]), keys, language);
    for (const key of keys) {
      const value = dictionaries[language][key];
      assert.ok(typeof value === "string" && value.trim(), `${language}: ${key}`);
      assert.deepEqual(placeholders(value), placeholders(dictionaries.en[key]), `${language}: ${key}`);
      const shortcuts = text => [...text.matchAll(/[（(]([A-Z])[）)]/g)].map(match => match[1]);
      assert.deepEqual(shortcuts(value), shortcuts(dictionaries.en[key]), `${language}: shortcut in ${key}`);
      assert.equal(value.split("\n").length, dictionaries.en[key].split("\n").length, `${language}: line breaks in ${key}`);
    }
  }
});

test("a rejected language choice keeps the current labels and direction until retry", async () => {
  const document = { documentElement: {} };
  const locale = moduleAt("../src/i18n/index.ts", document);
  await assert.rejects(locale.saveLanguage("ar", async () => { throw new Error("write failed"); }), /write failed/);
  assert.equal(locale.getLanguage(), "en");
  assert.equal(document.documentElement.dir, "ltr");
  await locale.saveLanguage("ar", async value => assert.equal(value, "ar"));
  assert.equal(document.documentElement.dir, "rtl");
  assert.equal(locale.t("Language"), "اللغة");
  await locale.saveLanguage("en", async () => locale.setLanguage("ja"));
  assert.equal(locale.getLanguage(), "ja", "a newer window event wins");
  assert.equal(document.documentElement.dir, "ltr");
});

test("usage guides list every selectable interface language", () => {
  const locale = moduleAt("../src/i18n/index.ts");
  const names = Object.values(locale.languageNames);
  assert.equal(names.length, languages.length);
  for (const file of ["usage.md", "usage.zh-CN.md", "usage.zh-TW.md", "usage.ja.md", "usage.de.md", "usage.ko.md", "usage.fr.md", "usage.ru.md", "usage.ar.md"]) {
    const text = readFileSync(new URL(`../docs/${file}`, import.meta.url), "utf8");
    for (const name of names) assert.ok(text.includes(name), `${file} missing ${name}`);
  }
});

test("locale resolution and live formatting cover every selectable language", async () => {
  const document = { documentElement: { lang: "" } };
  const locale = moduleAt("../src/i18n/index.ts", document);
  assert.equal(document.documentElement.lang, "en");
  assert.deepEqual(Array.from(locale.languages), languages);
  assert.deepEqual(Object.keys(locale.languageNames), languages);
  for (const language of languages) {
    assert.ok(typeof locale.languageNames[language] === "string" && locale.languageNames[language].trim(), `languageNames: ${language}`);
  }
  for (const [input, expected] of [
    ["en-GB", "en"], ["zh", "zh-Hans"], ["zh-CN", "zh-Hans"],
    ["zh_TW", "zh-Hant"], ["zh-Hant-HK", "zh-Hant"], ["zh-HK", "zh-Hant"],
    ["zh-Hans-TW", "zh-Hans"], ["zh-Hans-HK", "zh-Hans"], ["zh-Hant-CN", "zh-Hant"],
    ["de-AT", "de"], ["ko_KR", "ko"], ["fr-CA", "fr"], ["ja-JP", "ja"], ["ru-RU", "ru"],
    ["es", "es"], ["es-MX", "es"], ["es-419", "es"], ["pt", "pt-BR"], ["pt_BR", "pt-BR"],
    ["pt-PT", "pt-BR"], ["PT-AO", "pt-BR"], ["it-CH", "it"], ["th-TH", "th"], ["vi-VN", "vi"],
    ["id-ID", "id"], ["in", "id"], ["in_ID", "id"], ["tr-TR", "tr"], ["pl-PL", "pl"],
    ["nl-BE", "nl"], ["uk-UA", "uk"], ["ar-SA", "ar"], ["AR_EG", "ar"], ["ar-Arab-MA", "ar"],
    ["arx-SA", "en"], ["he-IL", "en"], ["", "en"], ["unknown", "en"],
  ]) assert.equal(locale.languageForLocale(input), expected, input);
  let changed = 0;
  const dispose = locale.onLanguageChange(() => changed++);
  for (const language of languages) {
    assert.equal(locale.isLanguage(language), true);
    await locale.loadLanguage(language);
    assert.equal(document.documentElement.lang, language);
    assert.equal(document.documentElement.dir, language === "ar" ? "rtl" : "ltr");
    assert.equal(locale.t("Language"), dictionaries[language].Language);
    assert.equal(locale.fmt("Checking video… %d%", 53.9), dictionaries[language]["Checking video… %d%"].replace("%d", "53"));
  }
  dispose();
  assert.equal(changed, languages.length - 1);
  assert.equal(locale.isLanguage("de-DE"), false);
  document.documentElement.lang = "en";
  await locale.loadLanguage("fr");
  assert.equal(document.documentElement.dir, "ltr");
  assert.equal(document.documentElement.lang, "fr", "same-language startup updates the document language");

  // Lazy setLanguage notifies listeners when the chunk arrives and ignores stale switches.
  const lazyLocale = moduleAt("../src/i18n/index.ts", { documentElement: { lang: "" } });
  let revisions = [];
  const stopLazy = lazyLocale.onLanguageChange(() => revisions.push(lazyLocale.getLanguageRevision()));
  lazyLocale.setLanguage("ja");
  lazyLocale.setLanguage("de");
  await new Promise(resolve => setImmediate(resolve));
  assert.equal(lazyLocale.getLanguage(), "de");
  assert.equal(lazyLocale.t("Language"), dictionaries.de.Language);
  assert.ok(revisions.length >= 3 && revisions.at(-1) === lazyLocale.getLanguageRevision());
  stopLazy();
});

test("capture and effect counts use Slavic few/many forms and one/other elsewhere", async () => {
  const locale = moduleAt("../src/i18n/index.ts");
  const forms = {
    one: "%d capture",
    few: "%d captures.few",
    many: "%d captures",
    other: "%d captures",
  };
  const effects = {
    one: "%d effect outside the edit",
    few: "%d effects outside the edit.few",
    many: "%d effects outside the edit",
    other: "%d effects outside the edit",
  };
  const rendered = (language, count, set) => dictionaries[language][set[locale.pluralCategory(count)]].replace("%d", String(count));
  await locale.loadLanguage("ru");
  for (const [count, category] of [[1, "one"], [2, "few"], [4, "few"], [5, "many"], [11, "many"], [21, "one"], [22, "few"], [0, "many"]]) {
    assert.equal(locale.pluralCategory(count), category, `ru ${count}`);
  }
  assert.equal(locale.plural(2, forms), "2 снимка");
  assert.equal(locale.plural(5, forms), "5 снимков");
  assert.equal(locale.plural(21, forms), "21 снимок");
  assert.equal(locale.plural(2, effects), "2 эффекта за пределами изменения");
  assert.equal(locale.plural(1, effects), "1 эффект за пределами изменения");
  await locale.loadLanguage("pl");
  assert.equal(locale.pluralCategory(1), "one");
  assert.equal(locale.pluralCategory(2), "few");
  assert.equal(locale.pluralCategory(5), "many");
  assert.equal(locale.pluralCategory(12), "many");
  assert.equal(locale.pluralCategory(22), "few");
  assert.equal(locale.plural(2, forms), "2 elementy");
  assert.equal(locale.plural(5, effects), "5 efektów poza edycją");
  assert.equal(locale.plural(2, effects), "2 efekty poza edycją");
  await locale.loadLanguage("uk");
  assert.equal(locale.pluralCategory(2), "few");
  assert.equal(locale.pluralCategory(11), "many");
  assert.equal(locale.plural(2, forms), "2 захоплення");
  assert.equal(locale.plural(5, forms), "5 захоплень");
  assert.equal(locale.plural(2, effects), "2 ефекти поза монтажем");
  await locale.loadLanguage("de");
  assert.equal(locale.pluralCategory(1), "one");
  assert.equal(locale.pluralCategory(0), "other");
  assert.equal(locale.plural(1, forms), "1 Aufnahme");
  assert.equal(locale.plural(2, forms), "2 Aufnahmen");
  assert.equal(locale.plural(1, effects), "1 Effekt außerhalb der Bearbeitung");
  await locale.loadLanguage("fr");
  assert.equal(locale.plural(1, effects), "1 effet hors du montage");
  assert.equal(locale.plural(2, effects), "2 effets hors du montage");
  await locale.loadLanguage("en");
  assert.equal(locale.plural(1, forms), "1 capture");
  assert.equal(locale.plural(2, forms), "2 captures");
  for (const language of ["zh-Hans", "ja", "ko", "th", "vi", "id", "tr", "es", "pt-BR", "it", "nl", "ar"]) {
    await locale.loadLanguage(language);
    assert.equal(locale.pluralCategory(1), "one", language);
    assert.equal(locale.pluralCategory(2), "other", language);
    assert.equal(locale.plural(2, forms), rendered(language, 2, forms), language);
    assert.equal(locale.plural(1, effects), rendered(language, 1, effects), language);
  }
});

test("a language change received during startup wins over the stale saved preference", async () => {
  const { initializeLanguage } = moduleAt("../src/i18n/language-sync.ts");
  let listener, resolveSaved;
  let localeReads = 0;
  const accepted = [];
  const startup = initializeLanguage({
    subscribe: async change => { listener = change; },
    getSaved: () => new Promise(resolve => { resolveSaved = resolve; }),
    getLocale: async () => { localeReads++; return "en"; },
    accept: language => { if (!languages.includes(language)) return false; accepted.push(language); return true; },
  });
  while (!resolveSaved) await Promise.resolve();
  listener("ko");
  resolveSaved("de");
  await startup;
  assert.deepEqual(accepted, ["ko"]);
  assert.equal(localeReads, 0);
  listener("fr");
  assert.deepEqual(accepted, ["ko", "fr"]);
});

test("OS locale is used only without a saved choice and cannot overwrite a newer event", async () => {
  const { initializeLanguage } = moduleAt("../src/i18n/language-sync.ts");
  let listener, resolveLocale;
  const accepted = [];
  const startup = initializeLanguage({
    subscribe: async change => { listener = change; },
    getSaved: async () => "invalid",
    getLocale: () => new Promise(resolve => { resolveLocale = resolve; }),
    accept: language => { if (!languages.includes(language)) return false; accepted.push(language); return true; },
  });
  // Allow the subscription and saved-preference reads to settle.
  while (!resolveLocale) await Promise.resolve();
  listener("zh-Hant");
  resolveLocale("en");
  await startup;
  assert.deepEqual(accepted, ["zh-Hant"]);
  let readLocale = false;
  await initializeLanguage({ subscribe: async () => {}, getSaved: async () => "ja",
    getLocale: async () => { readLocale = true; return "en"; },
    accept: language => languages.includes(language),
  });
  assert.equal(readLocale, false);
});

test("every saved language takes priority over the system locale", async () => {
  const { initializeLanguage } = moduleAt("../src/i18n/language-sync.ts");
  for (const language of languages) {
    const accepted = [];
    await initializeLanguage({
      subscribe: async () => {}, getSaved: async () => language,
      getLocale: async () => { assert.fail(`saved ${language} must not read the system locale`); },
      accept: value => {
        if (!languages.includes(value)) return false;
        accepted.push(value);
        return true;
      },
    });
    assert.deepEqual(accepted, [language]);
  }
});

test("native Portal labels match each complete UI dictionary without embedding the dictionaries", () => {
  const source = readFileSync(new URL("../src-tauri/src/core/locale.rs", import.meta.url), "utf8");
  const rustLanguagesBlock = source.match(/pub const LANGUAGES: \[&str; \d+\] = \[([\s\S]*?)\];/);
  assert.ok(rustLanguagesBlock, "Rust LANGUAGES constant");
  const rustLanguages = [...rustLanguagesBlock[1].matchAll(/"([^"]+)"/g)].map(match => match[1]);
  assert.deepEqual(rustLanguages, languages, "Rust and frontend language lists must match");

  const native = source.slice(source.indexOf("pub fn shortcut_descriptions"), source.indexOf("#[cfg(test)]"));
  const keys = ["Capture", "Pause/Resume Recording", "Stop Recording"];
  for (const language of languages.filter(language => language !== "en")) {
    const match = native.match(new RegExp(`"${language}" => \\[([\\s\\S]*?)\\]`));
    assert.ok(match, language);
    const values = [...match[1].matchAll(/"([^"\\]*(?:\\.[^"\\]*)*)"/g)].map(match => JSON.parse('"' + match[1] + '"'));
    assert.deepEqual(values, keys.map(key => dictionaries[language][key]), language);
  }
  const libSource = readFileSync(new URL("../src-tauri/src/lib.rs", import.meta.url), "utf8");
  const trayBlock = libSource.slice(libSource.indexOf("fn tray_labels("), libSource.indexOf("#[cfg(test)]"));
  const linuxTrayBlock = libSource.slice(libSource.indexOf("fn linux_tray_recording_labels("), libSource.indexOf("fn tray_tooltip("));
  const englishTray = ["Open Library", "Capture", "Quit Kiri"];
  for (const language of languages.filter(language => language !== "en")) {
    const match = trayBlock.match(new RegExp(`"${language}" => \\(([\\s\\S]*?)\\),`));
    assert.ok(match, `tray_labels: ${language}`);
    const values = [...match[1].matchAll(/"([^"\\]*(?:\\.[^"\\]*)*)"/g)].map(match => JSON.parse('"' + match[1] + '"'));
    assert.equal(values.length, 3, `tray_labels count: ${language}`);
    assert.equal(values[1], dictionaries[language].Capture, `tray_labels Capture: ${language}`);
    values.forEach((value, index) => {
      assert.ok(value.trim() && value !== englishTray[index], `tray_labels[${index}]: ${language}`);
    });
    assert.match(linuxTrayBlock, new RegExp(`"${language}"`), `linux_tray_recording_labels / paused: ${language}`);
  }
  const linuxIndicator = readFileSync(new URL("../src-tauri/src/platform/linux_recording_indicator.rs", import.meta.url), "utf8");
  const noticeBlock = linuxIndicator.slice(linuxIndicator.indexOf("pub fn recording_notice_text"), linuxIndicator.indexOf("pub fn arm_recording_feedback"));
  for (const language of languages.filter(language => language !== "en")) {
    assert.match(noticeBlock, new RegExp(`"${language}"[^\\n]*false\\)`), `linux recording notice (active): ${language}`);
    assert.match(noticeBlock, new RegExp(`"${language}"[^\\n]*true\\)`), `linux recording notice (paused): ${language}`);
  }
  const portal = readFileSync(new URL("../src-tauri/src/portal_shortcuts/linux.rs", import.meta.url), "utf8");
  assert.match(portal, /preferred_language/);
  assert.match(portal, /shortcut_descriptions\(language\)/);
  assert.doesNotMatch(portal, /include_str!.*i18n/);
  const commands = readFileSync(new URL("../src-tauri/src/commands.rs", import.meta.url), "utf8");
  const dialog = commands.slice(commands.indexOf("pub async fn save_file_dialog"), commands.indexOf("pub async fn save_file_dialog") + 1600);
  assert.match(dialog, /preferred_language[\s\S]*&get_locale\(\)/);
  assert.match(dialog, /png_filter_label\(language\)/);
});

test("an open confirmation follows language changes without freezing the library's translated copy", async () => {
  const libraryLocale = moduleAt("../src/i18n/index.ts");
  const dialogLocale = moduleAt("../src/i18n/index.ts");
  const { initializeLanguage } = moduleAt("../src/i18n/language-sync.ts");
  const listeners = [];
  for (const locale of [libraryLocale, dialogLocale]) await initializeLanguage({
    subscribe: async listener => { listeners.push(listener); },
    getSaved: async () => "fr", getLocale: async () => "en",
    accept: language => {
      if (!locale.isLanguage(language)) return false;
      locale.setLanguage(language); return true;
    },
  });
  const libraryHarness = createLibraryHarness({}, null, { modules: { "../i18n": libraryLocale } });
  const library = libraryHarness.mount("LibraryWindow", {});
  library.render(); await settleRequests();
  nodes(library.render()).find(node => node?.type?.name === "SegmentedPicker").props.onChange(3);
  library.render(); await settleRequests();
  nodes(library.render()).find(node => node?.props?.className?.includes("library-empty-trash")).props.onClick();
  const props = nodes(library.render()).find(node => node?.type === "empty-trash-dialog").props;
  const source = 'import React from "react";\n' + readFileSync(new URL("../src/components/EmptyTrashDialog.tsx", import.meta.url), "utf8");
  const dialogHarness = createLibraryHarness({}, source, {
    modules: { "../i18n": dialogLocale }, globals: { HTMLElement: class {} },
    attachRef: node => { if (node.type === "dialog") node.props.ref.current = { showModal() {}, close() {} }; },
  });
  const dialog = dialogHarness.mount("EmptyTrashDialog", props);
  for (const language of languages) {
    listeners.forEach(listener => listener(language));
    await Promise.all([libraryLocale.loadLanguage(language), dialogLocale.loadLanguage(language)]);
    const text = nodes(dialog.render());
    for (const key of ["Empty Trash?", "All captures in Trash will be permanently deleted. This cannot be undone.", "Empty Trash", "Cancel"])
      assert.ok(text.includes(dictionaries[language][key]), `${language}: ${key}`);
  }
  library.unmount(); dialog.unmount();
});

test("the Windows administrator tray item matches each complete UI dictionary", () => {
  const key = "Relaunch as Administrator";
  const libSource = readFileSync(new URL("../src-tauri/src/lib.rs", import.meta.url), "utf8");
  const start = libSource.indexOf("fn windows_tray_relaunch_label(");
  assert.ok(start > 0, "the Windows tray relaunch label must exist");
  const block = libSource.slice(start, libSource.indexOf("#[cfg(test)]", start));
  assert.equal(dictionaries.en[key], key);
  for (const language of languages.filter(language => language !== "en")) {
    const match = block.match(new RegExp(`"${language}" => "([^"]*)",`));
    assert.ok(match, `tray relaunch label: ${language}`);
    assert.equal(match[1], dictionaries[language][key], `tray relaunch label: ${language}`);
  }
  assert.match(block, /_ => "Relaunch as Administrator",/);
});

test("confirmation localizes the batch count while preserving caller-owned raw text", async () => {
  const locale = moduleAt("../src/i18n/index.ts");
  await locale.loadLanguage("fr");
  const assets = [testAsset, { ...testAsset, id: "second" }];
  const grid = { scrollTop: 0, scrollLeft: 0, clientLeft: 0, clientTop: 0,
    getBoundingClientRect: () => ({ left: 0, top: 0 }),
    scrollTo() {}, setPointerCapture() {}, hasPointerCapture: () => true, releasePointerCapture() {},
  };
  let request;
  const libraryHarness = createLibraryHarness({ listAssets: async () => assets,
    showConfirmDialog: (...args) => { request = args; return Promise.resolve(); },
  }, null, { modules: { "../i18n": locale }, attachRef(node) {
    if (node.props.onPointerDown && node.props.ref) node.props.ref.current = grid;
    if (node.type?.name === "AssetCard") node.props.registerRef({ offsetLeft: 10, offsetTop: 10, offsetWidth: 20, offsetHeight: 20 });
  } });
  const library = libraryHarness.mount("LibraryWindow", {});
  library.render(); await settleRequests();
  nodes(library.render()).find(node => node?.type?.name === "SegmentedPicker").props.onChange(3);
  library.render(); await settleRequests();
  const band = nodes(library.render()).find(node => node?.props?.onPointerDown);
  const event = { button: 0, pointerId: 1, clientX: 0, clientY: 0, currentTarget: grid, preventDefault() {} };
  band.props.onPointerDown(event);
  band.props.onPointerUp({ ...event, clientX: 100, clientY: 100 });
  nodes(library.render()).find(node => node?.type?.name === "BatchActionBar").props.onDelete();
  const [kind, title, message, confirmLabel, ids, localize] = request;
  const source = 'import React from "react";\n' + readFileSync(new URL("../src/windows/ConfirmWindow.tsx", import.meta.url), "utf8");
  const deleted = [];
  const harness = createLibraryHarness({ batchPermanentlyDelete: async ids => { deleted.push(ids); } }, source, { modules: {
    "../i18n": locale,
    "@tauri-apps/api/window": { getCurrentWindow: () => ({ close: async () => {} }) },
  } });
  const props = { kind, title, message, confirmLabel, ids, localize };
  const dialog = harness.mount("ConfirmWindow", props);
  for (const language of languages) {
    await locale.loadLanguage(language);
    assert.ok(nodes(dialog.render()).includes(dictionaries[language][props.confirmLabel].replace("{n}", "2")));
  }
  nodes(dialog.render()).find(node => node?.type === "button" && node.props.className.includes("destructive")).props.onClick();
  await settleRequests();
  assert.deepEqual(deleted, [assets.map(asset => asset.id)], "language changes must preserve the selected delete IDs");
  await locale.loadLanguage("fr");
  for (const localize of [false, undefined]) {
    const raw = { ...props, kind: "custom", title: "Empty Trash?", message: "Keep {n} and /capture/path.png verbatim", confirmLabel: "Delete Permanently (N)", localize };
    const text = nodes(dialog.render(raw));
    assert.ok(text.includes(raw.title)); assert.ok(text.includes(raw.message)); assert.ok(text.includes(raw.confirmLabel));
    assert.ok(text.includes(dictionaries.fr.Cancel));
  }
  library.unmount(); dialog.unmount();
});
