// YoriCamera Windows 11 Native Backend:
// - Windows 11 MFCreateVirtualCamera host + multi-client Named Pipe server
// - Windows built-in CLSID_MSH264DecoderMFT low-latency H.264 -> NV12 decoder
// - Winsock2 loopback TCP client + ADB forward helper + Ctrl+C signal handler
// Compiles cleanly with Zig 0.17.1 clang (-target x86_64-windows-gnu -fno-exceptions -fno-rtti).

#define WIN32_LEAN_AND_MEAN
#include <winsock2.h>
#include <ws2tcpip.h>
#include <windows.h>
#include <sddl.h>
#include <objbase.h>
#include <mfapi.h>
#include <mfidl.h>
#include <mftransform.h>
#include <mferror.h>
#include <codecapi.h>
#include <strmif.h>
#include <stdio.h>
#include <stdlib.h>
#include <string.h>

#include "mf_vcam_defs.h"
#include "vcam_ipc.h"
#include "win_backend.h"

// ---- Global Stop State ----

static volatile LONG g_stopRequested = 0;
static HANDLE g_globalStopEvent = NULL;
static bool g_wsaInitialized = false;
static bool g_mfInitialized = false;
static bool g_comInitialized = false;

static BOOL WINAPI YoriConsoleCtrlHandler(DWORD ctrlType) {
    switch (ctrlType) {
        case CTRL_C_EVENT:
        case CTRL_BREAK_EVENT:
        case CTRL_CLOSE_EVENT:
        case CTRL_LOGOFF_EVENT:
        case CTRL_SHUTDOWN_EVENT:
            InterlockedExchange(&g_stopRequested, 1);
            if (g_globalStopEvent) SetEvent(g_globalStopEvent);
            return TRUE;
        default:
            return FALSE;
    }
}

static void SetErr(char* buf, size_t len, const char* fmt, ...) {
    if (!buf || len == 0) return;
    va_list ap;
    va_start(ap, fmt);
    vsnprintf(buf, len, fmt, ap);
    va_end(ap);
}

static int Utf8ToWide(const char* src, wchar_t* dst, int dstCap) {
    if (!src || !src[0]) {
        if (dstCap > 0) dst[0] = L'\0';
        return 0;
    }
    int n = MultiByteToWideChar(CP_UTF8, 0, src, -1, dst, dstCap);
    if (n <= 0 && dstCap > 0) dst[0] = L'\0';
    return n;
}

// ---- Global Init / Shutdown ----

extern "C" int32_t yori_win_global_init(void) {
    InterlockedExchange(&g_stopRequested, 0);
    if (!g_globalStopEvent) {
        g_globalStopEvent = CreateEventW(NULL, TRUE, FALSE, NULL);
    } else {
        ResetEvent(g_globalStopEvent);
    }
    SetConsoleCtrlHandler(YoriConsoleCtrlHandler, TRUE);

    // Disable ADB wireless mDNS discovery (YoriCamera is USB-only) unless explicitly configured.
    if (GetEnvironmentVariableW(L"ADB_MDNS", NULL, 0) == 0 && GetLastError() == ERROR_ENVVAR_NOT_FOUND) {
        SetEnvironmentVariableW(L"ADB_MDNS", L"0");
    }

    WSADATA wsa = {};
    if (WSAStartup(MAKEWORD(2, 2), &wsa) != 0) {
        return -1;
    }
    g_wsaInitialized = true;

    HRESULT hr = CoInitializeEx(NULL, COINIT_MULTITHREADED);
    if (SUCCEEDED(hr)) {
        g_comInitialized = true;
    } else if (hr != RPC_E_CHANGED_MODE) {
        return (int32_t)hr;
    }

    hr = MFStartup(MF_VERSION, MFSTARTUP_FULL);
    if (FAILED(hr)) {
        return (int32_t)hr;
    }
    g_mfInitialized = true;
    return 0;
}

extern "C" void yori_win_global_shutdown(void) {
    SetConsoleCtrlHandler(YoriConsoleCtrlHandler, FALSE);
    if (g_mfInitialized) {
        MFShutdown();
        g_mfInitialized = false;
    }
    if (g_comInitialized) {
        CoUninitialize();
        g_comInitialized = false;
    }
    if (g_wsaInitialized) {
        WSACleanup();
        g_wsaInitialized = false;
    }
    if (g_globalStopEvent) {
        CloseHandle(g_globalStopEvent);
        g_globalStopEvent = NULL;
    }
}

extern "C" int32_t yori_win_stop_requested(void) {
    return InterlockedCompareExchange(&g_stopRequested, 0, 0) != 0 ? 1 : 0;
}

extern "C" void yori_win_sleep_ms(uint32_t ms) {
    if (g_globalStopEvent) {
        WaitForSingleObject(g_globalStopEvent, ms);
    } else {
        Sleep(ms);
    }
}

// ---- Virtual Camera Host + Multi-Client Named Pipe Server ----

struct YoriWinRuntime {
    HMODULE hSensorGroup = NULL;
    YoriIMFVirtualCamera* vcam = NULL;

    HANDLE hStopEvent = NULL;
    HANDLE hAcceptThread = NULL;

    SRWLOCK frameLock = SRWLOCK_INIT;
    CONDITION_VARIABLE frameCv = CONDITION_VARIABLE_INIT;
    uint8_t* frameBuf = NULL;
    uint32_t frameCap = 0;
    uint32_t frameW = 0;
    uint32_t frameH = 0;
    uint64_t framePts = 0;
    uint64_t frameSeq = 0;
    bool stopping = false;

    volatile LONG activeClients = 0;
};

struct PipeClientCtx {
    YoriWinRuntime* rt;
    HANDLE hPipe;
};

