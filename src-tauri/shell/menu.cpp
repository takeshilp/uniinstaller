// Classic Explorer handler for exefile and Directory. The separate lnkfile verb
// keeps the shortcut's own path. Nothing here resolves or opens a selected item.
#define WIN32_LEAN_AND_MEAN
#define NOMINMAX
#include <windows.h>
#include <shellapi.h>
#include <shlobj.h>
#include <strsafe.h>
#include <new>
#include <string>
#include <string_view>
#include <utility>

namespace {
using View = std::wstring_view;
using Text = std::wstring;
constexpr wchar_t caption[] = L"Удалить через Uninstaller";
constexpr wchar_t verb[] = L"Uniinstaller";
constexpr wchar_t library[] = L"UninstallerMenu.dll";
constexpr wchar_t executable[] = L"uniinstaller.exe";
constexpr size_t commandLimit = 32767; // CreateProcessW includes the terminating NUL.

bool same(View a, View b) {
    return !a.empty() && a.size() == b.size() && a.size() < commandLimit &&
        CompareStringOrdinal(a.data(), static_cast<int>(a.size()), b.data(), static_cast<int>(b.size()), TRUE) == CSTR_EQUAL;
}

bool drivePath(View path) {
    return path.size() >= 3 && path[1] == L':' && path[2] == L'\\' &&
        ((L'A' <= path[0] && path[0] <= L'Z') || (L'a' <= path[0] && path[0] <= L'z'));
}

// Keep the spelling Explorer supplied. The receiver reports non-local selections.
// In particular, never canonicalize a selected path here, even to test its type.
bool usablePath(View path, bool allowUnc) {
    if (path.size() >= commandLimit) return false;
    const bool extended = path.substr(0, 4) == L"\\\\?\\";
    if (extended) path.remove_prefix(4);
    if (drivePath(path)) {
        path.remove_prefix(3);
    } else {
        if (!allowUnc) return false;
        if (extended && same(path.substr(0, 4), L"UNC\\")) path.remove_prefix(4);
        else if (!extended && path.substr(0, 2) == L"\\\\") path.remove_prefix(2);
        else return false;
        const auto sep = path.find(L'\\');
        if (sep == View::npos || sep + 1 == path.size()) return false;
    }
    if (path.find_first_of(L"\"<>|:*?/") != View::npos) return false;
    for (size_t i = 0; i < path.size(); ++i) {
        if (path[i] < 32 || IS_LOW_SURROGATE(path[i])) return false;
        if (IS_HIGH_SURROGATE(path[i]) && (++i == path.size() || !IS_LOW_SURROGATE(path[i]))) return false;
    }
    while (!path.empty()) {
        const auto sep = path.find(L'\\');
        const auto part = path.substr(0, sep);
        if (part.empty() || part == L"." || part == L"..") return false;
        if (sep == View::npos) break;
        path.remove_prefix(sep + 1);
    }
    return true;
}

// CF_HDROP contains a double-NUL-terminated list. Bound every read by the
// HGLOBAL size. Refuse ANSI, a missing terminator, and a second path.
View onePath(const void* data, size_t bytes) {
    if (!data || bytes < sizeof(DROPFILES)) return {};
    DROPFILES header{};
    memcpy(&header, data, sizeof(header));
    if (!header.fWide || header.pFiles < sizeof(header) || header.pFiles > bytes ||
        header.pFiles % sizeof(wchar_t)) return {};
    const auto* start = static_cast<const BYTE*>(data) + header.pFiles;
    const size_t count = (bytes - header.pFiles) / sizeof(wchar_t);
    View list(reinterpret_cast<const wchar_t*>(start), count < commandLimit ? count : commandLimit);
    const auto end = list.find(L'\0');
    if (end == View::npos || end + 1 >= list.size() || list[end + 1] != 0) return {};
    const auto path = list.substr(0, end);
    return usablePath(path, true) ? path : View{};
}

struct Launch {
    Text folder, program, command;
};

// Only the loaded module determines the executable. Quotes cannot occur in
// Windows file names. Double a final backslash before the closing argument quote.
bool makeLaunch(View module, View path, Launch& out) {
    out = {};
    const auto last = module.rfind(L'\\');
    if (last == View::npos || !same(module.substr(last + 1), library) ||
        !usablePath(module, false) || !usablePath(path, true)) return false;
    Text folder(module.substr(0, last + 1));
    Text program = folder + executable;
    Text command = L"\"" + program + L"\" --open-path \"";
    const bool finalSlash = path.back() == L'\\';
    if (command.size() + path.size() + finalSlash + 2 > commandLimit) return false;
    command.append(path);
    if (finalSlash) command += L'\\';
    command += L'"';
    out = {std::move(folder), std::move(program), std::move(command)};
    return true;
}

bool ourVerb(const CMINVOKECOMMANDINFO* info) {
    if (!info || info->cbSize < sizeof(*info)) return false;
    // Integer offset 0 is our one menu item. Never dereference another offset.
    if (info->lpVerb && (IS_INTRESOURCE(info->lpVerb) || _stricmp(info->lpVerb, "Uniinstaller") != 0)) return false;
    if (info->fMask & CMIC_MASK_UNICODE) {
        if (info->cbSize < sizeof(CMINVOKECOMMANDINFOEX)) return false;
        const auto wide = reinterpret_cast<const CMINVOKECOMMANDINFOEX*>(info)->lpVerbW;
        if (wide && (IS_INTRESOURCE(wide) || !same(wide, verb))) return false;
    }
    return true;
}

bool ordinaryLevel(DWORD elevated, DWORD integrity) {
    return !elevated && integrity == SECURITY_MANDATORY_MEDIUM_RID;
}

struct Selection {
    Text path;
    ULONGLONG offered = 0;

