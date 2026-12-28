#![allow(dead_code,unused_imports)]
use std::{sync::{Mutex,Arc,atomic::{AtomicBool,AtomicUsize,Ordering}},io::{Read,Write,BufRead,Seek,SeekFrom},path::PathBuf};
use uuid::Uuid;
use tauri::{Manager,WebviewWindow,AppHandle,WebviewWindowBuilder,WebviewUrl};
use tauri::http::{Request,Response,StatusCode,Method};
use serde_json::{json,Value};
#[path="../project/src-tauri/src/frame_core.rs"] mod frame_core;
#[path="../project/src-tauri/src/preview_commands.rs"] mod preview_commands;
include!("catalog.rs");
const MEDIA_RANGE_MAX_BYTES:u64=1024*1024;
include!("production-range.rs");
include!("protocol-path.rs");
fn not_found()->Response<Vec<u8>>{Response::builder().status(404).body(vec![]).unwrap()}
fn serve(app:&tauri::AppHandle,_viewer:&str,request:&Request<Vec<u8>>)->Response<Vec<u8>>{
    let state=app.state::<state::AppState>();
    let uri=request.uri();
    let Some(protocol_route)=protocol_route(uri.host(),uri.path()) else{return not_found()};
    let route=protocol_route.route.as_str();
    let path=protocol_route.path;
    include!("protocol-branch.rs")
}
struct Fixture(String,Mutex<Value>,PathBuf,Value);
#[tauri::command]
fn switch_sample(window:WebviewWindow,f:tauri::State<'_,Fixture>, state:tauri::State<'_,state::AppState>){
 assert_eq!(window.label(),format!("viewer-{}",f.0));
 preview_commands::retire(window.label(),None);
 let mut cat=state.library.lock().unwrap();
 cat.a.path=f.2.clone();
 *f.1.lock().unwrap()=f.3.clone();
 println!("change isolated catalogue to 24s after unmount");
}
#[tauri::command]
fn get_asset(f:tauri::State<'_,Fixture>,id:String)->Result<Value,()>{
 if id!=f.0{return Err(())} Ok(json!({"id":id,"kind":"video","trashedAt":null}))
}
#[tauri::command]
fn platform_capabilities()->Value{json!({"videoEditing":true,"videoSpeedEditing":true,"videoEffectsEditing":true,"videoAnnotationsEditing":true,"videoExportPresets":true})}
#[tauri::command]
fn load_video_project(f:tauri::State<'_,Fixture>,id:String)->Result<Value,()>{
 if id!=f.0{return Err(())} println!("load existing project fixture {}",id);Ok(f.1.lock().unwrap().clone())
}
#[tauri::command]
fn save_video_project(f:tauri::State<'_,Fixture>,id:String,project:Value,revision:String)->Result<Value,()>{
 if id!=f.0{return Err(())} println!("in-memory save cursor={} clips={}",project["playhead"],project["edit"]["segments"]); Ok(json!({"state":"valid","revision":revision,"project":project}))
}
static COUNT:AtomicUsize=AtomicUsize::new(0);
static DONE:AtomicBool=AtomicBool::new(false);
extern "C"{fn finish();fn verify_display();fn handoff();fn install();fn guard(v:*mut std::ffi::c_void);fn silent(path:*const std::ffi::c_char);}
#[tauri::command]
fn report(window:WebviewWindow,line:String,done:bool){
 assert!(window.label().starts_with("viewer-"));
 println!("WK {}",line);
 if done&&!DONE.swap(true,Ordering::SeqCst){
   
   let w=window.clone();
   window.run_on_main_thread(move||{unsafe{finish()};w.destroy().unwrap()}).unwrap();
 }
}
#[tauri::command]
async fn verify_visible(window: WebviewWindow) -> Result<(), ()> {
 let (tx, rx) = std::sync::mpsc::sync_channel(1);
 window.run_on_main_thread(move || {
     unsafe { verify_display() };
     let _ = tx.send(());
 }).map_err(|_| ())?;
 rx.recv_timeout(std::time::Duration::from_millis(3200)).map_err(|_| ())
}
#[tauri::command]
fn prepared(window:WebviewWindow, f:tauri::State<'_,Fixture>) {
 assert_eq!(window.label(),format!("viewer-{}",f.0));
 window.run_on_main_thread(||unsafe{handoff()}).unwrap();
}
fn main(){
 let args:Vec<_>=std::env::args().collect();
 let id=args[1].clone();let label=format!("viewer-{id}");
 let limited=args.get(4).is_some_and(|s|s=="limited");let path=PathBuf::from(&args[2]);
 unsafe{silent(std::ffi::CString::new(args[2].as_bytes()).unwrap().as_ptr())}
 unsafe{silent(std::ffi::CString::new(args[5].as_bytes()).unwrap().as_ptr())}
 let data:Value=serde_json::from_str(&args[3]).unwrap();
 let asset=state::Asset{id:id.parse().unwrap(),path,kind:core::asset::CaptureKind::Video,trashed_at:None};
 let appstate=state::AppState{library:Mutex::new(state::Catalog{a:asset})};
 let mut host=tauri::Builder::default().enable_macos_default_menu(false)
  .manage(appstate).manage(Fixture(id.clone(),Mutex::new(data),args[5].clone().into(),serde_json::from_str(&args[6]).unwrap()))
  .register_asynchronous_uri_scheme_protocol("kiri",|ctx,request,responder|{
    let app=ctx.app_handle().clone();let viewer=ctx.webview_label().to_owned();
    std::mem::drop(tauri::async_runtime::spawn_blocking(move||{
      let res=serve(&app,&viewer,&request);
      let count=COUNT.fetch_add(1,Ordering::SeqCst);
      if count<4||res.status()!=206{println!("Range {} {:?} {} {:?} owner={} {}",request.method(),request.headers().get("range"),res.status(),res.headers().get("content-range"),viewer,request.uri());}
      responder.respond(res);
    }));
  })
  .invoke_handler({
    fn bind(b:impl Fn(tauri::ipc::Invoke<tauri::Wry>)->bool)->impl Fn(tauri::ipc::Invoke<tauri::Wry>)->bool {b}
    let call=bind(tauri::generate_handler![verify_visible,prepared,switch_sample,get_asset,platform_capabilities,load_video_project,save_video_project,report,preview_commands::open_video_preview,preview_commands::read_preview_frame,preview_commands::cancel_preview_frame,preview_commands::close_video_preview]);
    move |i:tauri::ipc::Invoke<tauri::Wry>|{
      if i.message.command().contains("preview"){println!("invoke {} {} {:?}",i.message.webview().label(),i.message.command(),i.message.payload());}
      call(i)
    }
  })
  .setup(move |app|{
    let w=WebviewWindowBuilder::new(app,&label,WebviewUrl::App(format!("index.html?id={id}&limited={limited}").into()))
      .visible(false).focused(false).focusable(true).center().title("Kiri · 282 · Video preview test").incognito(true).inner_size(1060.,720.)
      .background_throttling(tauri_utils::config::BackgroundThrottlingPolicy::Disabled).build()?;
    assert!(!w.is_visible()?&&!w.is_focused()?);
    w.with_webview(|v|unsafe{guard(v.inner().cast())})?;
    w.on_window_event(move|e|match e{
      tauri::WindowEvent::Focused(v)=>println!("focus={}",v),
      tauri::WindowEvent::Destroyed=>{preview_commands::retire(&label,None); println!("destroyed, revoked owner, range calls={}",COUNT.load(Ordering::SeqCst));}
      _=>()
    });
    Ok(())
  }).build(tauri::generate_context!()).unwrap();
 host.set_activation_policy(tauri::ActivationPolicy::Prohibited);
 unsafe{install();}
 host.run(|_,event|if matches!(event,tauri::RunEvent::Exit){preview_commands::retire_all();println!("Exit done={}",DONE.load(Ordering::SeqCst));});
}

