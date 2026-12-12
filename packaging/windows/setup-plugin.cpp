#include <windows.h>
#include <pluginapi.h>
#include <aclapi.h>
#include <bcrypt.h>
#include <msi.h>
#include <msiquery.h>
#include <restartmanager.h>
#include <sddl.h>
#include <shellapi.h>
#include <shlobj.h>

#include <algorithm>
#include <array>
#include <filesystem>
#include <memory>
#include <set>
#include <string>
#include <vector>
#pragma comment(lib,"rstrtmgr.lib")

namespace fs = std::filesystem;
using std::wstring;
using Bytes = std::vector<unsigned char>;
const wstring slug = SETUP_SLUG;
const wstring arp = L"Software\\Microsoft\\Windows\\CurrentVersion\\Uninstall\\" + slug;
const wstring pending = L"Software\\" + slug + L"\\Setup";
const wchar_t* stamp = L".clipp-rs-install.ini";

struct Failure { DWORD code; wstring message; };
[[noreturn]] void fail(const wchar_t* message, DWORD code = ERROR_INVALID_DATA) { throw Failure{code, message}; }
void check(LONG status, const wchar_t* message) { if (status != ERROR_SUCCESS) fail(message, status); }
bool eq(const wstring& a, const wstring& b) { return CompareStringOrdinal(a.c_str(), -1, b.c_str(), -1, TRUE) == CSTR_EQUAL; }

struct Close { void operator()(void* h) const { if (h && h != INVALID_HANDLE_VALUE) CloseHandle(h); } };
using Handle = std::unique_ptr<void, Close>;
struct FreeLocal { void operator()(void* p) const { LocalFree(p); } };
using Local = std::unique_ptr<void, FreeLocal>;
struct Msi { MSIHANDLE h{}; ~Msi() { if (h) MsiCloseHandle(h); } };

fs::path known(REFKNOWNFOLDERID id) {
    PWSTR p{};
    if (FAILED(SHGetKnownFolderPath(id, 0, nullptr, &p))) fail(L"Windows could not locate a user folder.");
    fs::path result(p);
    CoTaskMemFree(p);
    return result;
}

wstring value(const wstring& key, const wstring& name) {
    DWORD bytes{};
    constexpr DWORD flags = RRF_RT_REG_SZ | RRF_SUBKEY_WOW6464KEY;
    auto s = RegGetValueW(HKEY_CURRENT_USER, key.c_str(), name.c_str(), flags, nullptr, nullptr, &bytes);
    if (s == ERROR_FILE_NOT_FOUND || s == ERROR_PATH_NOT_FOUND) return {};
    check(s, L"A setup registry value is unreadable.");
    if (bytes > 65536) fail(L"A setup registry value is invalid.");
    std::vector<wchar_t> text(bytes / sizeof(wchar_t) + 1);
    check(RegGetValueW(HKEY_CURRENT_USER, key.c_str(), name.c_str(), flags, nullptr, text.data(), &bytes),
          L"A setup registry value is unreadable.");
    return text.data();
}

void set_pending(const wchar_t* name, const wstring& id) {
    HKEY key{};
    check(RegCreateKeyExW(HKEY_CURRENT_USER, pending.c_str(), 0, nullptr, 0, KEY_SET_VALUE | KEY_WOW64_64KEY,
                          nullptr, &key, nullptr), L"Could not open the pending Setup record.");
    auto s = id.empty() ? RegDeleteValueW(key, name) :
        RegSetValueExW(key, name, 0, REG_SZ, reinterpret_cast<const BYTE*>(id.c_str()),
                       static_cast<DWORD>((id.size() + 1) * sizeof(wchar_t)));
    if (s == ERROR_SUCCESS) s = RegFlushKey(key);
    RegCloseKey(key);
    if (s != ERROR_FILE_NOT_FOUND) check(s, L"Could not save the pending Setup record.");
}
void set_erase(const wstring& id) { set_pending(L"EraseIdentity",id); }

struct Principal {
    alignas(void*) std::array<BYTE, sizeof(TOKEN_USER) + SECURITY_MAX_SID_SIZE> storage{};
    PSID user{};
    Local installer;
    Principal() {
        DWORD size{};
        if (!GetTokenInformation(GetCurrentProcessToken(), TokenUser, storage.data(),
                                 static_cast<DWORD>(storage.size()), &size)) fail(L"Could not identify the Windows user.");
        user = reinterpret_cast<TOKEN_USER*>(storage.data())->User.Sid;
        PSID sid{};
        if (!ConvertStringSidToSidW(L"S-1-5-80-956008885-3418522649-1831038044-1853292631-2271478464", &sid))
            fail(L"Could not identify Windows Installer.");
        installer.reset(sid);
    }
    bool trusted(PSID sid) const {
        return sid && (EqualSid(sid, user) || IsWellKnownSid(sid, WinLocalSystemSid) ||
                       IsWellKnownSid(sid, WinBuiltinAdministratorsSid) || EqualSid(sid, installer.get()));
    }
};
const Principal& principal() { static const Principal user; return user; }

bool private_acl(HANDLE h, bool children, bool desktop = false) {
    PSID owner{};
    PACL acl{};
    PSECURITY_DESCRIPTOR raw{};
    check(GetSecurityInfo(h, SE_FILE_OBJECT, OWNER_SECURITY_INFORMATION | DACL_SECURITY_INFORMATION,
                          &owner, nullptr, &acl, nullptr, &raw), L"Could not verify a folder's permissions.");
    Local security(raw);
    bool safe = acl && principal().trusted(owner);
    bool shared = false;
    constexpr DWORD modify = FILE_GENERIC_READ | FILE_GENERIC_WRITE | FILE_GENERIC_EXECUTE | DELETE;
    DWORD mask = DELETE | WRITE_DAC | WRITE_OWNER | FILE_DELETE_CHILD | GENERIC_ALL | GENERIC_WRITE;
    if (children) mask |= FILE_ADD_FILE | FILE_ADD_SUBDIRECTORY | FILE_WRITE_ATTRIBUTES;
    for (WORD i = 0; safe && i < acl->AceCount; ++i) {
        void* raw_ace{};
        if (!GetAce(acl, i, &raw_ace)) fail(L"Could not read the folder's permissions.");
        auto ace = static_cast<ACCESS_ALLOWED_ACE*>(raw_ace);
        bool inherited_only = (ace->Header.AceFlags & INHERIT_ONLY_ACE) != 0;
        if (inherited_only && !children) continue;
        if (ace->Header.AceType == ACCESS_DENIED_ACE_TYPE) continue;
        if (desktop && ace->Header.AceType == ACCESS_ALLOWED_ACE_TYPE && (ace->Mask & mask) &&
            !(ace->Mask & ~modify) && IsWellKnownSid(&ace->SidStart, WinBuiltinUsersSid)) {
            shared = true;
            continue;
        }
        safe = ace->Header.AceType == ACCESS_ALLOWED_ACE_TYPE &&
               (!(ace->Mask & mask) || principal().trusted(&ace->SidStart) ||
                (inherited_only && IsWellKnownSid(&ace->SidStart, WinCreatorOwnerSid)));
    }
    if (!safe) {
        wchar_t path[MAX_PATH + 8]{};
        auto n = GetFinalPathNameByHandleW(h,path,ARRAYSIZE(path),FILE_NAME_NORMALIZED | VOLUME_NAME_DOS);
        wstring location = n > 4 && n < ARRAYSIZE(path) ? wstring(path + 4) : L"the selected folder";
        throw Failure{ERROR_ACCESS_DENIED,L"Setup could not verify private access to " + location + L"."};
    }
    return shared;
}

