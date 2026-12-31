import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import test from "node:test";
import ts from "typescript";
import * as resourceUrl from "../src/lib/kiri-resource-url.js";
import { createLibraryHarness, deferred, nodes, settleRequests } from "./helpers/library-render-harness.mjs";
import * as crop from "../src/annotation/crop.js";
import * as editorDocument from "../src/annotation/editor-document.js";
import * as imageEditState from "../src/annotation/image-edit-state.js";
import * as project from "../src/annotation/project.js";
import * as textComposition from "../src/annotation/text-composition.js";
import * as interactionLock from "../src/annotation/interaction-lock.js";

const editorSource = 'import React from "react";\n' + readFileSync(new URL("../src/windows/EditorWindow.tsx", import.meta.url), "utf8");
const overlaySource = 'import React from "react";\n' + readFileSync(new URL("../src/qr/QrOverlay.tsx", import.meta.url), "utf8");
const text = { kind: "text", id: 1, text: "saved", rect: { x: 8, y: 5, width: 80, height: 24 }, color: "white", background: "transparent", fontSize: 18 };
const find = (tree, type) => nodes(tree).find(node => node?.type === type);
const tool = (tree, title) => nodes(tree).find(node => node?.props?.title === title);
const button = (tree, title) => nodes(tree).find(node => node?.type === "button" && nodes(node).includes(title));
const qr = tree => find(tree, "qr-overlay");
const scan = (id, width = 1200, height = 800, codes = [{index: 0}]) => ({ requestId: id, width, height, codes, imageUrl: "unused-preview" });

function editor(options = {}) {
  class TestElement {
    constructor(tag) { this.tag = tag; }
    closest(selector) { return selector.split(",").includes(this.tag) ? this : null; }
  }
  const calls = [], mutations = [];
  let listener, sequence = 0, resize, resizePanel, pendingIntent = options.pendingIntent ?? false;
  const panel = { offsetWidth: 500, offsetHeight: 90 };
  let pendingCopy = options.pendingCopy ?? null;
  const size = { width: options.width ?? 1200, height: options.height ?? 800 };
  const document = { schemaVersion: 1, canvas: { width: size.width / 2, height: size.height / 2 }, sourcePixels: size, marks: [text] };
  const containerListeners = new Map();
  const container = { clientWidth: options.containerWidth ?? 800, clientHeight: options.containerHeight ?? 560, scrollLeft: 0, scrollTop: 0,
    getBoundingClientRect: () => ({left: 0, top: 0, width: container.clientWidth, height: container.clientHeight}),
    addEventListener: (name, listener) => containerListeners.set(name, listener),
    removeEventListener: name => containerListeners.delete(name),
    setPointerCapture() {},
  };
  const snapshot = { state: "valid", readOnly: options.readOnly ?? false, revisionSha256: "opened-revision", documentJson: JSON.stringify(document) };
  const canvas = {
    exportResult: async () => { mutations.push("export"); return options.exportResult?.(document) ?? null; },
    undo: () => mutations.push("undo"), redo: () => mutations.push("redo"),
    deleteSelection: () => mutations.push("delete"),
    // Style/text finalizers have no native/library side effect. The annotation
    // component tests own their content/history behavior; QR must not export.
    finishAppearanceAdjustment() {}, commitTextEditing() {}, clearSelection() {},
  };
  const api = {
    getAssetAnnotationProject: async () => options.snapshot ? await options.snapshot : snapshot,
    scanQr: (...args) => { calls.push(args); return options.scanQr?.(...args) ?? Promise.resolve(scan(args[0], size.width, size.height)); },
    cancelQr: async id => { calls.push(["cancel", id]); },
    getAsset: async () => { mutations.push("getAsset"); return null; },
    updateAsset: async (...args) => { mutations.push("updateAsset"); return options.updateAsset?.(...args) ?? { revisionSha256: "saved-revision", actionSucceeded: true }; },
    retryEditorCopy: async revision => { mutations.push(["retry", revision]); return options.retryEditorCopy?.(revision) ?? true; },
    takeEditorOpenRequest: async () => {
      if (!pendingIntent && !pendingCopy) return null;
      const request = { recognizeQr: pendingIntent, copyIntent: pendingCopy };
      pendingIntent = false; pendingCopy = null;
      return request;
    },
  };
  const harness = createLibraryHarness({}, editorSource, {
    search: options.search,
    captureKeys: options.captureKeys,
    strictEffects: options.strictEffects,
    devicePixelRatio: options.devicePixelRatio,
    modules: {
      "../lib/ipc": { api, isEditorRevisionMismatch: error => String(error) === "The screenshot changed after the editor opened.",
        isEditorAssetTrashed: error => String(error) === "The screenshot is in Trash. Restore it before saving.",
        onEditorOpenRequest: async callback => { listener = callback; if (options.listenerReady) await options.listenerReady; return () => { if (listener === callback) listener = null; }; } },
      "../annotation/model": { COLOR_HEX: { white: "#fff" }, COLOR_LABELS: { white: "White" }, COLOR_PRESETS: ["white"],
        nextCalloutNumber: marks => Math.min(999, marks.reduce((next,mark) => mark.kind === "callout" ? Math.max(next,mark.number+1) : next,1)) },
      "../annotation/LabelControls": {LabelControls: props => ({type:"label-controls",props})},
      "../annotation/CalloutControls": {CalloutControls: "callout-controls"},
      "../annotation/AnnotationStyleControls": {AnnotationStyleControls: "annotation-style-controls"},
      "../annotation/text-composition.js": textComposition,
      "../annotation/useAnnotationAppearance": { useAnnotationAppearance: () => [{ color: "white", penWidth: 3, shapeWidth: 2, textFontSize: 18, textBackgroundStyle: "transparent", mosaicBrushDiameter: 24, mosaicStyle: "pixel", mosaicIntensity: "standard" }, () => {}] },
      "../annotation/AnnotationCanvas": { __esModule: true, default: "annotation-canvas" },
      "../annotation/CropOverlay": { CropOverlay: "crop-overlay" },
      "../annotation/crop.js": crop,
      "../annotation/editor-document.js": editorDocument,
      "../annotation/interaction-lock.js": interactionLock,
      "../annotation/project.js": project,
      "../annotation/image-edit-state.js": imageEditState,
      "../qr/QrOverlay": { QrOverlay: "qr-overlay" },
      "./ImageCloseGuard": { ImageCloseGuard: "image-close-guard" },
    },
    globals: {
      crypto: { randomUUID: () => `request-${++sequence}` },
      fetch: async () => ({ ok: true, blob: async () => ({}) }),
      URL: { createObjectURL: () => "blob:opened-clean-source", revokeObjectURL: () => {} },
      Image: class { naturalWidth = size.width; naturalHeight = size.height; complete = true; async decode() {} },
      ResizeObserver: class {
        constructor(callback) { this.callback = callback; }
        observe(element) {
          if (element === panel) resizePanel = this.callback;
          else if (element === container) resize = this.callback;
        }
        disconnect() {}
      },
      Element: TestElement,
    },
    attachRef(node) {
      if (!node.props?.ref) return;
      if (node.type === "div") node.props.ref.current = node.props.className === "kiri-image-editor-properties" ? panel : container;
      if (node.type === "annotation-canvas") node.props.ref.current = canvas;
      if (node.type === "image-close-guard") node.props.ref.current = {
        requestClose: async () => mutations.push("closeEditor"),
        closeSaved: async () => mutations.push("closeSaved"),
      };
    },
  });
  const component = harness.mount("EditorWindow", { id: "saved-image" });
  return { ...harness, component, calls, mutations, document, container, element: tag => new TestElement(tag),
    scroll: (x, y) => { container.scrollLeft = x; container.scrollTop = y;
      nodes(component.render()).find(node => node?.props?.className === "kiri-image-editor-viewport").props.onScroll(); },
    wheel(deltaY, deltaMode = 0, extra = {}) {
      const event = {deltaY, deltaMode, clientX: 400, clientY: 280, ctrlKey: false, metaKey: false,
        defaultPrevented: false, preventDefault() { this.defaultPrevented = true; }, ...extra};
      containerListeners.get("wheel")?.(event);
      component.render();
      return event;
    },
    recognize: () => { pendingIntent = true; listener?.(); },
    annotate: intent => { pendingCopy = intent; listener?.(); },
    resize: (width, height) => { container.clientWidth = width; container.clientHeight = height; resize(); },
    resizePanel: height => { panel.offsetHeight = height; resizePanel(); },
    key(key, extra = {}) {
      const event = { type: "keydown", key, defaultPrevented: false, stopped: false,
        preventDefault() { this.defaultPrevented = true; }, stopPropagation() { this.stopped = true; }, ...extra };
      harness.window.dispatchEvent(event);
      return event;
    },
  };
}

