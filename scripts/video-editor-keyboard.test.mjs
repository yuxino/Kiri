import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import test from "node:test";
import { createLibraryHarness, deferred, nodes, settleRequests } from "./helpers/library-render-harness.mjs";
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

function playbackFixture(t, video = null, controls = {}) {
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
  const component = h.mount("VideoPlaybackControls", { ...controls, video: { current: media } });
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
  const {p, media, frame, plays} = numberedPreview(t, 10);
  media.readyState = 4;
  p.openEditor();
  nodes(p.render()).find(n=>n?.props?.className==="kiri-video-ruler-input").props.onChange({target:{value:4}});
  p.render();
  p.window.dispatchEvent(keyEvent("s"));
  const tree = nodes(p.render());
  const end = tree.find(n=>n?.props?.className==="kiri-video-trim-handle kiri-video-trim-handle--end");
  end.props.onKeyDown({key:"ArrowLeft",shiftKey:true,preventDefault(){}});
  p.render();
  frame(89, media.currentTime);
  p.window.dispatchEvent(keyEvent(" "));
  assert.equal(plays.length,1);
  assert.equal(tree.find(n=>n?.type==="video").props.ref.current.currentTime,4);
});

test("a presented frame ahead of currentTime cannot flash past the cut", t => {
  const {p, media, paints, frame, emit} = numberedPreview(t, 10);
  media.readyState = 4;
  const tree = nodes(p.openEditor());
  tree.find(n=>n?.props?.className==="kiri-video-trim-handle kiri-video-trim-handle--end")
    .props.onKeyDown({key:"ArrowLeft",shiftKey:true,preventDefault(){}});
  p.render();
  frame(89, media.currentTime);
  p.window.dispatchEvent(keyEvent(" "));
  emit("Play");
  media.currentTime=8.995;
  paints.length=0;
  frame(269,8.967);
  assert.deepEqual(paints,[269]);
  frame(270,9);
  assert.deepEqual(paints,[269]);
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

function numberedPreview(t, duration=24, visibilityState="visible", hasFrames=true) {
  const paints = [], plays = [], listeners = new Map();
  let present, media, decoded = 0;
  const canvas = () => {
    const surface = {getContext:()=>({clearRect(){},drawImage(source){
      surface.frame = source === media ? decoded : source.frame;
    }})};
    return surface;
  };
  const output = {getContext:()=>({clearRect(){},drawImage(source){paints.push(source.frame);}})};
  const p = createVideoPlayerHarness(capabilities, {
    document: {createElement:canvas,visibilityState},
    modules: {"./video-effect-render":{paintVideoEffects(){}}},
    attachRef(node) {
      if(node.type==="canvas")node.props.ref.current=output;
      if(node.type!=="video" || !node.props.ref || media)return;
      media=Object.assign(node.props.ref.current,{
        paused:true, duration, readyState:1,
        pause(){this.paused=true;},
        play(){plays.push(this.currentTime);this.paused=false;return Promise.resolve();},
        addEventListener(name,fn){listeners.set(name,fn);},
        removeEventListener(name){listeners.delete(name);},
        ...(hasFrames && {requestVideoFrameCallback(fn){present=fn;return 1;},cancelVideoFrameCallback(){present=null;}}),
      });
    },
  });
  t.after(()=>p.unmount());
  let refresh,timeout;
  p.window.setTimeout=fn=>{timeout=fn;return 1;};
  p.window.clearTimeout=()=>{timeout=null;};
  const expire=()=>{const callback=timeout;timeout=null;callback?.();};
  p.window.requestAnimationFrame=fn=>{refresh=fn;return 1;};
  p.window.cancelAnimationFrame=()=>{refresh=null;};
  const paintCycle=()=>{const callback=refresh;refresh=null;callback?.();};
  const video = () => nodes(p.render()).find(node=>node?.type==="video").props;
  const emit = name => {
    listeners.get(name.toLowerCase())?.({type:name.toLowerCase()});
    video()["on"+name]?.({currentTarget:media});
    p.render();
  };
  const frame = (id,mediaTime=id/30) => {decoded=id;present?.(0,{mediaTime});p.render();};
  const covered=()=>nodes(p.render()).some(n=>n?.props?.className==="kiri-video-opening");
  return {p,media,plays,paints,video,emit,frame,paintCycle,expire,covered,queued:()=>present};
}

test("opening a fresh copy starts at zero even when WebKit initially supplies a later keyframe", t => {
  const {media,plays,video,emit,frame} = numberedPreview(t,18);
  // The 18 s copy starts with source frame 90. A first sample at 1 s is 120.
  media.readyState=4;
  media.currentTime=1;
  if(video().autoPlay)media.play();
  emit("LoadedData");
  frame(120,1);
  assert.equal(media.currentTime,0);
  emit("Seeked");
  assert.deepEqual(plays,[]);
  frame(90,0);
  assert.deepEqual(plays,[0]);
  media.pause();
  media.currentTime=2.4;
  emit("Seeked");
  assert.deepEqual(plays,[0],"a subsequent seek must not restart playback");
});

async function crossCut(t) {
  const f=numberedPreview(t);
  const {p,media,frame,emit,paints}=f;
  const project=p.projectOptions().getProject();
  await p.projectOptions().restore({...project,playhead:13,
    edit:{...project.edit,segments:[{start:3,end:9},{start:12,end:21}]}},()=>true);
  p.render();
  media.readyState=4;
  frame(390);
  emit("LoadedData");
  emit("Seeked");
  assert.equal(media.currentTime,13);
  assert.equal(paints.at(-1),390);
  assert.deepEqual(f.plays,[]);
  const seek=value=>nodes(p.render()).find(n=>n?.props?.className==="kiri-video-ruler-input")
    .props.onChange({target:{value}});
  seek(5.7);
  p.render();
  frame(261);
  emit("Seeked");
  p.window.dispatchEvent(keyEvent(" "));
  emit("Play");
  media.currentTime=8.99;
  frame(269);
  media.currentTime=9;
  emit("TimeUpdate");
  assert.equal(media.currentTime,12);
  return {...f,seek};
}

test("a discontinuous cut paints the retained in point before resuming the media clock", async t => {
  const {media,frame,emit,paints,plays,paintCycle}=await crossCut(t);
  // seeked can precede the new presentation. While running the next callback
  // may already be one frame late. While paused the target is still available.
  emit("Seeked");
  frame(270);
  frame(media.paused?360:361);
  paintCycle();
  assert.deepEqual([...new Set(paints.slice(paints.indexOf(269)))],[269,360]);
  assert.deepEqual(plays,[8.7,12]);
  frame(361);
  assert.equal(paints.at(-1),361);
});

test("scrubbing away during a cut cancels its pending resume", async t => {
  const {media,seek,frame,emit,plays,paintCycle,expire}=await crossCut(t);
  emit("Seeked");
  seek(1);
  paintCycle();
  expire();
  frame(120);
  emit("Seeked");
  assert.equal(media.currentTime,4);
  assert.equal(media.paused,true);
  assert.deepEqual(plays,[8.7]);
});

test("Space during the internal cut pause stops playback rather than restarting it", async t => {
  const {p,media,emit,frame,plays}=await crossCut(t);
  emit("Pause");
  p.window.dispatchEvent(keyEvent(" "));
  frame(360);
  emit("Seeked");
  assert.equal(media.paused,true);
  assert.deepEqual(plays,[8.7]);
});

test("a seek made before the first data arrives takes precedence over autoplay", t => {
  const {media,emit,plays}=numberedPreview(t);
  media.currentTime=2.4;
  emit("Seeking");
  media.readyState=4;
  emit("LoadedData");
  emit("Seeked");
  assert.equal(media.currentTime,2.4);
  assert.deepEqual(plays,[]);
});


test("a paused decoder with no presentation callback cannot stall the next clip", async t => {
  const {emit,paints,plays,paintCycle,expire}=await crossCut(t);
  emit("Seeked");
  paintCycle();
  assert.deepEqual(plays,[8.7]);
  expire();
  assert.deepEqual(plays,[8.7,12]);
  assert.equal(paints.at(-1),269,"keep the last valid frame until a new sample arrives");
});


test("a zero clock cannot uncover a later first sample or start the player", t => {
  const {media,emit,frame,covered,plays,expire}=numberedPreview(t,18);
  media.readyState=4;
  emit("LoadedData");
  assert.equal(media.currentTime,0);
  frame(120,1);
  assert.equal(covered(),true);
  emit("Seeking");
  emit("Seeked");
  assert.equal(media.currentTime,0);
  emit("Seeked");
  assert.deepEqual(plays,[]);
  frame(90,0);
  expire();
  assert.equal(covered(),false);
  assert.deepEqual(plays,[0]);
});

test("a manual seek during first sample correction is never rewound", t => {
  const {media,emit,frame,covered,plays,expire}=numberedPreview(t,18);
  media.readyState=4;
  emit("LoadedData");
  frame(120,1);
  media.currentTime=3;
  emit("Seeking");
  emit("Seeked");
  expire();
  assert.equal(media.currentTime,3);
  assert.equal(covered(),false);
  assert.deepEqual(plays,[]);
});

function parkedOpening(t) {
  const f=numberedPreview(t,18);
  f.media.readyState=4;
  f.emit("LoadedData");
  f.frame(120,1);
  assert.equal(f.media.currentTime,1);
  f.media.seeking=true;
  f.emit("Seeking");
  return f;
}

test("Play and Space cannot start the original at a temporary opening anchor", t => {
  const f=parkedOpening(t);
  const props=nodes(f.p.render()).find(n=>n?.type==="playback-controls").props;
  const ui=playbackFixture(t,props.video,props);
  const click=()=>nodes(ui.component.render()).find(n=>n?.props?.className?.includes("kiri-playback-play")).props.onClick();
  click();
  ui.window.dispatchEvent(keyEvent(" "));
  assert.equal(ui.calls.play,0);
  f.media.seeking=false;
  f.emit("Seeked");
  assert.equal(f.media.currentTime,0);
  click();
  assert.equal(ui.calls.play,0);
  assert.equal(f.covered(),true);
  f.emit("Seeked");
  f.frame(90,0);
  assert.equal(f.covered(),false);
  assert.equal(ui.calls.play,1);
});

test("a queued media play while correcting must not cancel the origin seek", t => {
  const f=parkedOpening(t);
  f.media.paused=false;
  f.emit("Play");
  assert.equal(f.covered(),true);
  assert.equal(f.media.paused,true);
  f.media.seeking=false;
  f.emit("Seeked");
  assert.equal(f.media.currentTime,0);
  f.emit("Seeked");
  f.frame(90,0);
  assert.deepEqual(f.plays,[0]);
});

test("opening timeout retires the temporary position before late seeked or stale frames", t => {
  const f=parkedOpening(t);
  const late=f.queued();
  f.expire();
  assert.equal(f.media.currentTime,0);
  assert.equal(f.covered(),true);
  f.media.seeking=false;
  f.emit("Seeked");
  late(0,{mediaTime:1});
  assert.deepEqual(f.plays,[]);
  assert.equal(f.covered(),true);
  f.expire();
  assert.ok(nodes(f.p.render()).includes("Preview unavailable"));
  assert.equal(f.media.currentTime,0);
  f.media.paused=false;
  f.emit("Play");
  assert.equal(f.covered(),true);
  f.emit("Playing");
  assert.equal(f.covered(),false);
});

test("the user's newer target wins even before seeking is delivered", t => {
  for(const event of ["timeout","seeked"]) {
    const f=parkedOpening(t);
    const late=f.queued();
    f.media.currentTime=3;
    f.media.seeking=false;
    if(event==="timeout")f.expire();else f.emit("Seeked");
    f.emit("Seeking");
    f.emit("Seeked");
    late(0,{mediaTime:0});
    assert.equal(f.media.currentTime,3);
    assert.equal(f.covered(),false);
    assert.deepEqual(f.plays,[]);
  }
});

test("a silent opening never unmasks the clock; retry accepts only fresh evidence", t => {
  const {p,media,emit,covered,plays,expire,frame}=numberedPreview(t,18,"hidden");
  media.readyState=4;
  emit("LoadedData");
  expire();
  assert.equal(covered(),true);
  assert.deepEqual(plays,[]);
  emit("Seeked");
  expire();
  assert.equal(covered(),true);
  assert.deepEqual(plays,[]);
  const view=nodes(p.render());
  assert.ok(view.includes("Preview unavailable"));
  assert.ok(view.some(node=>node?.type==="playback-controls"));
  const retry=view.find(n=>n?.type==="button"&&nodes(n).includes("Retry"));
  frame(90,0);
  assert.equal(covered(),true,"expired evidence cannot reenable autoplay");
  retry.props.onClick();
  emit("Seeked");
  assert.equal(covered(),true);
  frame(90,0);
  assert.equal(covered(),false);
  assert.deepEqual(plays,[0]);
});

test("a silent first presentation can recover after one zero seek, without a user gesture", t => {
  const {media,emit,covered,plays,expire,frame,queued}=numberedPreview(t,18);
  let seeks=0;
  Object.defineProperty(media,"currentTime",{get:()=>0,set:t=>{assert.equal(t,0);seeks++;}});
  media.readyState=4;
  emit("LoadedData");
  const stale=queued();
  expire();
  assert.equal(seeks,1);
  stale(0,{mediaTime:0});
  assert.equal(covered(),true);
  emit("Seeked");
  frame(90,0);
  expire();
  assert.equal(covered(),false);
  assert.deepEqual(plays,[0]);
});

test("closing an unconfirmed opening invalidates its callbacks before the next viewer", t => {
  const first=numberedPreview(t,18);
  first.media.readyState=4;
  first.emit("LoadedData");
  const late=first.queued();
  first.p.unmount();
  const next=numberedPreview(t,18);
  next.media.readyState=4;
  next.emit("LoadedData");
  late(0,{mediaTime:0});
  first.expire();
  assert.equal(next.covered(),true);
  assert.deepEqual(first.plays,[]);
  next.frame(90,0);
  assert.equal(next.covered(),false);
  assert.deepEqual(next.plays,[0]);
});

test("a second wrong sample or a zero stamp before data cannot certify the opening", t => {
  const {media,emit,covered,plays,expire,frame}=numberedPreview(t,18);
  frame(120,0);
  media.readyState=4;
  emit("LoadedData");
  assert.equal(covered(),true);
  frame(120,1);
  emit("Seeking");
  emit("Seeked");
  emit("Seeked");
  frame(120,1);
  expire();
  assert.equal(covered(),true);
  assert.deepEqual(plays,[]);
});

test("no presentation API leaves original playback under user control", t => {
  const {p,media,emit,covered,plays}=numberedPreview(t,18,"visible",false);
  media.readyState=4;
  emit("LoadedData");
  assert.equal(covered(),true);
  assert.deepEqual(plays,[]);
  const view=nodes(p.render());
  assert.ok(view.includes("Preview unavailable"));
  assert.ok(view.some(node=>node?.type==="playback-controls"));
  assert.ok(!view.includes("Retry"));
  media.paused=false;
  emit("Play");
  assert.equal(covered(),true);
  emit("Playing");
  assert.equal(covered(),false);
  assert.deepEqual(plays,[],"no automatic play request was sent");
});

test("a stale presentation before seeked cannot release the next clip on the next refresh", async t => {
  const {media,frame,emit,paints,plays,paintCycle,expire}=await crossCut(t);
  media.seeking=true;
  emit("Seeking");
  frame(270);
  media.seeking=false;
  emit("Seeked");
  paintCycle();
  assert.deepEqual(plays,[8.7]);
  assert.equal(paints.at(-1),269);
  frame(360);
  assert.equal(paints.at(-1),360);
  expire();
  assert.deepEqual(plays,[8.7,12]);
});

test("an in-point presentation before seeked survives until it can be painted", async t => {
  const {media,frame,emit,paints,plays}=await crossCut(t);
  media.seeking=true;
  emit("Seeking");
  frame(360);
  assert.deepEqual(plays,[8.7]);
  media.seeking=false;
  emit("Seeked");
  assert.equal(paints.at(-1),360);
  assert.deepEqual(plays,[8.7,12]);
});

test("restoring an existing project retires the pending first presentation", async t => {
  const {media,p,emit,frame,plays,expire,covered}=numberedPreview(t);
  media.readyState=4;
  emit("LoadedData");
  frame(30,1);
  const project=p.projectOptions().getProject();
  await p.projectOptions().restore({...project,playhead:13,
    edit:{...project.edit,segments:[{start:3,end:9},{start:12,end:21}]}},()=>true);
  p.render();
  emit("Seeked");
  frame(390);
  expire();
  assert.equal(covered(),false);
  assert.equal(media.currentTime,13);
  assert.deepEqual(plays,[]);
});

test("hidden preview keeps a stale paused sample covered until the requested interval arrives", async t => {
  const {p, media, paints, emit, frame} = numberedPreview(t, 24, "hidden");
  const requests = [], closed = [];
  const source = {
    version: "A", assetId: "video", src: "media:video", mediaRevision: 0,
    read(targetUs, signal) {
      const request = deferred();
      requests.push({targetUs, signal, ...request});
      return request.promise;
    },
  };
  p.updateProps({stillSource: source});
  media.readyState = 4;
  const project = p.projectOptions().getProject();
  await p.projectOptions().restore({...project, playhead: 13,
    edit: {...project.edit, segments: [{start: 3,end: 9}, {start: 12,end: 21,speed: .75}]}}, () => true);
  p.render();
  emit("Seeked");
  await settleRequests();
  const seek = value => {
    nodes(p.render()).find(n => n?.props?.className === "kiri-video-ruler-input").props.onChange({target:{value}});
    p.render();
    emit("Seeked");
  };
  const send = (i, id, start, end, version = "A") => requests[i].resolve({
    version, targetUs: requests[i].targetUs, start, end,
    image: {frame: id, width: media.videoWidth, height: media.videoHeight, close: () => closed.push(id)},
  });
  seek(6.02);
  await settleRequests();
  assert.deepEqual(requests.map(r => r.targetUs), [13000000, 12015000]);
  assert.equal(requests[0].signal.aborted, true);
  send(0, 390, [13,1], [14,1]);
  frame(360, 12); // No duration. This presentation alone cannot prove coverage.
  await settleRequests();
  assert.deepEqual(paints, []);
  send(1, 360, [7200,600], [7220,600]);
  await settleRequests();
  assert.deepEqual(paints, [360]);
  assert.deepEqual(closed, [390,360]);
  assert.equal(Math.round(media.currentTime * 1e6), 12015000);

  seek(6.04);
  await settleRequests();
  send(2, 360, [12000,1000], [12030,1000]); // Exact exclusive end.
  await settleRequests();
  assert.deepEqual(paints, [360]);
  seek(6.08);
  await settleRequests();
  send(3, 361, [12040,1000], [12070,1000], "B");
  await settleRequests();
  assert.deepEqual(paints, [360]);
  assert.deepEqual(closed, [390,360,360,361]);
});

test("without frame evidence only an explicit choice opens a separate, uncut original", async t => {
  const {p, media, paints, plays, emit} = numberedPreview(t, 24, "visible", false);
  media.readyState = 4;
  const draft = p.projectOptions().getProject();
  const segments = [{start:3,end:9},{start:12,end:21}];
  await p.projectOptions().restore({...draft, playhead:13, edit:{...draft.edit,segments}},()=>true);
  const view = () => nodes(p.render());
  const fallback = () => view().find(n=>n?.type==="button" && nodes(n).includes("Original video (includes removed sections)"));
  const videos = () => view().filter(n=>n?.type==="video");
  emit("Seeked");
  assert.ok(fallback());
  assert.equal(videos().length,1);
  assert.ok(!view().includes("Retry"));
  assert.deepEqual(paints,[]);
  p.window.dispatchEvent(keyEvent(" "));
  assert.equal(videos().length,1, "Space must not reveal deleted material");
  assert.deepEqual(plays,[]);
  const seek = value => {
    view().find(n=>n?.props?.className==="kiri-video-ruler-input").props.onChange({target:{value}});
    emit("Seeked");
  };
  seek(6.015);
  const before = structuredClone(p.projectOptions().getProject());
  fallback().props.onClick();
  const [,original] = videos();
  assert.equal(original.props.src,"media:video");
  assert.equal(original.props.controls,true);
  assert.equal(original.props.autoPlay,true);
  assert.equal(media.paused,true);
  view().find(n=>n?.type==="button" && nodes(n).includes("Close")).props.onClick();
  assert.equal(videos().length,1);
  assert.deepEqual(p.projectOptions().getProject(),before);
  fallback().props.onClick();
  assert.equal(videos().length,2);
  seek(5.5);
  assert.equal(videos().length,1);
  assert.deepEqual(p.projectOptions().getProject().edit.segments,segments);
  assert.equal(media.currentTime,8.5);
  assert.deepEqual(paints,[]);
  assert.ok(fallback());
});
