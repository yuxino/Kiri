#import <AppKit/AppKit.h>
#import <WebKit/WebKit.h>
#import <AVFoundation/AVFoundation.h>
#include <unistd.h>
#include "policy.h"

static NSRunningApplication *orig;
static NSWindow *test;
static WKWebView *page;
static struct Gate gate;
static uint64_t start;
static BOOL armed;
static uint64_t tick(void) {return clock_gettime_nsec_np(CLOCK_MONOTONIC_RAW);}
static enum Owner owner(void) {
 NSRunningApplication *f=NSWorkspace.sharedWorkspace.frontmostApplication;
 if(!f)return UNKNOWN;
 if([f isEqual:orig])return ORIGINAL;
 return [f isEqual:NSRunningApplication.currentApplication]?SELF:OTHER;
}
// Attribution only. The input veto always uses the original launch timestamp.
// The returned labels describe sample time bounds, not the input device or user.
struct SampleBounds { uint64_t before, after; double age; };
static const char *relativeTo(struct SampleBounds b, uint64_t mark) {
 if(!mark)return "not-reached";
 if(b.before<mark || b.after<b.before || !isfinite(b.age) || b.age<=0)return "unknown";
 if(b.age>(b.after-mark)*1e-9)return "before";
 if(b.age<(b.before-mark)*1e-9)return "after";
 return "boundary";
}
static uint64_t readyAt, activeAt;
static struct Reading readState(struct SampleBounds *b) {
 // Only the predicate is kept. No global event tap, key data, identities or idle duration logged.
 struct Reading s={owner(),orig.active,NSApp.active,orig && !orig.terminated,false,true};
 b->before=tick();
 double age=CGEventSourceSecondsSinceLastEventType(kCGEventSourceStateCombinedSessionState,kCGAnyInputEventType);
 b->after=tick();
 b->age=age;
 double elapsed=(b->after-start)*1e-9;
 s.known=isfinite(age)&&age>0;
 s.fresh=s.known && !valid_age(age,elapsed);
 return s;
}
static BOOL requireVisible;
static BOOL displayed(void) {
 return test && test.screen && [test isOnActiveSpace] && !test.miniaturized &&
   (test.occlusionState & NSWindowOcclusionStateVisible) != 0 &&
   NSContainsRect(test.screen.frame, [test convertRectToScreen:[page convertRect:page.bounds toView:nil]]);
}
static void step(enum Event event) {
 if(gate.stage==STOPPED || !armed)return;
 struct SampleBounds b;
 struct Reading s=readState(&b);
 if((event==KEY || gate.stage==KEYED) &&
    (!test || page.window!=test || NSApp.keyWindow!=test || !test.keyWindow || !test.visible))event=UNKEY;
 if(requireVisible && gate.stage==KEYED && (event==SAMPLE || event==FINISH) &&
    !displayed())event=UNSAFE;
 enum Stage prior=gate.stage;
 int action=decide(&gate,event,s);
 if(event!=SAMPLE || gate.rc || gate.stage!=prior)
   fprintf(stdout,"t_ns=%llu phase=%d event=%d owner=%d originalActive=%d selfActive=%d known=%d input=%d action=%d stop=%d\n",
     (unsigned long long)(tick()-start),prior,event,s.owner,s.orig,s.self,s.known,s.fresh||event==INPUT,action,gate.rc);
 if(gate.rc==83)
   fprintf(stdout,"local_event=%d session_veto=%d since_launch=%s since_ready=%s since_active_check=%s\n",
     event==INPUT,s.fresh,relativeTo(b,start),relativeTo(b,readyAt),relativeTo(b,activeAt));
 if(gate.stage==STOPPED) {
   BOOL restore=owner()==SELF && NSApp.active && orig && !orig.terminated;
   [test orderOut:nil];
   if(restore && owner()==SELF && NSApp.active && !orig.terminated)[orig activateWithOptions:0];
   fprintf(stdout,"t_ns=%llu originalFrontNow=%d\n",(unsigned long long)(tick()-start),owner()==ORIGINAL);
   fflush(stdout);
   if(gate.rc)exit(gate.rc);
   return;
 }
 if(action==ASK) {
   readyAt=tick();
   step(SAMPLE); // Recheck after the ready log and before enabling activation.
   gate.stage=ACTIVATING; // The last pre-policy sample still requires the original owner.
   if(![NSApp setActivationPolicy:NSApplicationActivationPolicyAccessory]){step(UNSAFE);return;}
   step(SAMPLE);
   // Changing policy may already have transferred ownership. Never request it twice.
   if(gate.stage==ACTIVATING) {
     if(@available(macOS 14.0,*)){[NSApp activate];}
     else [NSApp activateIgnoringOtherApps:NO];
   }
 } else if(action==SHOW){
   activeAt=tick();
   step(SAMPLE);
   [test makeKeyAndOrderFront:nil];
 } else if(action==FOCUS){
   step(SAMPLE);
   if(![test makeFirstResponder:page]){step(UNSAFE);return;}
   step(SAMPLE);
 }
}
static void sampleLoop(CFRunLoopObserverRef obs,CFRunLoopActivity activity,void *info){step(SAMPLE);}
void install(void) {
 setvbuf(stdout,NULL,_IOLBF,0);
 pid_t token=-1;
 if(fread(&start,sizeof(start),1,stdin)!=1 || fread(&token,sizeof(token),1,stdin)!=1 ||
    start==0 || start>tick() || token<=0)exit(81);
 orig=[NSRunningApplication runningApplicationWithProcessIdentifier:token];
 if(!orig || orig.terminated || !orig.bundleIdentifier.length || [orig isEqual:NSRunningApplication.currentApplication]){printf("t_ns=%llu stop=81\n",(unsigned long long)(tick()-start));exit(81);}
 armed=YES;
 step(SAMPLE);
 fprintf(stdout,"t_ns=%llu armed=1 owner=1 originalActive=1 selfActive=0\n",(unsigned long long)(tick()-start));
 NSNotificationCenter *nc=NSNotificationCenter.defaultCenter;
 NSEventMask mask=NSEventMaskKeyDown|NSEventMaskKeyUp|NSEventMaskFlagsChanged|NSEventMaskLeftMouseDown|NSEventMaskLeftMouseUp|NSEventMaskOtherMouseDown|NSEventMaskOtherMouseUp|NSEventMaskRightMouseDown|NSEventMaskRightMouseUp|NSEventMaskScrollWheel|NSEventMaskMouseMoved|NSEventMaskLeftMouseDragged|NSEventMaskRightMouseDragged|NSEventMaskOtherMouseDragged|NSEventMaskGesture|NSEventMaskBeginGesture|NSEventMaskEndGesture|NSEventMaskMagnify|NSEventMaskSwipe|NSEventMaskRotate|NSEventMaskPressure|NSEventMaskTabletPoint|NSEventMaskSystemDefined;
 if(![NSEvent addLocalMonitorForEventsMatchingMask:mask handler:^NSEvent *(NSEvent *e){step(INPUT);return nil;}])step(UNSAFE);
 [nc addObserverForName:NSWindowDidChangeOcclusionStateNotification object:nil queue:nil usingBlock:^(NSNotification*n){
   if(requireVisible && n.object==test)step(SAMPLE);
 }];
 [nc addObserverForName:NSApplicationDidResignActiveNotification object:nil queue:nil usingBlock:^(NSNotification*n){step(RESIGN);}];
 [nc addObserverForName:NSApplicationDidBecomeActiveNotification object:nil queue:nil usingBlock:^(NSNotification*n){step(ACTIVATE);}];
 [nc addObserverForName:NSWindowDidResignKeyNotification object:nil queue:nil usingBlock:^(NSNotification*n){if(test==n.object)step(UNKEY);}];
 [nc addObserverForName:NSWindowDidBecomeKeyNotification object:nil queue:nil usingBlock:^(NSNotification*n){step(test && test==n.object?KEY:FOREIGN_KEY);}];
 [nc addObserverForName:NSWindowWillBeginSheetNotification object:nil queue:nil usingBlock:^(NSNotification*n){step(UNSAFE);}];
 [nc addObserverForName:NSWindowDidBecomeMainNotification object:nil queue:nil usingBlock:^(NSNotification*n){if(test!=n.object)step(FOREIGN_KEY);}];
 [NSWorkspace.sharedWorkspace.notificationCenter addObserverForName:NSWorkspaceDidDeactivateApplicationNotification object:nil queue:nil usingBlock:^(NSNotification*n){
   NSRunningApplication *a=n.userInfo[NSWorkspaceApplicationKey];
   if(!a || [a isEqual:NSRunningApplication.currentApplication])step(RESIGN);
 }];
 [NSWorkspace.sharedWorkspace.notificationCenter addObserverForName:NSWorkspaceDidActivateApplicationNotification object:nil queue:nil usingBlock:^(NSNotification*n){
   NSRunningApplication *a=n.userInfo[NSWorkspaceApplicationKey];
   if(![a isEqual:orig] && ![a isEqual:NSRunningApplication.currentApplication])step(UNSAFE);
   else if([a isEqual:orig] && gate.stage>=REQUEST)step(RESIGN);
   else if([a isEqual:NSRunningApplication.currentApplication] && owner()!=SELF)step(UNSAFE);
   else step(SAMPLE);
 }];
 CFRunLoopObserverRef obs=CFRunLoopObserverCreate(NULL,kCFRunLoopBeforeSources|kCFRunLoopBeforeWaiting|kCFRunLoopAfterWaiting,true,0,sampleLoop,NULL);
 if(!obs)step(UNSAFE);
 CFRunLoopAddObserver(CFRunLoopGetMain(),obs,kCFRunLoopCommonModes);
 CFRelease(obs);
 dispatch_after(dispatch_time(DISPATCH_TIME_NOW,90*NSEC_PER_SEC),dispatch_get_main_queue(),^{step(TIMEOUT);});
 step(SAMPLE);
}
void guard(void *obj) {
 WKWebView *v=(__bridge WKWebView*)obj;
 if(!v.window || v.window.visible || v.window.keyWindow || v.configuration.websiteDataStore.isPersistent ||
    NSApp.activationPolicy!=NSApplicationActivationPolicyProhibited || test)step(UNSAFE);
 test=v.window;page=v;
 step(SAMPLE);
}
void handoff(void) {
 if(!test || page.window!=test || test.visible || test.keyWindow || page.configuration.websiteDataStore.isPersistent ||
    NSApp.activationPolicy!=NSApplicationActivationPolicyProhibited)step(UNSAFE);
 step(READY);
}
void verify_display(void) {
 if(!NSThread.isMainThread || !armed)_exit(87);
 if(gate.stage!=KEYED){step(UNSAFE);return;}
 requireVisible=YES;
 step(SAMPLE);
 puts("display verified");
}
void finish(void){step(FINISH);}
void silent(const char *path){
 AVURLAsset *a=[AVURLAsset URLAssetWithURL:[NSURL fileURLWithPath:[NSString stringWithUTF8String:path]] options:nil];
 NSUInteger count=[a tracksWithMediaType:AVMediaTypeAudio].count;
 printf("sample audio tracks=%lu\n",(unsigned long)count);fflush(stdout);
 if(count!=0 || [a tracksWithMediaType:AVMediaTypeVideo].count!=1)_exit(94);
}

