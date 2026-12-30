export const MIN_CLIP = 0.05;
export const MAX_CLIPS = 128;
export function segmentSpeed(segment) { return segment.speed ?? 1; }
export function validVideoRange(start, end, duration) {
  return [start, end, duration].every(Number.isFinite) && duration > 0 && start >= 0 && end > start && end <= duration;
}
export function validSegments(segments, duration) {
  if (!segments.length || segments.length > MAX_CLIPS || !segments.every(s => validVideoRange(s.start,s.end,duration) && Number.isFinite(segmentSpeed(s)) && segmentSpeed(s)>=.25 && segmentSpeed(s)<=4)) return false;
  const sorted=[...segments].sort((a,b)=>a.start-b.start);
  return sorted.every((s,i)=>i===0 || s.start>=sorted[i-1].end);
}
export function videoTimeLabel(seconds) {
  if (!Number.isFinite(seconds) || seconds < 0) return "—";
  const tenths=Math.round(seconds*10);
  return `${Math.floor(tenths/600)}:${String(Math.floor(tenths/10)%60).padStart(2,"0")}.${tenths%10}`;
}
export function splitSegment(segments,time) {
  if (!Number.isFinite(time)||segments.length>=MAX_CLIPS)return segments;
  const index=segments.findIndex(s=>time>=s.start+MIN_CLIP && time<=s.end-MIN_CLIP);
  if(index<0)return segments;
  const current=segments[index];
  return [...segments.slice(0,index),{...current,end:time},{...current,start:time},...segments.slice(index+1)];
}
export function trimSegment(segments,index,edge,value,duration) {
  if(!Number.isFinite(value)||!segments[index])return segments;
  const segment=segments[index],minimum=Math.min(MIN_CLIP,segment.end-segment.start);
  const others=segments.filter((_,i)=>i!==index);
  const previousEnd=Math.max(0,...others.filter(s=>s.end<=segment.start).map(s=>s.end));
  const nextStart=Math.min(duration,...others.filter(s=>s.start>=segment.end).map(s=>s.start));
  const low=edge==='start'?previousEnd:segment.start+minimum;
  const high=edge==='start'?segment.end-minimum:nextStart;
  return segments.map((s,i)=>i===index?{...s,[edge]:Math.min(high,Math.max(low,value))}:s);
}
export function moveSegment(segments,from,to) {
  if(from===to||!segments[from]||to<0||to>=segments.length)return segments;
  const result=segments.slice(),[segment]=result.splice(from,1);result.splice(to,0,segment);return result;
}
export function timelineSegments(segments) {
  let offset=0;
  return segments.map((segment,index)=>{const start=offset;offset+=(segment.end-segment.start)/segmentSpeed(segment);return {segment,index,start,end:offset};});
}
export function timelineDuration(segments) {return segments.reduce((sum,s)=>sum+(s.end-s.start)/segmentSpeed(s),0);}
export function sourceAtOutput(segments,time) {
  const timeline=timelineSegments(segments);if(!timeline.length||!Number.isFinite(time))return null;
  const entry=timeline.find(s=>time<s.end);
  if(!entry){
    // Subtracting a fractional output offset can round just below the
    // exclusive source end. Return the stored boundary at the ruler limit.
    const last=timeline[timeline.length-1];
    return {index:last.index,time:last.segment.end};
  }
  return {index:entry.index,time:Math.min(entry.segment.end,entry.segment.start+Math.max(0,time-entry.start)*segmentSpeed(entry.segment))};
}
export function outputTime(segments,sourceTime,indexHint=-1) {
  const timeline=timelineSegments(segments);
  const hinted=timeline.find(s=>s.index===indexHint);
  // Actual clip matches win over a stale hint; unmatched overshoot stays on the hinted clip.
  const entry=(hinted&&sourceTime>=hinted.segment.start&&sourceTime<=hinted.segment.end?hinted:undefined)
    ??timeline.find(s=>sourceTime>=s.segment.start&&sourceTime<s.segment.end)
    ??timeline.find(s=>sourceTime===s.segment.end)
    ??(hinted&&sourceTime>hinted.segment.end?hinted:undefined);
  if(entry)return entry.start+Math.max(0,Math.min(sourceTime,entry.segment.end)-entry.segment.start)/segmentSpeed(entry.segment);
  const next=[...timeline].sort((a,b)=>a.segment.start-b.segment.start).find(s=>s.segment.start>sourceTime);return next?.start??timelineDuration(segments);
}
// Used for source-based effect editing; ordered playback tracks its clip index explicitly.
export function nextPlayableTime(segments,time) {
  const inside=segments.find(s=>time>=s.start&&time<s.end-.001);if(inside)return time;
  return [...segments].sort((a,b)=>a.start-b.start).find(s=>s.start>time)?.start??null;
}
export function deletedRanges(segments,duration) {
  const gaps=[];let previous=0;
  for(const s of [...segments].sort((a,b)=>a.start-b.start)){if(s.start>previous)gaps.push({start:previous,end:s.start});previous=s.end;}
  if(previous<duration)gaps.push({start:previous,end:duration});return gaps;
}
export function projectTimedRange(segments,start,end) {
  return timelineSegments(segments).flatMap(entry=>{
    const sourceStart=Math.max(start,entry.segment.start),sourceEnd=Math.min(end,entry.segment.end);
    if(sourceEnd<=sourceStart)return [];
    const speed=segmentSpeed(entry.segment);
    return [{index:entry.index,start:entry.start+(sourceStart-entry.segment.start)/speed,end:entry.start+(sourceEnd-entry.segment.start)/speed,sourceStart,sourceEnd,speed,clipStart:entry.start,clipEnd:entry.end}];
  });
}

// Decoder samples and visible cells have different counts. Use cell centres in
// output order and map back into the original recording, even during loading.
export const VIDEO_SAMPLE_COUNT = 12;
export function filmstripSlots(clip,duration,total) {
  if (!(duration>0 && total>0 && clip.end>clip.start)) return [];
  const span=clip.end-clip.start;
  const count=Math.min(8,Math.max(1,Math.ceil(span/segmentSpeed(clip)/total*VIDEO_SAMPLE_COUNT)));
  // Never use a thumbnail from the discarded side of a cut. A very short
  // clip without a decoded sample keeps its numbered lane and live preview.
  // Compare the same timestamps as useVideoThumbnails. Inverting the
  // formula can round an exact cut into the preceding half-open interval.
  const sampleTime=i=>Math.min(duration-Math.min(.001,duration/2),duration*(i+.5)/VIDEO_SAMPLE_COUNT);
  let first=0;
  while(first<VIDEO_SAMPLE_COUNT && sampleTime(first)<clip.start)first++;
  let limit=first;
  while(limit<VIDEO_SAMPLE_COUNT && sampleTime(limit)<clip.end)limit++;
  if(limit<=first)return [];
  const cells=Math.min(count,limit-first);
  return Array.from({length:cells},(_,i)=>first+Math.floor((i+.5)*(limit-first)/cells));
}

export function trimOverlay(original,current) {
  const scale=100/(original.end-original.start);
  return {left:Math.max(0,(current.start-original.start)*scale),right:Math.max(0,(original.end-current.end)*scale)};
}

export function removeVideoClip(segments,index) {
  if(segments.length<=1||!segments[index])return segments;
  return segments.filter((_,i)=>i!==index);
}
