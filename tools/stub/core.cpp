#define WIN32_LEAN_AND_MEAN
#include "core.h"
#if defined(__has_include)
#  if __has_include("version.h")
#    include "version.h"
#  endif
#endif
#ifndef APP_VERSION
#define APP_VERSION L"0.0.0"
#endif

#include <winhttp.h>
#include <wintrust.h>
#include <softpub.h>
#include <wincrypt.h>
#include <bcrypt.h>
#include <shellapi.h>

#include <algorithm>
#include <cstdio>
#include <cstdlib>
#include <cwctype>
#include <mutex>
#include <thread>
#include <utility>

#pragma comment(lib, "winhttp.lib")
#pragma comment(lib, "wintrust.lib")
#pragma comment(lib, "crypt32.lib")
#pragma comment(lib, "bcrypt.lib")
#pragma comment(lib, "shell32.lib")
#pragma comment(lib, "user32.lib")

static const std::wstring kUserAgent = std::wstring(L"WhaleShell/") + APP_VERSION;
static const wchar_t* kMetadataUrls[] = {
    L"https://builds.dotnet.microsoft.com/dotnet/release-metadata/11.0/releases.json",
    L"https://dotnetcli.blob.core.windows.net/dotnet/release-metadata/11.0/releases.json"
};

std::wstring FormatWinError(const wchar_t* what, DWORD code) {
    wchar_t buf[64];
    swprintf_s(buf, L"%lu", (unsigned long)code);
    return std::wstring(what) + L"（错误码 " + buf + L"）";
}

bool IsAdminUser() {
    TOKEN_ELEVATION elevation{};
    DWORD size = sizeof(elevation);
    if (!GetTokenInformation(GetCurrentProcessToken(), TokenElevation, &elevation, sizeof(elevation), &size))
        return false;
    return elevation.TokenIsElevated != 0;
}

bool DetectDotNet11() {
    wchar_t pf[MAX_PATH] = { 0 };
    DWORD n = GetEnvironmentVariableW(L"ProgramFiles", pf, MAX_PATH);
    std::wstring root = (n > 0 && n < MAX_PATH) ? std::wstring(pf) : L"C:\\Program Files";
    std::wstring dir = root + L"\\dotnet\\shared\\Microsoft.WindowsDesktop.App";
    WIN32_FIND_DATAW fd{};
    HANDLE h = FindFirstFileW((dir + L"\\*").c_str(), &fd);
    if (h == INVALID_HANDLE_VALUE) return false;
    bool found = false;
    do {
        if ((fd.dwFileAttributes & FILE_ATTRIBUTE_DIRECTORY) && fd.cFileName[0] != L'.') {
            if (_wtoi(fd.cFileName) == 11) {
                found = true;
                break;
            }
        }
    } while (FindNextFileW(h, &fd));
    FindClose(h);
    return found;
}

static std::wstring Utf8ToWide(const std::string& text) {
    if (text.empty()) return std::wstring();
    int need = MultiByteToWideChar(CP_UTF8, 0, text.data(), (int)text.size(), nullptr, 0);
    if (need <= 0) return std::wstring();
    std::wstring out((size_t)need, L'\0');
    MultiByteToWideChar(CP_UTF8, 0, text.data(), (int)text.size(), out.data(), need);
    return out;
}

static HINTERNET OpenWebSession() {
    HINTERNET h = WinHttpOpen(kUserAgent.c_str(), WINHTTP_ACCESS_TYPE_AUTOMATIC_PROXY,
                              WINHTTP_NO_PROXY_NAME, WINHTTP_NO_PROXY_BYPASS, 0);
    if (!h)
        h = WinHttpOpen(kUserAgent.c_str(), WINHTTP_ACCESS_TYPE_DEFAULT_PROXY,
                        WINHTTP_NO_PROXY_NAME, WINHTTP_NO_PROXY_BYPASS, 0);
    if (h) WinHttpSetTimeouts(h, 10000, 15000, 15000, 20000);
    return h;
}

struct HttpRequest {
    HINTERNET session = nullptr;
    HINTERNET connect = nullptr;
    HINTERNET request = nullptr;
    DWORD status = 0;
    std::wstring finalUrl;

    ~HttpRequest() { Close(); }

    void Close() {
        if (request) { WinHttpCloseHandle(request); request = nullptr; }
        if (connect) { WinHttpCloseHandle(connect); connect = nullptr; }
        if (session) { WinHttpCloseHandle(session); session = nullptr; }
    }
};

static std::wstring SimpleResolve(const std::wstring& base, const std::wstring& location) {
    if (location.find(L"://") != std::wstring::npos) return location;
    size_t p = base.find(L"://");
    if (p == std::wstring::npos) return location;
    size_t slash = base.find(L'/', p + 3);
    std::wstring origin = slash == std::wstring::npos ? base : base.substr(0, slash);
    if (!location.empty() && location[0] == L'/') return origin + location;
    return origin + L"/" + location;
}