void spelling(const fs::path& path) {
    auto s = path.native();
    if (s.size() < 3 || s.size() >= MAX_PATH || !iswalpha(s[0]) || s.substr(1, 2) != L":\\" ||
        GetDriveTypeW(path.root_path().c_str()) != DRIVE_FIXED ||
        s.find_first_of(L":/\"<>|?*", 2) != wstring::npos || (s.size() > 3 && s.back() == L'\\'))
        fail(L"Choose a folder on a local fixed drive.");
    for (const auto& part : path.relative_path()) {
        auto n = part.native();
        if (n.empty() || n.back() == L'.' || n.back() == L' ' ||
            std::any_of(n.begin(), n.end(), [](wchar_t c) { return c < L' '; })) fail(L"The folder name is invalid.");
    }
    if (s.find(L"\\\\", 2) != wstring::npos) fail(L"The folder name is invalid.");
}

DWORD attrs(const fs::path& path) {
    auto a = GetFileAttributesW(path.c_str());
    if (a == INVALID_FILE_ATTRIBUTES) {
        auto err = GetLastError();
        if (err != ERROR_FILE_NOT_FOUND && err != ERROR_PATH_NOT_FOUND) fail(L"A setup path is inaccessible.", err);
    }
    return a;
}

BY_HANDLE_FILE_INFORMATION inspect(HANDLE h, const fs::path& expected, bool directory) {
    BY_HANDLE_FILE_INFORMATION i{};
    if (!GetFileInformationByHandle(h, &i)) fail(L"Could not inspect a setup path.");
    if ((i.dwFileAttributes & FILE_ATTRIBUTE_REPARSE_POINT) ||
        ((i.dwFileAttributes & FILE_ATTRIBUTE_DIRECTORY) != 0) != directory || (!directory && i.nNumberOfLinks != 1))
        fail(L"Setup cannot use a link or redirected path here.");
    wchar_t final_path[MAX_PATH + 8]{};
    auto n = GetFinalPathNameByHandleW(h, final_path, ARRAYSIZE(final_path), FILE_NAME_NORMALIZED | VOLUME_NAME_DOS);
    if (n == 0 || n >= ARRAYSIZE(final_path) || !eq(final_path, L"\\\\?\\" + expected.native()))
        fail(L"Use the full local folder name without aliases or redirection.");
    return i;
}

Handle open_checked(const fs::path& path, bool dir, DWORD access, DWORD sharing) {
    Handle h(CreateFileW(path.c_str(), access, sharing, nullptr, OPEN_EXISTING,
                         FILE_FLAG_OPEN_REPARSE_POINT | (dir ? FILE_FLAG_BACKUP_SEMANTICS : 0), nullptr));
    if (h.get() == INVALID_HANDLE_VALUE) fail(L"A clipp-rs file or folder is in use or inaccessible.", GetLastError());
    inspect(h.get(), path, dir);
    return h;
}

// Metadata-only opens do not participate in Windows share-mode checks.
constexpr DWORD dir_access = READ_CONTROL | FILE_READ_ATTRIBUTES | FILE_LIST_DIRECTORY;
constexpr DWORD pin_share = FILE_SHARE_READ | FILE_SHARE_WRITE;

// Pin existing ancestors against renames. Only the nearest existing parent
// needs to forbid other users from adding children in the destination.
std::vector<Handle> protect(const fs::path& target, bool* shared_desktop = nullptr) {
    spelling(target);
    if (target == target.root_path()) fail(L"Choose a folder below the drive root.");
    std::vector<fs::path> chain;
    for (auto p = target.parent_path();; p = p.parent_path()) {
        if (attrs(p) != INVALID_FILE_ATTRIBUTES) chain.push_back(p);
        if (p == p.root_path()) break;
    }
    std::vector<Handle> pins;
    for (auto it = chain.rbegin(); it != chain.rend(); ++it) {
        auto h = open_checked(*it, true, dir_access, pin_share);
        private_acl(h.get(), *it == chain.front());
        pins.push_back(std::move(h));
    }
    if (attrs(target) != INVALID_FILE_ATTRIBUTES) {
        auto dir = open_checked(target, true, dir_access, pin_share);
        bool shared = private_acl(dir.get(), true, shared_desktop != nullptr);
        if (shared_desktop && (shared || *shared_desktop)) {
            *shared_desktop = true;
            pins.push_back(std::move(dir));
        }
    }
    return pins;
}

bool inside(const fs::path& child, const fs::path& parent) {
    auto a = child.begin();
    for (const auto& b : parent) {
        if (a == child.end() || !eq(a->native(), b.native())) return false;
        ++a;
    }
    return true;
}
bool overlaps(const fs::path& a, const fs::path& b) { return inside(a,b) || inside(b,a); }

struct Lease {
    fs::path path;
    std::vector<Handle> pins;
    Handle root, file;
    bool new_root{}, new_file{};
    explicit Lease(fs::path p, bool erase_requested = false) : path(std::move(p)), pins(protect(path)) {
        new_root = CreateDirectoryW(path.c_str(), nullptr) != FALSE;
        if (!new_root && GetLastError() != ERROR_ALREADY_EXISTS) fail(L"Could not open the clipp-rs data folder.");
        root = open_checked(path, true, dir_access | (erase_requested ? DELETE : 0), pin_share);
        private_acl(root.get(), true);
        auto lock = path / L"engine.lock";
        file.reset(CreateFileW(lock.c_str(), GENERIC_READ | GENERIC_WRITE | DELETE, FILE_SHARE_DELETE, nullptr,
                               OPEN_ALWAYS, FILE_FLAG_OPEN_REPARSE_POINT, nullptr));
        auto err = GetLastError();
        if (file.get() == INVALID_HANDLE_VALUE) {
            if (err == ERROR_SHARING_VIOLATION) fail(L"Quit clipp-rs from the tray and wait for saves to finish.", 32);
            fail(L"Could not lock the recording library.", err);
        }
        new_file = err != ERROR_ALREADY_EXISTS;
        inspect(file.get(), lock, false);
    }
    wstring identity() const {
        auto i = inspect(root.get(), path, true);
        wchar_t id[40]{};
        swprintf_s(id, L"%08lX-%08lX%08lX", i.dwVolumeSerialNumber, i.nFileIndexHigh, i.nFileIndexLow);
        return id;
    }
    ~Lease() {
        if (new_file && file) {
            FILE_DISPOSITION_INFO remove{TRUE};
            SetFileInformationByHandle(file.get(), FileDispositionInfo, &remove, sizeof(remove));
        }
        file.reset(); root.reset();
        if (new_root) RemoveDirectoryW(path.c_str());
    }
};