async function loadedEditor(options) {
  const h = editor(options);
  h.component.render();
  await settleRequests();
  h.component.render();
  return h;
}

test("holding Enter after committing inline text keeps the saved-image editor open until a fresh press", async () => {
  const committed = { ...text, text: "committed by Enter" };
  const h = await loadedEditor({ exportResult: document => ({ png: new Uint8Array([1]), document: { ...document, marks: [committed] } }) });
  const canvas = find(h.component.render(), "annotation-canvas");
  canvas.props.onTextDraftChange(committed, text.id, true);
  h.component.render();
  h.key("Enter", { target: h.element("textarea") });
  // The inline editor owns the first keydown and commits its draft. Subsequent
  // native repeat events target the canvas after that textarea is removed.
  canvas.props.onDocumentChange([committed]);
  canvas.props.onTextDraftChange(null, null, false);
  h.component.render();
  h.key("Enter", { target: h.element("canvas"), repeat: true });
  await settleRequests();
  assert.deepEqual(h.mutations, [], "repeat must neither export, update the asset nor close the editor");
  assert.equal(find(h.component.render(), "image-close-guard").props.dirty, true);

  h.key("Enter", { target: h.element("canvas"), repeat: false });
  await settleRequests();
  assert.deepEqual(h.mutations, ["export", "updateAsset", "closeSaved"], "a later deliberate Enter still saves and closes");
  h.component.unmount();
});

test("completion previews expose Annotate and preserve a deferred editor intent after an open failure", async () => {
  for (const deferred of [false, true]) {
    const calls = [];
    const source = 'import React from "react";\n' + readFileSync(new URL("../src/windows/ToastWindow.tsx", import.meta.url), "utf8");
    const h = createLibraryHarness({ openEditor: async (...args) => calls.push(args) }, source, {
      search: `?mode=completion&phase=ready&kind=image&assetId=saved-image&copyDeferred=${deferred}`,
      modules: {
        "../lib/kiri-resource-url.js": { kiriResourceUrl: (route, [id]) => route + ":" + id },
        "@tauri-apps/api/dpi": { LogicalSize: class {} },
        "@tauri-apps/api/event": { listen: async () => () => {} },
        "@tauri-apps/api/window": { getCurrentWindow: () => ({
          hide: async () => {}, setSize: async () => {}, setIgnoreCursorEvents: async () => {},
        }) },
      },
    });
    h.window.setTimeout = () => 1;
    h.window.clearTimeout = () => {};
    const toast = h.mount("ToastWindow", {});
    const preview = button(toast.render(), "Annotate");
    assert.equal(preview.props["aria-label"], "Edit screenshot");
    preview.props.onClick({detail: 1});
    await settleRequests();
    assert.deepEqual(calls, [["saved-image", false, deferred ? "deferred" : "completion"]]);
    toast.unmount();
  }
});

test("deferred long image opens at reading width and Save and Copy commits the original-size document once", async () => {
  const png = new Uint8Array([1, 2]);
  const saves = [];
  const h = await loadedEditor({
    search: "?copy=deferred", width: 1024, height: 32768, devicePixelRatio: 1,
    exportResult: document => ({ png, document, cropPixels: null }),
    updateAsset: (...args) => { saves.push(args); return { revisionSha256: "saved-revision", actionSucceeded: true }; },
  });
  const tree = h.component.render();
  assert.ok(nodes(tree).includes("Original saved locally. Not copied yet."));
  assert.ok(button(tree, "Save and Copy"));
  const canvas = find(tree, "annotation-canvas");
  assert.equal(canvas.props.viewSize.width, h.container.clientWidth - 24);
  h.scroll(0, 16000);
  h.component.render();
  h.key("Enter", { target: h.element("textarea"), isComposing: true });
  assert.deepEqual(h.mutations, []);
  h.key("Enter", { target: h.element("canvas") });
  button(tree, "Save and Copy").props.onClick();
  await settleRequests();
  assert.deepEqual(h.mutations, ["export", "updateAsset", "closeSaved"]);
  assert.equal(saves.length, 1);
  assert.equal(saves[0][0], "saved-image");
  assert.equal(saves[0][1], png);
  assert.deepEqual(saves[0][2].sourcePixels, { width: 1024, height: 32768 });
  assert.equal(saves[0][3].action, "saveAndCopy");
  assert.equal(saves[0][3].revisionSha256, "opened-revision");
  h.component.unmount();
});

test("a deferred save error replaces the original status until dismissed", async () => {
  const h = await loadedEditor({ search: "?copy=deferred", containerWidth: 520 });
  button(h.component.render(), "Save and Copy").props.onClick();
  await settleRequests();
  const tree = h.component.render();
  const alert = nodes(tree).find(node => node?.props?.role === "alert");
  assert.ok(nodes(alert).includes("Couldn't save the edited image. Try again."));
  assert.ok(!nodes(tree).includes("Original saved locally. Not copied yet."));
  assert.notEqual(alert.props.style?.position, "absolute");
  tool(alert, "Close").props.onClick();
  assert.ok(nodes(h.component.render()).includes("Original saved locally. Not copied yet."));
  h.component.unmount();
});

