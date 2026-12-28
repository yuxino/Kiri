import test from 'node:test';
import assert from 'node:assert/strict';
import { validVideoRange, videoTimeLabel } from '../src/windows/video-trim.js';
test('export rejects invalid metadata and empty, inverted or out-of-bounds selections', () => {
  for (const range of [[0,0,5],[3,2,5],[-1,2,5],[0,6,5],[0,1,Infinity],[NaN,2,5],[0,Infinity,5]]) {
    assert.equal(validVideoRange(...range), false);
  }
  assert.equal(validVideoRange(0, 0.02, 0.02), true);
  assert.equal(validVideoRange(1.125, 5, 5), true);
});
test('time labels carry rounded tenths into the next minute', () => {
  assert.equal(videoTimeLabel(59.99), '1:00.0');
  assert.equal(videoTimeLabel(3600), '60:00.0');
  assert.equal(videoTimeLabel(NaN), '—');
});
import {splitSegment,trimSegment,validSegments,nextPlayableTime,outputTime,timelineDuration,deletedRanges} from '../src/windows/video-trim.js';
test('split then delete the middle preserves chronological source ranges',()=>{
  let clips=splitSegment([{start:0,end:10}],2);
  clips=splitSegment(clips,6);
  clips=clips.filter((_,i)=>i!==1);
  assert.deepEqual(clips,[{start:0,end:2},{start:6,end:10}]);
  assert.equal(timelineDuration(clips),6);
  assert.equal(nextPlayableTime(clips,2.1),6);
  assert.equal(outputTime(clips,7),3);
  assert.deepEqual(deletedRanges(clips,10),[{start:2,end:6}]);
  assert.equal(nextPlayableTime(clips,10),null);
});
test('dragging handles cannot cross neighbors or collapse a clip',()=>{
  const clips=[{start:1,end:3},{start:5,end:8}];
  assert.equal(trimSegment(clips,0,'end',9,10)[0].end,5);
  assert.equal(trimSegment(clips,1,'start',0,10)[1].start,3);
  assert.ok(trimSegment(clips,1,'end',0,10)[1].end>5);
  assert.strictEqual(trimSegment(clips,0,'start',NaN,10),clips);
});
test('split boundaries and exhausted timeline remain safe',()=>{
  const clips=[{start:0,end:1}];
  assert.strictEqual(splitSegment(clips,0),clips);
  assert.strictEqual(splitSegment(clips,1),clips);
  assert.equal(validSegments([],1),false);
  assert.equal(validSegments([{start:0,end:.6},{start:.5,end:1}],1),false);
  assert.equal(nextPlayableTime([],0),null);
});