static bool WritePipeAll(HANDLE hPipe, HANDLE hStopEvent, const void* data, uint32_t len) {
    const uint8_t* p = (const uint8_t*)data;
    uint32_t remaining = len;
    while (remaining > 0) {
        OVERLAPPED ov = {};
        ov.hEvent = CreateEventW(NULL, TRUE, FALSE, NULL);
        if (!ov.hEvent) return false;

        DWORD written = 0;
        BOOL ok = WriteFile(hPipe, p, remaining, &written, &ov);
        if (!ok) {
            DWORD err = GetLastError();
            if (err == ERROR_IO_PENDING) {
                HANDLE waits[2] = { hStopEvent, ov.hEvent };
                DWORD w = WaitForMultipleObjects(2, waits, FALSE, 500);
                if (w != WAIT_OBJECT_0 + 1) {
                    CancelIoEx(hPipe, &ov);
                    GetOverlappedResult(hPipe, &ov, &written, TRUE);
                    CloseHandle(ov.hEvent);
                    return false;
                }
                if (!GetOverlappedResult(hPipe, &ov, &written, FALSE)) {
                    CloseHandle(ov.hEvent);
                    return false;
                }
            } else {
                CloseHandle(ov.hEvent);
                return false;
            }
        }
        CloseHandle(ov.hEvent);
        if (written == 0) return false;
        p += written;
        remaining -= written;
    }
    return true;
}

static DWORD WINAPI PipeClientThreadProc(LPVOID param) {
    PipeClientCtx* ctx = (PipeClientCtx*)param;
    YoriWinRuntime* rt = ctx->rt;
    HANDLE hPipe = ctx->hPipe;
    free(ctx);

    uint8_t* localBuf = NULL;
    uint32_t localCap = 0;
    uint64_t lastSentSeq = 0;

    while (true) {
        YoriVcamFrameHeader hdr = {};
        uint32_t payloadLen = 0;

        AcquireSRWLockShared(&rt->frameLock);
        while (!rt->stopping && rt->frameSeq == lastSentSeq) {
            SleepConditionVariableSRW(&rt->frameCv, &rt->frameLock, 250, CONDITION_VARIABLE_LOCKMODE_SHARED);
            if (WaitForSingleObject(rt->hStopEvent, 0) == WAIT_OBJECT_0) break;
        }
        if (rt->stopping || WaitForSingleObject(rt->hStopEvent, 0) == WAIT_OBJECT_0) {
            ReleaseSRWLockShared(&rt->frameLock);
            break;
        }
        if (rt->frameBuf && rt->frameW >= 2 && rt->frameH >= 2) {
            payloadLen = rt->frameW * rt->frameH * 3u / 2u;
            if (localCap < payloadLen) {
                uint8_t* nb = (uint8_t*)realloc(localBuf, payloadLen);
                if (!nb) {
                    ReleaseSRWLockShared(&rt->frameLock);
                    break;
                }
                localBuf = nb;
                localCap = payloadLen;
            }
            memcpy(localBuf, rt->frameBuf, payloadLen);
            hdr.magic = YORI_VCAM_FRAME_MAGIC;
            hdr.width = rt->frameW;
            hdr.height = rt->frameH;
            hdr.payload_len = payloadLen;
            hdr.pts_us = rt->framePts;
            lastSentSeq = rt->frameSeq;
        }
        ReleaseSRWLockShared(&rt->frameLock);

        if (payloadLen > 0) {
            if (!WritePipeAll(hPipe, rt->hStopEvent, &hdr, sizeof(hdr))) break;
            if (!WritePipeAll(hPipe, rt->hStopEvent, localBuf, payloadLen)) break;
        }
    }

    if (localBuf) free(localBuf);
    DisconnectNamedPipe(hPipe);
    CloseHandle(hPipe);
    InterlockedDecrement(&rt->activeClients);
    return 0;
}

static HANDLE CreateOnePipeInstance() {
    PSECURITY_DESCRIPTOR sd = NULL;
    SECURITY_ATTRIBUTES sa = {};
    sa.nLength = sizeof(sa);
    sa.bInheritHandle = FALSE;

    BOOL hasSd = ConvertStringSecurityDescriptorToSecurityDescriptorW(
        YORI_VCAM_PIPE_SDDL_W, SDDL_REVISION_1, &sd, NULL);
    if (hasSd) {
        sa.lpSecurityDescriptor = sd;
    }

    HANDLE hPipe = CreateNamedPipeW(
        YORI_VCAM_PIPE_NAME_W,
        PIPE_ACCESS_OUTBOUND | FILE_FLAG_OVERLAPPED,
        PIPE_TYPE_BYTE | PIPE_WAIT,
        PIPE_UNLIMITED_INSTANCES,
        4 * 1024 * 1024, // 4 MiB output buffer (fits >1 full 1080p NV12 frame)
        4096,
        0,
        hasSd ? &sa : NULL);

    if (sd) LocalFree(sd);
    return hPipe;
}

static DWORD WINAPI PipeAcceptThreadProc(LPVOID param) {
    YoriWinRuntime* rt = (YoriWinRuntime*)param;

    while (WaitForSingleObject(rt->hStopEvent, 0) != WAIT_OBJECT_0) {
        HANDLE hPipe = CreateOnePipeInstance();
        if (hPipe == INVALID_HANDLE_VALUE) {
            WaitForSingleObject(rt->hStopEvent, 200);
            continue;
        }

        OVERLAPPED ov = {};
        ov.hEvent = CreateEventW(NULL, TRUE, FALSE, NULL);
        if (!ov.hEvent) {
            CloseHandle(hPipe);
            WaitForSingleObject(rt->hStopEvent, 200);
            continue;
        }

        BOOL connected = ConnectNamedPipe(hPipe, &ov);
        if (!connected) {
            DWORD err = GetLastError();
            if (err == ERROR_PIPE_CONNECTED) {
                connected = TRUE;
            } else if (err == ERROR_IO_PENDING) {
                HANDLE waits[2] = { rt->hStopEvent, ov.hEvent };
                DWORD w = WaitForMultipleObjects(2, waits, FALSE, INFINITE);
                if (w == WAIT_OBJECT_0 + 1) {
                    DWORD dummy = 0;
                    connected = GetOverlappedResult(hPipe, &ov, &dummy, FALSE);
                } else {
                    CancelIoEx(hPipe, &ov);
                    DWORD dummy = 0;
                    GetOverlappedResult(hPipe, &ov, &dummy, TRUE);
                    connected = FALSE;
                }
            }
        }
        CloseHandle(ov.hEvent);

        if (!connected || WaitForSingleObject(rt->hStopEvent, 0) == WAIT_OBJECT_0) {
            CloseHandle(hPipe);
            continue;
        }

        PipeClientCtx* ctx = (PipeClientCtx*)malloc(sizeof(PipeClientCtx));
        if (!ctx) {
            CloseHandle(hPipe);
            continue;
        }
        ctx->rt = rt;
        ctx->hPipe = hPipe;
        InterlockedIncrement(&rt->activeClients);
        HANDLE hThr = CreateThread(NULL, 0, PipeClientThreadProc, ctx, 0, NULL);
        if (hThr) {
            CloseHandle(hThr);
        } else {
            InterlockedDecrement(&rt->activeClients);
            CloseHandle(hPipe);
            free(ctx);
        }
    }

    return 0;
}

