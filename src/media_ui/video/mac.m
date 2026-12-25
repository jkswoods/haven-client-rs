// Decode only the supplied bytes. The virtual URL has no network handler,
// and related URLs (including external QuickTime data references) are forbidden.
#import <AVFoundation/AVFoundation.h>
#import <CoreVideo/CoreVideo.h>
#import <Foundation/Foundation.h>
#include <math.h>
#include <stdint.h>

@interface HavenMovie : NSObject <AVAssetResourceLoaderDelegate>
@property(nonatomic, strong) NSData *bytes;
@property(nonatomic, strong) AVURLAsset *asset;
@property(nonatomic, strong) AVAssetTrack *video;
@property(nonatomic, strong) AVAssetReader *reader;
@property(nonatomic, strong) AVAssetReaderOutput *output;
@property(nonatomic, strong) AVVideoComposition *composition;
@property(nonatomic, strong) dispatch_queue_t queue;
@property(nonatomic, copy) NSString *uti;
@end

@implementation HavenMovie
- (BOOL)resourceLoader:(AVAssetResourceLoader *)unused
    shouldWaitForLoadingOfRequestedResource:(AVAssetResourceLoadingRequest *)request {
    if (![request.request.URL isEqual:self.asset.URL]) return NO;
    NSData *bytes = self.bytes;
    AVAssetResourceLoadingContentInformationRequest *info = request.contentInformationRequest;
    if (info) {
        info.contentType = self.uti;
        info.contentLength = (long long)bytes.length;
        info.byteRangeAccessSupported = YES;
    }
    AVAssetResourceLoadingDataRequest *data = request.dataRequest;
    if (data) {
        long long offset = MAX(data.currentOffset, data.requestedOffset);
        if (offset < 0 || offset > (long long)bytes.length || data.requestedLength < 0) return NO;
        NSUInteger available = bytes.length - (NSUInteger)offset;
        NSUInteger length = data.requestsAllDataToEndOfResource ? available :
            MIN(available, (NSUInteger)data.requestedLength);
        if (length) [data respondWithData:[bytes subdataWithRange:NSMakeRange((NSUInteger)offset, length)]];
    }
    [request finishLoading];
    return YES;
}

- (BOOL)seek:(double)at {
    [self.reader cancelReading];
    self.reader = [[AVAssetReader alloc] initWithAsset:self.asset error:nil];
    if (!self.reader) return NO;
    NSDictionary *settings = @{(NSString *)kCVPixelBufferPixelFormatTypeKey: @(kCVPixelFormatType_32BGRA)};
    AVAssetReaderVideoCompositionOutput *out =
        [[AVAssetReaderVideoCompositionOutput alloc] initWithVideoTracks:@[self.video] videoSettings:settings];
    out.videoComposition = self.composition;
    out.alwaysCopiesSampleData = NO;
    if (![self.reader canAddOutput:out]) return NO;
    [self.reader addOutput:out];
    self.output = out;
    CMTime start = CMTimeMakeWithSeconds(at, 60000);
    self.reader.timeRange = CMTimeRangeFromTimeToTime(start, self.asset.duration);
    return [self.reader startReading];
}
@end