wstring digest(HANDLE h) {
    BCRYPT_ALG_HANDLE alg{};
    if (BCryptOpenAlgorithmProvider(&alg, BCRYPT_SHA256_ALGORITHM, nullptr, 0) < 0) fail(L"SHA-256 is unavailable.");
    struct AlgGuard { BCRYPT_ALG_HANDLE h; ~AlgGuard(){ BCryptCloseAlgorithmProvider(h,0); } } close_alg{alg};
    BCRYPT_HASH_HANDLE hash{};
    if (BCryptCreateHash(alg, &hash, nullptr, 0, nullptr, 0, 0) < 0) fail(L"Could not start payload verification.");
    struct HashGuard { BCRYPT_HASH_HANDLE h; ~HashGuard(){ BCryptDestroyHash(h); } } close_hash{hash};
    Bytes block(256 * 1024);
    DWORD n{};
    for (;;) {
        if (!ReadFile(h, block.data(), static_cast<DWORD>(block.size()), &n, nullptr)) fail(L"Could not read the embedded MSI.");
        if (!n) break;
        if (BCryptHashData(hash, block.data(), n, 0) < 0) fail(L"Could not verify the embedded MSI.");
    }
    std::array<UCHAR, 32> bytes{};
    if (BCryptFinishHash(hash, bytes.data(), static_cast<ULONG>(bytes.size()), 0) < 0) fail(L"Could not verify the embedded MSI.");
    wstring text;
    for (auto b : bytes) {
        static constexpr wchar_t hex[] = L"0123456789abcdef";
        text += hex[b >> 4]; text += hex[b & 15];
    }
    return text;
}

wstring field(MSIHANDLE record, UINT column) {
    wchar_t buf[2048]{};
    DWORD size = ARRAYSIZE(buf);
    check(MsiRecordGetStringW(record, column, buf, &size), L"Invalid MSI metadata.");
    return buf;
}
std::vector<wstring> query(MSIHANDLE db, const wstring& sql) {
    Msi view;
    check(MsiDatabaseOpenViewW(db, sql.c_str(), &view.h), L"Invalid clipp-rs MSI table.");
    check(MsiViewExecute(view.h, 0), L"Could not read MSI metadata.");
    std::vector<wstring> values;
    for (;;) {
        Msi row;
        auto s = MsiViewFetch(view.h, &row.h);
        if (s == ERROR_NO_MORE_ITEMS) return values;
        check(s, L"Invalid MSI metadata.");
        values.push_back(field(row.h,1));
    }
}
wstring property(MSIHANDLE db, const wchar_t* name) {
    auto rows = query(db, L"SELECT `Value` FROM `Property` WHERE `Property`='" + wstring(name) + L"'");
    if (rows.size() != 1 || rows[0].empty()) fail(L"The package identity is missing.");
    return rows.front();
}
struct CI { bool operator()(const wstring& a, const wstring& b) const {
    return CompareStringOrdinal(a.c_str(), -1, b.c_str(), -1, TRUE) == CSTR_LESS_THAN;
}};
using Inventory = std::set<wstring, CI>;
struct Package {
    wstring primary, alternate;
    Inventory files;
    explicit Package(const fs::path& path) {
        Msi db;
        check(MsiOpenDatabaseW(path.c_str(), MSIDBOPEN_READONLY, &db.h), L"Could not open the clipp-rs MSI.");
        if (!eq(property(db.h, L"CLIPPSETUPSLUG"), slug)) fail(L"The package belongs to another installation.");
        primary = property(db.h,L"ProductCode");
        alternate = property(db.h,L"CLIPPALTERNATECODE");
        for (auto& name : query(db.h, L"SELECT `Name` FROM `Registry` WHERE `Key`='" + arp + L"\\Files'")) {
            fs::path rel(name);
            if (rel.is_absolute() || rel.has_root_name() || name.empty()) fail(L"The package file list is invalid.");
            spelling(fs::path(L"C:\\") / rel);
            if (!files.insert(name).second) fail(L"The package file list contains duplicate entries.");
        }
        for (auto f : {stamp,L"Uninstall.exe",L"clipp-engine.exe",L"clipp-dashboard.exe"})
            if (!files.count(f)) fail(L"The package does not contain all clipp-rs files.");
    }
};

struct Installed {
    fs::path path;
    wstring code;
    Inventory files;
    explicit Installed(const wstring& expected) {
        path = value(arp, L"InstallLocation"); code = value(arp,L"ProductCode");
        if (!eq(path.native(),expected)) fail(L"The registered installation changed. Reopen Setup.");
        if (path.empty()) {
            HKEY k{};
            auto status = RegOpenKeyExW(HKEY_CURRENT_USER, arp.c_str(), 0, KEY_READ | KEY_WOW64_64KEY, &k);
            if (status == ERROR_SUCCESS) RegCloseKey(k);
            if (status != ERROR_FILE_NOT_FOUND) fail(L"The clipp-rs installation record is incomplete.");
            return;
        }
        auto pins = protect(path);
        GUID guid{};
        if (FAILED(CLSIDFromString(code.c_str(), &guid))) fail(L"The registered MSI identity is invalid.");
        if (!eq(value(arp + L"\\Locations",code),path.native()))
            fail(L"The program folder does not match the location Windows Installer would remove.");
        wchar_t cached[MAX_PATH]{};
        DWORD size = ARRAYSIZE(cached);
        check(MsiGetProductInfoExW(code.c_str(), nullptr, MSIINSTALLCONTEXT_USERUNMANAGED, INSTALLPROPERTY_LOCALPACKAGE,
                                   cached, &size), L"The current user's Windows Installer registration is unavailable.");
        Package pkg(cached);
        if (!eq(code,pkg.primary) && !eq(code,pkg.alternate)) fail(L"The registered MSI belongs to another product.");
        files = std::move(pkg.files);
        auto marker = path / stamp;
        auto pin = open_checked(marker,false,GENERIC_READ,FILE_SHARE_READ);
        wchar_t location[MAX_PATH]{}, product[128]{};
        GetPrivateProfileStringW(L"Install",L"Path",L"",location,ARRAYSIZE(location),marker.c_str());
        GetPrivateProfileStringW(L"Install",L"Product",L"",product,ARRAYSIZE(product),marker.c_str());
        if (!eq(location,path.native()) || !eq(product,slug)) fail(L"The installation marker does not match Windows Installer.");
    }
};