// 发起 GET 请求并返回已收到响应头的请求；手动跟随最多 6 次重定向
static bool HttpStart(const std::wstring& url, const std::wstring& extraHeaders, HttpRequest& out, std::wstring& error) {
    out.Close();
    out.session = OpenWebSession();
    if (!out.session) {
        error = FormatWinError(L"无法初始化网络连接", GetLastError());
        return false;
    }
    std::wstring current = url;
    for (int hop = 0; hop <= 6; ++hop) {
        URL_COMPONENTS uc{};
        uc.dwStructSize = sizeof(uc);
        wchar_t scheme[16] = { 0 };
        wchar_t host[256] = { 0 };
        wchar_t path[4096] = { 0 };
        uc.lpszScheme = scheme;
        uc.dwSchemeLength = 16;
        uc.lpszHostName = host;
        uc.dwHostNameLength = 256;
        uc.lpszUrlPath = path;
        uc.dwUrlPathLength = 4096;
        if (!WinHttpCrackUrl(current.c_str(), (DWORD)current.size(), 0, &uc)) {
            error = FormatWinError(L"下载地址无效", GetLastError());
            return false;
        }
        host[std::min<DWORD>(uc.dwHostNameLength, 255)] = 0;
        path[std::min<DWORD>(uc.dwUrlPathLength, 4095)] = 0;
        const wchar_t* requestPath = path[0] ? path : L"/";

        HINTERNET connect = WinHttpConnect(out.session, host, uc.nPort, 0);
        if (!connect) {
            error = FormatWinError(L"无法连接下载服务器", GetLastError());
            return false;
        }
        DWORD flags = uc.nScheme == INTERNET_SCHEME_HTTPS ? WINHTTP_FLAG_SECURE : 0;
        HINTERNET request = WinHttpOpenRequest(connect, L"GET", requestPath, nullptr,
                                               WINHTTP_NO_REFERER, WINHTTP_DEFAULT_ACCEPT_TYPES, flags);
        if (!request) {
            error = FormatWinError(L"无法创建下载请求", GetLastError());
            WinHttpCloseHandle(connect);
            return false;
        }
        if (!extraHeaders.empty()) {
            WinHttpAddRequestHeaders(request, extraHeaders.c_str(), (DWORD)-1,
                                     WINHTTP_ADDREQ_FLAG_ADD | WINHTTP_ADDREQ_FLAG_REPLACE);
        }
        BOOL ok = WinHttpSendRequest(request, WINHTTP_NO_ADDITIONAL_HEADERS, 0, WINHTTP_NO_REQUEST_DATA, 0, 0, 0)
               && WinHttpReceiveResponse(request, nullptr);
        if (!ok) {
            DWORD e = GetLastError();
            WinHttpCloseHandle(request);
            WinHttpCloseHandle(connect);
            error = FormatWinError(L"访问下载地址失败", e);
            return false;
        }
        DWORD status = 0;
        DWORD statusSize = sizeof(status);
        if (!WinHttpQueryHeaders(request, WINHTTP_QUERY_STATUS_CODE | WINHTTP_QUERY_FLAG_NUMBER,
                                 WINHTTP_HEADER_NAME_BY_INDEX, &status, &statusSize, WINHTTP_NO_HEADER_INDEX)) {
            DWORD e = GetLastError();
            WinHttpCloseHandle(request);
            WinHttpCloseHandle(connect);
            error = FormatWinError(L"读取服务器响应失败", e);
            return false;
        }
        if (status == 301 || status == 302 || status == 303 || status == 307 || status == 308) {
            wchar_t location[2048] = { 0 };
            DWORD locationSize = sizeof(location);
            BOOL hasLocation = WinHttpQueryHeaders(request, WINHTTP_QUERY_LOCATION, WINHTTP_HEADER_NAME_BY_INDEX,
                                                   location, &locationSize, WINHTTP_NO_HEADER_INDEX);
            WinHttpCloseHandle(request);
            WinHttpCloseHandle(connect);
            if (!hasLocation) {
                error = L"服务器重定向地址缺失。";
                return false;
            }
            location[2047] = 0;
            current = SimpleResolve(current, location);
            continue;
        }
        out.connect = connect;
        out.request = request;
        out.status = status;
        out.finalUrl = current;
        return true;
    }
    error = L"重定向次数过多。";
    return false;
}