    bool beginQuery(UINT first, UINT last, UINT flags) {
        offered = 0;
        // Explorer queries a shortcut's target as a single item even in a group.
        // CMF_VERBSONLY distinguishes that lookup from the real selection.
        return !path.empty() && first <= last && !(flags & (CMF_VERBSONLY | CMF_DEFAULTONLY | CMF_NOVERBS));
    }
    bool consume(ULONGLONG current) {
        const auto previous = std::exchange(offered, 0);
        return previous && previous == current && !path.empty();
    }
};

#ifndef MENU_TEST
constexpr CLSID handlerId = {0xb45f0d37, 0x76ef, 0x40ca, {0x8c, 0xc8, 0xd8, 0x00, 0xe7, 0x9d, 0x48, 0xe4}};
constexpr wchar_t classId[] = L"{b45f0d37-76ef-40ca-8cc8-d800e79d48e4}";
constexpr wchar_t serverKey[] = LR"(Software\Classes\CLSID\{b45f0d37-76ef-40ca-8cc8-d800e79d48e4}\InprocServer32)";
extern "C" IMAGE_DOS_HEADER __ImageBase;
HINSTANCE instance() { return reinterpret_cast<HINSTANCE>(&__ImageBase); }

Text modulePath() {
    Text path(MAX_PATH, 0);
    for (;;) {
        const DWORD size = GetModuleFileNameW(instance(), path.data(), static_cast<DWORD>(path.size()));
        if (!size) return {};
        if (size < path.size()) {
            path.resize(size);
            return path;
        }
        if (path.size() >= commandLimit) return {};
        path.resize(path.size() * 2);
    }
}

bool matches(HKEY root, const wchar_t* subkey, const wchar_t* name, View expected) {
    Text value(expected.size() + 1, 0);
    DWORD size = static_cast<DWORD>(value.size() * sizeof(wchar_t));
    const auto rc = RegGetValueW(root, subkey, name, RRF_RT_REG_SZ | RRF_NOEXPAND, nullptr, value.data(), &size);
    return rc == ERROR_SUCCESS && size == value.size() * sizeof(wchar_t) &&
        same(View(value.data(), expected.size()), expected);
}

// No registry handles survive the call. Recheck both the opt-out and the
// installation when the user invokes a previously displayed menu item.
ULONGLONG registration(View module) {
    DWORD marker = 0, bytes = sizeof(marker);
    const auto rc = RegGetValueW(HKEY_CURRENT_USER, LR"(Software\github\Uniinstaller)", L"ExplorerMenu",
                                 RRF_RT_REG_DWORD, nullptr, &marker, &bytes);
    if (rc != ERROR_FILE_NOT_FOUND && rc != ERROR_PATH_NOT_FOUND && (rc != ERROR_SUCCESS || !marker)) return 0;
    if (module.empty() ||
        !matches(HKEY_CURRENT_USER, LR"(Software\Classes\exefile\shellex\ContextMenuHandlers\Uniinstaller)", nullptr, classId) ||
        !matches(HKEY_CURRENT_USER, LR"(Software\Classes\Directory\shellex\ContextMenuHandlers\Uniinstaller)", nullptr, classId)) return 0;
    struct ServerKey {
        HKEY key = nullptr;
        ~ServerKey() { if (key) RegCloseKey(key); }
    } server;
    FILETIME stamp{};
    if (RegOpenKeyExW(HKEY_CURRENT_USER, serverKey, 0, KEY_QUERY_VALUE, &server.key) != ERROR_SUCCESS ||
        !matches(server.key, nullptr, nullptr, module) ||
        !matches(server.key, nullptr, L"ThreadingModel", L"Apartment") ||
        RegQueryInfoKeyW(server.key, nullptr, nullptr, nullptr, nullptr, nullptr, nullptr,
                         nullptr, nullptr, nullptr, nullptr, &stamp) != ERROR_SUCCESS) return 0;
    return (static_cast<ULONGLONG>(stamp.dwHighDateTime) << 32) | stamp.dwLowDateTime;
}

bool ordinaryUser() {
    HANDLE token = nullptr;
    if (OpenThreadToken(GetCurrentThread(), TOKEN_QUERY, TRUE, &token)) {
        CloseHandle(token);
        return false;
    }
    if (GetLastError() != ERROR_NO_TOKEN ||
        !OpenProcessToken(GetCurrentProcess(), TOKEN_QUERY, &token)) return false;
    TOKEN_ELEVATION elevation{};
    DWORD bytes = 0;
    alignas(TOKEN_MANDATORY_LABEL) BYTE buffer[sizeof(TOKEN_MANDATORY_LABEL) + SECURITY_MAX_SID_SIZE]{};
    const bool ok = GetTokenInformation(token, TokenElevation, &elevation, sizeof(elevation), &bytes) &&
                    GetTokenInformation(token, TokenIntegrityLevel, buffer, sizeof(buffer), &bytes);
    CloseHandle(token);
    if (!ok) return false;
    auto* sid = reinterpret_cast<TOKEN_MANDATORY_LABEL*>(buffer)->Label.Sid;
    if (!IsValidSid(sid) || *GetSidSubAuthorityCount(sid) != 1) return false;
    return ordinaryLevel(elevation.TokenIsElevated, *GetSidSubAuthority(sid, 0));
}

bool ordinaryFile(const wchar_t* path) {
    const DWORD attributes = GetFileAttributesW(path);
    return attributes != INVALID_FILE_ATTRIBUTES && !(attributes & (FILE_ATTRIBUTE_DIRECTORY | FILE_ATTRIBUTE_REPARSE_POINT));
}

HRESULT launch(Selection& selection, const CMINVOKECOMMANDINFO* info) {
    if (!selection.offered || !ourVerb(info) || !ordinaryUser()) return E_ACCESSDENIED;
    const auto module = modulePath();
    Launch plan;
    if (!makeLaunch(module, selection.path, plan)) return E_INVALIDARG;
    const auto root = plan.folder.substr(0, plan.folder[1] == L':' ? 3 : 7);
    const auto drive = GetDriveTypeW(root.c_str());
    if ((drive != DRIVE_FIXED && drive != DRIVE_REMOVABLE && drive != DRIVE_RAMDISK) ||
        !ordinaryFile(module.c_str()) || !ordinaryFile(plan.program.c_str()) ||
        !selection.consume(registration(module))) return E_ACCESSDENIED;
    STARTUPINFOW startup{};
    startup.cb = sizeof(startup);
    PROCESS_INFORMATION process{};
    if (!CreateProcessW(plan.program.c_str(), plan.command.data(), nullptr, nullptr, FALSE, 0,
                        nullptr, plan.folder.c_str(), &startup, &process)) return HRESULT_FROM_WIN32(GetLastError());
    CloseHandle(process.hThread);
    CloseHandle(process.hProcess);
    return S_OK;
}

// Draw our own 32-bit icon resource into a transparent menu bitmap. No icon
// extraction, shell lookup or target access on the Explorer UI thread.
HBITMAP menuBitmap() {
    const int w = GetSystemMetrics(SM_CXSMICON), h = GetSystemMetrics(SM_CYSMICON);
    if (w < 1 || h < 1 || w > 256 || h > 256) return nullptr;
    auto icon = static_cast<HICON>(LoadImageW(instance(), MAKEINTRESOURCEW(1), IMAGE_ICON, w, h, LR_DEFAULTCOLOR));
    if (!icon) return nullptr;
    BITMAPINFO info{};
    info.bmiHeader = {sizeof(BITMAPINFOHEADER), w, -h, 1, 32, BI_RGB};
    void* bits = nullptr;
    HBITMAP image = CreateDIBSection(nullptr, &info, DIB_RGB_COLORS, &bits, nullptr, 0);
    HDC dc = CreateCompatibleDC(nullptr);
    bool ok = false;
    if (dc && image && bits) {
        ZeroMemory(bits, static_cast<size_t>(w) * h * 4);
        if (auto old = SelectObject(dc, image)) {
            ok = DrawIconEx(dc, 0, 0, icon, w, h, 0, nullptr, DI_NORMAL) != FALSE;
            SelectObject(dc, old);
        }
    }
    if (dc) DeleteDC(dc);
    DestroyIcon(icon);
    if (!ok && image) { DeleteObject(image); return nullptr; }
    return image;
}

volatile LONG objects = 0;
volatile LONG locks = 0;

class Handler final : public IShellExtInit, public IContextMenu {
    LONG refs = 1;
    Selection selection;
    HBITMAP bitmap = nullptr;
public:
    Handler() { InterlockedIncrement(&objects); }
    ~Handler() { if (bitmap) DeleteObject(bitmap); InterlockedDecrement(&objects); }
    HRESULT STDMETHODCALLTYPE QueryInterface(REFIID iid, void** out) override {
        if (!out) return E_POINTER;
        *out = nullptr;
        if (iid == IID_IUnknown || iid == IID_IShellExtInit) *out = static_cast<IShellExtInit*>(this);
        else if (iid == IID_IContextMenu) *out = static_cast<IContextMenu*>(this);
        else return E_NOINTERFACE;
        AddRef();
        return S_OK;
    }
    ULONG STDMETHODCALLTYPE AddRef() override { return InterlockedIncrement(&refs); }
    ULONG STDMETHODCALLTYPE Release() override {
        ULONG left = InterlockedDecrement(&refs);
        if (!left) delete this;
        return left;
    }
    HRESULT STDMETHODCALLTYPE Initialize(PCIDLIST_ABSOLUTE, IDataObject* data, HKEY) override {
        selection = {};
        if (!data) return E_INVALIDARG;
        FORMATETC format{CF_HDROP, nullptr, DVASPECT_CONTENT, -1, TYMED_HGLOBAL};
        STGMEDIUM medium{};
        if (data->GetData(&format, &medium) != S_OK) return E_INVALIDARG;
        HRESULT result = E_INVALIDARG;
        if (medium.tymed == TYMED_HGLOBAL && medium.hGlobal) {
            if (const auto* bytes = GlobalLock(medium.hGlobal)) {
                const View path = onePath(bytes, GlobalSize(medium.hGlobal));
                try {
                    if (!path.empty()) { selection.path.assign(path); result = S_OK; }
                } catch (...) { result = E_OUTOFMEMORY; }
                GlobalUnlock(medium.hGlobal);
            }
        }
        ReleaseStgMedium(&medium);
        return result;
    }
    HRESULT STDMETHODCALLTYPE QueryContextMenu(HMENU menu, UINT index, UINT first, UINT last, UINT flags) override {
        if (!selection.beginQuery(first, last, flags) || !menu) return S_OK;
        ULONGLONG current = 0;
        try { current = registration(modulePath()); } catch (...) { return E_OUTOFMEMORY; }
        if (!current) return S_OK;
        if (!bitmap) bitmap = menuBitmap();
        MENUITEMINFOW item{};
        item.cbSize = sizeof(item);
        item.fMask = MIIM_ID | MIIM_STRING | (bitmap ? MIIM_BITMAP : 0);
        item.wID = first;
        item.dwTypeData = const_cast<LPWSTR>(caption);
        item.hbmpItem = bitmap;
        if (!InsertMenuItemW(menu, index, TRUE, &item)) return E_FAIL;
        selection.offered = current;
        return MAKE_HRESULT(SEVERITY_SUCCESS, FACILITY_NULL, 1);
    }
    HRESULT STDMETHODCALLTYPE InvokeCommand(CMINVOKECOMMANDINFO* info) override {
        auto once = std::exchange(selection, {});
        try { return launch(once, info); } catch (...) { return E_OUTOFMEMORY; }
    }
    HRESULT STDMETHODCALLTYPE GetCommandString(UINT_PTR id, UINT type, UINT*, LPSTR text, UINT length) override {
        if (id || !selection.offered) return E_INVALIDARG;
        if (type == GCS_VALIDATEA || type == GCS_VALIDATEW) return S_OK;
        if (!text || !length) return E_INVALIDARG;
        if (type == GCS_VERBA) return StringCchCopyA(text, length, "Uniinstaller");
        if (type == GCS_VERBW) return StringCchCopyW(reinterpret_cast<LPWSTR>(text), length, verb);
        return E_NOTIMPL;
    }
};

class Factory final : public IClassFactory {
    LONG refs = 1;
public:
    Factory() { InterlockedIncrement(&objects); }
    ~Factory() { InterlockedDecrement(&objects); }
    HRESULT STDMETHODCALLTYPE QueryInterface(REFIID iid, void** out) override {
        if (!out) return E_POINTER;
        *out = nullptr;
        if (iid != IID_IClassFactory && iid != IID_IUnknown) return E_NOINTERFACE;
        *out = static_cast<IClassFactory*>(this);
        AddRef();
        return S_OK;
    }
    ULONG STDMETHODCALLTYPE AddRef() override { return InterlockedIncrement(&refs); }
    ULONG STDMETHODCALLTYPE Release() override {
        ULONG left = InterlockedDecrement(&refs);
        if (!left) delete this;
        return left;
    }
    HRESULT STDMETHODCALLTYPE CreateInstance(IUnknown* outer, REFIID iid, void** out) override {
        if (!out) return E_POINTER;
        *out = nullptr;
        if (outer) return CLASS_E_NOAGGREGATION;
        auto* object = new(std::nothrow) Handler;
        if (!object) return E_OUTOFMEMORY;
        HRESULT result = object->QueryInterface(iid, out);
        object->Release();
        return result;
    }
    HRESULT STDMETHODCALLTYPE LockServer(BOOL lock) override {
        if (lock) InterlockedIncrement(&locks);
        else InterlockedDecrement(&locks);
        return S_OK;
    }
};
#endif
}

#ifndef MENU_TEST
_Use_decl_annotations_ STDAPI DllGetClassObject(REFCLSID id, REFIID iid, void** out) {
    if (!out) return E_POINTER;
    *out = nullptr;
    if (id != handlerId) return CLASS_E_CLASSNOTAVAILABLE;
    auto* factory = new(std::nothrow) Factory;
    if (!factory) return E_OUTOFMEMORY;
    HRESULT result = factory->QueryInterface(iid, out);
    factory->Release();
    return result;
}
_Use_decl_annotations_ STDAPI DllCanUnloadNow() {
    return !InterlockedCompareExchange(&objects, 0, 0) && !InterlockedCompareExchange(&locks, 0, 0) ? S_OK : S_FALSE;
}
#endif
