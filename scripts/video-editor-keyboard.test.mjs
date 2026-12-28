import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import test from "node:test";
import { createLibraryHarness, nodes } from "./helpers/library-render-harness.mjs";
import { createVideoPlayerHarness } from "./helpers/video-player-harness.mjs";
import * as composition from "../src/annotation/text-composition.js";

const capabilities = Object.fromEntries([
  "videoEditing", "videoSpeedEditing", "videoEffectsEditing", "videoAnnotationsEditing", "videoExportPresets",
].map(key => [key, true]));

// Represent the focused element and its owning controls; no DOM or native media
// is needed to execute the production window handlers in their event phases.
class FocusTarget {
  constructor(...selectors) { this.selectors = selectors; }
  closest(selectors) {
    return selectors.split(",").some(selector => this.selectors.includes(selector)) ? this : null;
  }
}
function keyEvent(key, target = new FocusTarget(), flags = {}) {
  return { type: "keydown", key, code: key === " " ? "Space" : key,
    target, defaultPrevented: false, cancelBubble: false,
    preventDefault() { this.defaultPrevented = true; },
    stopPropagation() { this.cancelBubble = true; },
    stopImmediatePropagation() { this.cancelBubble = true; }, ...flags };
}
function playerFixture(t) {
  const component = createVideoPlayerHarness(capabilities);
  t.after(() => component.unmount());
  const media = nodes(component.openEditor()).find(node => node?.type === "video").props.ref.current;
  let plays = 0;
  media.paused = true;
  media.play = () => { plays++; return Promise.resolve(); };
  return { ...component, get plays() { return plays; } };
}
function annotationFixture(t) {
  const calls = { edit: 0, undo: 0, delete: 0, activate: 0 };
  const canvas = { finishAppearanceAdjustment() {}, commitTextEditing() {},
    editSelectedText() { calls.edit++; }, undo() { calls.undo++; },
    deleteSelection() { calls.delete++; }, clearSelection() {} };
  const source = 'import React from "react";\n' + readFileSync(new URL("../src/windows/VideoAnnotationsEditor.tsx", import.meta.url), "utf8");
  const h = createLibraryHarness({}, source, {
    globals: { HTMLElement: FocusTarget },
    attachRef(node) { if (node.type === "annotation-canvas") node.props.ref.current = canvas; },
    modules: {
      "./VideoEffectSlider": { VideoEffectSlider: "effect-slider" },
      "../components/ChoiceSelect": { ChoiceSelect: "choice-select" },
      "../annotation/AnnotationCanvas": "annotation-canvas",
      "../annotation/text-composition.js": composition,
      "../annotation/model": { COLOR_HEX: { white: "#fff" }, COLOR_LABELS: { white: "White" }, COLOR_PRESETS: ["white"] },
      "../annotation/useAnnotationAppearance": { useAnnotationAppearance: () => [{
        penWidth: 2, shapeWidth: 2, textFontSize: 20, mosaicBrushDiameter: 20,
      }, () => {}] },
    },
  });
  const component = h.mount("VideoAnnotationsEditor", {
    active: true, sourceSize: { width: 100, height: 100 }, viewSize: { width: 100, height: 100 },
    marks: [], revision: 0, disabled: false, onActivate() { calls.activate++; }, onChange() {}, onClose() {},
  });
  t.after(() => component.unmount());
  nodes(component.render()).find(node => node?.type === "annotation-canvas").props.onSelectionInfo({
    id: 1, kind: "text", fontSize: 20, text: "Example", color: "white",
  }, false);
  component.render();
  return { window: h.window, calls };
}

const activators = ["button", "[role=button]", "a[href]", "summary"];
const controls = ["input", "textarea", "select", "[contenteditable]", "[role=listbox]", "[role=menu]", "[role=dialog]", "dialog"];

test("Space on a focused editor action preserves activation instead of playing", t => {
  const f = playerFixture(t);
  for (const selector of activators) {
    const event = keyEvent(" ", new FocusTarget(selector));
    f.window.dispatchEvent(event);
    assert.equal(event.defaultPrevented, false, selector);
  }
  assert.equal(f.plays, 0);
  const canvasEvent = keyEvent(" ");
  f.window.dispatchEvent(canvasEvent);
  assert.equal(canvasEvent.defaultPrevented, true);
  assert.equal(f.plays, 1, "Space still plays from the editor canvas");
});

test("Enter reaches focused actions before the annotation capture listener", t => {
  const f = annotationFixture(t);
  for (const selector of activators) {
    const event = keyEvent("Enter", new FocusTarget(selector));
    f.window.dispatchThroughTarget(event, event => event.stopPropagation());
    assert.equal(event.defaultPrevented, false, selector);
  }
  assert.equal(f.calls.edit, 0);
  const canvasEvent = keyEvent("Enter");
  f.window.dispatchEvent(canvasEvent);
  assert.equal(canvasEvent.defaultPrevented, true);
  assert.equal(f.calls.edit, 1, "Enter still edits selected canvas text");
});

