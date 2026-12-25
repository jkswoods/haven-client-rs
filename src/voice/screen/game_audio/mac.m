// ScreenCaptureKit is already required by the system screen picker.
// This second, audio-only stream explicitly includes one running app.
#import <AppKit/AppKit.h>
#import <ScreenCaptureKit/ScreenCaptureKit.h>
#import <CoreMedia/CoreMedia.h>
#import <os/lock.h>
#import <stdatomic.h>

typedef struct { uint32_t pid; uint64_t instance; char label[256]; } Row;
static uint64_t launched(NSRunningApplication *app) {
    return (uint64_t)(app.launchDate.timeIntervalSince1970 * 1000000);
}

uint32_t haven_apps(Row *rows, uint32_t capacity) {
    @autoreleasepool {
        uint32_t n = 0;
        for (NSRunningApplication *app in NSWorkspace.sharedWorkspace.runningApplications) {
            if (n == capacity) break;
            if (app.activationPolicy != NSApplicationActivationPolicyRegular ||
                app.processIdentifier <= 0 || app.processIdentifier == getpid() ||
                app.terminated || !app.launchDate || !app.localizedName.length) continue;
            rows[n].pid = app.processIdentifier;
            rows[n].instance = launched(app);
            if ([app.localizedName getCString:rows[n].label maxLength:256 encoding:NSUTF8StringEncoding]) n++;
        }
        return n;
    }
}

API_AVAILABLE(macos(14.0))
@interface HavenAppSound : NSObject <SCStreamOutput, SCStreamDelegate> {
@public
    os_unfair_lock lock;
    float ring[5760];
    size_t readAt, count;
    atomic_bool ended;
}
@property (strong) SCStream *stream;
@property (strong) NSRunningApplication *app;
@end

@implementation HavenAppSound
- (void)stream:(SCStream *)stream didStopWithError:(NSError *)error {
    atomic_store(&ended, true);
}
- (void)stream:(SCStream *)stream didOutputSampleBuffer:(CMSampleBufferRef)buffer ofType:(SCStreamOutputType)type {
    if (type != SCStreamOutputTypeAudio || atomic_load(&ended) || !CMSampleBufferDataIsReady(buffer)) return;
    const AudioStreamBasicDescription *fmt = CMAudioFormatDescriptionGetStreamBasicDescription(CMSampleBufferGetFormatDescription(buffer));
    if (!fmt || fmt->mFormatID != kAudioFormatLinearPCM || fmt->mChannelsPerFrame != 1 ||
        fmt->mSampleRate != 48000 || fmt->mBitsPerChannel != 32 || !(fmt->mFormatFlags & kAudioFormatFlagIsFloat)) {
        atomic_store(&ended,true);
        return;
    }
    AudioBufferList list = {0};
    CMBlockBufferRef block = NULL;
    OSStatus status = CMSampleBufferGetAudioBufferListWithRetainedBlockBuffer(buffer, NULL, &list, sizeof(list),
        kCFAllocatorDefault, kCFAllocatorDefault, 0, &block);
    if (!status && list.mNumberBuffers == 1 && list.mBuffers[0].mData && os_unfair_lock_trylock(&lock)) {
        const float *p = list.mBuffers[0].mData;
        size_t frames = list.mBuffers[0].mDataByteSize / sizeof(float);
        size_t capacity = sizeof(ring) / sizeof(float);
        if (frames > capacity) { p += frames - capacity; frames = capacity; }
        if (frames + count > capacity) { readAt = 0; count = 0; }
        for (size_t i=0; i<frames; i++) ring[(readAt + count++) % capacity] = p[i];
        os_unfair_lock_unlock(&lock);
    }
    if (block) CFRelease(block);
}
@end

void *haven_audio_open(uint32_t pid, uint64_t instance) {
    @autoreleasepool {
        if (@available(macOS 14.0, *)) {
            if (!pid || pid == (uint32_t)getpid() || !instance) return NULL;
            NSRunningApplication *app = [NSRunningApplication runningApplicationWithProcessIdentifier:(pid_t)pid];
            if (!app || app.terminated || launched(app) != instance) return NULL;
            dispatch_semaphore_t ready = dispatch_semaphore_create(0);
            __block SCShareableContent *content;
            [SCShareableContent getShareableContentWithCompletionHandler:^(SCShareableContent *value, NSError *e) {
                content = e ? nil : value;
                dispatch_semaphore_signal(ready);
            }];
            if (dispatch_semaphore_wait(ready, dispatch_time(DISPATCH_TIME_NOW, 4*NSEC_PER_SEC))) return NULL;
            SCRunningApplication *source = nil;
            for (SCRunningApplication *a in content.applications)
                if (a.processID == (pid_t)pid) { source=a; break; }
            if (!source || !content.displays.count || app.terminated) return NULL;
            SCContentFilter *filter = [[SCContentFilter alloc] initWithDisplay:content.displays.firstObject
                includingApplications:@[source] exceptingWindows:@[]];
            SCStreamConfiguration *cfg = [SCStreamConfiguration new];
            cfg.capturesAudio = YES;
            cfg.excludesCurrentProcessAudio = YES;
            cfg.sampleRate = 48000;
            cfg.channelCount = 1;
            cfg.width = 32; cfg.height = 32;
            cfg.minimumFrameInterval = CMTimeMake(1, 1);
            HavenAppSound *audio = [HavenAppSound new];
            atomic_init(&audio->ended,false);
            audio->lock = OS_UNFAIR_LOCK_INIT;
            audio.app = app;
            audio.stream = [[SCStream alloc] initWithFilter:filter configuration:cfg delegate:audio];
            dispatch_queue_t q = dispatch_queue_create("org.havenclient.share.audio",DISPATCH_QUEUE_SERIAL);
            if (![audio.stream addStreamOutput:audio type:SCStreamOutputTypeAudio sampleHandlerQueue:q error:nil]) return NULL;
            // Close can race startup. The completion block owns the stream until the result arrives.
            SCStream *stream = audio.stream;
            [stream startCaptureWithCompletionHandler:^(NSError *e) {
                if (e) atomic_store(&audio->ended,true);
                else if (atomic_load(&audio->ended)) [stream stopCaptureWithCompletionHandler:nil];
            }];
            return (__bridge_retained void *)audio;
        }
        return NULL;
    }
}

int32_t haven_audio_read(void *handle, float *dest, uint32_t size) {
    @autoreleasepool {
        if (@available(macOS 14.0, *)) {
            HavenAppSound *audio = (__bridge HavenAppSound*)handle;
            if (atomic_load(&audio->ended) || audio.app.terminated) return -1;
            os_unfair_lock_lock(&audio->lock);
            uint32_t n = (uint32_t)MIN(audio->count, size);
            size_t capacity = sizeof(audio->ring) / sizeof(float);
            for (uint32_t i=0; i<n; i++) dest[i] = audio->ring[(audio->readAt+i)%capacity];
            audio->readAt = (audio->readAt+n)%capacity;
            audio->count -= n;
            os_unfair_lock_unlock(&audio->lock);
            return n;
        }
        return -1;
    }
}

void haven_audio_close(void *handle) {
    @autoreleasepool {
        if (@available(macOS 14.0, *)) {
            HavenAppSound *audio = (__bridge_transfer HavenAppSound*)handle;
            atomic_store(&audio->ended,true);
            [audio.stream removeStreamOutput:audio type:SCStreamOutputTypeAudio error:nil];
            [audio.stream stopCaptureWithCompletionHandler:nil];
            audio.stream = nil;
        }
    }
}