extern "C" YoriWinRuntime* yori_win_runtime_start(
    const char* friendly_name_utf8,
    int32_t all_users,
    char* err_buf,
    size_t err_buf_len)
{
    YoriWinRuntime* rt = (YoriWinRuntime*)calloc(1, sizeof(YoriWinRuntime));
    if (!rt) {
        SetErr(err_buf, err_buf_len, "out of memory");
        return NULL;
    }
    InitializeSRWLock(&rt->frameLock);
    InitializeConditionVariable(&rt->frameCv);
    rt->hStopEvent = CreateEventW(NULL, TRUE, FALSE, NULL);
    if (!rt->hStopEvent) {
        SetErr(err_buf, err_buf_len, "CreateEvent failed (%lu)", GetLastError());
        free(rt);
        return NULL;
    }

    // Start pipe server before starting virtual camera so FrameServer can connect immediately.
    rt->hAcceptThread = CreateThread(NULL, 0, PipeAcceptThreadProc, rt, 0, NULL);
    if (!rt->hAcceptThread) {
        SetErr(err_buf, err_buf_len, "failed to start pipe server thread (%lu)", GetLastError());
        CloseHandle(rt->hStopEvent);
        free(rt);
        return NULL;
    }

    rt->hSensorGroup = LoadLibraryW(L"mfsensorgroup.dll");
    if (!rt->hSensorGroup) {
        SetErr(err_buf, err_buf_len, "mfsensorgroup.dll not found (Windows 11 Build 22000+ is required)");
        yori_win_runtime_stop(rt);
        return NULL;
    }

    auto fnCreate = (PFN_MFCreateVirtualCamera)GetProcAddress(rt->hSensorGroup, "MFCreateVirtualCamera");
    if (!fnCreate) {
        SetErr(err_buf, err_buf_len, "MFCreateVirtualCamera export not found in mfsensorgroup.dll (Windows 11 required)");
        yori_win_runtime_stop(rt);
        return NULL;
    }

    wchar_t wName[128] = L"YoriCamera";
    if (friendly_name_utf8 && friendly_name_utf8[0]) {
        Utf8ToWide(friendly_name_utf8, wName, 128);
    }

    MFVirtualCameraAccess access = all_users
        ? MFVirtualCameraAccess_AllUsers
        : MFVirtualCameraAccess_CurrentUser;

    HRESULT hr = E_FAIL;
    for (int attempt = 0; attempt < 3; ++attempt) {
        if (rt->vcam) {
            rt->vcam->Remove();
            rt->vcam->Release();
            rt->vcam = NULL;
            Sleep(350);
        }

        hr = fnCreate(
            MFVirtualCameraType_SoftwareCameraSource,
            MFVirtualCameraLifetime_Session,
            access,
            wName,
            CLSID_YORICAMERA_VCAM_STR,
            NULL,
            0,
            &rt->vcam);
        if (FAILED(hr) || !rt->vcam) {
            SetErr(err_buf, err_buf_len,
                   "MFCreateVirtualCamera failed (hr=0x%08lX). Make sure YoriCameraVcam.dll is registered.",
                   (unsigned long)hr);
            yori_win_runtime_stop(rt);
            return NULL;
        }

        hr = rt->vcam->Start(NULL);
        if (SUCCEEDED(hr)) {
            break;
        }
        // MF_E_INVALIDREQUEST (0xC00D36B2) can occur if a previous crashed virtual camera session
        // was left behind or FrameServer was just restarted; Remove() + retry cleanly recovers.
        if (hr != MF_E_INVALIDREQUEST || attempt == 2) {
            SetErr(err_buf, err_buf_len,
                   "IMFVirtualCamera::Start failed (hr=0x%08lX). Ensure YoriCameraVcam.dll is registered and Windows Camera Frame Server is running.",
                   (unsigned long)hr);
            yori_win_runtime_stop(rt);
            return NULL;
        }
    }

    return rt;
}

extern "C" void yori_win_runtime_publish_nv12(
    YoriWinRuntime* rt,
    const uint8_t* nv12_data,
    uint32_t width,
    uint32_t height,
    uint64_t pts_us)
{
    if (!rt || !nv12_data || width < 2 || height < 2) return;
    uint32_t payloadLen = width * height * 3u / 2u;
    if (payloadLen > YORI_VCAM_MAX_PAYLOAD) return;

    AcquireSRWLockExclusive(&rt->frameLock);
    if (!rt->stopping) {
        if (rt->frameCap < payloadLen) {
            uint8_t* nb = (uint8_t*)realloc(rt->frameBuf, payloadLen);
            if (nb) {
                rt->frameBuf = nb;
                rt->frameCap = payloadLen;
            }
        }
        if (rt->frameBuf && rt->frameCap >= payloadLen) {
            memcpy(rt->frameBuf, nv12_data, payloadLen);
            rt->frameW = width;
            rt->frameH = height;
            rt->framePts = pts_us;
            rt->frameSeq++;
        }
    }
    ReleaseSRWLockExclusive(&rt->frameLock);
    WakeAllConditionVariable(&rt->frameCv);
}