// The synchronous reader lives entirely on a dedicated worker. The deployment
// target includes older systems with the synchronous AVAssetTrack API.
#pragma clang diagnostic push
#pragma clang diagnostic ignored "-Wdeprecated-declarations"
void *haven_movie_open(const uint8_t *data, size_t length, uint32_t *width, uint32_t *height, double *duration) {
    @autoreleasepool { @try {
        if (length < 12) return NULL;
        HavenMovie *m = [HavenMovie new];
        m.bytes = [NSData dataWithBytes:data length:length];
        BOOL quicktime = memcmp(data + 8, "qt  ", 4) == 0;
        m.uti = quicktime ? @"com.apple.quicktime-movie" : @"public.mpeg-4";
        NSURL *source = [NSURL URLWithString:quicktime ? @"haven-local://file/clip.mov" : @"haven-local://file/clip.mp4"];
        m.asset = [AVURLAsset URLAssetWithURL:source options:@{AVURLAssetReferenceRestrictionsKey:
            @(AVAssetReferenceRestrictionForbidAll)}];
        m.queue = dispatch_queue_create("app.haven.local-video", DISPATCH_QUEUE_SERIAL);
        [m.asset.resourceLoader setDelegate:m queue:m.queue];
        AVAssetTrack *track = [m.asset tracksWithMediaType:AVMediaTypeVideo].firstObject;
        if (!track || m.asset.hasProtectedContent) return NULL;
        double seconds = CMTimeGetSeconds(m.asset.duration);
        if (!isfinite(seconds) || seconds <= 0. || seconds > 300.) return NULL;
        CGSize natural = track.naturalSize;
        if (!(natural.width > 0 && natural.height > 0 && natural.width <= 4096 &&
            natural.height <= 4096 && natural.width * natural.height <= 4096 * 2304)) return NULL;
        CGAffineTransform t = track.preferredTransform;
        CGRect rect = CGRectApplyAffineTransform((CGRect){CGPointZero,natural}, t);
        double w = CGRectGetWidth(rect), h = CGRectGetHeight(rect);
        if (!(w >= 1 && h >= 1 && w <= 8192 && h <= 8192)) return NULL;
        double scale = MIN(1., MIN(1280. / w, 720. / h));
        *width = (uint32_t)MAX(2., 2. * floor(w * scale * .5));
        *height = (uint32_t)MAX(2., 2. * floor(h * scale * .5));
        *duration = seconds;
        AVMutableVideoComposition *comp = [AVMutableVideoComposition videoComposition];
        comp.renderSize = CGSizeMake(*width,*height);
        comp.frameDuration = CMTimeMake(1, 24);
        AVMutableVideoCompositionInstruction *instr = [AVMutableVideoCompositionInstruction videoCompositionInstruction];
        instr.timeRange = CMTimeRangeMake(kCMTimeZero,m.asset.duration);
        AVMutableVideoCompositionLayerInstruction *layer =
            [AVMutableVideoCompositionLayerInstruction videoCompositionLayerInstructionWithAssetTrack:track];
        t.tx -= rect.origin.x; t.ty -= rect.origin.y;
        [layer setTransform:CGAffineTransformConcat(t,CGAffineTransformMakeScale(scale,scale)) atTime:kCMTimeZero];
        instr.layerInstructions = @[layer];
        comp.instructions = @[instr];
        m.composition = comp;
        m.video = track;
        if (![m seek:0]) return NULL;
        return (__bridge_retained void *)m;
    } @catch (NSException *ex) { return NULL; } }
}
#pragma clang diagnostic pop

int haven_movie_seek(void *p, double at) {
    @autoreleasepool { @try {
        return [(__bridge HavenMovie *)p seek:at] ? 1 : 0;
    } @catch (NSException *ex) { return 0; } }
}

int haven_movie_next(void *p, uint8_t *rgba, size_t capacity, double *seconds) {
    @autoreleasepool { @try {
        HavenMovie *m = (__bridge HavenMovie *)p;
        CMSampleBufferRef sample = [m.output copyNextSampleBuffer];
        if (!sample) return m.reader.status == AVAssetReaderStatusCompleted ? 0 : -1;
        CVPixelBufferRef image = CMSampleBufferGetImageBuffer(sample);
        *seconds = CMTimeGetSeconds(CMSampleBufferGetPresentationTimeStamp(sample));
        int ok = -1;
        if (image && CVPixelBufferGetPixelFormatType(image)==kCVPixelFormatType_32BGRA &&
            CVPixelBufferLockBaseAddress(image,kCVPixelBufferLock_ReadOnly)==kCVReturnSuccess) {
            size_t w = CVPixelBufferGetWidth(image), h = CVPixelBufferGetHeight(image);
            size_t stride = CVPixelBufferGetBytesPerRow(image);
            const uint8_t *base = CVPixelBufferGetBaseAddress(image);
            if (base && w == (size_t)m.composition.renderSize.width &&
                h == (size_t)m.composition.renderSize.height && stride >= 4*w && capacity == 4*w*h) {
                for (size_t y=0; y<h; y++) {
                    const uint8_t *src = base + stride*y;
                    for (size_t x=0; x<w; x++,src+=4,rgba+=4) {
                        rgba[0]=src[2]; rgba[1]=src[1]; rgba[2]=src[0]; rgba[3]=255;
                    }
                }
                ok=1;
            }
            CVPixelBufferUnlockBaseAddress(image,kCVPixelBufferLock_ReadOnly);
        }
        CFRelease(sample);
        return ok;
    } @catch (NSException *ex) { return -1; } }
}
void haven_movie_close(void *p) {
    @autoreleasepool {
        HavenMovie *m = (__bridge_transfer HavenMovie *)p;
        [m.reader cancelReading];
        [m.asset.resourceLoader setDelegate:nil queue:NULL];
    }
}
