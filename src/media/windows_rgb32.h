#pragma once

#include <mfapi.h>
#include <mfreadwrite.h>
#include <mferror.h>
#include <wrl/client.h>
#include <climits>
#include <cstdlib>

namespace haven {
// The reader can announce the decoder's padded storage size on its first
// sample or after a seek. Keep Rust's visible dimensions fixed. Only accept a
// larger surface when its display aperture identifies the original picture.
struct Rgb32Layout {
    UINT32 rows = 0, left = 0, top = 0;
    LONG stride = 0;

    HRESULT refresh(IMFSourceReader *reader, DWORD stream, UINT32 width, UINT32 height) {
        Microsoft::WRL::ComPtr<IMFMediaType> type;
        HRESULT hr = reader->GetCurrentMediaType(stream, &type);
        if (FAILED(hr)) return hr;
        GUID major{}, subtype{};
        if (FAILED(type->GetGUID(MF_MT_MAJOR_TYPE, &major)) || major != MFMediaType_Video ||
            FAILED(type->GetGUID(MF_MT_SUBTYPE, &subtype)) || subtype != MFVideoFormat_RGB32)
            return MF_E_INVALIDMEDIATYPE;
        UINT32 w = 0, h = 0, raw = 0;
        hr = MFGetAttributeSize(type.Get(), MF_MT_FRAME_SIZE, &w, &h);
        if (FAILED(hr)) return hr;
        if (!width || !height || width > w || height > h || w > 4096 || h > 4096)
            return HRESULT_FROM_WIN32(ERROR_BAD_LENGTH);
        UINT32 x = 0, y = 0;
        if (w != width || h != height) {
            MFVideoArea area{};
            UINT32 size = 0;
            auto aperture = [&](REFGUID attribute) {
                return type->GetBlob(attribute, reinterpret_cast<UINT8*>(&area), sizeof(area), &size);
            };
            hr = aperture(MF_MT_MINIMUM_DISPLAY_APERTURE);
            if (hr == MF_E_ATTRIBUTENOTFOUND) hr = aperture(MF_MT_GEOMETRIC_APERTURE);
            if (FAILED(hr)) return hr;
            if (size != sizeof(area) || area.OffsetX.fract || area.OffsetY.fract ||
                area.OffsetX.value < 0 || area.OffsetY.value < 0 ||
                area.Area.cx != static_cast<LONG>(width) || area.Area.cy != static_cast<LONG>(height))
                return HRESULT_FROM_WIN32(ERROR_INVALID_PARAMETER);
            x = static_cast<UINT32>(area.OffsetX.value);
            y = static_cast<UINT32>(area.OffsetY.value);
            if (x > w - width || y > h - height) return E_BOUNDS;
        }
        const LONG row = static_cast<LONG>(w * 4);
        const LONG pitch = SUCCEEDED(type->GetUINT32(MF_MT_DEFAULT_STRIDE, &raw))
            ? static_cast<LONG>(raw) : -row;
        if (pitch == LONG_MIN || std::abs(pitch) < row) return HRESULT_FROM_WIN32(ERROR_INVALID_DATA);
        rows = h;
        left = x;
        top = y;
        stride = pitch;
        return S_OK;
    }
};
}