extern "C" void yori_win_runtime_stop(YoriWinRuntime* rt) {
    if (!rt) return;

    if (rt->vcam) {
        // Per Windows MF VCam guidance: call Remove() without double-calling Shutdown()
        rt->vcam->Remove();
        rt->vcam->Release();
        rt->vcam = NULL;
    }

    AcquireSRWLockExclusive(&rt->frameLock);
    rt->stopping = true;
    ReleaseSRWLockExclusive(&rt->frameLock);
    WakeAllConditionVariable(&rt->frameCv);

    if (rt->hStopEvent) SetEvent(rt->hStopEvent);
    if (rt->hAcceptThread) {
        WaitForSingleObject(rt->hAcceptThread, 2000);
        CloseHandle(rt->hAcceptThread);
        rt->hAcceptThread = NULL;
    }

    // Wait briefly for active client writer threads to detach cleanly
    for (int i = 0; i < 40 && InterlockedCompareExchange(&rt->activeClients, 0, 0) > 0; ++i) {
        Sleep(25);
    }

    if (rt->hStopEvent) { CloseHandle(rt->hStopEvent); rt->hStopEvent = NULL; }
    if (rt->hSensorGroup) { FreeLibrary(rt->hSensorGroup); rt->hSensorGroup = NULL; }
    if (rt->frameBuf) { free(rt->frameBuf); rt->frameBuf = NULL; }
    free(rt);
}

// ---- ADB Forward Helper ----

static bool FileExistsW(const wchar_t* path) {
    DWORD attr = GetFileAttributesW(path);
    return (attr != INVALID_FILE_ATTRIBUTES) && ((attr & FILE_ATTRIBUTE_DIRECTORY) == 0);
}

static bool TryPathW(const wchar_t* candidate, wchar_t* outPath, size_t outCap) {
    if (!candidate || !candidate[0]) return false;
    if (FileExistsW(candidate)) {
        wcsncpy(outPath, candidate, outCap - 1);
        outPath[outCap - 1] = L'\0';
        return true;
    }
    return false;
}

static bool ResolveAdbExe(const char* override_utf8, wchar_t* outPath, size_t outCap) {
    if (override_utf8 && override_utf8[0]) {
        Utf8ToWide(override_utf8, outPath, (int)outCap);
        return true;
    }

    // 1. Co-located with yoricamera.exe (e.g. C:\Program Files\YoriCamera\platform-tools\adb.exe)
    wchar_t exePath[MAX_PATH] = {};
    DWORD exeLen = GetModuleFileNameW(NULL, exePath, MAX_PATH);
    if (exeLen > 0 && exeLen < MAX_PATH) {
        wchar_t* slash = wcsrchr(exePath, L'\\');
        if (slash) {
            *slash = L'\0';
            wchar_t probe[MAX_PATH] = {};
            _snwprintf(probe, MAX_PATH, L"%ls\\adb.exe", exePath);
            if (TryPathW(probe, outPath, outCap)) return true;
            _snwprintf(probe, MAX_PATH, L"%ls\\platform-tools\\adb.exe", exePath);
            if (TryPathW(probe, outPath, outCap)) return true;
        }
    }

    // 2. Non-admin per-user auto-installed Platform-Tools (%LOCALAPPDATA%\YoriCamera\platform-tools\adb.exe)
    wchar_t localAppData[MAX_PATH] = {};
    bool hasLocal = GetEnvironmentVariableW(L"LOCALAPPDATA", localAppData, MAX_PATH) > 0;
    if (hasLocal) {
        wchar_t userAdb[MAX_PATH] = {};
        _snwprintf(userAdb, MAX_PATH, L"%ls\\YoriCamera\\platform-tools\\adb.exe", localAppData);
        if (TryPathW(userAdb, outPath, outCap)) return true;
    }

    // 3. System PATH
    if (SearchPathW(NULL, L"adb.exe", NULL, (DWORD)outCap, outPath, NULL) > 0) {
        return true;
    }

    // 4. Common manual / SDK install locations
    const wchar_t* candidates[] = {
        L"C:\\Program Files\\YoriCamera\\platform-tools\\adb.exe",
        L"C:\\ADB\\adb.exe",
        L"C:\\platform-tools\\adb.exe",
        L"C:\\Android\\platform-tools\\adb.exe",
    };
    for (size_t i = 0; i < sizeof(candidates) / sizeof(candidates[0]); ++i) {
        if (TryPathW(candidates[i], outPath, outCap)) return true;
    }

    if (hasLocal) {
        wchar_t sdkAdb[MAX_PATH] = {};
        _snwprintf(sdkAdb, MAX_PATH, L"%ls\\Android\\Sdk\\platform-tools\\adb.exe", localAppData);
        if (TryPathW(sdkAdb, outPath, outCap)) return true;

        // 5. WinGet Google.PlatformTools package
        wchar_t wingetPattern[MAX_PATH] = {};
        _snwprintf(wingetPattern, MAX_PATH, L"%ls\\Microsoft\\WinGet\\Packages\\Google.PlatformTools*", localAppData);
        WIN32_FIND_DATAW fd = {};
        HANDLE hFind = FindFirstFileW(wingetPattern, &fd);
        if (hFind != INVALID_HANDLE_VALUE) {
            do {
                if (fd.dwFileAttributes & FILE_ATTRIBUTE_DIRECTORY) {
                    wchar_t wgAdb[MAX_PATH] = {};
                    _snwprintf(wgAdb, MAX_PATH, L"%ls\\Microsoft\\WinGet\\Packages\\%ls\\platform-tools\\adb.exe",
                               localAppData, fd.cFileName);
                    if (TryPathW(wgAdb, outPath, outCap)) {
                        FindClose(hFind);
                        return true;
                    }
                }
            } while (FindNextFileW(hFind, &fd));
            FindClose(hFind);
        }
    }
    return false;
}