test("loading a long image allows Escape but ignores Enter and tool shortcuts until ready", async () => {
  const opening = deferred();
  const h = editor({ search: "?copy=deferred", snapshot: opening.promise });
  h.component.render();
  h.key("Enter");
  h.key("c");
  let tree = h.component.render();
  assert.ok(!nodes(tree).includes("The screenshot changed. Close and reopen the editor."));
  assert.equal(tool(tree, "Save As…").props.disabled, true);
  assert.equal(button(tree, "Save and Copy").props.disabled, true);
  assert.deepEqual(h.mutations, []);
  opening.resolve({ state: "valid", revisionSha256: "ready", documentJson: JSON.stringify(h.document) });
  await settleRequests();
  tree = h.component.render();
  assert.equal(find(tree, "annotation-canvas").props.interactionDisabled, false);
  assert.equal(button(tree, "Save and Copy").props.disabled, false);
  h.key("c");
  assert.ok(find(h.component.render(), "crop-overlay"));
  h.component.unmount();

  const pending = editor({ search: "?copy=deferred", snapshot: deferred().promise });
  pending.component.render();
  pending.key("Escape");
  assert.deepEqual(pending.mutations, ["closeEditor"]);
  pending.component.unmount();
});

test("a clipboard failure preserves the commit, retries that revision only and guards stale retries", async () => {
  for (const changed of [false, true]) {
    const h = await loadedEditor({
      search: "?copy=completion",
      exportResult: document => ({ png: new Uint8Array([1]), document, cropPixels: null }),
      updateAsset: () => ({ revisionSha256: "new-revision", actionSucceeded: false }),
      retryEditorCopy: () => { if (changed) throw "The screenshot changed after the editor opened."; return true; },
    });
    const initial = h.component.render();
    assert.ok(!nodes(initial).includes("Original saved locally. Not copied yet."));
    button(initial, "Save and Copy").props.onClick();
    await settleRequests();
    const tree = h.component.render();
    assert.ok(nodes(tree).includes("Saved — Copy Failed"));
    assert.equal(find(tree, "image-close-guard").props.dirty, false);
    assert.equal(find(tree, "annotation-canvas").props.interactionDisabled, true);
    button(tree, "Retry Copy").props.onClick();
    h.key("Enter", { target: h.element("canvas") });
    await settleRequests();
    const expected = ["export", "updateAsset", ["retry", "new-revision"]];
    if (changed) {
      assert.ok(nodes(h.component.render()).includes("The screenshot changed. Close and reopen the editor."));
      assert.equal(button(h.component.render(), "Retry Copy").props.disabled, true);
    } else expected.push("closeSaved");
    assert.deepEqual(h.mutations, expected);
    h.component.unmount();
  }
});

test("editor IPC preserves a Trash rejection after staging annotations", async () => {
  const message = "The screenshot is in Trash. Restore it before saving.";
  const calls = [];
  const module = { exports: {} };
  const source = readFileSync(new URL("../src/lib/ipc.ts", import.meta.url), "utf8");
  const code = ts.transpileModule(source, { compilerOptions: { module: ts.ModuleKind.CommonJS } }).outputText;
  new Function("require", "module", "exports", code)(name => ({
    "@tauri-apps/api/core": { invoke: async (command, ...args) => {
      calls.push([command, ...args]);
      if (command === "prepare_asset_annotation") return "staged-token";
      throw message;
    } },
    "@tauri-apps/api/event": {},
    "./kiri-resource-url.js": resourceUrl,
  })[name], module, module.exports);
  const { api, isEditorAssetTrashed } = module.exports;
  const png = new Uint8Array([1]);
  await assert.rejects(api.updateAsset("saved-image", png, {}, {
    action: "save", cropPixels: null, saveToken: null, revisionSha256: "opened-revision",
  }), error => isEditorAssetTrashed(error));
  assert.equal(isEditorAssetTrashed("other save failure"), false);
  assert.equal(calls[0][0], "prepare_asset_annotation");
  assert.equal(calls[1][0], "update_asset");
  assert.equal(calls[1][1], png);
  assert.equal(calls[1][2].headers["x-kiri-annotation-token"], "staged-token");
});

test("a trashed screenshot save retains dirty edits and the opened revision for a restored retry", async () => {
  const message = "The screenshot is in Trash. Restore it before saving.";
  const edited = { ...text, text: "keep these edits" };
  const revisions = [];
  let trashed = true;
  const h = await loadedEditor({
    exportResult: document => ({ png: new Uint8Array([1]), document: { ...document, marks: [edited] } }),
    updateAsset: async (_id, _png, _document, options) => {
      revisions.push(options.revisionSha256);
      if (trashed) throw message;
      return { revisionSha256: "saved-revision", actionSucceeded: true };
    },
  });
  find(h.component.render(), "annotation-canvas").props.onDocumentChange([edited]);
  h.component.render();
  h.key("Enter", { target: h.element("canvas") });
  await settleRequests();
  let tree = h.component.render();
  assert.ok(nodes(tree).includes(message));
  assert.equal(find(tree, "image-close-guard").props.dirty, true);
  assert.equal(find(tree, "annotation-canvas").props.interactionLock.locked, false);
  assert.deepEqual(h.mutations, ["export", "updateAsset"], "a rejected save keeps the editor open");

  trashed = false;
  h.key("Enter", { target: h.element("canvas") });
  await settleRequests();
  tree = h.component.render();
  assert.deepEqual(revisions, ["opened-revision", "opened-revision"]);
  assert.equal(find(tree, "image-close-guard").props.dirty, false);
  assert.deepEqual(h.mutations, ["export", "updateAsset", "export", "updateAsset", "closeSaved"]);
  h.component.unmount();
});

test("saved-image Enter leaves IME confirmation and focused controls with their owner", async () => {
  const h = await loadedEditor();
  for (const extra of [{ isComposing: true }, { keyCode: 229 }]) {
    h.key("Enter", { target: h.element("canvas"), ...extra });
  }
  const composingTarget = h.element("canvas");
  textComposition.setTextComposition(composingTarget, true);
  h.key("Enter", { target: composingTarget, isComposing: false });
  textComposition.setTextComposition(composingTarget, false);
  for (const tag of ["textarea", "input", "select", "button", "[contenteditable]"]) {
    h.key("Enter", { target: h.element(tag), repeat: false });
  }
  await settleRequests();
  assert.deepEqual(h.mutations, []);
  h.component.unmount();
});