bool HttpProbe(const std::wstring& url, long long& total, bool& rangeSupported, std::wstring& error) {
    total = 0;
    rangeSupported = false;
    for (int attempt = 1; attempt <= 3; ++attempt) {
        HttpRequest r;
        std::wstring err;
        if (!HttpStart(url, L"Range: bytes=0-0\r\n", r, err)) {
            error = err;
        }
        else if (r.status == 206) {
            wchar_t contentRange[256] = { 0 };
            DWORD len = sizeof(contentRange);
            if (WinHttpQueryHeaders(r.request, WINHTTP_QUERY_CONTENT_RANGE, WINHTTP_HEADER_NAME_BY_INDEX,
                                    contentRange, &len, WINHTTP_NO_HEADER_INDEX)) {
                contentRange[255] = 0;
                const wchar_t* slash = wcschr(contentRange, L'/');
                if (slash && slash[1]) {
                    long long size = _wtoi64(slash + 1);
                    if (size > 0) {
                        total = size;
                        rangeSupported = true;
                        return true;
                    }
                }
            }
            error = L"服务器返回的文件大小无效。";
        }
        else if (r.status == 200) {
            wchar_t contentLength[64] = { 0 };
            DWORD len = sizeof(contentLength);
            if (WinHttpQueryHeaders(r.request, WINHTTP_QUERY_CONTENT_LENGTH, WINHTTP_HEADER_NAME_BY_INDEX,
                                    contentLength, &len, WINHTTP_NO_HEADER_INDEX)) {
                long long size = _wtoi64(contentLength);
                if (size > 0) {
                    total = size;
                    return true;
                }
            }
            error = L"无法获取安装包大小。";
        }
        else {
            wchar_t code[32];
            swprintf_s(code, L"%lu", (unsigned long)r.status);
            error = std::wstring(L"下载服务器返回 HTTP ") + code + L"。";
        }
        if (attempt < 3) Sleep(500 * attempt);
    }
    return false;
}

static bool HttpGetString(const std::wstring& url, std::wstring& body, std::wstring& error) {
    HttpRequest r;
    std::wstring err;
    if (!HttpStart(url, L"", r, err)) {
        error = err;
        return false;
    }
    if (r.status != 200) {
        wchar_t code[32];
        swprintf_s(code, L"%lu", (unsigned long)r.status);
        error = std::wstring(L"元数据服务器返回 HTTP ") + code + L"。";
        return false;
    }
    std::string data;
    char buf[16384];
    for (;;) {
        DWORD got = 0;
        if (!WinHttpReadData(r.request, buf, sizeof(buf), &got)) {
            error = FormatWinError(L"读取元数据失败", GetLastError());
            return false;
        }
        if (got == 0) break;
        data.append(buf, got);
        if (data.size() > 4 * 1024 * 1024) {
            error = L"元数据内容异常。";
            return false;
        }
    }
    body = Utf8ToWide(data);
    return true;
}

struct JsonValue {
    enum class Type { Null, Bool, Number, String, Array, Object };
    Type type = Type::Null;
    std::wstring str;
    std::vector<JsonValue> arr;
    std::vector<std::pair<std::wstring, JsonValue>> obj;

    const JsonValue* Get(const wchar_t* key) const {
        if (type != Type::Object) return nullptr;
        for (const auto& kv : obj)
            if (kv.first == key) return &kv.second;
        return nullptr;
    }
};

class JsonParser {
public:
    explicit JsonParser(const std::wstring& text) : s(text) {}

    bool Parse(JsonValue& out) {
        Skip();
        if (!ParseValue(out)) return false;
        Skip();
        return i == s.size();
    }

private:
    const std::wstring& s;
    size_t i = 0;

    void Skip() {
        while (i < s.size() && (s[i] == L' ' || s[i] == L'\t' || s[i] == L'\r' || s[i] == L'\n')) ++i;
    }

    bool ParseValue(JsonValue& v) {
        Skip();
        if (i >= s.size()) return false;
        wchar_t c = s[i];
        if (c == L'{') return ParseObject(v);
        if (c == L'[') return ParseArray(v);
        if (c == L'"') {
            v.type = JsonValue::Type::String;
            return ParseString(v.str);
        }
        if (c == L't') {
            if (s.compare(i, 4, L"true") == 0) { i += 4; v.type = JsonValue::Type::Bool; return true; }
            return false;
        }
        if (c == L'f') {
            if (s.compare(i, 5, L"false") == 0) { i += 5; v.type = JsonValue::Type::Bool; return true; }
            return false;
        }
        if (c == L'n') {
            if (s.compare(i, 4, L"null") == 0) { i += 4; v.type = JsonValue::Type::Null; return true; }
            return false;
        }
        if (c == L'-' || (c >= L'0' && c <= L'9')) {
            v.type = JsonValue::Type::Number;
            while (i < s.size() && (iswdigit(s[i]) || s[i] == L'-' || s[i] == L'+' || s[i] == L'.' || s[i] == L'e' || s[i] == L'E')) ++i;
            return true;
        }
        return false;
    }