test("editing fields, menus and dialogs retain their own keys", t => {
  const player = playerFixture(t), annotation = annotationFixture(t);
  const before = player.projectOptions().getProject();
  for (const selector of controls) for (const key of [" ", "Enter", "Delete", "p"]) {
    for (const owner of [player, annotation]) {
      const event = keyEvent(key, new FocusTarget(selector));
      owner.window.dispatchEvent(event);
      assert.equal(event.defaultPrevented, false, `${selector}: ${key}`);
    }
  }
  assert.equal(player.plays, 0);
  assert.deepEqual(player.projectOptions().getProject(), before);
  assert.deepEqual(annotation.calls, { edit: 0, undo: 0, delete: 0, activate: 0 });
});

test("handled events and IME confirmation never activate editor shortcuts", t => {
  const player = playerFixture(t), annotation = annotationFixture(t);
  const before = player.projectOptions().getProject();
  for (const flags of [{ defaultPrevented: true }, { isComposing: true }, { keyCode: 229 }]) {
    for (const key of [" ", "Enter", "Delete", "p"]) {
      player.window.dispatchEvent(keyEvent(key, new FocusTarget(), flags));
      annotation.window.dispatchEvent(keyEvent(key, new FocusTarget(), flags));
    }
  }
  assert.equal(player.plays, 0);
  assert.deepEqual(player.projectOptions().getProject(), before);
  assert.deepEqual(annotation.calls, { edit: 0, undo: 0, delete: 0, activate: 0 });
});

test("focused buttons keep document undo shortcuts", t => {
  const f = annotationFixture(t);
  const event = keyEvent("z", new FocusTarget("button"), { metaKey: true });
  f.window.dispatchEvent(event);
  assert.equal(event.defaultPrevented, true);
  assert.equal(f.calls.undo, 1);
});

function playbackFixture(t, video = null) {
  const source = 'import React from "react";\n' + readFileSync(new URL("../src/windows/VideoPlaybackControls.tsx", import.meta.url), "utf8");
  const calls = { play: 0, pause: 0 };
  const media = video?.current ?? { duration: 60, currentTime: 10,
    addEventListener() {}, removeEventListener() {} };
  Object.assign(media, { paused: true, volume: 1, muted: false, playbackRate: 1,
    play() { calls.play++; return Promise.resolve(); }, pause() { calls.pause++; } });
  const h = createLibraryHarness({}, source, {
    modules: {
      "./video-trim.js": { videoTimeLabel: String },
      "../annotation/text-composition.js": composition,
      "@tauri-apps/api/window": { getCurrentWindow: () => ({
        isFullscreen: async () => false, onResized: async () => () => {},
      }) },
    },
    globals: { localStorage: { getItem: () => null } },
  });
  const component = h.mount("VideoPlaybackControls", { video: { current: media } });
  component.render(); t.after(() => component.unmount());
  return { component, window: h.window, media, calls };
}

test("failed preview removes playback shortcuts until the retained video recovers", t => {
  const readonly = Object.fromEntries(Object.keys(capabilities).map(key => [key, false]));
  const player = createVideoPlayerHarness(readonly);
  t.after(() => player.unmount());
  let playback = null;
  const render = (props = {}) => {
    const tree = player.updateProps(props);
    const controls = nodes(tree).find(node => node?.type === "playback-controls");
    if (!controls) {
      playback?.component.unmount();
      playback = null;
    } else if (!playback) playback = playbackFixture(t, controls.props.video);
    return tree;
  };
  const initial = render();
  const media = nodes(initial).find(node => node?.type === "video").props.ref.current;
  const previousPlayback = playback;
  playback.window.dispatchEvent(keyEvent(" "));
  assert.equal(playback.calls.play, 1);

  const failed = render({ suspended: true });
  assert.equal(playback, null, "failure must remove the hidden preview's keyboard owner");
  assert.equal(nodes(failed).find(node => node?.type === "video").props.ref.current, media);
  const time = media.currentTime;
  for (const key of [" ", "ArrowLeft", "ArrowRight"]) {
    const event = keyEvent(key);
    previousPlayback.window.dispatchEvent(event);
    assert.equal(event.defaultPrevented, false, key);
  }
  assert.equal(previousPlayback.calls.play, 1, "error-page Space cannot restart hidden audio");
  assert.equal(media.currentTime, time, "error-page arrows cannot seek the hidden video");

  const recovered = render({ suspended: false, mediaRevision: 1 });
  assert.equal(nodes(recovered).find(node => node?.type === "video").props.ref.current, media);
  playback.window.dispatchEvent(keyEvent(" "));
  assert.equal(playback.calls.play, 1, "playback shortcuts return after decoder recovery");
});

