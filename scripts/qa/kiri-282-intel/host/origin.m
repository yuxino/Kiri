#import <AppKit/AppKit.h>
#include <stdint.h>
// In-memory comparison only. The anonymous stdin pipe is never a file or a log.
static NSRunningApplication *before;
uint64_t markOrigin(void) {
 @autoreleasepool {
   uint64_t t=clock_gettime_nsec_np(CLOCK_MONOTONIC_RAW);
   before=NSWorkspace.sharedWorkspace.frontmostApplication;
   return before && before.active && !before.terminated && before.bundleIdentifier.length ? t:0;
 }
}
int transientHandle(void) {return before.processIdentifier;}
int sameOrigin(void) {
 @autoreleasepool {
   return !before.terminated && before.active && [before isEqual:NSWorkspace.sharedWorkspace.frontmostApplication];
 }
}
