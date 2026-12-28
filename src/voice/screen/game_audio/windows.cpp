// WASAPI process loopback. The virtual endpoint never opens a render device
// or the default microphone. Older Windows versions fail closed.
#define WIN32_LEAN_AND_MEAN
#define NOMINMAX
#include <windows.h>
#include <mmdeviceapi.h>
#include <audioclient.h>
#include <audioclientactivationparams.h>
#include <audiopolicy.h>
#include <wrl.h>
#include <algorithm>
#include <cstdint>
#include <cwchar>
#include <memory>
#include <new>

using namespace Microsoft::WRL;
struct Row { uint32_t pid; uint64_t instance; char label[256]; };
struct Listing { Row* rows; uint32_t capacity; uint32_t n; };

static uint64_t birth(HANDLE process) {
    FILETIME start{}, end{}, kernel{}, user{};
    if (!GetProcessTimes(process,&start,&end,&kernel,&user)) return 0;
    return (uint64_t(start.dwHighDateTime) << 32) | start.dwLowDateTime;
}
static void addApp(Listing& l, DWORD pid) {
    if (l.n == l.capacity || !pid || pid == GetCurrentProcessId()) return;
    for (uint32_t i=0; i<l.n; i++) if (l.rows[i].pid == pid) return;
    HANDLE h = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION | SYNCHRONIZE,FALSE,pid);
    if (!h) return;
    wchar_t path[1024];
    DWORD length = ARRAYSIZE(path);
    auto instance = birth(h);
    BOOL ok = QueryFullProcessImageNameW(h,0,path,&length) && WaitForSingleObject(h,0)==WAIT_TIMEOUT;
    CloseHandle(h);
    if (!instance || !ok) return;
    const auto slash = wcsrchr(path,L'\\');
    Row& out = l.rows[l.n];
    if (!WideCharToMultiByte(CP_UTF8,0,slash?slash+1:path,-1,out.label,sizeof(out.label),nullptr,nullptr)) return;
    out.pid = pid;
    out.instance = instance;
    l.n++;
}

static BOOL CALLBACK window(HWND hwnd, LPARAM state) {
    Listing& l = *reinterpret_cast<Listing*>(state);
    if (l.n == l.capacity) return FALSE;
    if (IsWindowVisible(hwnd) && !GetWindow(hwnd,GW_OWNER)) {
        DWORD pid = 0;
        GetWindowThreadProcessId(hwnd,&pid);
        addApp(l,pid);
    }
    return TRUE;
}

extern "C" uint32_t haven_apps(Row* rows,uint32_t capacity) {
    Listing listing{rows,capacity,0};
    EnumWindows(window,reinterpret_cast<LPARAM>(&listing));
    return listing.n;
}

// A game or browser can render audio from a process that owns no window.
// List those actual render sessions first, including on non-default outputs.
// This one-shot lookup reads session metadata only. It never starts capture.
static void playing(Listing& l) {
    ComPtr<IMMDeviceEnumerator> devices;
    ComPtr<IMMDeviceCollection> outputs;
    UINT count = 0;
    if (FAILED(CoCreateInstance(__uuidof(MMDeviceEnumerator),nullptr,CLSCTX_ALL,
                                IID_PPV_ARGS(&devices))) ||
        FAILED(devices->EnumAudioEndpoints(eRender,DEVICE_STATE_ACTIVE,&outputs)) ||
        FAILED(outputs->GetCount(&count))) return;
    for (UINT i=0; i<count && l.n<l.capacity; ++i) {
        ComPtr<IMMDevice> device;
        ComPtr<IAudioSessionManager2> manager;
        ComPtr<IAudioSessionEnumerator> sessions;
        int size = 0;
        if (FAILED(outputs->Item(i,&device)) ||
            FAILED(device->Activate(__uuidof(IAudioSessionManager2),CLSCTX_ALL,nullptr,
                                    reinterpret_cast<void**>(manager.GetAddressOf()))) ||
            FAILED(manager->GetSessionEnumerator(&sessions)) ||
            FAILED(sessions->GetCount(&size))) continue;
        for (int j=0; j<size && l.n<l.capacity; ++j) {
            ComPtr<IAudioSessionControl> session;
            ComPtr<IAudioSessionControl2> control;
            AudioSessionState state{};
            DWORD pid = 0;
            if (FAILED(sessions->GetSession(j,&session)) ||
                FAILED(session->GetState(&state)) || state!=AudioSessionStateActive ||
                FAILED(session.As(&control)) || control->IsSystemSoundsSession()!=S_FALSE ||
                control->GetProcessId(&pid)!=S_OK) continue;
            addApp(l,pid);
        }
    }
}

extern "C" uint32_t haven_playing(Row* rows,uint32_t capacity) {
    if (FAILED(CoInitializeEx(nullptr,COINIT_MULTITHREADED))) return 0;
    Listing listing{rows,capacity,0};
    playing(listing);
    CoUninitialize();
    return listing.n;
}