import {segmentSpeed,moveSegment,sourceAtOutput,timelineSegments,projectTimedRange} from '../src/windows/video-trim.js';
test('reordered clips validate source non-overlap while output follows array and individual speeds',()=>{
 const clips=[{start:8,end:12,speed:2},{start:0,end:4,speed:.5},{start:5,end:7}];
 assert.equal(validSegments(clips,12),true);assert.equal(timelineDuration(clips),12);
 assert.deepEqual(timelineSegments(clips).map(c=>[c.start,c.end]),[[0,2],[2,10],[10,12]]);
 assert.deepEqual(sourceAtOutput(clips,2),{index:1,time:0});
 assert.deepEqual(sourceAtOutput(clips,6),{index:1,time:2});
 assert.deepEqual(sourceAtOutput(clips,12),{index:2,time:7});
 assert.equal(outputTime(clips,10),1);assert.equal(outputTime(clips,2),6);
 for(const speed of [0,.2,4.1,NaN])assert.equal(validSegments([{start:0,end:1,speed}],1),false);
});
test('source adjacency uses index hints and trim bounds use source order after reordering',()=>{
 const clips=[{start:4,end:8,speed:2},{start:0,end:4}];
 assert.equal(outputTime(clips,4,0),0);assert.equal(outputTime(clips,4,1),6);
 assert.equal(trimSegment(clips,0,'start',1,10)[0].start,4);
 assert.equal(trimSegment(clips,1,'end',7,10)[1].end,4);
 assert.equal(trimSegment(clips,0,'end',20,10)[0].end,10);
});
test('reordered output clock clamps a hinted clip after slight source-end overshoot',()=>{
 const clips=[{start:5,end:10},{start:0,end:4}];
 assert.equal(outputTime(clips,4.0001,1),9);
});
test('reordered output clock maps an exact source end without a hint',()=>{
 const clips=[{start:5,end:10},{start:0,end:4}];
 assert.equal(outputTime(clips,4),9);
});
test('output clock boundaries retain clip ownership and speed',()=>{
 const clips=[{start:5,end:10,speed:2},{start:0,end:4,speed:.5}];
 assert.equal(outputTime(clips,4.0001,1),10.5);
 assert.equal(outputTime(clips,4),10.5);
 assert.equal(outputTime(clips,6,1),.5);
 assert.equal(outputTime(clips,10,0),2.5);
 assert.equal(outputTime(clips,10.0001,0),2.5);
 assert.equal(outputTime(clips,4.0001),0);
 assert.equal(outputTime(clips,2,99),6.5);
});
test('output clock finds source gaps in source order and clamps only hinted overshoot',()=>{
 const clips=[{start:8,end:10},{start:5,end:7},{start:0,end:4}];
 assert.equal(outputTime(clips,4.5),2);
 assert.equal(outputTime(clips,7.5),0);
 assert.equal(outputTime(clips,10),2);
 assert.equal(outputTime(clips,10.0001),8);
 assert.equal(outputTime(clips,10.0001,0),2);
});
test('split and reorder preserve speed and undo can restore original document without mutation',()=>{
 const original=[{start:0,end:8,speed:2},{start:9,end:12,speed:.5}];
 const split=splitSegment(original,4),reordered=moveSegment(split,2,0);
 assert.deepEqual(reordered,[original[1],{start:0,end:4,speed:2},{start:4,end:8,speed:2}]);
 assert.equal(timelineDuration(reordered),timelineDuration(original));assert.equal(original.length,2);
 assert.equal(segmentSpeed({start:0,end:1}),1);
 assert.strictEqual(moveSegment(original,0,0),original);
});
test('timed effects project onto output order and speed without changing source times',()=>{
 const clips=[{start:8,end:12,speed:2},{start:0,end:4,speed:.5}];
 const result=projectTimedRange(clips,2,10);
 assert.deepEqual(result.map(r=>[r.index,r.start,r.end,r.sourceStart,r.sourceEnd]),[[0,0,1,8,10],[1,6,10,2,4]]);
 assert.deepEqual(projectTimedRange(clips,4,8),[]);
 assert.deepEqual(clips,[{start:8,end:12,speed:2},{start:0,end:4,speed:.5}]);
});

import { filmstripSlots, trimOverlay, removeVideoClip } from '../src/windows/video-trim.js';

test('the filmstrip spans the whole cut even when twelve samples fit in eight cells', () => {
  assert.deepEqual(filmstripSlots({start:0,end:10},10,10),[0,2,3,5,6,8,9,11]);
  assert.deepEqual(filmstripSlots({start:6,end:9,speed:2},10,6),[7,9,10]);
  assert.deepEqual(filmstripSlots({start:9.99,end:10},10,10),[]);
  assert.deepEqual(filmstripSlots({start:0,end:0},0,0),[]);
});

test('dragging a trim edge tracks the original strip until release, including retimed clips', () => {
  const original = {start:2,end:10,speed:2};
  assert.deepEqual(trimOverlay(original,{...original,start:4}),{left:25,right:0});
  assert.deepEqual(trimOverlay(original,{...original,end:6}),{left:0,right:50});
  assert.deepEqual(trimOverlay(original,{...original,start:0}),{left:0,right:0});
});

test('delete never removes the last clip or changes a stale selection', () => {
  const a={start:0,end:1}, b={start:3,end:4}, c={start:5,end:6};
  const single=[a], all=[a,b,c];
  assert.equal(removeVideoClip(single,0),single);
  assert.equal(removeVideoClip(all,-1),all);
  assert.deepEqual(removeVideoClip(all,1),[a,c]);
  assert.deepEqual(all,[a,b,c]);
});

test('a trimmed strip never borrows an excluded frame or repeats a sample', () => {
  assert.deepEqual(filmstripSlots({start:1,end:4},10,6),[1,2,3,4]);
  assert.deepEqual(filmstripSlots({start:6,end:9},10,6),[7,8,9,10]);
  assert.deepEqual(filmstripSlots({start:1.3,end:1.5},10,1),[]);
});
