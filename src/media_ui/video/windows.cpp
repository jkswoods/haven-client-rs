// MP4 playback from an in-memory stream. No file name, URL or path from a
// message reaches Media Foundation. All calls stay on a single worker.
#define NOMINMAX
#ifndef _WIN32_WINNT
#define _WIN32_WINNT 0x0A00
#endif
#include <windows.h>
#include <mfapi.h>
#include <mfidl.h>
#include <mfreadwrite.h>
#include <shlwapi.h>
#include <wrl/client.h>
#include "windows_rgb32.h"
#include <algorithm>
#include <cmath>
#include <cstdint>
#include <limits>
#include <memory>

using Microsoft::WRL::ComPtr;

namespace {
constexpr DWORD video = static_cast<DWORD>(MF_SOURCE_READER_FIRST_VIDEO_STREAM);
constexpr DWORD allStreams = static_cast<DWORD>(MF_SOURCE_READER_ALL_STREAMS);
constexpr DWORD mediaSource = static_cast<DWORD>(MF_SOURCE_READER_MEDIASOURCE);

struct Movie {
    bool com = false, mf = false;
    ComPtr<IMFSourceReader> reader;
    ComPtr<IMFByteStream> bytes;
    ComPtr<IStream> memory;
    UINT32 width = 0, height = 0, rotation = 0, outWidth = 0, outHeight = 0;
    haven::Rgb32Layout layout;
    double duration = 0., next = 0.;
    ~Movie() {
        reader.Reset();
        if (bytes) bytes->Close();
        bytes.Reset();
        memory.Reset();
        if (mf) MFShutdown();
        if (com) CoUninitialize();
    }