std::vector<Handle> destination(const Installed& old, const fs::path& target, const fs::path& data, bool prepare = false) {
    // NSIS is 32-bit, so its ProgramFiles known folder points to Program Files (x86).
    wchar_t native[MAX_PATH]{};
    DWORD bytes = sizeof(native);
    check(RegGetValueW(HKEY_LOCAL_MACHINE,L"SOFTWARE\\Microsoft\\Windows\\CurrentVersion",L"ProgramFilesDir",
                       RRF_RT_REG_SZ | RRF_SUBKEY_WOW6464KEY,nullptr,native,&bytes),L"Could not locate Program Files.");
    for (const auto& system_folder : {fs::path(native), known(FOLDERID_ProgramFilesX86)}) {
        if (!inside(target,system_folder)) continue;
        auto parent = target;
        while (parent != system_folder && attrs(parent) == INVALID_FILE_ATTRIBUTES) parent = parent.parent_path();
        Handle writable(CreateFileW(parent.c_str(),FILE_ADD_FILE | FILE_ADD_SUBDIRECTORY,
            FILE_SHARE_READ | FILE_SHARE_WRITE | FILE_SHARE_DELETE,nullptr,OPEN_EXISTING,
            FILE_FLAG_BACKUP_SEMANTICS | FILE_FLAG_OPEN_REPARSE_POINT,nullptr));
        bool denied = writable.get() == INVALID_HANDLE_VALUE && GetLastError() == ERROR_ACCESS_DENIED;
        if (denied || eq(target.native(),system_folder.native())) {
            throw Failure{ERROR_ELEVATION_REQUIRED, L"Program Files is a Windows system folder. This setup installs for your account. Choose " +
                (data.parent_path() / L"Programs" / slug).native() + L" or another folder you can write to."};
        }
        break;
    }
    auto pins = protect(target);
    if (overlaps(target, data) || overlaps(target, data.parent_path() / L"clipp-rs") ||
        overlaps(target, data.parent_path() / L"Packages")) fail(L"Choose a folder outside the recording library and Windows packages.");
#if SETUP_QA
    if (overlaps(target,data.parent_path() / L"Programs" / L"clipp-rs") ||
        overlaps(target,data.parent_path() / L"clipp-rs-installer-tests")) fail(L"Choose a separate QA installation folder.");
#endif
    if (!old.path.empty() && eq(old.path.native(),target.native())) return pins;
    if (!old.path.empty() && overlaps(target,old.path)) fail(L"Choose a folder outside the existing installation.");
    if (prepare) {
        std::vector<fs::path> missing;
        for (auto p = target; attrs(p) == INVALID_FILE_ATTRIBUTES; p = p.parent_path()) missing.push_back(p);
        for (auto it = missing.rbegin(); it != missing.rend(); ++it) {
            if (!CreateDirectoryW(it->c_str(),nullptr)) fail(L"Could not create the selected program folder.",GetLastError());
            pins.push_back(open_checked(*it,true,dir_access,pin_share));
            private_acl(pins.back().get(),true);
        }
        if (missing.empty()) {
            pins.push_back(open_checked(target,true,dir_access,pin_share));
            private_acl(pins.back().get(),true);
        }
    }
    if (attrs(target) != INVALID_FILE_ATTRIBUTES && !fs::is_empty(target)) fail(L"Choose a new or empty folder.");
    return pins;
}

void check_inventory(const Installed& old, const Package* incoming, bool update) {
    if (old.path.empty()) return;
    Inventory names = old.files;
    if (incoming) names.insert(incoming->files.begin(), incoming->files.end());
    for (const auto& name : names) {
        auto path = old.path / name;
        auto pins = protect(path.parent_path());
        auto a = attrs(path);
        if (a == INVALID_FILE_ATTRIBUTES) {
            if (update && old.files.count(name)) fail(L"A registered program file is missing. Run Setup to repair clipp-rs.");
        } else {
            if (!old.files.count(name)) fail(L"A new package file would replace an unrelated file. Move it before updating.");
            auto h = open_checked(path,false,dir_access,FILE_SHARE_READ | FILE_SHARE_WRITE | FILE_SHARE_DELETE);
            private_acl(h.get(),true);
        }
    }
}

void require_closed(const fs::path& path) {
    DWORD session{};
    wchar_t key[CCH_RM_SESSION_KEY + 1]{};
    check(RmStartSession(&session,0,key),L"Could not check running clipp-rs processes.");
    struct End { DWORD handle; ~End(){ RmEndSession(handle); } } end{session};
    auto engine = path / L"clipp-engine.exe", dashboard = path / L"clipp-dashboard.exe";
    LPCWSTR files[]{engine.c_str(),dashboard.c_str()};
    check(RmRegisterResources(session,2,files,0,nullptr,0,nullptr),L"Could not check running clipp-rs processes.");
    UINT needed{}, count{};
    DWORD reasons{};
    auto s = RmGetList(session,&needed,&count,nullptr,&reasons);
    if (s == ERROR_MORE_DATA || needed) fail(L"Quit clipp-rs from the tray and wait for saves to finish.",32);
    check(s,L"Could not check running clipp-rs processes.");
}
template<class T> struct Com { T* p{}; ~Com(){ if (p) p->Release(); } T* operator->() const { return p; } };
struct LinkSource {
    fs::path path;
    Handle dir;
    explicit LinkSource(const fs::path& parent) {
        GUID id{};
        wchar_t name[40]{};
        if (FAILED(CoCreateGuid(&id)) || !StringFromGUID2(id,name,ARRAYSIZE(name))) fail(L"Could not stage the shortcuts.");
        path = parent / (slug + name);
        auto pins = protect(path);
        if (!CreateDirectoryW(path.c_str(),nullptr)) fail(L"Could not stage the shortcuts.");
        dir = open_checked(path,true,dir_access,pin_share);
        private_acl(dir.get(),true);
    }
    ~LinkSource() {
        DeleteFileW((path / L"start.lnk").c_str());
        DeleteFileW((path / L"desktop.lnk").c_str());
        dir.reset();
        RemoveDirectoryW(path.c_str());
    }
};
wstring msi_arg(const wchar_t* name, const fs::path& path) {
    return L" " + wstring(name) + L"=\"" + path.native() + L"\"";
}
constexpr wchar_t desktop_record[] = L"DesktopReceipt";
wstring file_identity(HANDLE h, const fs::path& path) {
    auto info = inspect(h,path,false);
    wchar_t id[40]{};
    swprintf_s(id,L"%08lX-%08lX%08lX",info.dwVolumeSerialNumber,info.nFileIndexHigh,info.nFileIndexLow);
    return id;
}
void unlink_shortcut(Handle& file) {
    FILE_DISPOSITION_INFO_EX remove{FILE_DISPOSITION_FLAG_DELETE | FILE_DISPOSITION_FLAG_POSIX_SEMANTICS};
    if (!SetFileInformationByHandle(file.get(),FileDispositionInfoEx,&remove,sizeof(remove)))
        fail(L"Could not remove the desktop shortcut.",GetLastError());
    file.reset();
}
struct DesktopReceipt {
    wstring code, id, dashboard, registered, destination;
    explicit DesktopReceipt(wstring raw) {
        if (raw.empty()) return;
        for (auto field : {&code,&id,&dashboard,&registered}) {
            auto end = raw.find(L'|');
            if (end == wstring::npos) fail(L"The desktop shortcut record is invalid.");
            *field = raw.substr(0,end);
            raw.erase(0,end+1);
        }
        destination = std::move(raw);
    }
};
struct DesktopPublication {
    std::vector<Handle> pins;
    fs::path path, source;
    Handle previous;
    wstring previous_dashboard;

