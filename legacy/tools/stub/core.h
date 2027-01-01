#pragma once

#include <windows.h>
#include <atomic>
#include <string>
#include <vector>

struct DownloadControl {
    std::atomic<long long> downloaded{ 0 };
    std::atomic<long long> total{ 0 };
    std::atomic<bool> cancel{ false };
};

bool DetectDotNet11();
bool IsAdminUser();
bool FetchDotNetRuntimeInfo(std::wstring& url, std::wstring& sha512, std::wstring& version, std::wstring& error);
bool HttpProbe(const std::wstring& url, long long& total, bool& rangeSupported, std::wstring& error);
bool DownloadFile(const std::wstring& url, long long total, bool rangeSupported, DownloadControl& ctl, std::wstring& outPath, std::wstring& error);
bool VerifySha512(const std::wstring& path, const std::wstring& expectedHex, std::wstring& error);
bool VerifyAuthenticode(const std::wstring& path, std::wstring& error);
int RunInstallerElevated(const std::wstring& exePath, const std::wstring& args, unsigned timeoutMs, std::wstring& error);
void DeleteDownloadFile(const std::wstring& path);

bool ComputeSha256(const void* data, size_t len, std::vector<BYTE>& out);
bool HashFileSha256(const std::wstring& path, std::vector<BYTE>& out);
std::wstring BytesToHex(const std::vector<BYTE>& bytes);
std::wstring FormatWinError(const wchar_t* what, DWORD code);