test("saved-image recognition uses the original stage and exact opened revision without exporting edits", async () => {
  const h = await loadedEditor();
  const before = h.component.render();
  const source = find(before, "annotation-canvas").props.image;
  tool(before, "Recognize QR Codes").props.onClick();
  let tree = h.component.render();
  assert.deepEqual(h.calls[0], ["request-1", null, "saved-image", "opened-revision"]);
  assert.equal(qr(tree).props.scan, null);
  assert.equal(find(tree, "annotation-canvas").props.image, source);
  assert.equal(find(tree, "annotation-canvas").props.interactionDisabled, true);
  assert.ok(nodes(tree).some(node => node?.props?.style?.backgroundImage === 'url("blob:opened-clean-source")'));
  assert.ok(nodes(tree).some(node => node?.props?.style?.visibility === "hidden"));
  assert.equal(nodes(tree).some(node => ["dialog", "img", "qr-dialog"].includes(node?.type)), false);
  assert.deepEqual(h.mutations, []);
  await settleRequests();
  tree = h.component.render();
  assert.equal(qr(tree).props.scan.requestId, "request-1");
  qr(tree).props.onOpened();
  tree = h.component.render();
  assert.equal(qr(tree), undefined);
  assert.equal(find(tree, "annotation-canvas").props.image, source);
  assert.equal(find(tree, "annotation-canvas").props.interactionDisabled, false);
  assert.equal(nodes(tree).some(node => node?.props?.style?.visibility === "hidden"), false);
  assert.deepEqual(h.mutations, [], "default-browser success leaves this editor open");
  h.component.unmount();
});

test("QR arrows follow padded aspect-fit CSS pixels across resize, independent of the logical document and pending crop", async () => {
  const h = await loadedEditor();
  tool(h.component.render(), "Crop (C)").props.onClick();
  let tree = h.component.render();
  const pendingCrop = { x: 30, y: 40, width: 350, height: 210 };
  find(tree, "crop-overlay").props.onChange(pendingCrop);
  tool(h.component.render(), "Recognize QR Codes").props.onClick();
  tree = h.component.render();
  assert.ok(Math.abs(qr(tree).props.sourceRect.x - 12) < 1e-9);
  assert.ok(Math.abs(qr(tree).props.sourceRect.width - 776) < 1e-9);
  assert.ok(Math.abs(qr(tree).props.sourceRect.y - 64 / 3) < 1e-9);
  assert.ok(Math.abs(qr(tree).props.sourceRect.height - 1552 / 3) < 1e-9);
  assert.deepEqual(find(tree, "annotation-canvas").props.region, { x: 0, y: 0, width: 600, height: 400 });
  assert.deepEqual(find(tree, "crop-overlay").props.selection, pendingCrop);
  assert.equal(find(tree, "crop-overlay").props.active, false);
  h.resize(250, 100);
  tree = h.component.render();
  assert.deepEqual(qr(tree).props.sourceRect, { x: 68, y: 12, width: 114, height: 76 });
  assert.deepEqual(qr(tree).props.bounds, { x: 0, y: 0, width: 250, height: 100 });
  h.key("Escape");
  tree = h.component.render();
  assert.deepEqual(find(tree, "crop-overlay").props.selection, pendingCrop);
  assert.equal(find(tree, "crop-overlay").props.active, true);
  h.component.unmount();
});

test("a pending crop stays cancellable while annotating without changing marks, tool or canvas coordinates", async () => {
  const h = await loadedEditor();
  const before = find(h.component.render(), "annotation-canvas").props;
  tool(h.component.render(), "Crop (C)").props.onClick();
  let tree = h.component.render();
  const pendingCrop = {x: 30, y: 40, width: 350, height: 210};
  find(tree, "crop-overlay").props.onChange(pendingCrop);
  tool(h.component.render(), "Rectangle (R)").props.onClick();
  tree = h.component.render();
  const marks = [text, {kind: "rectangle", id: 2, rect: {x: 80, y: 60, width: 80, height: 50}, color: "white", width: 3}];
  find(tree, "annotation-canvas").props.onDocumentChange(marks);
  tree = h.component.render();
  const cancel = button(tree, "Cancel crop");
  assert.ok(cancel, "switching to a drawing tool must retain the pending crop action");
  assert.equal(find(tree, "annotation-style-controls").props.tool, "rectangle");
  assert.deepEqual(find(tree, "annotation-canvas").props.viewSize, before.viewSize);
  assert.deepEqual(find(tree, "annotation-canvas").props.region, before.region);
  let stopped = false;
  cancel.props.onKeyDown({key: "Enter", stopPropagation() {stopped = true;}});
  assert.equal(stopped, true, "Enter activates Cancel crop without also saving the image");
  cancel.props.onClick();
  tree = h.component.render();
  assert.equal(find(tree, "crop-overlay"), undefined);
  assert.equal(button(tree, "Cancel crop"), undefined);
  assert.equal(find(tree, "annotation-canvas").props.tool, "rectangle");
  assert.deepEqual(find(tree, "annotation-canvas").props.viewSize, before.viewSize);
  assert.deepEqual(find(tree, "annotation-canvas").props.region, before.region);
  assert.equal(find(tree, "image-close-guard").props.dirty, true, "annotations still require the close guard after removing only the crop");
  assert.deepEqual(h.mutations, [], "cancelling crop must not export, undo annotations or close the editor");
  h.component.unmount();
});

test("crop cancellation stays in the toolbar without covering image handles", async () => {
  const h = await loadedEditor();
  tool(h.component.render(), "Crop (C)").props.onClick();
  let tree = h.component.render();
  const toolbar = nodes(tree).find(node => node?.props?.className === "kiri-image-editor-toolbar");
  assert.ok(button(toolbar, "Cancel crop"));
  assert.equal(find(tree, "annotation-style-controls"), undefined);
  assert.equal(nodes(tree).some(node => node?.props?.className === "kiri-image-editor-properties"), false);
  assert.equal(tool(tree, "Tool options").props.disabled, true);
  tool(tree, "Select (V)").props.onClick();
  tree = h.component.render();
  assert.ok(button(tree, "Cancel crop"), "pending crop remains cancellable in Select");
  assert.equal(find(tree, "annotation-style-controls"), undefined);
  tool(tree, "Recognize QR Codes").props.onClick();
  tree = h.component.render();
  assert.equal(button(tree, "Cancel crop").props.disabled, true);
  h.component.unmount();
});