extern "C" int32_t yori_win_adb_forward(
    const char* adb_path_utf8,
    const char* serial_utf8,
    uint16_t port,
    char* err_buf,
    size_t err_buf_len)
{
    wchar_t adbExe[MAX_PATH] = {};
    if (!ResolveAdbExe(adb_path_utf8, adbExe, MAX_PATH)) {
        SetErr(err_buf, err_buf_len, "adb.exe not found (install Android Platform-Tools or pass --adb <path>)");
        return -1;
    }

    wchar_t wSerial[128] = {};
    wchar_t cmdLine[1024] = {};
    if (serial_utf8 && serial_utf8[0]) {
        Utf8ToWide(serial_utf8, wSerial, 128);
        _snwprintf(cmdLine, 1024, L"\"%ls\" -s \"%ls\" forward tcp:%u localabstract:yoricamera_video",
                   adbExe, wSerial, (unsigned)port);
    } else {
        _snwprintf(cmdLine, 1024, L"\"%ls\" forward tcp:%u localabstract:yoricamera_video",
                   adbExe, (unsigned)port);
    }

    SECURITY_ATTRIBUTES sa = {};
    sa.nLength = sizeof(sa);
    sa.bInheritHandle = TRUE;
    HANDLE hRead = NULL, hWrite = NULL;
    CreatePipe(&hRead, &hWrite, &sa, 0);
    if (hRead) SetHandleInformation(hRead, HANDLE_FLAG_INHERIT, 0);

    STARTUPINFOEXW siex = {};
    siex.StartupInfo.cb = sizeof(STARTUPINFOW);
    siex.StartupInfo.dwFlags = STARTF_USESHOWWINDOW;
    siex.StartupInfo.wShowWindow = SW_HIDE;

    // Restrict inherited handles strictly to `hWrite` so yoricamera.exe's own stdout/stderr
    // pipes (connected to the desktop GUI) can never leak into adb.exe or the adb daemon.
    LPPROC_THREAD_ATTRIBUTE_LIST attrList = NULL;
    SIZE_T attrSize = 0;
    DWORD createFlags = CREATE_NO_WINDOW;
    BOOL inheritHandles = FALSE;
    HANDLE inheritList[1] = { hWrite };
    if (hWrite) {
        InitializeProcThreadAttributeList(NULL, 1, 0, &attrSize);
        if (attrSize > 0) {
            attrList = (LPPROC_THREAD_ATTRIBUTE_LIST)malloc(attrSize);
            if (attrList && InitializeProcThreadAttributeList(attrList, 1, 0, &attrSize)) {
                if (UpdateProcThreadAttribute(
                        attrList,
                        0,
                        PROC_THREAD_ATTRIBUTE_HANDLE_LIST,
                        inheritList,
                        sizeof(inheritList),
                        NULL,
                        NULL)) {
                    siex.StartupInfo.cb = sizeof(STARTUPINFOEXW);
                    siex.StartupInfo.dwFlags |= STARTF_USESTDHANDLES;
                    siex.StartupInfo.hStdOutput = hWrite;
                    siex.StartupInfo.hStdError = hWrite;
                    siex.StartupInfo.hStdInput = NULL;
                    siex.lpAttributeList = attrList;
                    createFlags |= EXTENDED_STARTUPINFO_PRESENT;
                    inheritHandles = TRUE;
                } else {
                    DeleteProcThreadAttributeList(attrList);
                    free(attrList);
                    attrList = NULL;
                }
            } else {
                free(attrList);
                attrList = NULL;
            }
        }
    }

    PROCESS_INFORMATION pi = {};
    BOOL ok = CreateProcessW(
        NULL,
        cmdLine,
        NULL,
        NULL,
        inheritHandles,
        createFlags,
        NULL,
        NULL,
        &siex.StartupInfo,
        &pi);
    if (attrList) {
        DeleteProcThreadAttributeList(attrList);
        free(attrList);
    }
    if (hWrite) CloseHandle(hWrite);

    if (!ok) {
        DWORD err = GetLastError();
        if (hRead) CloseHandle(hRead);
        SetErr(err_buf, err_buf_len, "CreateProcess(adb) failed (%lu)", err);
        return -2;
    }

    // Drain adb output without ever blocking past the 8s timeout (or stop signal).
    char outBuf[512] = {};
    size_t outLen = 0;
    ULONGLONG startTick = GetTickCount64();
    bool exited = false;
    while (true) {
        if (hRead) {
            DWORD avail = 0;
            while (PeekNamedPipe(hRead, NULL, 0, NULL, &avail, NULL) && avail > 0) {
                if (outLen + 1 < sizeof(outBuf)) {
                    DWORD toRead = (DWORD)(sizeof(outBuf) - 1 - outLen);
                    if (avail < toRead) toRead = avail;
                    DWORD got = 0;
                    if (!ReadFile(hRead, outBuf + outLen, toRead, &got, NULL) || got == 0) break;
                    outLen += got;
                } else {
                    char discard[256];
                    DWORD toRead = avail < sizeof(discard) ? avail : (DWORD)sizeof(discard);
                    DWORD got = 0;
                    if (!ReadFile(hRead, discard, toRead, &got, NULL) || got == 0) break;
                }
            }
        }
        if (WaitForSingleObject(pi.hProcess, 25) == WAIT_OBJECT_0) {
            exited = true;
            break;
        }
        if (yori_win_stop_requested() || (GetTickCount64() - startTick) >= 8000) {
            TerminateProcess(pi.hProcess, 1);
            WaitForSingleObject(pi.hProcess, 500);
            break;
        }
    }
    if (hRead) {
        DWORD avail = 0;
        while (outLen + 1 < sizeof(outBuf) &&
               PeekNamedPipe(hRead, NULL, 0, NULL, &avail, NULL) && avail > 0) {
            DWORD toRead = (DWORD)(sizeof(outBuf) - 1 - outLen);
            if (avail < toRead) toRead = avail;
            DWORD got = 0;
            if (!ReadFile(hRead, outBuf + outLen, toRead, &got, NULL) || got == 0) break;
            outLen += got;
        }
        outBuf[outLen] = '\0';
        CloseHandle(hRead);
    }

    DWORD exitCode = 1;
    if (exited) {
        GetExitCodeProcess(pi.hProcess, &exitCode);
    }
    CloseHandle(pi.hThread);
    CloseHandle(pi.hProcess);

    if (exitCode != 0) {
        // Trim trailing CR/LF
        while (outLen > 0 && (outBuf[outLen - 1] == '\r' || outBuf[outLen - 1] == '\n')) {
            outBuf[--outLen] = '\0';
        }
        SetErr(err_buf, err_buf_len, "adb forward exited %lu: %s",
               (unsigned long)exitCode, outLen > 0 ? outBuf : "no device?");
        return (int32_t)exitCode;
    }
    return 0;
}