    bool ParseString(std::wstring& out) {
        if (i >= s.size() || s[i] != L'"') return false;
        ++i;
        out.clear();
        while (i < s.size()) {
            wchar_t c = s[i++];
            if (c == L'"') return true;
            if (c != L'\\') {
                out.push_back(c);
                continue;
            }
            if (i >= s.size()) return false;
            wchar_t e = s[i++];
            switch (e) {
            case L'"': out.push_back(L'"'); break;
            case L'\\': out.push_back(L'\\'); break;
            case L'/': out.push_back(L'/'); break;
            case L'b': out.push_back(L'\b'); break;
            case L'f': out.push_back(L'\f'); break;
            case L'n': out.push_back(L'\n'); break;
            case L'r': out.push_back(L'\r'); break;
            case L't': out.push_back(L'\t'); break;
            case L'u': {
                if (i + 4 > s.size()) return false;
                unsigned code = 0;
                for (int k = 0; k < 4; ++k) {
                    wchar_t h = s[i++];
                    code <<= 4;
                    if (h >= L'0' && h <= L'9') code |= (unsigned)(h - L'0');
                    else if (h >= L'a' && h <= L'f') code |= (unsigned)(h - L'a' + 10);
                    else if (h >= L'A' && h <= L'F') code |= (unsigned)(h - L'A' + 10);
                    else return false;
                }
                out.push_back((wchar_t)code);
                break;
            }
            default: return false;
            }
        }
        return false;
    }

    bool ParseArray(JsonValue& v) {
        v.type = JsonValue::Type::Array;
        ++i;
        Skip();
        if (i < s.size() && s[i] == L']') { ++i; return true; }
        while (true) {
            JsonValue item;
            if (!ParseValue(item)) return false;
            v.arr.push_back(std::move(item));
            Skip();
            if (i >= s.size()) return false;
            if (s[i] == L',') { ++i; continue; }
            if (s[i] == L']') { ++i; return true; }
            return false;
        }
    }

    bool ParseObject(JsonValue& v) {
        v.type = JsonValue::Type::Object;
        ++i;
        Skip();
        if (i < s.size() && s[i] == L'}') { ++i; return true; }
        while (true) {
            Skip();
            std::wstring key;
            if (i >= s.size() || s[i] != L'"' || !ParseString(key)) return false;
            Skip();
            if (i >= s.size() || s[i] != L':') return false;
            ++i;
            JsonValue value;
            if (!ParseValue(value)) return false;
            v.obj.emplace_back(std::move(key), std::move(value));
            Skip();
            if (i >= s.size()) return false;
            if (s[i] == L',') { ++i; continue; }
            if (s[i] == L'}') { ++i; return true; }
            return false;
        }
    }
};

bool FetchDotNetRuntimeInfo(std::wstring& url, std::wstring& sha512, std::wstring& version, std::wstring& error) {
    url.clear();
    sha512.clear();
    version.clear();
    std::wstring body;
    bool fetched = false;
    std::wstring lastError;
    for (const wchar_t* metadataUrl : kMetadataUrls) {
        for (int attempt = 1; attempt <= 3 && !fetched; ++attempt) {
            std::wstring err;
            if (HttpGetString(metadataUrl, body, err)) {
                fetched = true;
                break;
            }
            lastError = err;
            if (attempt < 3) Sleep(500 * attempt);
        }
        if (fetched) break;
    }
    if (!fetched) {
        error = lastError.empty() ? L"无法获取 .NET 官方发布信息。" : lastError;
        return false;
    }

    JsonValue root;
    JsonParser parser(body);
    if (!parser.Parse(root) || root.type != JsonValue::Type::Object) {
        error = L"官方发布信息解析失败。";
        return false;
    }
    const JsonValue* releases = root.Get(L"releases");
    if (!releases || releases->type != JsonValue::Type::Array || releases->arr.empty()) {
        error = L"官方发布信息缺少版本列表。";
        return false;
    }
    const JsonValue* desktop = releases->arr[0].Get(L"windowsdesktop");
    if (!desktop) {
        error = L"官方发布信息缺少 Windows Desktop 运行时条目。";
        return false;
    }
    if (const JsonValue* ver = desktop->Get(L"version")) {
        if (ver->type == JsonValue::Type::String) version = ver->str;
    }
    const JsonValue* files = desktop->Get(L"files");
    if (!files || files->type != JsonValue::Type::Array) {
        error = L"官方发布信息缺少文件列表。";
        return false;
    }
    for (const auto& file : files->arr) {
        const JsonValue* name = file.Get(L"name");
        const JsonValue* rid = file.Get(L"rid");
        if (!name || !rid || name->type != JsonValue::Type::String || rid->type != JsonValue::Type::String) continue;
        if (name->str != L"windowsdesktop-runtime-win-x64.exe" || rid->str != L"win-x64") continue;
        const JsonValue* u = file.Get(L"url");
        const JsonValue* h = file.Get(L"hash");
        if (u && h && u->type == JsonValue::Type::String && h->type == JsonValue::Type::String) {
            url = u->str;
            sha512 = h->str;
        }
        break;
    }
    if (url.empty() || sha512.size() != 128) {
        error = L"官方发布信息中找不到 .NET 11 x64 桌面运行时安装包。";
        return false;
    }
    return true;
}