test("QR pauses background shortcuts synchronously and Escape restores crop, marks and an uncommitted text draft", async () => {
  const pending = deferred();
  const h = await loadedEditor({ scanQr: () => pending.promise });
  let tree = h.component.render();
  const canvas = find(tree, "annotation-canvas");
  canvas.props.onTextDraftChange({ ...text, id: 2, text: "uncommitted" }, null, true);
  canvas.props.onDocumentChange([text, { ...text, id: 3, text: "new mark" }]);
  tool(tree, "Crop (C)").props.onClick();
  tree = h.component.render();
  const cropBefore = find(tree, "crop-overlay").props.selection;
  tool(tree, "Recognize QR Codes").props.onClick();
  assert.equal(canvas.props.interactionLock.locked, true, "first await already prevents canvas mutation");
  assert.equal(find(tree, "image-close-guard").props.lock.locked, false, "native close retains its dirty-edit guard");
  for (const [key, extra] of [["Enter", {}], ["z", {metaKey: true}], ["Delete", {}], ["v", {}]]) h.key(key, extra);
  tree = h.component.render();
  assert.deepEqual(h.mutations, []);
  assert.equal(tool(tree, "Save").props.disabled, true);
  assert.equal(tool(tree, "Save As…").props.disabled, true);
  assert.ok(nodes(tree).some(node => node?.props?.inert === true));
  const imeEscape = h.key("Escape", { isComposing: true });
  assert.equal(imeEscape.defaultPrevented, false);
  assert.ok(qr(h.component.render()));
  const escape = h.key("Escape");
  assert.equal(escape.defaultPrevented, true);
  assert.equal(escape.stopped, true);
  tree = h.component.render();
  assert.equal(qr(tree), undefined);
  assert.deepEqual(find(tree, "crop-overlay").props.selection, cropBefore);
  assert.equal(find(tree, "crop-overlay").props.active, true);
  assert.equal(find(tree, "image-close-guard").props.dirty, true);
  // Restoring the marks still leaves the same uncommitted text draft dirty.
  find(tree, "annotation-canvas").props.onDocumentChange([text]);
  find(tree, "crop-overlay").props.onChange(null);
  tree = h.component.render();
  assert.equal(find(tree, "image-close-guard").props.dirty, true);
  find(tree, "annotation-canvas").props.onTextDraftChange(null, null, false);
  assert.equal(find(h.component.render(), "image-close-guard").props.dirty, false);
  pending.resolve(scan("request-1"));
  await settleRequests();
  assert.equal(qr(h.component.render()), undefined, "a cancelled late scan cannot reopen QR");
  assert.deepEqual(h.calls.filter(call => call[0] === "cancel"), [["cancel", "request-1"]]);
  assert.deepEqual(h.mutations, []);
  h.component.unmount();
});

test("failed and mismatched scans never place arrows; retry uses a new request and ignores old responses", async () => {
  const requests = [deferred(), deferred()];
  let attempt = 0;
  const h = await loadedEditor({ scanQr: () => requests[attempt++].promise });
  tool(h.component.render(), "Recognize QR Codes").props.onClick();
  let tree = h.component.render();
  qr(tree).props.onRetry();
  tree = h.component.render();
  requests[0].reject("old error");
  await settleRequests();
  assert.equal(qr(h.component.render()).props.failed, false);
  requests[1].resolve(scan("request-2", 1199, 800));
  await settleRequests();
  tree = h.component.render();
  assert.equal(qr(tree).props.scan, null);
  assert.equal(qr(tree).props.failed, true);
  assert.equal(qr(tree).props.error, "The screenshot changed. Close and reopen the editor.");
  assert.deepEqual(h.calls.slice(0, 3), [["request-1", null, "saved-image", "opened-revision"], ["cancel", "request-1"], ["request-2", null, "saved-image", "opened-revision"]]);
  h.component.unmount();
});

test("revision rejection retains the source and draft; closing a loading QR request cancels only that request", async () => {
  const h = await loadedEditor({ scanQr: async () => { throw "The screenshot changed after the editor opened."; } });
  let tree = h.component.render();
  find(tree, "annotation-canvas").props.onTextDraftChange({ ...text, id: 2, text: "keep me" }, null, true);
  tool(tree, "Recognize QR Codes").props.onClick();
  await settleRequests();
  tree = h.component.render();
  assert.equal(qr(tree).props.error, "The screenshot changed. Close and reopen the editor.");
  qr(tree).props.onClose();
  tree = h.component.render();
  assert.equal(find(tree, "image-close-guard").props.dirty, true);
  assert.deepEqual(h.mutations, []);
  h.component.unmount();

  const pending = deferred();
  const loading = await loadedEditor({ scanQr: () => pending.promise });
  tool(loading.component.render(), "Recognize QR Codes").props.onClick();
  loading.component.unmount();
  pending.resolve(scan("request-1"));
  await settleRequests();
  assert.deepEqual(loading.calls, [["request-1", null, "saved-image", "opened-revision"], ["cancel", "request-1"]]);
});

test("a canvas cancellation in the pre-render gap only leaves QR and keeps the editor open", async () => {
  const pending = deferred();
  const h = await loadedEditor({ scanQr: () => pending.promise });
  const tree = h.component.render();
  tool(tree, "Recognize QR Codes").props.onClick();
  await find(tree, "annotation-canvas").props.onCancel();
  assert.equal(qr(h.component.render()), undefined);
  assert.deepEqual(h.calls.at(-1), ["cancel", "request-1"]);
  assert.deepEqual(h.mutations, []);
  pending.resolve(scan("request-1"));
  await settleRequests();
  assert.equal(qr(h.component.render()), undefined);
  h.component.unmount();
});

test("new-editor query and existing-editor event both wait for the revision-bound image before scanning", async () => {
  for (const fromQuery of [true, false]) {
    const opening = deferred();
    const h = editor({ search: fromQuery ? "?window=editor&qr=1" : "", snapshot: opening.promise, strictEffects: true });
    h.component.render();
    if (!fromQuery) h.recognize();
    assert.equal(h.calls.length, 0);
    opening.resolve({ state: "valid", revisionSha256: "ready-revision", documentJson: JSON.stringify(h.document) });
    await settleRequests();
    h.component.render();
    assert.deepEqual(h.calls[0], ["request-1", null, "saved-image", "ready-revision"]);
    h.recognize();
    assert.equal(h.calls.length, 1, "repeated entry requests do not duplicate an active scan");
    h.component.unmount();
  }
});

test("OCR images stay read-only after leaving QR and expose only recognition and close", async () => {
  const h = await loadedEditor({ search: "?window=editor&qr=1&readonly=1", readOnly: true });
  let tree = h.component.render();
  assert.ok(qr(tree));
  h.key("Escape");
  tree = h.component.render();
  assert.equal(qr(tree), undefined);
  assert.ok(tool(tree, "Recognize QR Codes"));
  assert.ok(tool(tree, "Close"));
  for (const title of ["Crop (C)", "Pen (P)", "Undo", "Recognize Saved Image Locally"]) assert.equal(tool(tree, title), undefined);
  assert.equal(tool(tree, "Save"), undefined);
  assert.equal(tool(tree, "Save As…"), undefined);
  assert.equal(find(tree, "annotation-canvas").props.interactionDisabled, true);
  assert.equal(find(tree, "annotation-canvas").props.interactionLock.locked, true);
  for (const [key, extra] of [["Enter", {}], ["z", { metaKey: true }], ["Delete", {}], ["c", {}]]) h.key(key, extra);
  assert.deepEqual(h.mutations, []);
  assert.equal(find(h.component.render(), "image-close-guard").props.dirty, false);
  h.key("Escape");
  assert.deepEqual(h.mutations, ["closeEditor"]);
  h.component.unmount();
});