test("preview playback ignores handled, composing and modified shortcut keys", t => {
  const f = playbackFixture(t);
  for (const flags of [{ defaultPrevented: true }, { isComposing: true }, { keyCode: 229 },
    { metaKey: true }, { ctrlKey: true }, { altKey: true }, { shiftKey: true }]) {
    for (const key of [" ", "ArrowLeft", "ArrowRight"]) {
      const event = keyEvent(key, new FocusTarget(), flags);
      f.window.dispatchEvent(event);
      assert.equal(event.defaultPrevented, !!flags.defaultPrevented);
    }
  }
  assert.deepEqual(f.calls, { play: 0, pause: 0 });
  assert.equal(f.media.currentTime, 10);
});

test("preview fields, focused actions, menus and dialogs keep their own keys", t => {
  const f = playbackFixture(t);
  for (const selector of [...activators, ...controls]) for (const key of [" ", "ArrowLeft", "ArrowRight"]) {
    const event = keyEvent(key, new FocusTarget(selector));
    f.window.dispatchEvent(event);
    assert.equal(event.defaultPrevented, false, `${selector}: ${key}`);
  }
  assert.deepEqual(f.calls, { play: 0, pause: 0 });
  assert.equal(f.media.currentTime, 10);
});

test("plain preview shortcuts still toggle playback and seek within the video", t => {
  const f = playbackFixture(t);
  const key = value => { const event = keyEvent(value); f.window.dispatchEvent(event); assert.equal(event.defaultPrevented, true); };
  key(" "); assert.equal(f.calls.play, 1);
  f.media.paused = false; key(" "); assert.equal(f.calls.pause, 1);
  key("ArrowRight"); assert.equal(f.media.currentTime, 15);
  key("ArrowLeft"); assert.equal(f.media.currentTime, 10);
  f.media.currentTime = 58; key("ArrowRight"); assert.equal(f.media.currentTime, 60);
  f.media.currentTime = 2; key("ArrowLeft"); assert.equal(f.media.currentTime, 0);
});

test("the focused ruler keeps split, delete and undo on the edited clock", t => {
  const p = playerFixture(t);
  const target = new FocusTarget("input", ".kiri-video-ruler-input");
  const keys = (key, flags={}) => {
    p.window.dispatchEvent(keyEvent(key, target, flags));
    p.render();
  };
  const read = () => p.projectOptions().getProject();
  const seek = value => {
    nodes(p.render()).find(n=>n?.props?.className==="kiri-video-ruler-input").props.onChange({target:{value}});
    p.render();
  };
  keys("Delete");
  assert.deepEqual(read().edit.segments,[{start:0,end:10}]);
  seek(4);keys("s");seek(6);keys("s");
  assert.equal(read().edit.segments.length,3);
  seek(5);keys("Delete");
  assert.deepEqual(read().edit.segments,[{start:0,end:4},{start:6,end:10}]);
  assert.equal(read().playhead,6);
  keys("z",{ctrlKey:true});
  assert.equal(read().playhead,5);
  assert.equal(read().edit.segments.length,3);
  keys("z",{ctrlKey:true,shiftKey:true});
  assert.equal(read().playhead,6);
  assert.equal(read().edit.segments.length,2);
});

test("the out point previews the retained side and saves the exact boundary", t => {
  const p = playerFixture(t);
  const tree = nodes(p.render());
  const out = tree.find(node=>node?.props?.className==="kiri-video-trim-handle kiri-video-trim-handle--end");
  out.props.onKeyDown({key:"ArrowLeft",shiftKey:true,preventDefault(){}});
  p.render();
  const media = tree.find(node=>node?.type==="video").props.ref.current;
  assert.ok(media.currentTime<9 && media.currentTime>=8.999);
  assert.equal(p.projectOptions().getProject().playhead,9);
  assert.deepEqual(p.projectOptions().getProject().edit.segments,[{start:0,end:9}]);
});

test("nudging another clip's edge targets that clip for the next delete", t => {
  const p = playerFixture(t);
  const ruler = new FocusTarget("input", ".kiri-video-ruler-input");
  nodes(p.render()).find(n=>n?.props?.className==="kiri-video-ruler-input").props.onChange({target:{value:4}});
  p.render();
  p.window.dispatchEvent(keyEvent("s", ruler));
  const firstEnd = nodes(p.render()).find(n=>n?.props?.className==="kiri-video-trim-handle kiri-video-trim-handle--end");
  firstEnd.props.onKeyDown({key:"ArrowLeft",shiftKey:true,preventDefault(){}});
  p.render();
  p.window.dispatchEvent(keyEvent("Delete", new FocusTarget("[role=slider]")));
  p.render();
  assert.deepEqual(p.projectOptions().getProject().edit.segments,[{start:4,end:10}]);
});