// ---- Winsock2 Loopback TCP Client ----

extern "C" uintptr_t yori_win_tcp_connect_local(uint16_t port) {
    SOCKET s = socket(AF_INET, SOCK_STREAM, IPPROTO_TCP);
    if (s == INVALID_SOCKET) return 0;

    int one = 1;
    setsockopt(s, IPPROTO_TCP, TCP_NODELAY, (const char*)&one, sizeof(one));
    DWORD rcvTimeoutMs = 5000;
    setsockopt(s, SOL_SOCKET, SO_RCVTIMEO, (const char*)&rcvTimeoutMs, sizeof(rcvTimeoutMs));

    struct sockaddr_in addr = {};
    addr.sin_family = AF_INET;
    addr.sin_port = htons(port);
    addr.sin_addr.s_addr = htonl(INADDR_LOOPBACK);

    if (connect(s, (struct sockaddr*)&addr, sizeof(addr)) != 0) {
        closesocket(s);
        return 0;
    }
    return (uintptr_t)s;
}

extern "C" int32_t yori_win_tcp_read_exact(uintptr_t sock, uint8_t* dst, size_t len) {
    SOCKET s = (SOCKET)sock;
    size_t gotTotal = 0;
    while (gotTotal < len) {
        if (yori_win_stop_requested()) return 0;
        size_t chunk = len - gotTotal;
        if (chunk > 65536) chunk = 65536;
        int n = recv(s, (char*)(dst + gotTotal), (int)chunk, 0);
        if (n <= 0) {
            return 0;
        }
        gotTotal += (size_t)n;
    }
    return 1;
}

extern "C" void yori_win_tcp_close(uintptr_t sock) {
    if (sock != 0) {
        closesocket((SOCKET)sock);
    }
}

// ---- Windows Built-in H.264 MFT Decoder (CLSID_MSH264DecoderMFT -> NV12) ----

struct YoriH264Decoder {
    IMFTransform* mft = NULL;
    bool providesSamples = false;
    DWORD outputBufSize = 0;

    uint32_t codedW = 0;
    uint32_t codedH = 0;
    uint32_t visX = 0;
    uint32_t visY = 0;
    uint32_t visW = 0;
    uint32_t visH = 0;
    int32_t defaultStride = 0;

    uint8_t* nv12Out = NULL;
    size_t nv12Cap = 0;
};

static HRESULT ConfigureMftOutputNV12(YoriH264Decoder* dec) {
    IMFMediaType* chosen = NULL;
    for (DWORD i = 0; ; ++i) {
        IMFMediaType* cand = NULL;
        HRESULT hr = dec->mft->GetOutputAvailableType(0, i, &cand);
        if (hr == MF_E_NO_MORE_TYPES) break;
        if (FAILED(hr) || !cand) return hr;

        GUID sub = GUID_NULL;
        if (SUCCEEDED(cand->GetGUID(MF_MT_SUBTYPE, &sub)) && IsEqualGUID(sub, MFVideoFormat_NV12)) {
            chosen = cand;
            break;
        }
        cand->Release();
    }
    if (!chosen) return MF_E_INVALIDMEDIATYPE;

    HRESULT hr = dec->mft->SetOutputType(0, chosen, 0);
    chosen->Release();
    if (FAILED(hr)) return hr;

    // Query actual negotiated output type to extract coded dimensions, stride, and visible aperture
    IMFMediaType* cur = NULL;
    hr = dec->mft->GetOutputCurrentType(0, &cur);
    if (FAILED(hr) || !cur) return hr;

    UINT32 cw = 0, ch = 0;
    MFGetAttributeSize(cur, MF_MT_FRAME_SIZE, &cw, &ch);
    dec->codedW = cw;
    dec->codedH = ch;

    UINT32 rawStride = 0;
    if (SUCCEEDED(cur->GetUINT32(MF_MT_DEFAULT_STRIDE, &rawStride))) {
        INT32 s = (INT32)rawStride;
        dec->defaultStride = (s < 0) ? -s : s;
    } else {
        dec->defaultStride = (int32_t)cw;
    }

    dec->visX = 0;
    dec->visY = 0;
    dec->visW = cw;
    dec->visH = ch;

    MFVideoArea area = {};
    UINT32 areaSize = 0;
    if (SUCCEEDED(cur->GetBlob(MF_MT_MINIMUM_DISPLAY_APERTURE, (UINT8*)&area, sizeof(area), &areaSize)) &&
        areaSize == sizeof(area) && area.Area.cx > 0 && area.Area.cy > 0) {
        dec->visX = (uint32_t)(area.OffsetX.value >= 0 ? area.OffsetX.value : 0);
        dec->visY = (uint32_t)(area.OffsetY.value >= 0 ? area.OffsetY.value : 0);
        dec->visW = (uint32_t)area.Area.cx;
        dec->visH = (uint32_t)area.Area.cy;
    } else if (SUCCEEDED(cur->GetBlob(MF_MT_GEOMETRIC_APERTURE, (UINT8*)&area, sizeof(area), &areaSize)) &&
               areaSize == sizeof(area) && area.Area.cx > 0 && area.Area.cy > 0) {
        dec->visX = (uint32_t)(area.OffsetX.value >= 0 ? area.OffsetX.value : 0);
        dec->visY = (uint32_t)(area.OffsetY.value >= 0 ? area.OffsetY.value : 0);
        dec->visW = (uint32_t)area.Area.cx;
        dec->visH = (uint32_t)area.Area.cy;
    }

    // Clamp and even-align visible rect
    dec->visX &= ~1u;
    dec->visY &= ~1u;
    if (dec->visX + dec->visW > dec->codedW) dec->visW = dec->codedW - dec->visX;
    if (dec->visY + dec->visH > dec->codedH) dec->visH = dec->codedH - dec->visY;
    dec->visW &= ~1u;
    dec->visH &= ~1u;
    cur->Release();

    MFT_OUTPUT_STREAM_INFO osi = {};
    hr = dec->mft->GetOutputStreamInfo(0, &osi);
    if (FAILED(hr)) return hr;
    dec->providesSamples = (osi.dwFlags & (MFT_OUTPUT_STREAM_PROVIDES_SAMPLES | MFT_OUTPUT_STREAM_CAN_PROVIDE_SAMPLES)) != 0;
    dec->outputBufSize = osi.cbSize;
    if (dec->outputBufSize == 0 && dec->codedW > 0 && dec->codedH > 0) {
        dec->outputBufSize = (DWORD)((size_t)dec->defaultStride * dec->codedH * 3 / 2);
    }
    return S_OK;
}