test("Annotate reuses an open library editor and keeps its dirty draft until a deliberate Save and Copy", async () => {
  const actions = [];
  const h = await loadedEditor({
    exportResult: document => ({png: new Uint8Array([1]), document, cropPixels: null}),
    updateAsset: (_id, _png, _doc, options) => { actions.push(options.action); },
  });
  const initial = h.component.render();
  assert.ok(tool(initial, "Save"));
  const canvas = find(initial, "annotation-canvas");
  canvas.props.onDocumentChange([{...text, text: "existing draft"}]);
  h.component.render();
  h.annotate("completion");
  await settleRequests();
  const tree = h.component.render();
  assert.equal(find(tree, "annotation-canvas").props.image, canvas.props.image);
  assert.equal(find(tree, "image-close-guard").props.dirty, true);
  assert.ok(button(tree, "Save and Copy"));
  assert.equal(tool(tree, "Save"), undefined);
  assert.deepEqual(h.mutations, []);
  assert.deepEqual(h.calls, []);
  h.key("Enter", { target: h.element("canvas") });
  await settleRequests();
  assert.deepEqual(actions, ["saveAndCopy"]);
  h.component.unmount();
});

test("an existing editor drains a queued request after its listener is ready", async () => {
  const ready = deferred();
  const h = await loadedEditor({ pendingIntent: true, pendingCopy: "deferred", listenerReady: ready.promise, strictEffects: true });
  assert.equal(h.calls.length, 0, "no unregistered setup consumes the queued intent");
  ready.resolve();
  await settleRequests();
  let tree = h.component.render();
  assert.deepEqual(h.calls[0], ["request-1", null, "saved-image", "opened-revision"]);
  assert.ok(qr(tree));
  assert.equal(button(tree, "Save and Copy").props.disabled, true);
  assert.ok(nodes(tree).includes("Original saved locally. Not copied yet."));
  h.key("Escape");
  assert.equal(button(h.component.render(), "Save and Copy").props.disabled, false);
  h.recognize();
  await settleRequests();
  tree = h.component.render();
  assert.equal(qr(tree).props.scan.requestId, "request-2");
  assert.equal(h.calls.filter(call => call[0].startsWith("request-")).length, 2);
  h.component.unmount();
});

test("native dirty-guard save first leaves QR and still exports through the original editor", async () => {
  const pending = deferred();
  const h = await loadedEditor({ scanQr: () => pending.promise });
  tool(h.component.render(), "Recognize QR Codes").props.onClick();
  const tree = h.component.render();
  await find(tree, "image-close-guard").props.onSave();
  assert.equal(qr(h.component.render()), undefined);
  assert.deepEqual(h.calls.at(-1), ["cancel", "request-1"]);
  assert.deepEqual(h.mutations, ["export"]);
  h.component.unmount();
});

test("saved editor's compact overlay reuses its CSS source rect; capture keeps outward rounding", () => {
  const harness = createLibraryHarness({}, overlaySource, { modules: { "./QrResults": { QrResults: "qr-results" } } });
  const sourceRect = { x: 50, y: 0, width: 150, height: 100 };
  const viewport = { x: 0, y: 0, width: 250, height: 100 };
  const component = harness.mount("QrOverlay", { scan: scan("request-1"), failed: false,
    sourceRect, selection: {x: 0, y: 0, width: 600, height: 400}, bounds: viewport, scale: 2, onClose() {}, onOpened() {} });
  let tree = component.render();
  assert.equal(find(tree, "qr-results").props.sourceRect, sourceRect);
  assert.equal(find(tree, "qr-results").props.viewport, viewport);
  assert.equal(nodes(tree).some(node => node?.type === "img" || node?.type === "dialog"), false);
  tree = component.render({ scan: scan("capture", 121, 61), failed: false,
    selection: {x: 10.2, y: 20.7, width: 60, height: 30}, bounds: viewport, scale: 2, onClose() {}, onOpened() {} });
  assert.deepEqual(find(tree, "qr-results").props.sourceRect, { x: 10, y: 20.5, width: 60.5, height: 30.5 });
  component.unmount();
});

test("loading, no-result and failure use a small status with close/retry and no duplicated preview", () => {
  let closed = 0, retried = 0;
  const harness = createLibraryHarness({}, overlaySource, { modules: { "./QrResults": { QrResults: "qr-results" } } });
  const props = { scan: null, failed: false, selection: { x: 0, y: 0, width: 400, height: 300 }, bounds: { x: 0, y: 0, width: 400, height: 300 }, scale: 1, onClose: () => closed++, onRetry: () => retried++, onOpened() {} };
  const component = harness.mount("QrOverlay", props);
  let tree = component.render();
  assert.ok(nodes(tree).includes("Recognizing QR Codes…"));
  assert.equal(button(tree, "Retry"), undefined);
  tree = component.render({ ...props, failed: true });
  assert.ok(nodes(tree).includes("QR recognition failed."));
  assert.equal(find(tree, "div").props.className, "qr-overlay");
  button(tree, "Retry").props.onClick();
  nodes(tree).find(node => node?.props?.["aria-label"] === "Close").props.onClick();
  assert.equal(retried, 1); assert.equal(closed, 1);
  tree = component.render({ ...props, scan: scan("empty", 400, 300, []) });
  assert.ok(nodes(tree).includes("No QR codes found. Try a clearer image or a larger selection."));
  assert.ok(button(tree, "Retry"));
  assert.equal(nodes(tree).some(node => ["dialog", "img"].includes(node?.type)), false);
  component.unmount();
});