// The async operation retains this completion object. On timeout the caller
// drops its references without leaving a callback pointing at a stack object.
class Completion final : public RuntimeClass<RuntimeClassFlags<ClassicCom>,
    IActivateAudioInterfaceCompletionHandler, FtmBase> {
public:
    HANDLE ready = CreateEventW(nullptr,TRUE,FALSE,nullptr);
    ComPtr<IAudioClient> client;
    ~Completion() { if (ready) CloseHandle(ready); }
    STDMETHOD(ActivateCompleted)(IActivateAudioInterfaceAsyncOperation* op) override {
        HRESULT status = E_FAIL;
        ComPtr<IUnknown> activated;
        if (SUCCEEDED(op->GetActivateResult(&status,&activated)) && SUCCEEDED(status) && activated)
            activated.As(&client);
        SetEvent(ready);
        return S_OK;
    }
};

struct Capture {
    HANDLE process = nullptr;
    HANDLE ready = nullptr;
    ComPtr<IAudioClient> client;
    ComPtr<IAudioCaptureClient> reader;
    float pending[4800];
    UINT32 next = 0, count = 0;
    ~Capture() {
        if (client) client->Stop();
        reader.Reset();
        client.Reset();
        if (ready) CloseHandle(ready);
        if (process) CloseHandle(process);
        CoUninitialize();
    }
};

extern "C" void* haven_audio_open(uint32_t pid, uint64_t instance) {
    if (!pid || !instance || pid==GetCurrentProcessId() || FAILED(CoInitializeEx(nullptr,COINIT_MULTITHREADED)))
        return nullptr;
    std::unique_ptr<Capture> c(new(std::nothrow) Capture);
    if (!c) { CoUninitialize(); return nullptr; }
    c->process = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION|SYNCHRONIZE,FALSE,pid);
    if (!c->process || birth(c->process)!=instance) return nullptr;
    AUDIOCLIENT_ACTIVATION_PARAMS params{};
    params.ActivationType = AUDIOCLIENT_ACTIVATION_TYPE_PROCESS_LOOPBACK;
    params.ProcessLoopbackParams.TargetProcessId = pid;
    params.ProcessLoopbackParams.ProcessLoopbackMode = PROCESS_LOOPBACK_MODE_INCLUDE_TARGET_PROCESS_TREE;
    PROPVARIANT blob{};
    blob.vt = VT_BLOB;
    blob.blob.cbSize = sizeof(params);
    blob.blob.pBlobData = reinterpret_cast<BYTE*>(&params);
    auto callback = Make<Completion>();
    ComPtr<IActivateAudioInterfaceAsyncOperation> op;
    if (!callback || !callback->ready ||
        FAILED(ActivateAudioInterfaceAsync(VIRTUAL_AUDIO_DEVICE_PROCESS_LOOPBACK,
            __uuidof(IAudioClient),&blob,callback.Get(),&op)) ||
        WaitForSingleObject(callback->ready,4000)!=WAIT_OBJECT_0 || !callback->client)
        return nullptr;
    c->client=callback->client;
    WAVEFORMATEX format{WAVE_FORMAT_PCM,2,48000,192000,4,16,0};
    c->ready=CreateEventW(nullptr,FALSE,FALSE,nullptr);
    const auto flags=AUDCLNT_STREAMFLAGS_LOOPBACK|AUDCLNT_STREAMFLAGS_EVENTCALLBACK|AUDCLNT_STREAMFLAGS_AUTOCONVERTPCM|
        AUDCLNT_STREAMFLAGS_SRC_DEFAULT_QUALITY;
    if (!c->ready || FAILED(c->client->Initialize(AUDCLNT_SHAREMODE_SHARED,flags,200000,0,&format,nullptr)) ||
        FAILED(c->client->SetEventHandle(c->ready)) ||
        FAILED(c->client->GetService(IID_PPV_ARGS(&c->reader))) ||
        WaitForSingleObject(c->process,0)!=WAIT_TIMEOUT || FAILED(c->client->Start()))
        return nullptr;
    return c.release();
}

extern "C" int32_t haven_audio_read(void* handle, float* dest, uint32_t size) {
    auto& c = *static_cast<Capture*>(handle);
    if (WaitForSingleObject(c.process,0)!=WAIT_TIMEOUT) return -1;
    if (!c.count) {
        BYTE* data=nullptr;
        UINT32 frames=0;
        DWORD flags=0;
        if (FAILED(c.reader->GetNextPacketSize(&frames))) return -1;
        if (!frames) {
            // A silent process need not signal. Keep Stop responsive even then.
            const DWORD ready=WaitForSingleObject(c.ready,16);
            if (ready==WAIT_FAILED) return -1;
            if (ready!=WAIT_OBJECT_0) return 0;
        }
        const auto hr=c.reader->GetBuffer(&data,&frames,&flags,nullptr,nullptr);
        if (hr==AUDCLNT_S_BUFFER_EMPTY) return 0;
        if (FAILED(hr)) return -1;
        const auto pcm = reinterpret_cast<const int16_t*>(data);
        c.next=0;
        c.count=std::min<UINT32>(frames,ARRAYSIZE(c.pending));
        for (UINT32 i=0;i<c.count;i++)
            c.pending[i] = (flags & AUDCLNT_BUFFERFLAGS_SILENT) || !pcm ? 0.f :
                (pcm[2*i]+pcm[2*i+1])/65536.f;
        if (FAILED(c.reader->ReleaseBuffer(frames))) return -1;
    }
    const auto n=std::min<UINT32>(size,c.count);
    std::copy_n(c.pending+c.next,n,dest);
    c.count-=n;
    c.next+=n;
    return static_cast<int32_t>(n);
}

extern "C" void haven_audio_close(void* handle) {
    delete static_cast<Capture*>(handle);
}
