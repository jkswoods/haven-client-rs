// Local video only. Polling never blocks on a frame from a camera
// that has been unplugged. A callback owns no Rust pointers.
#define NOMINMAX
#ifndef _WIN32_WINNT
#define _WIN32_WINNT 0x0A00
#endif
#include <windows.h>
#include <mfapi.h>
#include <mfidl.h>
#include <mfreadwrite.h>
#include <wrl.h>
#include "windows_rgb32.h"
#include <algorithm>
#include <cstdint>
#include <cstdlib>
#include <cstring>
#include <memory>
#include <mutex>

namespace {
using namespace Microsoft::WRL;
constexpr DWORD video = static_cast<DWORD>(MF_SOURCE_READER_FIRST_VIDEO_STREAM);
using Flags = RuntimeClassFlags<ClassicCom>;

class Ready final : public RuntimeClass<Flags, IMFSourceReaderCallback, FtmBase> {
    std::mutex lock;
    ComPtr<IMFSample> frame;
    int state = 0;
public:
    static constexpr int formatChanged = 2;
    STDMETHODIMP OnReadSample(HRESULT hr, DWORD, DWORD flags, LONGLONG, IMFSample *sample) override {
        std::lock_guard<std::mutex> guard(lock);
        frame=sample;
        state=FAILED(hr) || (flags & (MF_SOURCE_READERF_ERROR | MF_SOURCE_READERF_ENDOFSTREAM)) ? -1 :
            (flags & MF_SOURCE_READERF_CURRENTMEDIATYPECHANGED) ? formatChanged : 1;
        return S_OK;
    }
    STDMETHODIMP OnEvent(DWORD,IMFMediaEvent*) override {return S_OK;}
    STDMETHODIMP OnFlush(DWORD) override {return S_OK;}
    int take(ComPtr<IMFSample>& out) {
        std::lock_guard<std::mutex> guard(lock);
        out.Swap(frame);
        int result=state;state=0;
        return result;
    }
};

using CameraFound = void (*)(void *, const char *, const char *);

bool deviceText(IMFActivate *source, REFGUID field, char *dest, int cap) {
    wchar_t wide[4096];
    return SUCCEEDED(source->GetString(field,wide,4096,nullptr))
        && WideCharToMultiByte(CP_UTF8,WC_ERR_INVALID_CHARS,wide,-1,dest,cap,nullptr,nullptr)>1;
}

struct Camera {
    bool com=false,mf=false;
    ComPtr<IMFMediaSource> device;
    ComPtr<IMFSourceReader> reader;
    ComPtr<Ready> callback;
    UINT32 width=0,height=0;
    haven::Rgb32Layout layout;
    ~Camera(){
        if (reader) reader->Flush(video);
        if (device) device->Shutdown();
        reader.Reset(); device.Reset(); callback.Reset();
        if (mf) MFShutdown();
        if (com) CoUninitialize();
    }
    bool request(){
        return SUCCEEDED(reader->ReadSample(video,0,nullptr,nullptr,nullptr,nullptr));
    }
    bool find(const char *key, void *context, CameraFound report) {
        com=SUCCEEDED(CoInitializeEx(nullptr, COINIT_MULTITHREADED));
        if (!com) return false;
        mf=SUCCEEDED(MFStartup(MF_VERSION));
        if (!mf) return false;
        ComPtr<IMFAttributes> query;
        if (FAILED(MFCreateAttributes(&query,1)) ||
            FAILED(query->SetGUID(MF_DEVSOURCE_ATTRIBUTE_SOURCE_TYPE,MF_DEVSOURCE_ATTRIBUTE_SOURCE_TYPE_VIDCAP_GUID))) return false;
        IMFActivate **list=nullptr;
        UINT32 count=0;
        if (FAILED(MFEnumDeviceSources(query.Get(),&list,&count))) return false;
        // A friendly name can refer to several cameras. Match only the
        // original symbolic link, never a list index after a hot-plug.
        HRESULT hr=E_FAIL;
        for (UINT32 i=0;i<count;++i) {
            char path[4096],name[512];
            const bool valid=deviceText(list[i],MF_DEVSOURCE_ATTRIBUTE_SOURCE_TYPE_VIDCAP_SYMBOLIC_LINK,
                                        path,sizeof(path));
            if (report) {
                if (valid && deviceText(list[i],MF_DEVSOURCE_ATTRIBUTE_FRIENDLY_NAME,name,sizeof(name)))
                    report(context,path,name);
            } else if (key ? (valid && std::strcmp(path,key)==0) : i==0) {
                hr=list[i]->ActivateObject(IID_PPV_ARGS(&device));
                break;
            }
        }
        for (UINT32 i=0;i<count;++i) list[i]->Release();
        CoTaskMemFree(list);
        return SUCCEEDED(hr);
    }
    bool open(const char *key) {
        if (!find(key,nullptr,nullptr)) return false;
        ComPtr<IMFAttributes> options;
        callback=Make<Ready>();
        // Ready implements both the reader callback and the free-threaded
        // marshaler. Pass the reader interface to disambiguate IUnknown.
        IMFSourceReaderCallback *sink = callback.Get();
        if (!sink || FAILED(MFCreateAttributes(&options,2)) ||
            FAILED(options->SetUnknown(MF_SOURCE_READER_ASYNC_CALLBACK,sink)) ||
            FAILED(options->SetUINT32(MF_SOURCE_READER_ENABLE_VIDEO_PROCESSING,TRUE)) ||
            FAILED(MFCreateSourceReaderFromMediaSource(device.Get(),options.Get(),&reader))) return false;
        // Choose one supported format near VGA before requesting RGB output.
        ComPtr<IMFMediaType> preferred;
        int best=INT_MAX;
        for (DWORD n=0;n<512;n++) {
            ComPtr<IMFMediaType> type;
            if (FAILED(reader->GetNativeMediaType(video,n,&type))) break;
            UINT32 w=0,h=0,a=0,b=0;
            if (FAILED(MFGetAttributeSize(type.Get(),MF_MT_FRAME_SIZE,&w,&h)) ||
                w<160 || h<120 || w>1280 || h>720) continue;
            MFGetAttributeRatio(type.Get(),MF_MT_FRAME_RATE,&a,&b);
            int score=std::abs(int(w)-640) + std::abs(int(h)-480);
            if (b && a/b<15) score+=2000;
            if (b && a/b>30) score+=200;
            if (score<best) {preferred=type;best=score;}
        }
        ComPtr<IMFMediaType> rgb,actual;
        if (!preferred || FAILED(reader->SetCurrentMediaType(video,nullptr,preferred.Get())) ||
            FAILED(MFCreateMediaType(&rgb)) ||
            FAILED(rgb->SetGUID(MF_MT_MAJOR_TYPE,MFMediaType_Video)) ||
            FAILED(rgb->SetGUID(MF_MT_SUBTYPE,MFVideoFormat_RGB32)) ||
            FAILED(reader->SetCurrentMediaType(video,nullptr,rgb.Get())) ||
            FAILED(reader->GetCurrentMediaType(video,&actual)) ||
            FAILED(MFGetAttributeSize(actual.Get(),MF_MT_FRAME_SIZE,&width,&height)) ||
            width<2 || height<2 || width>1280 || height>720) return false;
        return SUCCEEDED(layout.refresh(reader.Get(), video, width, height)) && request();
    }
    int read(uint8_t *dst,size_t cap) {
        if (cap<width*height*4) return -1;
        ComPtr<IMFSample> frame;
        int state=callback->take(frame);
        if (state<=0) return state;
        if (state==Ready::formatChanged &&
            FAILED(layout.refresh(reader.Get(), video, width, height))) return -1;
        if (!request()) return -1;
        if (!frame) return 0;
        ComPtr<IMFMediaBuffer> buffer;
        if (FAILED(frame->ConvertToContiguousBuffer(&buffer))) return -1;
        BYTE *src=nullptr;
        DWORD len=0;
        if (FAILED(buffer->Lock(&src,nullptr,&len))) return -1;
        const size_t pitch=std::abs(layout.stride);
        int ok=-1;
        if (src && uint64_t(pitch)*(layout.rows-1)+(layout.left+width)*4<=len) {
            for (UINT32 y=0;y<height;++y) {
                UINT32 row=layout.stride<0 ? layout.rows-1-layout.top-y : layout.top+y;
                memcpy(dst+size_t(width)*4*y,src+row*pitch+layout.left*4,width*4);
            }
            ok=1;
        }
        buffer->Unlock();
        return ok;
    }
};
}
extern "C" int haven_camera_permission(int){return 1;}
extern "C" void haven_camera_list(void *context,CameraFound report) {
    if (report) {
        try { Camera cam; cam.find(nullptr,context,report); } catch (...) {}
    }
}
extern "C" void *haven_camera_open(const char *key){
    try {
        auto cam=std::make_unique<Camera>();
        if (!cam->open(key)) return nullptr;
        return cam.release();
    } catch (...) {return nullptr;}
}
extern "C" int haven_camera_read(void *p,uint8_t *dst,size_t cap,uint32_t *width,uint32_t *height){
    auto *cam=static_cast<Camera*>(p);
    *width=cam->width;*height=cam->height;
    return cam->read(dst,cap);
}
extern "C" void haven_camera_close(void *p){delete static_cast<Camera*>(p);}