static bool ExtractSampleNV12(YoriH264Decoder* dec, IMFSample* sample, YoriDecodedFrame* out) {
    if (!sample || dec->visW < 2 || dec->visH < 2 || dec->codedH < dec->visH) return false;

    IMFMediaBuffer* buf = NULL;
    HRESULT hr = sample->ConvertToContiguousBuffer(&buf);
    if (FAILED(hr) || !buf) return false;

    BYTE* data = NULL;
    LONG pitch = 0;
    DWORD curLen = 0;
    IMF2DBuffer* buf2d = NULL;
    bool locked2d = false;
    bool locked1d = false;

    if (SUCCEEDED(buf->QueryInterface(IID_IMF2DBuffer, (void**)&buf2d)) && buf2d) {
        if (SUCCEEDED(buf2d->Lock2D(&data, &pitch))) {
            locked2d = true;
        }
    }
    if (!locked2d) {
        DWORD maxLen = 0;
        if (SUCCEEDED(buf->Lock(&data, &maxLen, &curLen))) {
            locked1d = true;
            pitch = (dec->defaultStride > 0) ? (LONG)dec->defaultStride : (LONG)dec->codedW;
        }
    }

    bool ok = false;
    if ((locked2d || locked1d) && data && pitch > 0) {
        size_t stride = (size_t)pitch;
        size_t needBytes = (size_t)dec->visW * dec->visH * 3 / 2;
        if (dec->nv12Cap < needBytes) {
            uint8_t* nb = (uint8_t*)realloc(dec->nv12Out, needBytes);
            if (nb) {
                dec->nv12Out = nb;
                dec->nv12Cap = needBytes;
            }
        }
        if (dec->nv12Out && dec->nv12Cap >= needBytes) {
            // Note: UV plane starts at codedH * stride (e.g. 1088 * stride for 1080p H.264)!
            const uint8_t* srcY = data + (size_t)dec->visY * stride + dec->visX;
            const uint8_t* srcUV = data + (size_t)dec->codedH * stride + (size_t)(dec->visY / 2) * stride + dec->visX;

            uint8_t* dstY = dec->nv12Out;
            uint8_t* dstUV = dec->nv12Out + (size_t)dec->visW * dec->visH;

            for (uint32_t y = 0; y < dec->visH; ++y) {
                memcpy(dstY + (size_t)y * dec->visW, srcY + (size_t)y * stride, dec->visW);
            }
            for (uint32_t y = 0; y < dec->visH / 2; ++y) {
                memcpy(dstUV + (size_t)y * dec->visW, srcUV + (size_t)y * stride, dec->visW);
            }

            LONGLONG sampleTimeHns = 0;
            sample->GetSampleTime(&sampleTimeHns);
            out->nv12_data = dec->nv12Out;
            out->width = dec->visW;
            out->height = dec->visH;
            out->pts_us = sampleTimeHns / 10;
            ok = true;
        }
    }

    if (locked2d) buf2d->Unlock2D();
    else if (locked1d) buf->Unlock();
    if (buf2d) buf2d->Release();
    buf->Release();
    return ok;
}

static int32_t PullOutputFrame(YoriH264Decoder* dec, YoriDecodedFrame* out) {
    for (int attempt = 0; attempt < 4; ++attempt) {
        MFT_OUTPUT_DATA_BUFFER odb = {};
        odb.dwStreamID = 0;

        IMFSample* allocSample = NULL;
        if (!dec->providesSamples) {
            DWORD sz = dec->outputBufSize;
            if (sz < 4096) sz = 1920 * 1088 * 3 / 2;
            if (FAILED(MFCreateSample(&allocSample))) return -1;
            IMFMediaBuffer* mb = NULL;
            if (FAILED(MFCreateMemoryBuffer(sz, &mb))) {
                allocSample->Release();
                return -1;
            }
            allocSample->AddBuffer(mb);
            mb->Release();
            odb.pSample = allocSample;
        }

        DWORD status = 0;
        HRESULT hr = dec->mft->ProcessOutput(0, 1, &odb, &status);
        if (odb.pEvents) {
            odb.pEvents->Release();
            odb.pEvents = NULL;
        }

        if (hr == MF_E_TRANSFORM_NEED_MORE_INPUT) {
            if (allocSample) allocSample->Release();
            return 0;
        }
        if (hr == MF_E_TRANSFORM_STREAM_CHANGE) {
            if (allocSample) allocSample->Release();
            if (odb.pSample && odb.pSample != allocSample) odb.pSample->Release();
            if (FAILED(ConfigureMftOutputNV12(dec))) return -1;
            continue;
        }
        if (FAILED(hr)) {
            if (allocSample) allocSample->Release();
            if (odb.pSample && odb.pSample != allocSample) odb.pSample->Release();
            return -1;
        }

        IMFSample* gotSample = odb.pSample;
        bool extracted = ExtractSampleNV12(dec, gotSample, out);
        if (gotSample) gotSample->Release();
        return extracted ? 1 : 0;
    }
    return 0;
}