    void arm(const Installed& old, const fs::path& target) {
        if (!path.empty() && previous)
            set_pending(desktop_record,old.code + L"|" + file_identity(previous.get(),path) + L"|" +
                        previous_dashboard + L"|" + old.path.native() + L"|" + target.native());
    }

    void publish() {
        if (path.empty()) return;
        if (source.empty()) {
            if (previous) unlink_shortcut(previous);
            set_pending(desktop_record,L"");
            return;
        }

        // A same-volume rename publishes a complete shortcut and never writes through an existing name.
        auto input = open_checked(source,false,GENERIC_READ | READ_CONTROL,FILE_SHARE_READ);
        PACL acl{};
        PSECURITY_DESCRIPTOR raw{};
        check(GetSecurityInfo(input.get(),SE_FILE_OBJECT,DACL_SECURITY_INFORMATION,nullptr,nullptr,&acl,nullptr,&raw),
              L"Could not read the staged shortcut permissions.");
        Local security(raw);
        SECURITY_DESCRIPTOR sd{};
        if (!acl || !InitializeSecurityDescriptor(&sd,SECURITY_DESCRIPTOR_REVISION) ||
            !SetSecurityDescriptorDacl(&sd,TRUE,acl,FALSE) ||
            !SetSecurityDescriptorControl(&sd,SE_DACL_PROTECTED,SE_DACL_PROTECTED))
            fail(L"Could not protect the desktop shortcut.");
        SECURITY_ATTRIBUTES permissions{sizeof(permissions),&sd,FALSE};
        auto temp = path.parent_path() / (source.parent_path().filename().native() + L".tmp");
        inspect(pins.back().get(),path.parent_path(),true);
        Handle output(CreateFileW(temp.c_str(),GENERIC_WRITE | READ_CONTROL | DELETE,0,&permissions,CREATE_NEW,
                                 FILE_ATTRIBUTE_NORMAL,nullptr));
        if (output.get() == INVALID_HANDLE_VALUE) fail(L"Could not prepare the desktop shortcut.",GetLastError());
        try {
            inspect(output.get(),temp,false);
            private_acl(output.get(),true);
            std::array<BYTE,4096> block{};
            for (;;) {
                DWORD read{}, written{};
                if (!ReadFile(input.get(),block.data(),static_cast<DWORD>(block.size()),&read,nullptr))
                    fail(L"Could not read the staged shortcut.",GetLastError());
                if (!read) break;
                if (!WriteFile(output.get(),block.data(),read,&written,nullptr) || written != read)
                    fail(L"Could not write the desktop shortcut.");
            }
            if (!FlushFileBuffers(output.get())) fail(L"Could not save the desktop shortcut.",GetLastError());
            if (previous) unlink_shortcut(previous);
            auto name = path.native();
            alignas(FILE_RENAME_INFO) std::array<BYTE,sizeof(FILE_RENAME_INFO) + MAX_PATH*sizeof(wchar_t)> buffer{};
            auto rename = reinterpret_cast<FILE_RENAME_INFO*>(buffer.data());
            rename->FileNameLength = static_cast<DWORD>(name.size()*sizeof(wchar_t));
            std::copy(name.begin(),name.end(),rename->FileName);
            if (!SetFileInformationByHandle(output.get(),FileRenameInfo,rename,static_cast<DWORD>(buffer.size())))
                fail(L"Could not publish the desktop shortcut.",GetLastError());
        } catch (...) {
            FILE_DISPOSITION_INFO_EX remove{FILE_DISPOSITION_FLAG_DELETE | FILE_DISPOSITION_FLAG_POSIX_SEMANTICS};
            SetFileInformationByHandle(output.get(),FileDispositionInfoEx,&remove,sizeof(remove));
            throw;
        }
        set_pending(desktop_record,L"");
    }
};
DWORD choice(const wchar_t* name);
fs::path desktop_folder() {
    return SETUP_QA ? known(FOLDERID_LocalAppData) / L"clipp-rs-installer-tests" / slug / L"Desktop" : known(FOLDERID_Desktop);
}
void cleanup_desktop(const wstring& record) {
    if (record.empty()) return;
    DesktopReceipt receipt(record);
    GUID code{};
    DWORD size{};
    if (FAILED(CLSIDFromString(receipt.code.c_str(),&code)) ||
        MsiGetProductInfoExW(receipt.code.c_str(),nullptr,MSIINSTALLCONTEXT_USERUNMANAGED,INSTALLPROPERTY_PRODUCTSTATE,
                            nullptr,&size) != ERROR_UNKNOWN_PRODUCT) fail(L"Windows Installer has not confirmed shortcut cleanup.");
    auto folder = desktop_folder(), path = folder / (slug + L".lnk");
    if (attrs(path) != INVALID_FILE_ATTRIBUTES) {
        bool shared = true;
        auto pins = protect(folder,&shared);
        auto file = open_checked(path,false,DELETE | READ_CONTROL | FILE_READ_ATTRIBUTES,FILE_SHARE_READ);
        if (file_identity(file.get(),path) == receipt.id) {
            private_acl(file.get(),true);
            unlink_shortcut(file);
        }
    }
    set_pending(desktop_record,L"");
}
wstring shell_options(const Installed& old, const fs::path& target, const fs::path& scratch,
                      bool desktop, bool startup, bool installing, DesktopPublication& publication) {
    auto shell = known(FOLDERID_LocalAppData) / L"clipp-rs-installer-tests" / slug;
    auto programs = SETUP_QA ? shell / L"Programs" : known(FOLDERID_Programs);
    wstring run_key = SETUP_QA ? L"Software\\clipp-rs-installer-tests\\" + slug + L"\\Run" :
                                 L"Software\\Microsoft\\Windows\\CurrentVersion\\Run";
    auto run = value(run_key, slug);
    if (!run.empty() && (old.path.empty() || !eq(run,L"\"" + (old.path / L"clipp-engine.exe").native() + L"\" --background")))
        fail(L"A different program owns the clipp-rs sign-in entry.");
    wstring options = L" DESKTOP=" + wstring(desktop ? L"1" : L"0") + L" STARTUP=" + (startup ? L"1" : L"0");
    for (bool is_desktop : {false,true}) {
        bool wanted = installing && (!is_desktop || desktop);
        bool registered = is_desktop && !old.path.empty() && choice(L"Desktop");
        bool managed_before = is_desktop && !old.path.empty() && value(arp,L"DesktopMode") == L"1";
        DesktopReceipt receipt(managed_before ? value(pending,desktop_record) : wstring{});
        bool retry = !receipt.id.empty() &&
            (eq(receipt.destination,old.path.native()) || eq(receipt.registered,old.path.native()));
        if (is_desktop && !wanted && !registered && !retry) continue;
        auto folder = is_desktop ? desktop_folder() : programs;
        auto link_path = folder / (slug + L".lnk");
        bool exists = attrs(link_path) != INVALID_FILE_ATTRIBUTES;
        bool managed = managed_before;
        auto pins = protect(folder,is_desktop ? &managed : nullptr);
        if (managed && !managed_before && registered)
            fail(L"The existing Windows Installer shortcut needs a private Desktop folder.",ERROR_ACCESS_DENIED);
        if (managed) {
            spelling(link_path);
            if (wanted && attrs(folder) == INVALID_FILE_ATTRIBUTES) fail(L"Windows could not locate the Desktop folder.");
            options += L" SHAREDDESKTOP=1";
            publication.path = link_path;
            publication.pins = std::move(pins);
        }
        if (!exists && !wanted) continue;
        Handle h;
        bool retarget = !exists;
        Com<IShellLinkW> link;
        Com<IPersistFile> file;
        wchar_t resolved[MAX_PATH]{};
        constexpr wchar_t collision[] = L"A different shortcut already uses the clipp-rs name. Move or rename that shortcut first.";
        if (FAILED(CoCreateInstance(CLSID_ShellLink,nullptr,CLSCTX_INPROC_SERVER,IID_PPV_ARGS(&link.p))) ||
            FAILED(link->QueryInterface(IID_PPV_ARGS(&file.p)))) fail(L"Windows could not create a shortcut.");
        if (exists) {
            if (old.path.empty() || (is_desktop && !registered && !retry)) fail(collision);
            h = open_checked(link_path,false,managed ? GENERIC_READ | READ_CONTROL : dir_access,
                             managed ? FILE_SHARE_READ | FILE_SHARE_DELETE : FILE_SHARE_READ);
            bool retry_file = retry && receipt.id == file_identity(h.get(),link_path);
            if (managed && !registered && !retry_file) {
                if (wanted) fail(collision);
                continue;
            }
            private_acl(h.get(),true);
            if (FAILED(file->Load(link_path.c_str(),STGM_READ)) ||
                FAILED(link->GetPath(resolved,ARRAYSIZE(resolved),nullptr,SLGP_RAWPATH)))
                fail(collision);
            if (!eq(resolved,(old.path / L"clipp-dashboard.exe").native())) {
                if (!retry_file || !eq(receipt.dashboard,resolved)) fail(collision);
            }
            retarget = wanted && !eq(resolved,(target / L"clipp-dashboard.exe").native());
            if (managed && (!wanted || retarget)) {
                auto removal = open_checked(link_path,false,DELETE | READ_CONTROL | FILE_READ_ATTRIBUTES,FILE_SHARE_READ);
                if (file_identity(h.get(),link_path) != file_identity(removal.get(),link_path))
                    fail(L"The desktop shortcut changed during Setup.");
                h = std::move(removal);
                publication.previous_dashboard = resolved;
            }
        }
        if (managed) publication.previous = std::move(h);
        if (!wanted) continue;
        auto copy = scratch / (is_desktop ? L"desktop.lnk" : L"start.lnk");
        if (!retarget) {
            if (!CopyFileW(link_path.c_str(),copy.c_str(),TRUE)) fail(L"Could not preserve the current shortcut.");
        } else {
            auto dashboard = (target / L"clipp-dashboard.exe").native();
            wchar_t icon[MAX_PATH]{};
            int icon_index{};
            if (exists && SUCCEEDED(link->GetIconLocation(icon,ARRAYSIZE(icon),&icon_index)) && eq(icon,resolved) &&
                FAILED(link->SetIconLocation(dashboard.c_str(),icon_index))) fail(L"Could not retarget the shortcut icon.");
            // Keep the literal target when 32-bit setup and 64-bit Explorer
            // disagree on the location of the Program Files known folder.
            Com<IShellLinkDataList> data;
            DWORD flags{};
            if (FAILED(link->SetPath(dashboard.c_str())) ||
                FAILED(link->QueryInterface(IID_PPV_ARGS(&data.p))) ||
                FAILED(data->GetFlags(&flags)) ||
                FAILED(data->SetFlags(flags | SLDF_DISABLE_KNOWNFOLDER_RELATIVE_TRACKING)) ||
                FAILED(link->SetWorkingDirectory(target.c_str())) ||
                FAILED(file->Save(copy.c_str(),FALSE))) fail(L"Could not preserve the shortcut while moving clipp-rs.");
        }
        if (managed && retarget) publication.source = copy;
        else if (managed) publication.previous.reset(); // The current link is already correct. Only clear its receipt after MSI succeeds.
        options += msi_arg(is_desktop ? L"DESKTOPLINKSOURCE" : L"STARTLINKSOURCE",scratch);
    }
    return options;
}