    bool open(const uint8_t *data, size_t n) {
        if (n < 12 || n > 32u * 1024 * 1024) return false;
        com = SUCCEEDED(CoInitializeEx(nullptr, COINIT_MULTITHREADED));
        if (!com) return false;
        mf = SUCCEEDED(MFStartup(MF_VERSION));
        if (!mf) return false;
        memory.Attach(SHCreateMemStream(data, static_cast<UINT>(n)));
        if (!memory || FAILED(MFCreateMFByteStreamOnStream(memory.Get(), &bytes))) return false;
        ComPtr<IMFAttributes> hint;
        if (SUCCEEDED(bytes.As(&hint))) hint->SetString(MF_BYTESTREAM_CONTENT_TYPE, L"video/mp4");
        ComPtr<IMFAttributes> options;
        if (FAILED(MFCreateAttributes(&options, 2)) ||
            FAILED(options->SetUINT32(MF_SOURCE_READER_ENABLE_VIDEO_PROCESSING, TRUE)) ||
            FAILED(MFCreateSourceReaderFromByteStream(bytes.Get(), options.Get(), &reader))) return false;
        if (FAILED(reader->SetStreamSelection(allStreams, FALSE)) ||
            FAILED(reader->SetStreamSelection(video, TRUE))) return false;
        PROPVARIANT len{};
        HRESULT hr = reader->GetPresentationAttribute(mediaSource, MF_PD_DURATION, &len);
        if (SUCCEEDED(hr) && len.vt == VT_UI8) duration = len.uhVal.QuadPart / 10000000.;
        PropVariantClear(&len);
        if (duration <= 0. || duration > 300.) return false;
        ComPtr<IMFMediaType> input, rgb;
        if (FAILED(reader->GetNativeMediaType(video, 0, &input)) ||
            FAILED(MFGetAttributeSize(input.Get(), MF_MT_FRAME_SIZE, &width, &height)) ||
            !width || !height || width>4096 || height>4096 || width*height>4096*2304) return false;
        input->GetUINT32(MF_MT_VIDEO_ROTATION, &rotation);
        if (rotation != 0 && rotation != 90 && rotation != 180 && rotation != 270) return false;
        if (FAILED(MFCreateMediaType(&rgb)) ||
            FAILED(rgb->SetGUID(MF_MT_MAJOR_TYPE, MFMediaType_Video)) ||
            FAILED(rgb->SetGUID(MF_MT_SUBTYPE, MFVideoFormat_RGB32)) ||
            FAILED(reader->SetCurrentMediaType(video, nullptr, rgb.Get())) ||
            FAILED(layout.refresh(reader.Get(), video, width, height))) return false;
        UINT32 w=width,h=height;
        if (rotation == 90 || rotation == 270) std::swap(w,h);
        double scale = std::min(1.,std::min(1280. / w,720. / h));
        outWidth = std::max(1u,static_cast<UINT32>(w*scale));
        outHeight = std::max(1u,static_cast<UINT32>(h*scale));
        return true;
    }
    bool copy(const BYTE *base, DWORD length, const BYTE *top, LONG pitch, uint8_t *out) const {
        if (!base || !top || !out || pitch == LONG_MIN || std::abs(pitch)<static_cast<LONG>((layout.left+width)*4)) return false;
        // Lock2DSize returns the top scan line even for a bottom-up DIB.
        const uintptr_t first = reinterpret_cast<uintptr_t>(top);
        const uintptr_t start = reinterpret_cast<uintptr_t>(base);
        if (first < start || first - start >= length) return false;
        const int64_t a = static_cast<int64_t>(first-start)
            + static_cast<int64_t>(layout.top)*pitch + layout.left*4;
        const int64_t b = a + static_cast<int64_t>(height-1) * pitch;
        if (std::min(a,b)<0 || std::max(a,b)+4*width>length) return false;
        bool turn = rotation==90 || rotation==270;
        for (UINT32 y=0; y<outHeight; ++y) {
            const UINT32 v = y*(turn ? width : height)/outHeight;
            for (UINT32 x=0; x<outWidth; ++x, out+=4) {
                const UINT32 u = x*(turn ? height : width)/outWidth;
                const UINT32 col = rotation==90 ? v : rotation==180 ? width-1-u :
                    rotation==270 ? width-1-v : u;
                const UINT32 row = rotation==90 ? height-1-u : rotation==180 ? height-1-v :
                    rotation==270 ? u : v;
                const BYTE *s=base + (a + static_cast<int64_t>(row)*pitch + col*4);
                out[0]=s[2];out[1]=s[1];out[2]=s[0];out[3]=255;
            }
        }
        return true;
    }
    int read(uint8_t *out, size_t size, double *at) {
        if (size != 4u*outWidth*outHeight) return E_INVALIDARG;
        for (int attempts=0;attempts<2048;++attempts) {
            ComPtr<IMFSample> sample;
            LONGLONG stamp=0;
            DWORD flags=0;
            HRESULT hr=reader->ReadSample(video,0,nullptr,&flags,&stamp,&sample);
            if (FAILED(hr)) return hr;
            if (flags & MF_SOURCE_READERF_ERROR) return E_FAIL;
            if (flags & MF_SOURCE_READERF_ENDOFSTREAM) return 0;
            if (flags & MF_SOURCE_READERF_CURRENTMEDIATYPECHANGED) {
                hr = layout.refresh(reader.Get(), video, width, height);
                if (FAILED(hr)) return hr;
            }
            *at = stamp/10000000.;
            if (!sample || *at + 0.0001 < next) continue;
            next = *at + 1./30.;
            ComPtr<IMFMediaBuffer> buffer;
            hr=sample->ConvertToContiguousBuffer(&buffer);
            if (FAILED(hr)) return hr;
            ComPtr<IMF2DBuffer2> image;
            BYTE *top=nullptr,*base=nullptr;
            DWORD length=0;
            LONG pitch=0;
            if (SUCCEEDED(buffer.As(&image)) &&
                SUCCEEDED(image->Lock2DSize(MF2DBuffer_LockFlags_Read,&top,&pitch,&base,&length))) {
                bool ok=copy(base,length,top,pitch,out);
                image->Unlock2D();
                return ok ? 1 : HRESULT_FROM_WIN32(ERROR_INVALID_DATA);
            }
            hr=buffer->Lock(&base,nullptr,&length);
            if (FAILED(hr)) return hr;
            const LONG stride = layout.stride;
            uint64_t offset = stride < 0 ? uint64_t(-stride)*(layout.rows-1) : 0;
            bool ok=base && offset<length && copy(base,length,base+offset,stride,out);
            buffer->Unlock();
            return ok ? 1 : HRESULT_FROM_WIN32(ERROR_INSUFFICIENT_BUFFER);
        }
        return -1;
    }
};
}

extern "C" void *haven_movie_open(const uint8_t *data, size_t n, uint32_t *w, uint32_t *h, double *duration) {
    try {
        auto movie=std::make_unique<Movie>();
        if (!movie->open(data,n)) return nullptr;
        *w=movie->outWidth; *h=movie->outHeight; *duration=movie->duration;
        return movie.release();
    } catch (...) { return nullptr; }
}
extern "C" int haven_movie_seek(void *p, double at) {
    Movie *movie=static_cast<Movie*>(p);
    if (!std::isfinite(at) || at<0. || at>=movie->duration) return 0;
    PROPVARIANT position{};
    position.vt=VT_I8;
    position.hVal.QuadPart=static_cast<LONGLONG>(at*10000000.);
    movie->next=at;
    return SUCCEEDED(movie->reader->SetCurrentPosition(GUID_NULL,position)) ? 1 : 0;
}
extern "C" int haven_movie_next(void *p, uint8_t *out, size_t len, double *at) {
    return static_cast<Movie*>(p)->read(out,len,at);
}
extern "C" void haven_movie_close(void *p) {delete static_cast<Movie*>(p);}
