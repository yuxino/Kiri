// Only called with the private COW snapshot used for this viewer's byte ranges.
// No AppKit, audio or independently resolved library paths.
#import <Foundation/Foundation.h>
#import <AVFoundation/AVFoundation.h>
#import <CoreMedia/CoreMedia.h>
#import <CoreVideo/CoreVideo.h>
#include <stdio.h>
#include <stdlib.h>
#include <math.h>
#define CHECK(x, why) do { if (!(x)) return false; } while(0)
@interface KiriFrameTask : NSObject
@property(nonatomic) BOOL cancelled;
@property(nonatomic,strong) AVAssetReader *reader;
@end
@implementation KiriFrameTask
@end
void *kiri_frame_new(void) {
    return (__bridge_retained void *)[KiriFrameTask new];
}
void kiri_frame_free(void *ptr) { @autoreleasepool {
    KiriFrameTask *task=(__bridge_transfer KiriFrameTask *)ptr;
    (void)task;
}}
void kiri_frame_cancel(void *ptr) { @autoreleasepool {
    KiriFrameTask *task=(__bridge KiriFrameTask *)ptr;
    AVAssetReader *reader;
    @synchronized(task){ task.cancelled=YES; reader=task.reader; task.reader=nil; }
    // Never block the UI or hold the session mutex waiting for a decoder.
    if (reader) dispatch_async(dispatch_get_global_queue(QOS_CLASS_USER_INITIATED,0),^{ [reader cancelReading]; });
}}
typedef bool (*KiriWriteFrame)(void *, int64_t,int32_t,int64_t,int32_t,uint32_t,uint32_t,size_t,const uint8_t *);
static BOOL valid(CMTime t) { return CMTIME_IS_NUMERIC(t) && t.epoch==0 && t.timescale>0; }
static BOOL contains(CMTime a,CMTime b,CMTime t) {
    return valid(a)&&valid(b)&&CMTimeCompare(a,t)<=0 && CMTimeCompare(t,b)<0;
}
static bool read_frame(NSURL *url, CMTime target,KiriFrameTask *task,KiriWriteFrame writeFrame,void *context) {
    @synchronized(task){ CHECK(!task.cancelled,"cancelled"); }
    AVURLAsset *asset=[AVURLAsset URLAssetWithURL:url options:@{AVURLAssetPreferPreciseDurationAndTimingKey:@YES}];
#pragma clang diagnostic push
#pragma clang diagnostic ignored "-Wdeprecated-declarations"
    NSArray *tracks=[asset tracksWithMediaType:AVMediaTypeVideo];
#pragma clang diagnostic pop
    CHECK(tracks.count==1&&asset.providesPreciseDurationAndTiming,"no single precise track");
    AVAssetTrack *track=tracks.firstObject;
    CHECK(track.enabled && track.canProvideSampleCursors && !asset.hasProtectedContent,"unsupported track");
    CHECK(CGAffineTransformIsIdentity(track.preferredTransform),"transform unsupported");
    CHECK(CMTimeRangeContainsTime(track.timeRange,target)&&CMTimeCompare(target,asset.duration)<0,"outside track");
#pragma clang diagnostic push
#pragma clang diagnostic ignored "-Wdeprecated-declarations"
    AVAssetTrackSegment *segment=[track segmentForTrackTime:target];
#pragma clang diagnostic pop
    CHECK(segment&&!segment.empty,"empty edit");
    CMTimeRange edit=segment.timeMapping.target;
    CHECK(CMTimeRangeContainsTime(edit,target),"outside edit");
    AVSampleCursor *cursor=[track makeSampleCursorWithPresentationTimeStamp:target];
    CHECK(cursor,"no cursor");
    CMTime pts=cursor.presentationTimeStamp,dts=cursor.decodeTimeStamp,span=cursor.currentSampleDuration;
    CHECK(valid(pts)&&CMTimeCompare(pts,target)<=0&&CMTimeRangeContainsTime(edit,pts),"invalid sample start");
    // Use a decode span only when both adjacent presentation and decode
    // boundaries agree, there is no reordering, and the edit has unit rate.
    CHECK(CMTimeCompare(segment.timeMapping.source.duration,edit.duration)==0,"retimed edit");
    CHECK(valid(dts)&&valid(span)&&CMTimeCompare(pts,dts)==0&&CMTimeCompare(span,kCMTimeZero)>0,"unproven time mapping");
    CHECK(![cursor samplesWithEarlierDecodeTimeStampsMayHaveLaterPresentationTimeStampsThanCursor:cursor]&&
          ![cursor samplesWithLaterDecodeTimeStampsMayHaveEarlierPresentationTimeStampsThanCursor:cursor],"reordering possible");
    AVSampleCursor *previous=[cursor copy];
    if([previous stepInPresentationOrderByCount:-1]==-1) {
        CHECK(CMTimeCompare(previous.presentationTimeStamp,pts)<0,"duplicate timestamp");
    }
    AVSampleCursor *decodedNext=[cursor copy];
    int64_t advanced=[decodedNext stepInDecodeOrderByCount:1];
    CMTime limit=CMTimeMinimum(CMTimeRangeGetEnd(edit),CMTimeRangeGetEnd(track.timeRange));
    if([cursor stepInPresentationOrderByCount:1]==1) {
        CMTime next=cursor.presentationTimeStamp;
        CHECK(valid(next)&&CMTimeCompare(next,pts)>0,"invalid PTS order");
        CHECK(advanced==1&&[cursor comparePositionInDecodeOrderWithPositionOfCursor:decodedNext]==NSOrderedSame,"reordered neighbor");
        CHECK(CMTimeCompare(cursor.decodeTimeStamp,next)==0&&CMTimeCompare(CMTimeAdd(pts,span),next)==0,"noncontiguous interval");
        limit=CMTimeMinimum(limit,next);
    }
    else CHECK(advanced==0&&CMTimeCompare(CMTimeAdd(pts,span),limit)==0,"unverified tail");
    CHECK(contains(pts,limit,target),"outside presentation bounds");
    AVAssetReader *reader=[[AVAssetReader alloc]initWithAsset:asset error:nil];
    AVAssetReaderTrackOutput *output=[AVAssetReaderTrackOutput assetReaderTrackOutputWithTrack:track outputSettings:@{(id)kCVPixelBufferPixelFormatTypeKey:@(kCVPixelFormatType_32BGRA)}];
    output.alwaysCopiesSampleData=NO;
    CHECK([reader canAddOutput:output],"no output");
    [reader addOutput:output];
    reader.timeRange=CMTimeRangeFromTimeToTime(pts,asset.duration);
    @synchronized(task){ CHECK(!task.cancelled,"cancelled"); }
    CHECK([reader startReading],"reader failed");
    // Only one path can take the active reader. Cancelling it independently
    // from both the user request and the worker's finally block can trap in
    // AVFoundation's observer cleanup. Publish it only across blocking I/O.
    BOOL canRead;
    @synchronized(task){
        canRead=!task.cancelled;
        if(canRead)task.reader=reader;
    }
    if(!canRead){ [reader cancelReading]; return false; }
    CMSampleBufferRef sb=NULL;
    BOOL finishHere=NO;
    @try { sb=[output copyNextSampleBuffer]; }
    @finally {
        @synchronized(task){
            finishHere=task.reader!=nil;
            task.reader=nil;
        }
        if(finishHere)[reader cancelReading];
    }
    CHECK(sb,"no image sample");
    bool ok=false;
    @try {
        @synchronized(task){ CHECK(!task.cancelled,"cancelled"); }
        CHECK(CMSampleBufferGetNumSamples(sb)==1 && CMSampleBufferDataIsReady(sb),"not one ready sample");
        CMTime actual=CMSampleBufferGetPresentationTimeStamp(sb), start=CMSampleBufferGetOutputPresentationTimeStamp(sb);
        CMTime duration=CMSampleBufferGetOutputDuration(sb);
        CHECK(valid(actual)&&valid(start)&&CMTimeCompare(actual,pts)==0&&CMTimeCompare(start,pts)==0,"mismatched decoded sample");
        CMTime end=limit;
        if(valid(duration)){
            CHECK(CMTimeCompare(duration,kCMTimeZero)>0,"empty display duration");
            end=CMTimeMinimum(end,CMTimeAdd(start,duration));
        }
        CHECK(contains(start,end,target),"target in gap");
        CVPixelBufferRef image=CMSampleBufferGetImageBuffer(sb);
        CHECK(image&&CVPixelBufferGetPixelFormatType(image)==kCVPixelFormatType_32BGRA,"unexpected pixels");
        size_t w=CVPixelBufferGetWidth(image),h=CVPixelBufferGetHeight(image),row=CVPixelBufferGetBytesPerRow(image);
        CHECK(w&&h&&w<=4096&&h<=4096&&w*4<=row,"unsupported dimensions");
        CHECK(CVPixelBufferLockBaseAddress(image,kCVPixelBufferLock_ReadOnly)==kCVReturnSuccess,"no pixel access");
        const unsigned char *p=CVPixelBufferGetBaseAddress(image);
        if(p)ok=writeFrame(context,start.value,start.timescale,end.value,end.timescale,(uint32_t)w,(uint32_t)h,row,p);
        CVPixelBufferUnlockBaseAddress(image,kCVPixelBufferLock_ReadOnly);
    } @finally {
        CFRelease(sb);
    }
    @synchronized(task){ return ok && !task.cancelled; }
}
bool kiri_frame_read(void *ptr, const char *privatePath, int64_t targetUs,KiriWriteFrame deliver,void *context) {
    @autoreleasepool {
        KiriFrameTask *task=(__bridge KiriFrameTask *)ptr;
        @try {
            NSString *path=[[NSFileManager defaultManager] stringWithFileSystemRepresentation:privatePath length:strlen(privatePath)];
            return read_frame([NSURL fileURLWithPath:path], CMTimeMake(targetUs,1000000),task,deliver,context);
        } @catch(NSException *e) { return false; }
        @finally { @synchronized(task){ task.reader=nil; } }
    }
}