test("long-image QR source geometry follows actual size, zoom and scroll while document coordinates stay fixed", async () => {
  const h = await loadedEditor({width: 1200, height: 12000, devicePixelRatio: 2});
  let tree = h.component.render();
  assert.deepEqual(find(tree, "annotation-canvas").props.viewSize, {width: 600, height: 6000});
  h.scroll(0, 1600);
  tree = h.component.render();
  assert.deepEqual(find(tree, "annotation-canvas").props.visibleViewport,
    {x: 0, y: 1492, width: 600, height: 752});
  tool(tree, "Recognize QR Codes").props.onClick();
  tree = h.component.render();
  assert.deepEqual(qr(tree).props.sourceRect, {x: 100, y: -1588, width: 600, height: 6000});
  assert.deepEqual(qr(tree).props.selection, {x: 0, y: 0, width: 600, height: 6000});
  assert.deepEqual(qr(tree).props.bounds, {x: 0, y: 0, width: 800, height: 560});
  h.scroll(0, 2800);
  tree = h.component.render();
  assert.equal(qr(tree).props.sourceRect.y, -2788);
  h.key("Escape");
  tree = h.component.render();
  tool(tree, "Zoom in").props.onClick();
  tree = h.component.render();
  assert.deepEqual(find(tree, "annotation-canvas").props.viewSize, {width: 750, height: 7500});
  const sourceCenterBefore = (2800 + 280 - 12) / .5;
  const sourceCenterAfter = (h.container.scrollTop + 280 - 12) / .625;
  assert.equal(sourceCenterAfter, sourceCenterBefore, "toolbar zoom must retain the same source point at the viewport center");
  tool(tree, "Recognize QR Codes").props.onClick();
  tree = h.component.render();
  assert.deepEqual(qr(tree).props.sourceRect, {x: 25, y: 12 - h.container.scrollTop, width: 750, height: 7500});
  assert.deepEqual(find(tree, "annotation-canvas").props.region, {x: 0, y: 0, width: 600, height: 6000});
  assert.deepEqual(h.mutations, [], "view controls must not save, crop or edit the document");
  h.component.unmount();
});


test("initial long-image loading after a real viewport measurement starts at its first row", async () => {
  const h = await loadedEditor({width: 1200, height: 12000, devicePixelRatio: 2,
    containerWidth: 1190, containerHeight: 780});
  assert.equal(h.container.scrollTop, 0);
  assert.equal(h.container.scrollLeft, 0);
  const tree = h.component.render();
  assert.deepEqual(find(tree, "annotation-canvas").props.visibleViewport, {x: 0, y: 0, width: 600, height: 864});
  h.component.unmount();
});

test("a DPI-only screen transition preserves the visible image center", async () => {
  const h = await loadedEditor({width: 4000, height: 30000, devicePixelRatio: 1});
  button(h.component.render(), "Actual size").props.onClick(); h.component.render();
  h.scroll(500, 8000); h.component.render();
  const before = {x: 500 + 400 - 12, y: 8000 + 280 - 12};
  h.window.devicePixelRatio = 2;
  h.window.dispatchEvent({type: "resize"});
  const tree = h.component.render();
  assert.deepEqual(find(tree, "annotation-canvas").props.viewSize, {width: 2000, height: 15000});
  assert.equal((h.container.scrollLeft + 400 - 12) / .5, before.x);
  assert.equal((h.container.scrollTop + 280 - 12) / .5, before.y);
  assert.deepEqual(h.mutations, []);
  h.component.unmount();
});


test("QR viewing retains ordinary wheel scrolling and normalized modifier-wheel zoom", async () => {
  for (const [deltaY, deltaMode] of [[16, 0], [1, 1]]) {
    const h = await loadedEditor({width: 1200, height: 12000, devicePixelRatio: 2});
    tool(h.component.render(), "Recognize QR Codes").props.onClick(); h.component.render();
    assert.equal(h.wheel(100).defaultPrevented, false, "QR must not swallow ordinary scrolling to codes below the viewport");
    assert.equal(h.wheel(deltaY, deltaMode, {ctrlKey: true}).defaultPrevented, true);
    const tree = h.component.render();
    assert.ok(Math.abs(qr(tree).props.sourceRect.width - 600 * Math.exp(-16 * .008)) < 1e-7);
    assert.deepEqual(h.mutations, []);
    h.component.unmount();
  }
});

test("an active annotation pointer locks wheel and button zoom until the gesture ends", async () => {
  const h = await loadedEditor({width: 1200, height: 12000, devicePixelRatio: 2});
  const stage = () => nodes(h.component.render()).find(node => node?.props?.className === "kiri-image-editor-viewport");
  stage().props.onPointerDownCapture({button: 0, target: null, currentTarget: h.container});
  const before = find(h.component.render(), "annotation-canvas").props.viewSize;
  assert.equal(h.wheel(80).defaultPrevented, true);
  tool(h.component.render(), "Zoom in").props.onClick();
  assert.deepEqual(find(h.component.render(), "annotation-canvas").props.viewSize, before);
  h.window.dispatchEvent({type: "pointerup"}); h.component.render();
  tool(h.component.render(), "Zoom in").props.onClick();
  assert.deepEqual(find(h.component.render(), "annotation-canvas").props.viewSize,
    {width: before.width * 1.25, height: before.height * 1.25});
  assert.deepEqual(h.mutations, []);
  h.component.unmount();
});


test("zoom in never shrinks a tiny image already fitted beyond the normal zoom ceiling", async () => {
  const h = await loadedEditor({width: 100, height: 100, devicePixelRatio: 2});
  button(h.component.render(), "Fit width").props.onClick();
  let tree = h.component.render();
  const fitted = find(tree, "annotation-canvas").props.viewSize;
  assert.equal(fitted.width, 776);
  tool(tree, "Zoom in").props.onClick();
  tree = h.component.render();
  assert.deepEqual(find(tree, "annotation-canvas").props.viewSize, fitted,
    "the ceiling may stop enlargement but must never reverse the requested direction");
  tool(tree, "Zoom out").props.onClick();
  tree = h.component.render();
  assert.ok(Math.abs(find(tree, "annotation-canvas").props.viewSize.width - fitted.width * .8) < 1e-7);
  assert.deepEqual(find(tree, "annotation-canvas").props.region, {x: 0, y: 0, width: 50, height: 50});
  assert.deepEqual(h.mutations, []);
  h.component.unmount();
});


test("a textarea pointer that can become a callout drag also locks zoom without consuming text selection", async () => {
  const h = await loadedEditor({width: 1200, height: 12000, devicePixelRatio: 2});
  const stage = () => nodes(h.component.render()).find(node => node?.props?.className === "kiri-image-editor-viewport");
  const target = h.element("textarea");
  const event = {button: 0, target, currentTarget: h.container,
    prevented: false, stopped: false, preventDefault() {this.prevented = true;}, stopPropagation() {this.stopped = true;}};
  stage().props.onPointerDownCapture(event);
  assert.equal(event.prevented, false); assert.equal(event.stopped, false);
  const before = find(h.component.render(), "annotation-canvas").props.viewSize;
  assert.equal(h.wheel(-80, 0, {ctrlKey: true, target}).defaultPrevented, true);
  tool(h.component.render(), "Zoom in").props.onClick();
  assert.deepEqual(find(h.component.render(), "annotation-canvas").props.viewSize, before);
  h.window.dispatchEvent({type: "pointerup"}); h.component.render();
  tool(h.component.render(), "Zoom in").props.onClick();
  assert.equal(find(h.component.render(), "annotation-canvas").props.viewSize.width, before.width * 1.25);
  assert.deepEqual(h.mutations, []);
  h.component.unmount();
});

