#pragma once

#include <mfapi.h>
#include <mfreadwrite.h>
#include <wrl/client.h>
#include <climits>
#include <cstdlib>

namespace haven {
// A source reader may confirm its output format with the first sample or
// after a seek. The destination belongs to Rust and has a fixed size.
// Accept a new stride only after validating the complete RGB32 layout.
inline bool refresh_rgb32(IMFSourceReader *reader, DWORD stream, UINT32 width,
                          UINT32 height, LONG &stride) {
    Microsoft::WRL::ComPtr<IMFMediaType> type;
    GUID major{}, subtype{};
    UINT32 w = 0, h = 0, raw = 0;
    if (FAILED(reader->GetCurrentMediaType(stream, &type)) ||
        FAILED(type->GetGUID(MF_MT_MAJOR_TYPE, &major)) || major != MFMediaType_Video ||
        FAILED(type->GetGUID(MF_MT_SUBTYPE, &subtype)) || subtype != MFVideoFormat_RGB32 ||
        FAILED(MFGetAttributeSize(type.Get(), MF_MT_FRAME_SIZE, &w, &h)) ||
        w != width || h != height || !w || !h || w > 4096 || h > 4096) return false;
    const LONG row = static_cast<LONG>(w * 4);
    const LONG pitch = SUCCEEDED(type->GetUINT32(MF_MT_DEFAULT_STRIDE, &raw))
        ? static_cast<LONG>(raw) : -row;
    if (pitch == LONG_MIN || std::abs(pitch) < row) return false;
    stride = pitch;
    return true;
}
}