std::wstring BytesToHex(const std::vector<BYTE>& bytes) {
    static const wchar_t* digits = L"0123456789abcdef";
    std::wstring out;
    out.reserve(bytes.size() * 2);
    for (BYTE b : bytes) {
        out.push_back(digits[b >> 4]);
        out.push_back(digits[b & 0x0F]);
    }
    return out;
}

static bool HashBuffer(LPCWSTR algId, const void* data, size_t len, std::vector<BYTE>& out) {
    BCRYPT_ALG_HANDLE alg = nullptr;
    if (BCryptOpenAlgorithmProvider(&alg, algId, nullptr, 0) != 0) return false;
    DWORD objectLength = 0, hashLength = 0, done = 0;
    bool ok = false;
    if (BCryptGetProperty(alg, BCRYPT_OBJECT_LENGTH, (PUCHAR)&objectLength, sizeof(objectLength), &done, 0) == 0 &&
        BCryptGetProperty(alg, BCRYPT_HASH_LENGTH, (PUCHAR)&hashLength, sizeof(hashLength), &done, 0) == 0) {
        std::vector<BYTE> object(objectLength);
        BCRYPT_HASH_HANDLE hash = nullptr;
        if (BCryptCreateHash(alg, &hash, object.data(), objectLength, nullptr, 0, 0) == 0) {
            const BYTE* p = (const BYTE*)data;
            size_t remaining = len;
            bool dataOk = true;
            while (remaining > 0) {
                ULONG chunk = (ULONG)std::min<size_t>(remaining, 1u << 20);
                if (BCryptHashData(hash, (PUCHAR)p, chunk, 0) != 0) { dataOk = false; break; }
                p += chunk;
                remaining -= chunk;
            }
            if (dataOk) {
                out.resize(hashLength);
                if (BCryptFinishHash(hash, out.data(), hashLength, 0) == 0) ok = true;
            }
            BCryptDestroyHash(hash);
        }
    }
    BCryptCloseAlgorithmProvider(alg, 0);
    return ok;
}

static bool HashFileWithAlg(const std::wstring& path, LPCWSTR algId, std::vector<BYTE>& out) {
    HANDLE file = CreateFileW(path.c_str(), GENERIC_READ, FILE_SHARE_READ | FILE_SHARE_WRITE, nullptr,
                              OPEN_EXISTING, FILE_ATTRIBUTE_NORMAL, nullptr);
    if (file == INVALID_HANDLE_VALUE) return false;
    BCRYPT_ALG_HANDLE alg = nullptr;
    if (BCryptOpenAlgorithmProvider(&alg, algId, nullptr, 0) != 0) {
        CloseHandle(file);
        return false;
    }
    DWORD objectLength = 0, hashLength = 0, done = 0;
    bool ok = false;
    if (BCryptGetProperty(alg, BCRYPT_OBJECT_LENGTH, (PUCHAR)&objectLength, sizeof(objectLength), &done, 0) == 0 &&
        BCryptGetProperty(alg, BCRYPT_HASH_LENGTH, (PUCHAR)&hashLength, sizeof(hashLength), &done, 0) == 0) {
        std::vector<BYTE> object(objectLength);
        BCRYPT_HASH_HANDLE hash = nullptr;
        if (BCryptCreateHash(alg, &hash, object.data(), objectLength, nullptr, 0, 0) == 0) {
            std::vector<BYTE> buffer(256 * 1024);
            bool dataOk = true;
            for (;;) {
                DWORD got = 0;
                if (!ReadFile(file, buffer.data(), (DWORD)buffer.size(), &got, nullptr)) { dataOk = false; break; }
                if (got == 0) break;
                if (BCryptHashData(hash, buffer.data(), got, 0) != 0) { dataOk = false; break; }
            }
            if (dataOk) {
                out.resize(hashLength);
                if (BCryptFinishHash(hash, out.data(), hashLength, 0) == 0) ok = true;
            }
            BCryptDestroyHash(hash);
        }
    }
    BCryptCloseAlgorithmProvider(alg, 0);
    CloseHandle(file);
    return ok;
}