void collect_erase(const fs::path& dir, const fs::path& lease_path, std::vector<Handle>& nodes) {
    for (const auto& entry : fs::directory_iterator(dir)) {
        auto p = entry.path();
        if (eq(p.native(),lease_path.native())) continue;
        auto a = attrs(p);
        bool subdir = (a & FILE_ATTRIBUTE_DIRECTORY) != 0;
        auto h = open_checked(p,subdir,DELETE | FILE_READ_ATTRIBUTES | READ_CONTROL,FILE_SHARE_READ | FILE_SHARE_WRITE);
        if (subdir) {
            private_acl(h.get(),true);
            collect_erase(p,lease_path,nodes);
        }
        nodes.push_back(std::move(h));
    }
}
void discard(Handle& h) {
    FILE_DISPOSITION_INFO_EX info{FILE_DISPOSITION_FLAG_DELETE | FILE_DISPOSITION_FLAG_IGNORE_READONLY_ATTRIBUTE};
    if (!SetFileInformationByHandle(h.get(),FileDispositionInfoEx,&info,sizeof(info)))
        fail(L"Data cleanup is pending. Close open clipp-rs files and run Setup /UNINSTALL again.",GetLastError());
    h.reset();
}
void erase(Lease& lease) {
    std::vector<Handle> nodes;
    // Open every file for deletion before removing the first recording.
    try {
        collect_erase(lease.path,lease.path / L"engine.lock",nodes);
    } catch (const Failure& e) {
        fail(L"Data cleanup is pending. Close open clipp-rs files and run Setup /UNINSTALL again.",
             e.code == ERROR_SHARING_VIOLATION ? ERROR_BUSY : e.code);
    }
    for (auto& h : nodes) discard(h);
    discard(lease.file);
    discard(lease.root);
    if (attrs(lease.path) != INVALID_FILE_ATTRIBUTES) fail(L"Data cleanup is pending. Run Setup /UNINSTALL again.");
    set_erase(L"");
}

