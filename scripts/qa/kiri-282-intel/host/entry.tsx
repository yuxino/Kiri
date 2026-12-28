import {createRoot} from 'react-dom/client'
import {VideoTrimPlayer} from '../project/src/windows/VideoTrimPlayer'
import {openPreview} from '../project/src/windows/frame-session'
import {ViewerWindow} from '../project/src/windows/ViewerWindow'
import {getCurrentWindow} from '@tauri-apps/api/window'
import {invoke} from '@tauri-apps/api/core'
const id=new URLSearchParams(location.search).get('id')!
const note=(...x)=>invoke('report',{line:x.join(' '),done:false})
let root=createRoot(document.getElementById('root')!)

let exiting=false
async function exit(line) {if(exiting)return;exiting=true;await invoke('report',{line,done:true})}
addEventListener('error',e=>note('error',e.message,e.lineno,e.colno))
addEventListener('unhandledrejection',e=>note('reject',String(e.reason)))
const q=(s:string)=>document.querySelector(s) as any
function inspect() {
 const v=q('video'),canvas=q('.kiri-video-effect-preview')
 return JSON.stringify({rafs,presentations,video:v&&[v.readyState,v.error?.code,v.paused,v.currentTime,v.seeking],canvas:canvas&&[canvas.width,canvas.height],text:document.body.innerText.slice(0,120)})
}
setTimeout(()=>exit('timeout '+inspect()),55000)
const scratch=document.createElement('canvas')
scratch.width=640;scratch.height=360
const ctx=scratch.getContext('2d',{willReadFrequently:true})
const masks=[0x7b6f,0x2492,0x73e7,0x73cf,0x5bc9,0x79cf,0x79ef,0x7249,0x7bef,0x7bcf]
function number(image:any){
 if(!image)return -1
 ctx.clearRect(0,0,640,360)
 ctx.drawImage(image,0,0,640,360)
 let n=0
 const raw=ctx.getImageData(0,0,640,218).data
 for(let k=0;k<5;k++){
  let bits=0
  for(let i=0;i<15;i++)bits=bits*2+Number(raw[4*((96+28*Math.floor(i/3))*640+84+100*k+28*(i%3))]>150)
  const digit=masks.indexOf(bits);if(digit<0)return -1;n=n*10+digit
 }return n
}
import '../project/src/styles/design-system.css'
let rafs=0,presentations=0
let stage='opening'
const frame=()=>new Promise<void>(res=>requestAnimationFrame(()=>{rafs++;res()}))
const clock=()=>Math.round(performance.now()*10)/10
const visible=(el:any)=>el?.isConnected&&el.getBoundingClientRect().width>0&&el.getBoundingClientRect().height>0&&getComputedStyle(el).visibility!=='hidden'&&getComputedStyle(el).display!=='none'
const clear=()=>!q('.kiri-video-surface [role=status]')&&!q('.kiri-video-opening')
const canvas=()=>q('.kiri-video-effect-preview')
function inView(el:any){
 if(!visible(el))return false
 const box=el.getBoundingClientRect()
 if(box.right<=0||box.bottom<=0||box.left>=innerWidth||box.top>=innerHeight)return false
 for(let node=el;node;node=node.parentElement)if(Number(getComputedStyle(node).opacity)===0)return false
 return true
}
function sample(el:any){
 const value=number(el)
 if(value<0){void exit('UNREADABLE '+stage+' '+inspect());throw Error('unreadable sample')}
 return value
}
async function until(fn:()=>any,ms=6500){
 let deadline=performance.now()+ms
 while(!exiting&&!fn()){
   if(performance.now()>deadline)throw Error('no observation '+stage)
   await frame()
 }
 if(exiting)throw Error('closed')
}
const seek=(x:number)=>{
 const slider=q('.kiri-video-ruler-input')
 Object.getOwnPropertyDescriptor(HTMLInputElement.prototype,'value').set.call(slider,String(x))
 slider.dispatchEvent(new Event('input',{bubbles:true}))
}
const openRaf:number[]=[],openPlay:number[]=[],removed:number[]=[]
const ids=(rows:any[])=>rows.map(row=>row[0])
let draws:any[]=[],shown:any[]=[],opening:any[]=[],original:any[]=[]
function collect(list:any[],el:any,time:number,kind:string){
 const f=sample(el)
 if((kind==='draw'||kind==='raf')&&f>=270&&f<360)removed.push(f)
 if(list.at(-1)?.[0]!==f){
  const point=[f,clock(),time]
  list.push(point)
  void note('PIXEL',kind,stage,...point)
 }
 return f
}
const native=CanvasRenderingContext2D.prototype.drawImage
CanvasRenderingContext2D.prototype.drawImage=function(...a:any[]){
 const result=native.apply(this,a)
 if(!exiting&&this.canvas.classList.contains('kiri-video-effect-preview')){
  try { collect(draws,this.canvas,q('.kiri-video-surface>video')?.currentTime,'draw') }
  catch(e){void exit('UNREADABLE edited draw '+String(e))}
 }
 return result
}
let observing=false
function watch(fromRaf=false){
 if(exiting||!observing)return
 try{
  if(document.visibilityState!=='visible'||!document.hasFocus()){
    void exit('lost focus');return
  }
  if(fromRaf&&stage==='original'){
    const raw=q('.kiri-video-surface [role=status] video')
    if(raw&&!raw.paused&&raw.readyState>=2&&inView(raw))collect(original,raw,raw.currentTime,'video')
  }
  let v=q('.kiri-video-surface>video')
  if(v&&v.readyState>=2&&visible(v)&&clear()&&document.visibilityState==='visible'){
   if(stage==='opening'&&v.duration===18&&!canvas()&&inView(v)){
     const pixel=collect(opening,v,v.currentTime,'open')
     if(fromRaf&&openRaf.at(-1)!==pixel)openRaf.push(pixel)
   }
   if(stage!=='opening'&&inView(canvas())&&draws.length)collect(shown,canvas(),v.currentTime,'raf')
  }
 }catch(e){void exit('UNREADABLE '+stage+' '+String(e))}
}
new MutationObserver(()=>{if(stage==='opening')watch()}).observe(document.body,{subtree:true,childList:true})
document.addEventListener('play',e=>{
 if(exiting)return
 if(stage==='opening'){
   watch()
   const v=q('.kiri-video-surface>video')
   openPlay.push(v===e.target&&v.readyState>=2&&inView(v)&&clear()&&!canvas()?sample(v):-1)
 }
 void note('play',stage,clock(),(e.target as any).currentTime,'lastPaint',draws.at(-1)?.[0])
},true)
async function monitor(){
 while(!exiting){await frame();watch(true)}
}
async function change(){
 const v=q('.kiri-video-surface>video')
 const version=new URL(v.src).searchParams.get('v')
 if(!version)throw Error('missing version')
 stage='change'
 root.unmount()
 await invoke('close_video_preview',{version})
 root=createRoot(document.getElementById('root')!)
}
const surface=()=>q('.kiri-video-surface>video')
async function main(){
 const w=getCurrentWindow()
 if(w.label!=='viewer-'+id)throw Error('owner')
 // One deadline covers handoff, hidden frames and the native focus checks.
 const deadline=performance.now()+3200
 let timer!:number, pendingFrame:number|undefined
 const timeout=new Promise<never>((_,reject)=>{
   timer=window.setTimeout(()=>reject(Error('focus timeout')),3200)
 })
 const focused=()=>document.visibilityState==='visible'&&document.hasFocus()
 function checkFocus(requireFocus=true){
   if(exiting)throw Error('closed')
   if(requireFocus&&!focused())throw Error('lost focus')
   if(!(performance.now()<deadline))throw Error('focus timeout')
 }
 try{
   await Promise.race([invoke('prepared'),timeout])
   checkFocus(false)
   while(!focused()){
     const next=new Promise<void>(resolve=>{
       pendingFrame=requestAnimationFrame(()=>{pendingFrame=undefined;rafs++;resolve()})
     })
     await Promise.race([next,timeout])
     checkFocus(false)
   }
   checkFocus()
   if(!await Promise.race([w.isVisible(),timeout]))throw Error('not visible')
   checkFocus()
   if(!await Promise.race([w.isFocused(),timeout]))throw Error('not focused')
   checkFocus()
   await Promise.race([invoke('verify_visible'),timeout])
   checkFocus()
   await Promise.race([note('visible focused',document.visibilityState,document.hasFocus(),clock()),timeout])
 }finally{
   window.clearTimeout(timer)
   if(pendingFrame!==undefined)cancelAnimationFrame(pendingFrame)
 }
 // A delayed timer must never let a late frame or IPC reply start the test.
 checkFocus()
 for(const event of ['blur','pagehide','visibilitychange']){
   window.addEventListener(event,()=>{if(!exiting&&(event!=='visibilitychange'||!focused()))void exit('lost focus')})
 }
 observing=true
 void monitor()
 root.render(<ViewerWindow id={id}/>)
 await until(()=>surface()?.readyState>=2&&visible(surface())&&clear()&&surface().duration===18)
 await until(()=>opening.length>=6&&openRaf.length>=6)
 const openIds=ids(opening)
 await note('opening result',JSON.stringify(opening))
 await change()
 await invoke('switch_sample')
 stage='restore'
 root.render(<ViewerWindow id={id}/>)
 await until(()=>surface()?.duration===24&&surface().paused&&!surface().seeking&&clear()&&visible(canvas())&&shown.length)
 let v=surface()
 await note('restore',sample(canvas()),v.currentTime,'firstShown',shown[0][0])
 const restored={pixels:ids(shown), final:sample(canvas()), time:v.currentTime}
 stage='seek'
 seek(5.5)
 await until(()=>!v.seeking&&clear()&&Math.abs(v.currentTime-8.5)<.001&&draws.length>=2)
 await frame()
 await note('start crossing',sample(canvas()),v.currentTime)
 const seekEnd={draw:draws.at(-1)?.[0], raf:shown.at(-1)?.[0], time:v.currentTime}
 stage='play';draws=[];shown=[]
 q('.kiri-video-edit-tools button').click()
 await until(()=>v.currentTime>12.5&&shown.length&&shown.at(-1)?.[0]>=375&&draws.at(-1)?.[0]>=375)
 if(!v.paused)q('.kiri-video-edit-tools button').click()
 await note('cross draws',JSON.stringify(draws))
 await note('cross visible raf',JSON.stringify(shown))
 const crossing={draw:ids(draws),raf:ids(shown),paused:v.paused}
 await change()
 stage='limited-start';draws=[];shown=[]
 Object.defineProperty(HTMLVideoElement.prototype,'requestVideoFrameCallback',{value:undefined})
 Object.defineProperty(HTMLVideoElement.prototype,'cancelVideoFrameCallback',{value:undefined})
 const mediaOnly=await openPreview(id)
 if(!mediaOnly)throw Error('missing fixture')
 const caps={videoEditing:true,videoSpeedEditing:true,videoEffectsEditing:true,videoAnnotationsEditing:true,videoExportPresets:true}
 root.render(<VideoTrimPlayer id={id} src={mediaOnly.src} capabilities={caps} editable={true}
   onClosePreparationChange={()=>{}} onClose={()=>{}} onError={()=>exit('media-error')}/>)
 const action=()=>q('.kiri-video-surface [role=status] button')
 const raw=()=>q('.kiri-video-surface [role=status] video')
 const clips=()=>JSON.stringify([...document.querySelectorAll('.kiri-video-clip-select')].map(x=>x.getAttribute('aria-label')))
 const ready=()=>!!q('.kiri-video-export>button:not(:disabled)')
 await until(()=>action()&&surface()?.readyState>=2&&!surface().seeking)
 v=surface()
 if(raw()||!v.paused||v.currentTime!==13||draws.length)throw Error('unexpected auto reveal')
 seek(6.015)
 await until(()=>action()&&!v.seeking&&Math.abs(v.currentTime-12.015)<.001)
 const time=v.currentTime, before=clips()
 if(raw()||!v.paused||draws.length)throw Error('unexpected original')
 await note('limited choice',action().innerText,time,before)
 stage='original'
 action().click()
 await until(()=>raw()&&visible(raw())&&raw().readyState>=2)
 const rawPlayer=raw()
 if(!rawPlayer.controls||rawPlayer===v)throw Error('not independent')
 await until(()=>original.length>=8&&rawPlayer.currentTime>=0.65,4500)
 const rawTime=rawPlayer.currentTime
 await note('original pixels',JSON.stringify(original))
 if(!v.paused||v.currentTime!==time||draws.length)throw Error('draft disturbed')
 stage='return'
 action().click()
 await until(()=>!raw()&&action()&&ready())
 await note('back',v.currentTime,clips(),'unchanged',clips()===before&&v.currentTime===time&&v.paused,'export',ready())
 if(clips()!==before||v.currentTime!==time||!v.paused||JSON.parse(before).length!==2)throw Error('changed draft')
 await note('proof', JSON.stringify({openIds,openRaf,openPlay,restored,seekEnd,crossing,removed,
   raw:ids(original),rawTime,rawIndependent:rawPlayer!==v,back:v.currentTime,
   unchanged:v.paused&&clips()===before&&JSON.parse(before).length===2,canExport:ready()}))
 root.unmount();mediaOnly.close()
 await exit('sequence ended')
}
main().catch(e=>exit('stopped '+stage+' '+String(e)+' '+inspect()))