bool ComputeSha256(const void* data, size_t len, std::vector<BYTE>& out) {
    return HashBuffer(BCRYPT_SHA256_ALGORITHM, data, len, out);
}

bool HashFileSha256(const std::wstring& path, std::vector<BYTE>& out) {
    return HashFileWithAlg(path, BCRYPT_SHA256_ALGORITHM, out);
}

bool VerifySha512(const std::wstring& path, const std::wstring& expectedHex, std::wstring& error) {
    std::vector<BYTE> digest;
    if (!HashFileWithAlg(path, BCRYPT_SHA512_ALGORITHM, digest)) {
        error = L"无法计算 SHA512";
        return false;
    }
    std::wstring expected = expectedHex;
    for (auto& c : expected)
        if (c >= L'A' && c <= L'F') c = (wchar_t)(c - L'A' + L'a');
    if (BytesToHex(digest) != expected) {
        error = L"SHA512 不一致";
        return false;
    }
    return true;
}

bool VerifyAuthenticode(const std::wstring& path, std::wstring& error) {
    WINTRUST_FILE_INFO fileInfo{};
    fileInfo.cbStruct = sizeof(fileInfo);
    fileInfo.pcwszFilePath = path.c_str();
    WINTRUST_DATA data{};
    data.cbStruct = sizeof(data);
    data.dwUIChoice = WTD_UI_NONE;
    data.fdwRevocationChecks = WTD_REVOKE_WHOLECHAIN;
    data.dwUnionChoice = WTD_CHOICE_FILE;
    data.pFile = &fileInfo;
    data.dwStateAction = WTD_STATEACTION_VERIFY;
    GUID action = WINTRUST_ACTION_GENERIC_VERIFY_V2;
    LONG result = WinVerifyTrust(nullptr, &action, &data);
    data.dwStateAction = WTD_STATEACTION_CLOSE;
    WinVerifyTrust(nullptr, &action, &data);
    if (result != 0) {
        switch ((HRESULT)result) {
        case TRUST_E_NOSIGNATURE: error = L"数字签名缺少有效签名"; break;
        case CERT_E_EXPIRED: error = L"数字签名证书已过期"; break;
        case TRUST_E_SUBJECT_NOT_TRUSTED: error = L"数字签名主体不受信任"; break;
        case CERT_E_UNTRUSTEDROOT: error = L"数字签名证书根不受信任"; break;
        case CERT_E_CHAINING: error = L"数字签名证书链无效"; break;
        case CERT_E_REVOKED: error = L"数字签名证书已吊销"; break;
        case CERT_E_UNTRUSTEDTESTROOT: error = L"数字签名证书来自测试根"; break;
        case CERT_E_REVOCATION_FAILURE:
        case CRYPT_E_NO_REVOCATION_CHECK:
        case CRYPT_E_REVOCATION_OFFLINE:
            error = L"无法校验证书吊销状态（可能因无法连接证书吊销服务器，请检查网络后重试）"; break;
        case TRUST_E_EXPLICIT_DISTRUST: error = L"数字签名证书被明确拒绝"; break;
        case TRUST_E_BAD_DIGEST: error = L"数字签名内容已损坏"; break;
        default: error = FormatWinError(L"数字签名无效或不受信任", (DWORD)result); break;
        }
        return false;
    }

    HCERTSTORE store = nullptr;
    HCRYPTMSG message = nullptr;
    if (!CryptQueryObject(CERT_QUERY_OBJECT_FILE, path.c_str(),
                          CERT_QUERY_CONTENT_FLAG_PKCS7_SIGNED_EMBED, CERT_QUERY_FORMAT_FLAG_BINARY, 0,
                          nullptr, nullptr, nullptr, &store, &message, nullptr) || !store || !message) {
        if (store) CertCloseStore(store, 0);
        if (message) CryptMsgClose(message);
        error = L"无法读取数字签名信息";
        return false;
    }
    bool microsoft = false;
    DWORD signerSize = 0;
    if (CryptMsgGetParam(message, CMSG_SIGNER_INFO_PARAM, 0, nullptr, &signerSize) && signerSize > 0) {
        std::vector<BYTE> buf(signerSize);
        if (CryptMsgGetParam(message, CMSG_SIGNER_INFO_PARAM, 0, buf.data(), &signerSize)) {
            CMSG_SIGNER_INFO* signer = (CMSG_SIGNER_INFO*)buf.data();
            CERT_INFO certInfo{};
            certInfo.Issuer = signer->Issuer;
            certInfo.SerialNumber = signer->SerialNumber;
            PCCERT_CONTEXT cert = CertFindCertificateInStore(store, X509_ASN_ENCODING | PKCS_7_ASN_ENCODING, 0,
                                                             CERT_FIND_SUBJECT_CERT, &certInfo, nullptr);
            if (cert) {
                DWORD chars = CertNameToStrW(X509_ASN_ENCODING | PKCS_7_ASN_ENCODING, &cert->pCertInfo->Subject,
                                             CERT_X500_NAME_STR | CERT_NAME_STR_NO_PLUS_FLAG, nullptr, 0);
                if (chars > 0) {
                    std::vector<wchar_t> subjectName(chars);
                    CertNameToStrW(X509_ASN_ENCODING | PKCS_7_ASN_ENCODING, &cert->pCertInfo->Subject,
                                   CERT_X500_NAME_STR | CERT_NAME_STR_NO_PLUS_FLAG, subjectName.data(), chars);
                    if (wcsstr(subjectName.data(), L"Microsoft Corporation")) microsoft = true;
                }
                CertFreeCertificateContext(cert);
            }
        }
    }
    CertCloseStore(store, 0);
    CryptMsgClose(message);
    if (!microsoft) {
        error = L"数字签名不是 Microsoft Corporation";
        return false;
    }
    return true;
}