DWORD choice(const wchar_t* name) {
    DWORD result{}, size = sizeof(result);
    check(RegGetValueW(HKEY_CURRENT_USER,arp.c_str(),name,RRF_RT_REG_DWORD | RRF_SUBKEY_WOW6464KEY,
                       nullptr,&result,&size),L"The registered setup choices are invalid.");
    if (result > 1) fail(L"The registered setup choices are invalid.");
    return result;
}
bool completed(UINT s) { return s == 0 || s == ERROR_SUCCESS_REBOOT_REQUIRED || s == ERROR_SUCCESS_REBOOT_INITIATED; }

wstring confirmed_identity(const wstring& intent) {
    // A single flushed registry value binds the consent, product, commit and
    // folder. Interrupted setup can leave "armed", which never authorizes erase.
    constexpr wchar_t prefix[] = L"committed ";
    constexpr size_t offset = ARRAYSIZE(prefix) - 1;
    if (!intent.starts_with(prefix) || intent.size() <= offset + 39 || intent[offset + 38] != L' ')
        fail(L"Windows Installer completion was not confirmed. Your recordings have been kept.");
    auto code = intent.substr(offset,38);
    GUID id{};
    if (FAILED(CLSIDFromString(code.c_str(),&id))) fail(L"The data cleanup record is invalid.");
    DWORD size{};
    auto s = MsiGetProductInfoExW(code.c_str(),nullptr,MSIINSTALLCONTEXT_USERUNMANAGED,INSTALLPROPERTY_PRODUCTSTATE,
                                   nullptr,&size);
    if (s != ERROR_UNKNOWN_PRODUCT) fail(L"Windows Installer has not confirmed removal. Your recordings have been kept.");
    return intent.substr(offset + 39);
}

// A normal launch needs no extra process. For Run as administrator, keep the
// same account, command line and exit code, dropping the split token's elevation.
int personal_setup() {
    auto require = [](BOOL ok) {
        if (!ok) fail(L"Could not start setup with standard user permissions.",GetLastError());
    };
    DWORD size{};
    TOKEN_ELEVATION_TYPE kind{};
    require(GetTokenInformation(GetCurrentProcessToken(),TokenElevationType,&kind,sizeof(kind),&size));
    if (kind != TokenElevationTypeFull) return -1;
    TOKEN_ELEVATION elevation{};
    require(GetTokenInformation(GetCurrentProcessToken(),TokenElevation,&elevation,sizeof(elevation),&size));
    if (!elevation.TokenIsElevated) return -1;

    HANDLE raw{};
    require(OpenProcessToken(GetCurrentProcess(),TOKEN_DUPLICATE | TOKEN_QUERY | TOKEN_ADJUST_DEFAULT |
                             TOKEN_ASSIGN_PRIMARY,&raw));
    Handle current(raw);
    require(CreateRestrictedToken(current.get(),LUA_TOKEN | DISABLE_MAX_PRIVILEGE,
                                  0,nullptr,0,nullptr,0,nullptr,&raw));
    Handle user(raw);
    alignas(DWORD) BYTE sid[SECURITY_MAX_SID_SIZE]{};
    size = sizeof(sid);
    require(CreateWellKnownSid(WinMediumLabelSid,nullptr,sid,&size));
    TOKEN_MANDATORY_LABEL label{{sid,SE_GROUP_INTEGRITY}};
    require(SetTokenInformation(user.get(),TokenIntegrityLevel,&label,sizeof(label) + size));
    require(GetTokenInformation(user.get(),TokenElevation,&elevation,sizeof(elevation),&size));
    if (elevation.TokenIsElevated) fail(L"Start setup without administrator permissions.",ERROR_ACCESS_DENIED);

    wstring image(32768,0), command(GetCommandLineW());
    DWORD length = GetModuleFileNameW(nullptr,image.data(),static_cast<DWORD>(image.size()));
    require(length && length < image.size());
    STARTUPINFOW startup{sizeof(startup)};
    PROCESS_INFORMATION child{};
    require(CreateProcessAsUserW(user.get(),image.c_str(),command.data(),nullptr,nullptr,FALSE,0,
                                 nullptr,nullptr,&startup,&child));
    Handle process(child.hProcess), thread(child.hThread);
    require(WaitForSingleObject(process.get(),INFINITE) == WAIT_OBJECT_0);
    DWORD code{};
    require(GetExitCodeProcess(process.get(),&code));
    return static_cast<int>(code);
}

