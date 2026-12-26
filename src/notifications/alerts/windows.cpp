// In-process Win32 activation for an installed per-user Start menu shortcut.
// The only argument accepted by the activator is the live numeric click token.
#ifndef _WIN32_WINNT
#define _WIN32_WINNT 0x0A00
#endif
#define NOMINMAX
#include <windows.h>
#include <shobjidl.h>
#include <notificationactivationcallback.h>
#include <wrl.h>
#include <winrt/Windows.Foundation.h>
#include <winrt/Windows.Foundation.Collections.h>
#include <winrt/Windows.Data.Xml.Dom.h>
#include <winrt/Windows.UI.Notifications.h>
#include <atomic>
#include <chrono>
#include <cstdint>
#include <string>

namespace {
using namespace Microsoft::WRL;
using namespace winrt::Windows::UI::Notifications;
using NoticeCallback = void (*)(uint8_t, uint64_t);
constexpr wchar_t appId[] = L"org.havenclient.native";
constexpr GUID activatorId = {0x12fd0a2b, 0xb6e5, 0x4b1a, {0xa7, 0x89, 0x27, 0xd8, 0xf5, 0xf3, 0xd6, 0x27}};
std::atomic<NoticeCallback> report{nullptr};
std::atomic<uint64_t> current{0};
// Only touched by the notification worker, never by the activation callback.
thread_local DWORD cookie = 0;
thread_local ToastNotifier notifier{nullptr};
thread_local ToastNotification notice{nullptr};

class OpenHaven final : public RuntimeClass<RuntimeClassFlags<ClassicCom>, INotificationActivationCallback> {
public:
    HRESULT STDMETHODCALLTYPE Activate(LPCWSTR app, LPCWSTR args,
                                        const NOTIFICATION_USER_INPUT_DATA *, ULONG) noexcept override {
        const auto callback = report.load();
        const auto token = current.load();
        if (!callback || !token || !app || !args || wcscmp(app, appId) != 0) return S_OK;
        wchar_t expected[24] = {};
        swprintf_s(expected, L"%llu", static_cast<unsigned long long>(token));
        if (wcscmp(expected, args) == 0) callback(4, token);
        return S_OK;
    }
};

class Factory final : public RuntimeClass<RuntimeClassFlags<ClassicCom>, IClassFactory> {
public:
    HRESULT STDMETHODCALLTYPE CreateInstance(IUnknown *outer, REFIID iid, void **out) noexcept override {
        if (!out) return E_POINTER;
        *out = nullptr;
        if (outer) return CLASS_E_NOAGGREGATION;
        auto child = Make<OpenHaven>();
        return child ? child->QueryInterface(iid, out) : E_OUTOFMEMORY;
    }
    HRESULT STDMETHODCALLTYPE LockServer(BOOL) noexcept override { return S_OK; }
};

void clear() noexcept {
    current.store(0);
    if (notice) {
        try { notifier.Hide(notice); } catch (...) {}
        notice = nullptr;
    }
    try { ToastNotificationManager::History().Remove(L"latest", L"activity", appId); }
    catch (...) {}
}
}

extern "C" void haven_notices_identity() noexcept {
    SetCurrentProcessExplicitAppUserModelID(appId);
}

extern "C" void haven_notices_stop() noexcept {
    report.store(nullptr);
    if (cookie) { CoRevokeClassObject(cookie); cookie = 0; }
    clear();
    notifier = nullptr;
    winrt::uninit_apartment();
}

extern "C" bool haven_notices_start(NoticeCallback callback) noexcept {
    try { winrt::init_apartment(winrt::apartment_type::multi_threaded); }
    catch (...) { callback(3, 0); return false; }
    uint8_t status = 3;
    try {
        notifier = ToastNotificationManager::CreateToastNotifier(appId);
        if (notifier.Setting() == NotificationSetting::Enabled) {
            auto factory = Make<Factory>();
            if (factory && SUCCEEDED(CoRegisterClassObject(activatorId, factory.Get(), CLSCTX_LOCAL_SERVER,
                                                         REGCLS_MULTIPLEUSE, &cookie))) {
                report.store(callback);
                callback(1, 0);
                return true;
            }
        } else {
            status = 2;
        }
    } catch (...) {}
    haven_notices_stop();
    callback(status, 0);
    return false;
}

extern "C" void haven_notices_post(uint64_t token, const char *text) noexcept {
    clear();
    if (!token || !text) return;
    try {
        winrt::Windows::Data::Xml::Dom::XmlDocument doc;
        doc.LoadXml(L"<toast><visual><binding template='ToastGeneric'><text>Haven Native</text>"
                    L"<text>Activity</text></binding></visual><audio silent='true'/></toast>");
        doc.DocumentElement().SetAttribute(L"launch", winrt::to_hstring(token));
        doc.GetElementsByTagName(L"text").Item(1).InnerText(winrt::to_hstring(text));
        notice = ToastNotification(doc);
        notice.Group(L"activity");
        notice.Tag(L"latest");
        auto expires = winrt::clock::now() + std::chrono::minutes(2);
        notice.ExpirationTime(winrt::box_value(expires).as<winrt::Windows::Foundation::IReference<winrt::Windows::Foundation::DateTime>>());
        current.store(token);
        notifier.Show(notice);
    } catch (...) {
        clear();
        if (auto callback = report.load()) callback(3, 0);
    }
}