static std::wstring GetTempDownloadDir() {
    wchar_t tmp[MAX_PATH] = { 0 };
    DWORD n = GetTempPathW(MAX_PATH, tmp);
    std::wstring root = (n > 0 && n < MAX_PATH) ? std::wstring(tmp, n) : L".\\";
    while (!root.empty() && (root.back() == L'\\' || root.back() == L'/')) root.pop_back();
    std::wstring parent = root + L"\\WhaleShell";
    std::wstring dir = parent + L"\\dl_" + std::to_wstring(GetCurrentProcessId()) + L"_" + std::to_wstring(GetTickCount64());
    CreateDirectoryW(parent.c_str(), nullptr);
    CreateDirectoryW(dir.c_str(), nullptr);
    return dir;
}

void DeleteDownloadFile(const std::wstring& path) {
    if (path.empty()) return;
    DeleteFileW(path.c_str());
    size_t p = path.find_last_of(L"\\/");
    if (p != std::wstring::npos) RemoveDirectoryW(path.substr(0, p).c_str());
}

static bool DownloadSegment(const std::wstring& url, long long start, long long end, bool useRange,
                            const std::wstring& path, DownloadControl& ctl, long long& written, std::wstring& error) {
    written = 0;
    HttpRequest r;
    std::wstring headers;
    if (useRange) headers = L"Range: bytes=" + std::to_wstring(start) + L"-" + std::to_wstring(end) + L"\r\n";
    if (!HttpStart(url, headers, r, error)) return false;
    if (useRange && r.status != 206) {
        wchar_t code[32];
        swprintf_s(code, L"%lu", (unsigned long)r.status);
        error = std::wstring(L"分段下载返回 HTTP ") + code + L"。";
        return false;
    }
    if (!useRange && r.status != 200 && r.status != 206) {
        wchar_t code[32];
        swprintf_s(code, L"%lu", (unsigned long)r.status);
        error = std::wstring(L"下载返回 HTTP ") + code + L"。";
        return false;
    }
    HANDLE file = CreateFileW(path.c_str(), GENERIC_WRITE, FILE_SHARE_READ | FILE_SHARE_WRITE, nullptr,
                              OPEN_EXISTING, FILE_ATTRIBUTE_NORMAL, nullptr);
    if (file == INVALID_HANDLE_VALUE) {
        error = FormatWinError(L"无法写入临时文件", GetLastError());
        return false;
    }
    LARGE_INTEGER position{};
    position.QuadPart = start;
    if (!SetFilePointerEx(file, position, nullptr, FILE_BEGIN)) {
        error = FormatWinError(L"无法定位临时文件", GetLastError());
        CloseHandle(file);
        return false;
    }
    long long remaining = end - start + 1;
    std::vector<char> buffer(64 * 1024);
    while (remaining > 0) {
        if (ctl.cancel.load()) {
            error = L"已取消";
            CloseHandle(file);
            return false;
        }
        DWORD want = (DWORD)std::min<long long>((long long)buffer.size(), remaining);
        DWORD got = 0;
        if (!WinHttpReadData(r.request, buffer.data(), want, &got)) {
            error = FormatWinError(L"下载中断", GetLastError());
            CloseHandle(file);
            return false;
        }
        if (got == 0) {
            error = L"连接提前结束";
            CloseHandle(file);
            return false;
        }
        DWORD wrote = 0;
        if (!WriteFile(file, buffer.data(), got, &wrote, nullptr) || wrote != got) {
            error = FormatWinError(L"写入临时文件失败", GetLastError());
            CloseHandle(file);
            return false;
        }
        written += got;
        remaining -= got;
        ctl.downloaded.fetch_add(got);
    }
    CloseHandle(file);
    return true;
}