test("play from a trimmed out point continues in output order across a deleted gap", t => {
  const p = playerFixture(t);
  nodes(p.render()).find(n=>n?.props?.className==="kiri-video-ruler-input").props.onChange({target:{value:4}});
  p.render();
  p.window.dispatchEvent(keyEvent("s"));
  const tree = nodes(p.render());
  const end = tree.find(n=>n?.props?.className==="kiri-video-trim-handle kiri-video-trim-handle--end");
  end.props.onKeyDown({key:"ArrowLeft",shiftKey:true,preventDefault(){}});
  p.render();
  p.window.dispatchEvent(keyEvent(" "));
  assert.equal(p.plays,1);
  assert.equal(tree.find(n=>n?.type==="video").props.ref.current.currentTime,4);
});

test("a presented frame ahead of currentTime cannot flash past the cut", t => {
  let present;
  const frames = [];
  const canvas = () => ({getContext:()=>({clearRect(){},drawImage(){}})});
  const output = {getContext:()=>({clearRect(){},drawImage(){frames.push("paint");}})};
  const p = createVideoPlayerHarness(capabilities, {
    document: {createElement:canvas},
    modules: {"./video-effect-render":{paintVideoEffects(){}}},
    attachRef(node) {
      if(node.type==="canvas")node.props.ref.current=output;
      if(node.type==="video")Object.assign(node.props.ref.current,{
        paused:true,readyState:2,play(){this.paused=false;return Promise.resolve();},
        requestVideoFrameCallback(fn){present=fn;return 1;},cancelVideoFrameCallback(){},
      });
    },
  });
  t.after(()=>p.unmount());
  const tree = nodes(p.openEditor());
  const media = tree.find(n=>n?.type==="video").props.ref.current;
  tree.find(n=>n?.props?.className==="kiri-video-trim-handle kiri-video-trim-handle--end")
    .props.onKeyDown({key:"ArrowLeft",shiftKey:true,preventDefault(){}});
  p.render();
  p.window.dispatchEvent(keyEvent(" "));
  media.currentTime=8.995;
  frames.length=0;
  present(0,{mediaTime:8.967});
  assert.equal(frames.length,1);
  present(0,{mediaTime:9});
  assert.equal(frames.length,1);
});

test("the end of a retimed ruler preserves the exact exclusive source out point", async t => {
  const p = playerFixture(t);
  const project = p.projectOptions().getProject();
  const segments = [{start:0,end:4,speed:0.75},{start:5,end:8}];
  await p.projectOptions().restore({...project, edit:{...project.edit,segments}}, () => true);
  const tree = nodes(p.render());
  const ruler = tree.find(n=>n?.props?.className==="kiri-video-ruler-input");
  const media = tree.find(n=>n?.type==="video").props.ref.current;
  ruler.props.onChange({target:{value:ruler.props.max}});
  p.render();
  assert.equal(media.currentTime,7.999);
  assert.equal(p.projectOptions().getProject().playhead,8);
  assert.deepEqual(p.projectOptions().getProject().edit.segments,segments);
  ruler.props.onChange({target:{value:ruler.props.max-0.0005}});
  assert.ok(Math.abs(media.currentTime-7.9995)<1e-9);
});

test("the delete control names the selected segment after split, reselection and undo", t => {
  const p = playerFixture(t);
  const target = new FocusTarget("input", ".kiri-video-ruler-input");
  const seek = value => {
    nodes(p.render()).find(n=>n?.props?.className==="kiri-video-ruler-input").props.onChange({target:{value}});
    p.render();
  };
  const press = (key, flags={}) => {
    p.window.dispatchEvent(keyEvent(key,target,flags));
    p.render();
  };
  const check = number => {
    const tree = nodes(p.render());
    const selected = tree.filter(n=>n?.props?.className==="kiri-video-clip-select"&&n.props["aria-pressed"]);
    assert.equal(selected.length,1);
    assert.ok(nodes(selected[0]).includes(number));
    assert.ok(tree.some(n=>n?.props?.["aria-label"]==="Delete segment "+number));
  };
  seek(4);press("s");seek(6);press("s");check("03");
  seek(5);check("02");press("Delete");
  assert.deepEqual(p.projectOptions().getProject().edit.segments,[{start:0,end:4},{start:6,end:10}]);
  press("z",{ctrlKey:true});check("02");
});
