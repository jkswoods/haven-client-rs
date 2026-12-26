// The session has exactly one video input. No sound, media files or preview
// windows are created. The Rust worker controls permission, lifetime and rate.
#import <AVFoundation/AVFoundation.h>
#import <CoreVideo/CoreVideo.h>
#import <Foundation/Foundation.h>
#include <stdint.h>

@interface HavenCamera : NSObject <AVCaptureVideoDataOutputSampleBufferDelegate> {
    CVPixelBufferRef _latest;
}
@property(nonatomic, strong) AVCaptureSession *session;
@property(nonatomic, strong) AVCaptureVideoDataOutput *output;
@property(nonatomic, strong) dispatch_queue_t queue;
- (CVPixelBufferRef)take CF_RETURNS_RETAINED;
@end
@implementation HavenCamera
- (void)captureOutput:(AVCaptureOutput *)output didOutputSampleBuffer:(CMSampleBufferRef)sample
        fromConnection:(AVCaptureConnection *)connection {
    CVPixelBufferRef buffer = CMSampleBufferGetImageBuffer(sample);
    if (!buffer) return;
    CVPixelBufferRef old;
    @synchronized(self) {
        old = _latest;
        _latest = CVPixelBufferRetain(buffer);
    }
    if (old) CVPixelBufferRelease(old);
}
- (CVPixelBufferRef)take {
    @synchronized(self) {
        CVPixelBufferRef frame = _latest;
        _latest = NULL;
        return frame;
    }
}
- (void)dealloc {
    if (_latest) CVPixelBufferRelease(_latest);
}
@end

int haven_camera_permission(int ask) {
    @autoreleasepool {
        AVAuthorizationStatus status = [AVCaptureDevice authorizationStatusForMediaType:AVMediaTypeVideo];
        if (status == AVAuthorizationStatusAuthorized) return 1;
        if (status != AVAuthorizationStatusNotDetermined) return -1;
        if (ask) {
            // A CLI build without usage text must not trigger a TCC abort.
            if (![[NSBundle mainBundle] objectForInfoDictionaryKey:@"NSCameraUsageDescription"]) return -2;
            [AVCaptureDevice requestAccessForMediaType:AVMediaTypeVideo completionHandler:^(BOOL granted){(void)granted;}];
        }
        return 0;
    }
}
// Enumerate on demand, without creating a capture session. The ID stays in
// the picker and is resolved again on the worker when the user clicks Open.
typedef void (*CameraFound)(void *, const char *, const char *);
void haven_camera_list(void *context, CameraFound report) {
    @autoreleasepool { @try {
        if (haven_camera_permission(0) < 0) return;
        if (![[NSBundle mainBundle] objectForInfoDictionaryKey:@"NSCameraUsageDescription"]
            && haven_camera_permission(0) != 1) return;
        AVCaptureDeviceType external;
#if __MAC_OS_X_VERSION_MIN_REQUIRED >= 140000
        external=AVCaptureDeviceTypeExternal;
#else
        if (@available(macOS 14.0,*)) {
            external=AVCaptureDeviceTypeExternal;
        } else {
            external=AVCaptureDeviceTypeExternalUnknown;
        }
#endif
        AVCaptureDeviceDiscoverySession *search=[AVCaptureDeviceDiscoverySession
            discoverySessionWithDeviceTypes:@[AVCaptureDeviceTypeBuiltInWideAngleCamera,external]
            mediaType:AVMediaTypeVideo position:AVCaptureDevicePositionUnspecified];
        for (AVCaptureDevice *d in search.devices) {
            if (d.connected && [d hasMediaType:AVMediaTypeVideo])
                report(context, d.uniqueID.UTF8String, d.localizedName.UTF8String);
        }
    } @catch (NSException *ex){} }
}
void *haven_camera_open(const char *key) {
    @autoreleasepool { @try {
        if (haven_camera_permission(0)!=1) return NULL;
        AVCaptureDevice *device=key
            ? [AVCaptureDevice deviceWithUniqueID:[NSString stringWithUTF8String:key]]
            : [AVCaptureDevice defaultDeviceWithMediaType:AVMediaTypeVideo];
        if (!device || !device.connected || ![device hasMediaType:AVMediaTypeVideo]) return NULL;
        AVCaptureDeviceInput *input=[AVCaptureDeviceInput deviceInputWithDevice:device error:nil];
        if (!input) return NULL;
        HavenCamera *cam=[HavenCamera new];
        AVCaptureSession *session=[AVCaptureSession new];
        cam.session=session;
        if (![session canAddInput:input]) return NULL;
        [session addInput:input];
        if ([session canSetSessionPreset:AVCaptureSessionPreset640x480]) {
            session.sessionPreset=AVCaptureSessionPreset640x480;
        } else if ([session canSetSessionPreset:AVCaptureSessionPreset1280x720]) {
            session.sessionPreset=AVCaptureSessionPreset1280x720;
        } else return NULL;
        AVCaptureVideoDataOutput *out=[AVCaptureVideoDataOutput new];
        out.videoSettings=@{(NSString *)kCVPixelBufferPixelFormatTypeKey:@(kCVPixelFormatType_32BGRA)};
        out.alwaysDiscardsLateVideoFrames=YES;
        cam.output=out;
        if (![session canAddOutput:out]) return NULL;
        cam.queue=dispatch_queue_create("app.haven.camera", DISPATCH_QUEUE_SERIAL);
        [out setSampleBufferDelegate:cam queue:cam.queue];
        [session addOutput:out];
        [session startRunning];
        if (!session.running) {
            [out setSampleBufferDelegate:nil queue:NULL];
            return NULL;
        }
        return (__bridge_retained void *)cam;
    } @catch (NSException *ex){return NULL;} }
}

int haven_camera_read(void *p, uint8_t *bgra, size_t cap, uint32_t *width, uint32_t *height) {
    @autoreleasepool {
        HavenCamera *cam=(__bridge HavenCamera *)p;
        if (!cam.session.running) return -1;
        CVPixelBufferRef buffer=[cam take];
        if (!buffer) return 0;
        int ok=-1;
        if (CVPixelBufferGetPixelFormatType(buffer)==kCVPixelFormatType_32BGRA &&
            CVPixelBufferLockBaseAddress(buffer,kCVPixelBufferLock_ReadOnly)==kCVReturnSuccess) {
            size_t w=CVPixelBufferGetWidth(buffer),h=CVPixelBufferGetHeight(buffer);
            size_t pitch=CVPixelBufferGetBytesPerRow(buffer);
            const uint8_t *src=CVPixelBufferGetBaseAddress(buffer);
            if (src && w>0 && h>0 && w<=1280 && h<=720 && pitch>=4*w && 4*w*h<=cap) {
                for (size_t y=0;y<h;y++) memcpy(bgra+y*w*4, src+y*pitch, 4*w);
                *width=(uint32_t)w;*height=(uint32_t)h;
                ok=1;
            }
            CVPixelBufferUnlockBaseAddress(buffer,kCVPixelBufferLock_ReadOnly);
        }
        CVPixelBufferRelease(buffer);
        return ok;
    }
}
void haven_camera_close(void *p) {
    @autoreleasepool {
        HavenCamera *cam=(__bridge_transfer HavenCamera *)p;
        [cam.output setSampleBufferDelegate:nil queue:NULL];
        [cam.session stopRunning];
    }
}