bool DownloadFile(const std::wstring& url, long long total, bool rangeSupported, DownloadControl& ctl,
                  std::wstring& outPath, std::wstring& error) {
    outPath.clear();
    ctl.downloaded.store(0);
    ctl.total.store(total);
    std::wstring dir = GetTempDownloadDir();
    std::wstring path = dir + L"\\installer.exe";
    HANDLE file = CreateFileW(path.c_str(), GENERIC_READ | GENERIC_WRITE, FILE_SHARE_READ | FILE_SHARE_WRITE, nullptr,
                              CREATE_ALWAYS, FILE_ATTRIBUTE_NORMAL, nullptr);
    if (file == INVALID_HANDLE_VALUE) {
        DWORD e = GetLastError();
        RemoveDirectoryW(dir.c_str());
        error = FormatWinError(L"无法创建临时文件", e);
        return false;
    }
    LARGE_INTEGER size{};
    size.QuadPart = total;
    bool sized = SetFilePointerEx(file, size, nullptr, FILE_BEGIN) && SetEndOfFile(file);
    DWORD sizeError = sized ? 0 : GetLastError();
    CloseHandle(file);
    if (!sized) {
        DeleteDownloadFile(path);
        error = FormatWinError(L"无法分配临时文件（磁盘空间不足？）", sizeError);
        return false;
    }

    int parts = (rangeSupported && total >= 1024 * 1024) ? 4 : 1;
    std::mutex errorMutex;
    std::wstring firstError;
    std::atomic<bool> failed{ false };
    std::vector<std::thread> threads;
    for (int i = 0; i < parts; ++i) {
        long long start = total * i / parts;
        long long end = (i == parts - 1) ? total - 1 : total * (i + 1) / parts - 1;
        threads.emplace_back([&, start, end]() {
            long long written = 0;
            std::wstring err;
            for (int attempt = 1; attempt <= 3; ++attempt) {
                if (ctl.cancel.load() || failed.load()) return;
                err.clear();
                if (DownloadSegment(url, start, end, parts > 1, path, ctl, written, err)) return;
                ctl.downloaded.fetch_sub(written);
                written = 0;
                if (ctl.cancel.load()) return;
                if (attempt == 3) {
                    {
                        std::lock_guard<std::mutex> lock(errorMutex);
                        if (firstError.empty()) firstError = err.empty() ? L"下载失败" : err;
                    }
                    failed.store(true);
                    return;
                }
                for (int s = 0; s < attempt * 5 && !ctl.cancel.load(); ++s) Sleep(100);
            }
        });
    }
    for (auto& t : threads) t.join();

    if (ctl.cancel.load()) {
        DeleteDownloadFile(path);
        error = L"已取消";
        return false;
    }
    if (failed.load()) {
        DeleteDownloadFile(path);
        error = firstError.empty() ? L"下载失败" : firstError;
        return false;
    }

    WIN32_FILE_ATTRIBUTE_DATA fad{};
    long long actual = -1;
    if (GetFileAttributesExW(path.c_str(), GetFileExInfoStandard, &fad))
        actual = ((long long)fad.nFileSizeHigh << 32) | fad.nFileSizeLow;
    if (actual != total) {
        DeleteDownloadFile(path);
        error = L"下载文件大小不符。";
        return false;
    }
    outPath = path;
    return true;
}

int RunInstallerElevated(const std::wstring& exePath, const std::wstring& args, unsigned timeoutMs, std::wstring& error) {
    SHELLEXECUTEINFOW info{};
    info.cbSize = sizeof(info);
    info.fMask = SEE_MASK_NOCLOSEPROCESS | SEE_MASK_NOASYNC;
    info.lpVerb = IsAdminUser() ? L"open" : L"runas";
    info.lpFile = exePath.c_str();
    info.lpParameters = args.c_str();
    info.nShow = SW_SHOWNORMAL;
    if (!ShellExecuteExW(&info)) {
        DWORD e = GetLastError();
        if (e == ERROR_CANCELLED) {
            error = L"未授予管理员权限，自动安装已取消。";
            return -2;
        }
        error = FormatWinError(L"无法启动安装程序", e);
        return -1;
    }
    if (!info.hProcess) {
        error = L"无法获取安装进程。";
        return -1;
    }
    DWORD wait = WaitForSingleObject(info.hProcess, timeoutMs);
    if (wait == WAIT_TIMEOUT) {
        CloseHandle(info.hProcess);
        error = L"安装程序超过限定时间仍未结束，请稍后重新打开本程序。";
        return -3;
    }
    DWORD code = 0;
    GetExitCodeProcess(info.hProcess, &code);
    CloseHandle(info.hProcess);
    return (int)code;
}