int run(const std::vector<wstring>& args) {
    if (args.empty()) fail(L"Missing setup action.",ERROR_INVALID_PARAMETER);
    const auto& action = args.front();
    if (action == L"personal") return personal_setup();
    fs::path data = known(FOLDERID_LocalAppData) / slug;
    if (action == L"check" && args.size() == 3) {
        Installed old(args[2]);
        destination(old,args[1],data);
        return 0;
    }
    if ((action == L"install" && args.size() == 8) || (action == L"verify" && args.size() == 3)) {
        // NSIS can inherit an 8.3 alias for its extraction directory from TEMP.
        wchar_t payload[MAX_PATH]{};
        auto length = GetLongPathNameW(args[1].c_str(), payload, ARRAYSIZE(payload));
        if (length >= ARRAYSIZE(payload) || (!length && GetLastError() != ERROR_ACCESS_DENIED))
            fail(L"Could not expand the embedded MSI path.");
        // A traverse-only parent can prevent expansion of an already valid long path.
        const fs::path msi = length ? fs::path(payload) : fs::path(args[1]);
        auto msi_pin = open_checked(msi,false,GENERIC_READ,FILE_SHARE_READ);
        if (!eq(digest(msi_pin.get()),args[2])) fail(L"The embedded Windows Installer package failed SHA-256 verification.",ERROR_CRC);
        Package pkg(msi);
        if (action == L"verify") return 0;
        bool update = args[6] == L"update";
        if ((!update && args[6] != L"install") || (args[4] != L"0" && args[4] != L"1") ||
            (args[5] != L"0" && args[5] != L"1")) fail(L"Invalid setup options.");
        Lease guard(data);
        Installed old(args[7]);
        if (update && (old.path.empty() || !eq(old.path.native(),args[3]))) fail(L"An update requires the current registered installation.");
        auto target = fs::path(args[3]);
        auto target_pins = destination(old,target,data,true);
        std::vector<Handle> old_pins;
        if (!old.path.empty()) {
            old_pins = protect(old.path);
            if (overlaps(old.path,data)) fail(L"The registered folder overlaps the recording library.");
            check_inventory(old,eq(old.path.native(),target.native()) ? &pkg : nullptr,update);
            require_closed(old.path);
        }
        if (!value(pending,L"EraseIdentity").empty())
            fail(L"Finish pending data cleanup with Setup /UNINSTALL, or use /UNINSTALL /REMOVEDATA=0 to keep the data.");
        if (old.path.empty()) cleanup_desktop(value(pending,desktop_record));
        bool desktop = update ? choice(L"Desktop") != 0 : args[4] == L"1";
        bool startup = update ? choice(L"Startup") != 0 : args[5] == L"1";
        LinkSource links(data.parent_path());
        DesktopPublication desktop_link;
        auto options = L"REBOOT=ReallySuppress MSIRESTARTMANAGERCONTROL=Disable" + msi_arg(L"INSTALLFOLDER",target) +
            shell_options(old,target,links.path,desktop,startup,true,desktop_link);
        desktop_link.arm(old,target);
        if (eq(old.code,pkg.primary)) options += L" TRANSFORMS=:Alternate MSINEWINSTANCE=1";
        MsiSetInternalUI(INSTALLUILEVEL_NONE,nullptr);
        auto s = MsiInstallProductW(msi.c_str(),options.c_str());
        if (!completed(s)) fail(L"Windows Installer could not install this version of clipp-rs.",s);
        desktop_link.publish();
        return s;
    }
    if (action == L"uninstall" && args.size() == 3 && (args[2] == L"0" || args[2] == L"1")) {
        bool remove = args[2] == L"1";
        auto intent = value(pending,L"EraseIdentity");
        auto shortcut = value(pending,desktop_record);
        if (args[1].empty() && intent.empty()) {
            if (shortcut.empty() || remove) fail(L"There is no registered installation or pending data cleanup.");
            Lease guard(data);
            Installed absent(args[1]);
            cleanup_desktop(shortcut);
            return 0;
        }
        wstring confirmed;
        if (args[1].empty() && remove) confirmed = confirmed_identity(intent);
        if (args[1].empty() && (!remove || attrs(data) == INVALID_FILE_ATTRIBUTES)) {
            Installed absent(args[1]);
            cleanup_desktop(shortcut);
            set_erase(L"");
            return 0;
        }
        Lease guard(data,remove);
        Installed old(args[1]);
        if (old.path.empty()) {
            if (confirmed.empty() || !eq(confirmed,guard.identity())) fail(L"The recording folder has changed. Its contents have been kept.");
            cleanup_desktop(shortcut);
            erase(guard);
            return 0;
        }
        if (overlaps(old.path,data)) fail(L"The registered folder overlaps the recording library.");
        auto pins = protect(old.path);
        check_inventory(old,nullptr,false);
        require_closed(old.path);
        DesktopPublication desktop_link;
        shell_options(old,{},{},false,false,false,desktop_link);
        desktop_link.arm(old,{});
        auto identity = old.code + L" " + guard.identity();
        if (remove) set_erase(L"armed " + identity);
        else if (!intent.empty()) set_erase(L"");
        MsiSetInternalUI(INSTALLUILEVEL_NONE,nullptr);
        auto s = MsiConfigureProductExW(old.code.c_str(),INSTALLLEVEL_DEFAULT,INSTALLSTATE_ABSENT,
                                        L"REBOOT=ReallySuppress MSIRESTARTMANAGERCONTROL=Disable");
        if (!completed(s)) {
            if (remove) set_erase(L"");
            fail(L"Windows Installer could not remove clipp-rs.",s);
        }
        if (remove) {
            auto receipt = L"committed " + identity;
            set_erase(receipt);
            confirmed_identity(receipt);
        }
        desktop_link.publish();
        if (remove) erase(guard);
        return s;
    }
    fail(L"Invalid setup arguments.",ERROR_INVALID_PARAMETER);
}

// Reuse the mode argument as the return slot. NSIS owns the stack and
// allocates each string with GlobalAlloc, including empty arguments.
int dispatch(stack_t& slot) {
    const bool interactive = eq(slot.text,L"interactive");
    bool checking_directory = false;
    try {
        std::vector<wstring> args;
        // Pop only this call's arguments. The wizard can have its own stack entries.
        if (!slot.next) fail(L"Missing setup action.");
        const wstring action = slot.next->text;
        const size_t count = action == L"personal" ? 1 : action == L"install" ? 8 : 3;
        while (args.size() < count) {
            if (!slot.next) fail(L"Missing setup argument.");
            auto entry = slot.next;
            args.emplace_back(entry->text);
            slot.next = entry->next;
            GlobalFree(entry);
        }
        checking_directory = !args.empty() && args.front() == L"check";
        if (!interactive && !eq(slot.text,L"silent")) fail(L"Invalid setup mode.");
        if (FAILED(CoInitializeEx(nullptr,COINIT_APARTMENTTHREADED))) fail(L"Could not initialize Windows Shell.");
        struct ComGuard { ~ComGuard(){ CoUninitialize(); } } com;
        return run(args);
    } catch (const Failure& e) {
        auto message = e.message + L" (Windows error " + std::to_wstring(e.code) + L")";
        if (interactive && e.code != ERROR_SHARING_VIOLATION && !(checking_directory && e.code == ERROR_ELEVATION_REQUIRED))
            MessageBoxW(nullptr,message.c_str(),L"clipp-rs Setup",MB_OK | MB_ICONERROR);
        OutputDebugStringW(message.c_str());
        return e.code ? static_cast<int>(e.code) : 1;
    } catch (...) {
        if (interactive) MessageBoxW(nullptr,L"Setup could not access the required Windows files.",L"clipp-rs Setup",MB_OK | MB_ICONERROR);
        return 1;
    }
}

extern "C" __declspec(dllexport) void __cdecl Run(HWND,int capacity,wchar_t*,stack_t** stack,extra_parameters*) {
    auto& slot = **stack;
    _itow_s(dispatch(slot),slot.text,capacity,10);
}