test("Space pan mode clears before a focused label button stops keyup bubbling", async () => {
  const h = await loadedEditor();
  const stage = () => nodes(h.component.render()).find(node => node?.props?.className === "kiri-image-editor-viewport");
  h.key(" ", {code: "Space"});
  assert.equal(stage().props["data-pan-ready"], true);
  let stopped = false;
  const event = {type: "keyup", key: " ", code: "Space", target: h.element("button"), cancelBubble: false,
    stopPropagation() {this.cancelBubble = true; stopped = true;}};
  h.window.dispatchThroughTarget(event, event => event.stopPropagation());
  assert.equal(stopped, true, "the child retains its activation handling");
  assert.equal(stage().props["data-pan-ready"], undefined, "window capture must release pan even when the keyup cannot bubble");
  h.key(" ", {code: "Space"}); assert.equal(stage().props["data-pan-ready"], true);
  h.window.dispatchEvent({type: "blur"});
  assert.equal(stage().props["data-pan-ready"], undefined);
  assert.deepEqual(h.mutations, []);
  h.component.unmount();
});

test("editor tool options panel can be dragged freely and remembers manual collapse across tool switches", async () => {
  const h = await loadedEditor();
  tool(h.component.render(), "Arrow (A)").props.onClick();
  let tree = h.component.render();
  const panel = () => nodes(h.component.render()).find(node => node?.props?.className === "kiri-image-editor-properties");
  assert.ok(panel());
  const controls = find(tree, "annotation-style-controls");
  const chrome = nodes(controls.props.panelChrome);
  const moveButton = chrome.find(node => node?.props?.["aria-label"] === "Move tool options");
  const hideButton = chrome.find(node => node?.props?.["aria-label"] === "Hide tool options");
  assert.ok(moveButton, "move handle is rendered");
  assert.ok(hideButton, "hide button is rendered");

  // Pointer drag moves the panel inside the stage.
  const grip = { setPointerCapture() {}, hasPointerCapture: () => true, releasePointerCapture() {} };
  moveButton.props.onPointerDown({ button: 0, isPrimary: true, pointerId: 1, clientX: 20, clientY: 20,
    currentTarget: grip, preventDefault() {}, stopPropagation() {} });
  moveButton.props.onPointerMove({ pointerId: 1, clientX: 160, clientY: 110,
    currentTarget: grip, preventDefault() {}, stopPropagation() {} });
  moveButton.props.onPointerUp({ pointerId: 1, currentTarget: grip, stopPropagation() {} });
  assert.deepEqual(panel().props.style, { left: 152, top: 100 });

  // Arrow keys nudge the panel.
  moveButton.props.onKeyDown({ key: "ArrowRight", shiftKey: true, currentTarget: { blur() {} },
    preventDefault() {}, stopPropagation() {} });
  assert.deepEqual(panel().props.style, { left: 162, top: 100 });

  // Manual hide persists across tool switches until re-opened via Tool options.
  hideButton.props.onClick();
  assert.equal(panel(), undefined);
  tool(h.component.render(), "Rectangle (R)").props.onClick();
  assert.equal(panel(), undefined, "switching tools must not force-reopen a hidden options panel");
  tool(h.component.render(), "Tool options").props.onClick();
  assert.ok(panel(), "explicit Tool options click reopens the panel");
  assert.deepEqual(panel().props.style, { left: 162, top: 100 }, "reopening preserves dragged position");

  // A taller tool must not push controls below the stage after dragging to its bottom.
  moveButton.props.onPointerDown({ button: 0, isPrimary: true, pointerId: 2, clientX: 20, clientY: 20,
    currentTarget: grip, preventDefault() {}, stopPropagation() {} });
  moveButton.props.onPointerMove({ pointerId: 2, clientX: 1020, clientY: 1020,
    currentTarget: grip, preventDefault() {}, stopPropagation() {} });
  moveButton.props.onPointerUp({ pointerId: 2, currentTarget: grip, stopPropagation() {} });
  assert.deepEqual(panel().props.style, { left: 292, top: 462 });
  h.resizePanel(240);
  assert.deepEqual(panel().props.style, { left: 292, top: 312 });
  tool(h.component.render(), "Tool options").props.onClick();
  tool(h.component.render(), "Pen (P)").props.onClick();
  assert.equal(panel(), undefined, "the toolbar also remembers manual collapse");
  h.component.unmount();
});

const saved = keys => ({ captureKeys: keys, updateAsset: () => ({ revisionSha256: "saved-revision", actionSucceeded: true }),
  exportResult: document => ({ png: new Uint8Array([1]), document, cropPixels: null }) });
const saves = h => h.mutations.filter(name => name === "updateAsset").length;

test("Shift+Enter follows its own editor key before the default save", async () => {
  const h = await loadedEditor(saved({ copyOnly: "C", crop: "Shift+Enter" }));
  h.key("Enter", { shiftKey: true, target: h.element("canvas") });
  await settleRequests();
  assert.equal(saves(h), 0, "switching to crop must not save");
  assert.ok(find(h.component.render(), "crop-overlay"));

  const defaults = await loadedEditor(saved());
  defaults.key("Enter", { shiftKey: true, target: defaults.element("canvas") });
  await settleRequests();
  assert.equal(saves(defaults), 1, "Shift+Enter still saves while it has no action of its own");
});

test("a focused editor toolbar button does not swallow a configured Shift+Enter", async () => {
  const toolbar = h => nodes(h.component.render()).find(node => node?.props?.className === "kiri-image-editor-toolbar");
  const press = (h, extra = {}) => {
    const event = { key: "Enter", shiftKey: true, preventDefault() { this.prevented = true; }, stopPropagation() {}, ...extra };
    toolbar(h).props.onKeyDownCapture(event);
    return event;
  };
  const h = await loadedEditor(saved({ copyOnly: null, finish: "Shift+Enter" }));
  assert.equal(press(h, { shiftKey: false }).prevented, undefined, "plain Enter clicks the focused button");
  assert.equal(press(h, { repeat: true }).prevented, true);
  await settleRequests();
  assert.equal(saves(h), 0);
  assert.equal(press(h).prevented, true);
  await settleRequests();
  assert.equal(saves(h), 1);

  const crop = await loadedEditor(saved({ crop: "Shift+Enter" }));
  assert.equal(press(crop).prevented, true);
  assert.ok(find(crop.component.render(), "crop-overlay"));
  assert.equal(saves(crop), 0);

  const defaults = await loadedEditor(saved());
  assert.equal(press(defaults).prevented, undefined, "the default leaves the focused button alone");
  const readOnly = await loadedEditor({ ...saved({ copyOnly: null, finish: "Shift+Enter" }), readOnly: true });
  assert.equal(press(readOnly).prevented, undefined);
});