extern "C" YoriH264Decoder* yori_h264_decoder_create(char* err_buf, size_t err_buf_len) {
    YoriH264Decoder* dec = (YoriH264Decoder*)calloc(1, sizeof(YoriH264Decoder));
    if (!dec) {
        SetErr(err_buf, err_buf_len, "out of memory");
        return NULL;
    }

    HRESULT hr = CoCreateInstance(
        CLSID_MSH264DecoderMFT, NULL, CLSCTX_INPROC_SERVER, IID_IMFTransform, (void**)&dec->mft);
    if (FAILED(hr) || !dec->mft) {
        SetErr(err_buf, err_buf_len, "CoCreateInstance(CLSID_MSH264DecoderMFT) failed (hr=0x%08lX)", (unsigned long)hr);
        free(dec);
        return NULL;
    }

    // Enable low-latency decoding mode so P/IDR frames output immediately with 0-frame reordering lag
    IMFAttributes* mftAttrs = NULL;
    if (SUCCEEDED(dec->mft->GetAttributes(&mftAttrs)) && mftAttrs) {
        mftAttrs->SetUINT32(CODECAPI_AVLowLatencyMode, TRUE);
        mftAttrs->Release();
    }
    ICodecAPI* codecApi = NULL;
    if (SUCCEEDED(dec->mft->QueryInterface(IID_ICodecAPI, (void**)&codecApi)) && codecApi) {
        VARIANT v;
        VariantInit(&v);
        v.vt = VT_BOOL;
        v.boolVal = VARIANT_TRUE;
        codecApi->SetValue(&CODECAPI_AVLowLatencyMode, &v);
        codecApi->Release();
    }

    IMFMediaType* inType = NULL;
    hr = MFCreateMediaType(&inType);
    if (SUCCEEDED(hr)) {
        inType->SetGUID(MF_MT_MAJOR_TYPE, MFMediaType_Video);
        inType->SetGUID(MF_MT_SUBTYPE, MFVideoFormat_H264);
        inType->SetUINT32(MF_MT_INTERLACE_MODE, MFVideoInterlace_Progressive);
        MFSetAttributeSize(inType, MF_MT_FRAME_SIZE, 1920, 1080);
        MFSetAttributeRatio(inType, MF_MT_FRAME_RATE, 60, 1);
        hr = dec->mft->SetInputType(0, inType, 0);
        inType->Release();
    }
    if (FAILED(hr)) {
        SetErr(err_buf, err_buf_len, "H264 MFT SetInputType failed (hr=0x%08lX)", (unsigned long)hr);
        yori_h264_decoder_destroy(dec);
        return NULL;
    }

    hr = ConfigureMftOutputNV12(dec);
    if (FAILED(hr)) {
        SetErr(err_buf, err_buf_len, "H264 MFT SetOutputType(NV12) failed (hr=0x%08lX)", (unsigned long)hr);
        yori_h264_decoder_destroy(dec);
        return NULL;
    }

    dec->mft->ProcessMessage(MFT_MESSAGE_NOTIFY_BEGIN_STREAMING, 0);
    dec->mft->ProcessMessage(MFT_MESSAGE_NOTIFY_START_OF_STREAM, 0);
    return dec;
}

extern "C" void yori_h264_decoder_destroy(YoriH264Decoder* dec) {
    if (!dec) return;
    if (dec->mft) {
        dec->mft->ProcessMessage(MFT_MESSAGE_NOTIFY_END_OF_STREAM, 0);
        dec->mft->Release();
        dec->mft = NULL;
    }
    if (dec->nv12Out) { free(dec->nv12Out); dec->nv12Out = NULL; }
    free(dec);
}

extern "C" void yori_h264_decoder_flush(YoriH264Decoder* dec) {
    if (!dec || !dec->mft) return;
    dec->mft->ProcessMessage(MFT_MESSAGE_COMMAND_FLUSH, 0);
    dec->mft->ProcessMessage(MFT_MESSAGE_NOTIFY_START_OF_STREAM, 0);
}

extern "C" int32_t yori_h264_decoder_decode(
    YoriH264Decoder* dec,
    const uint8_t* annexb_data,
    size_t annexb_len,
    int64_t pts_us,
    YoriDecodedFrame* out_frame)
{
    if (!dec || !dec->mft || !annexb_data || annexb_len == 0 || !out_frame) return -1;

    IMFSample* inSample = NULL;
    IMFMediaBuffer* inBuf = NULL;
    if (FAILED(MFCreateSample(&inSample))) return -1;
    if (FAILED(MFCreateMemoryBuffer((DWORD)annexb_len, &inBuf))) {
        inSample->Release();
        return -1;
    }

    BYTE* dst = NULL;
    if (FAILED(inBuf->Lock(&dst, NULL, NULL))) {
        inBuf->Release();
        inSample->Release();
        return -1;
    }
    memcpy(dst, annexb_data, annexb_len);
    inBuf->Unlock();
    inBuf->SetCurrentLength((DWORD)annexb_len);
    inSample->AddBuffer(inBuf);
    inBuf->Release();
    inSample->SetSampleTime((LONGLONG)pts_us * 10LL);

    HRESULT hr = dec->mft->ProcessInput(0, inSample, 0);
    if (hr == MF_E_NOTACCEPTING) {
        // Drain one pending output frame then retry ProcessInput
        YoriDecodedFrame drained = {};
        PullOutputFrame(dec, &drained);
        hr = dec->mft->ProcessInput(0, inSample, 0);
    }
    inSample->Release();

    if (FAILED(hr)) {
        return -1;
    }

    // Drain until we get the newest available frame (low-latency: never build backlog)
    int32_t gotAny = 0;
    while (true) {
        int32_t r = PullOutputFrame(dec, out_frame);
        if (r < 0) return -1;
        if (r == 0) break;
        gotAny = 1;
    }
    return gotAny;
}
