// YoriCamera Windows 11 Virtual Camera Media Foundation COM DLL (YoriCameraVcam.dll)
// Zero third-party / WinRT / WIL / libstdc++ runtime dependencies.
// Compiles cleanly with Zig 0.17.1 clang (-target x86_64-windows-gnu -fno-exceptions -fno-rtti).

#define WIN32_LEAN_AND_MEAN
#include <windows.h>
#include <objbase.h>
#include <propvarutil.h>
#include <stdint.h>
#include <stdlib.h>
#include <string.h>

#include "mf_vcam_defs.h"
#include "vcam_ipc.h"

static HMODULE g_hModule = NULL;
static volatile LONG g_dllRefCount = 0;

static void DllAddRef() { InterlockedIncrement(&g_dllRefCount); }
static void DllRelease() { InterlockedDecrement(&g_dllRefCount); }

// ---- Lightweight IMFAttributes forwarding helper ----

class AttributesBase {
protected:
    IMFAttributes* m_attrs = NULL;

    HRESULT InitAttributes() {
        if (m_attrs) return S_OK;
        return MFCreateAttributes(&m_attrs, 4);
    }

    void ReleaseAttributes() {
        if (m_attrs) {
            m_attrs->Release();
            m_attrs = NULL;
        }
    }

    ~AttributesBase() { ReleaseAttributes(); }
};

#define IMPLEMENT_MF_ATTRIBUTES_FORWARDING(ATTR_PTR) \
    HRESULT STDMETHODCALLTYPE GetItem(REFGUID guidKey, PROPVARIANT* pValue) override { return (ATTR_PTR) ? (ATTR_PTR)->GetItem(guidKey, pValue) : MF_E_SHUTDOWN; } \
    HRESULT STDMETHODCALLTYPE GetItemType(REFGUID guidKey, MF_ATTRIBUTE_TYPE* pType) override { return (ATTR_PTR) ? (ATTR_PTR)->GetItemType(guidKey, pType) : MF_E_SHUTDOWN; } \
    HRESULT STDMETHODCALLTYPE CompareItem(REFGUID guidKey, REFPROPVARIANT Value, BOOL* pbResult) override { return (ATTR_PTR) ? (ATTR_PTR)->CompareItem(guidKey, Value, pbResult) : MF_E_SHUTDOWN; } \
    HRESULT STDMETHODCALLTYPE Compare(IMFAttributes* pTheirs, MF_ATTRIBUTES_MATCH_TYPE MatchType, BOOL* pbResult) override { return (ATTR_PTR) ? (ATTR_PTR)->Compare(pTheirs, MatchType, pbResult) : MF_E_SHUTDOWN; } \
    HRESULT STDMETHODCALLTYPE GetUINT32(REFGUID guidKey, UINT32* punValue) override { return (ATTR_PTR) ? (ATTR_PTR)->GetUINT32(guidKey, punValue) : MF_E_SHUTDOWN; } \
    HRESULT STDMETHODCALLTYPE GetUINT64(REFGUID guidKey, UINT64* punValue) override { return (ATTR_PTR) ? (ATTR_PTR)->GetUINT64(guidKey, punValue) : MF_E_SHUTDOWN; } \
    HRESULT STDMETHODCALLTYPE GetDouble(REFGUID guidKey, double* pfValue) override { return (ATTR_PTR) ? (ATTR_PTR)->GetDouble(guidKey, pfValue) : MF_E_SHUTDOWN; } \
    HRESULT STDMETHODCALLTYPE GetGUID(REFGUID guidKey, GUID* pguidValue) override { return (ATTR_PTR) ? (ATTR_PTR)->GetGUID(guidKey, pguidValue) : MF_E_SHUTDOWN; } \
    HRESULT STDMETHODCALLTYPE GetStringLength(REFGUID guidKey, UINT32* pcchLength) override { return (ATTR_PTR) ? (ATTR_PTR)->GetStringLength(guidKey, pcchLength) : MF_E_SHUTDOWN; } \
    HRESULT STDMETHODCALLTYPE GetString(REFGUID guidKey, LPWSTR pwszValue, UINT32 cchBufSize, UINT32* pcchLength) override { return (ATTR_PTR) ? (ATTR_PTR)->GetString(guidKey, pwszValue, cchBufSize, pcchLength) : MF_E_SHUTDOWN; } \
    HRESULT STDMETHODCALLTYPE GetAllocatedString(REFGUID guidKey, LPWSTR* ppwszValue, UINT32* pcchLength) override { return (ATTR_PTR) ? (ATTR_PTR)->GetAllocatedString(guidKey, ppwszValue, pcchLength) : MF_E_SHUTDOWN; } \
    HRESULT STDMETHODCALLTYPE GetBlobSize(REFGUID guidKey, UINT32* pcbBlobSize) override { return (ATTR_PTR) ? (ATTR_PTR)->GetBlobSize(guidKey, pcbBlobSize) : MF_E_SHUTDOWN; } \
    HRESULT STDMETHODCALLTYPE GetBlob(REFGUID guidKey, UINT8* pBuf, UINT32 cbBufSize, UINT32* pcbBlobSize) override { return (ATTR_PTR) ? (ATTR_PTR)->GetBlob(guidKey, pBuf, cbBufSize, pcbBlobSize) : MF_E_SHUTDOWN; } \
    HRESULT STDMETHODCALLTYPE GetAllocatedBlob(REFGUID guidKey, UINT8** ppBuf, UINT32* pcbSize) override { return (ATTR_PTR) ? (ATTR_PTR)->GetAllocatedBlob(guidKey, ppBuf, pcbSize) : MF_E_SHUTDOWN; } \
    HRESULT STDMETHODCALLTYPE GetUnknown(REFGUID guidKey, REFIID riid, LPVOID* ppv) override { return (ATTR_PTR) ? (ATTR_PTR)->GetUnknown(guidKey, riid, ppv) : MF_E_SHUTDOWN; } \
    HRESULT STDMETHODCALLTYPE SetItem(REFGUID guidKey, REFPROPVARIANT Value) override { return (ATTR_PTR) ? (ATTR_PTR)->SetItem(guidKey, Value) : MF_E_SHUTDOWN; } \
    HRESULT STDMETHODCALLTYPE DeleteItem(REFGUID guidKey) override { return (ATTR_PTR) ? (ATTR_PTR)->DeleteItem(guidKey) : MF_E_SHUTDOWN; } \
    HRESULT STDMETHODCALLTYPE DeleteAllItems() override { return (ATTR_PTR) ? (ATTR_PTR)->DeleteAllItems() : MF_E_SHUTDOWN; } \
    HRESULT STDMETHODCALLTYPE SetUINT32(REFGUID guidKey, UINT32 unValue) override { return (ATTR_PTR) ? (ATTR_PTR)->SetUINT32(guidKey, unValue) : MF_E_SHUTDOWN; } \
    HRESULT STDMETHODCALLTYPE SetUINT64(REFGUID guidKey, UINT64 unValue) override { return (ATTR_PTR) ? (ATTR_PTR)->SetUINT64(guidKey, unValue) : MF_E_SHUTDOWN; } \
    HRESULT STDMETHODCALLTYPE SetDouble(REFGUID guidKey, double fValue) override { return (ATTR_PTR) ? (ATTR_PTR)->SetDouble(guidKey, fValue) : MF_E_SHUTDOWN; } \
    HRESULT STDMETHODCALLTYPE SetGUID(REFGUID guidKey, REFGUID guidValue) override { return (ATTR_PTR) ? (ATTR_PTR)->SetGUID(guidKey, guidValue) : MF_E_SHUTDOWN; } \
    HRESULT STDMETHODCALLTYPE SetString(REFGUID guidKey, LPCWSTR wszValue) override { return (ATTR_PTR) ? (ATTR_PTR)->SetString(guidKey, wszValue) : MF_E_SHUTDOWN; } \
    HRESULT STDMETHODCALLTYPE SetBlob(REFGUID guidKey, const UINT8* pBuf, UINT32 cbBufSize) override { return (ATTR_PTR) ? (ATTR_PTR)->SetBlob(guidKey, pBuf, cbBufSize) : MF_E_SHUTDOWN; } \
    HRESULT STDMETHODCALLTYPE SetUnknown(REFGUID guidKey, IUnknown* pUnknown) override { return (ATTR_PTR) ? (ATTR_PTR)->SetUnknown(guidKey, pUnknown) : MF_E_SHUTDOWN; } \
    HRESULT STDMETHODCALLTYPE LockStore() override { return (ATTR_PTR) ? (ATTR_PTR)->LockStore() : MF_E_SHUTDOWN; } \
    HRESULT STDMETHODCALLTYPE UnlockStore() override { return (ATTR_PTR) ? (ATTR_PTR)->UnlockStore() : MF_E_SHUTDOWN; } \
    HRESULT STDMETHODCALLTYPE GetCount(UINT32* pcItems) override { return (ATTR_PTR) ? (ATTR_PTR)->GetCount(pcItems) : MF_E_SHUTDOWN; } \
    HRESULT STDMETHODCALLTYPE GetItemByIndex(UINT32 unIndex, GUID* pguidKey, PROPVARIANT* pValue) override { return (ATTR_PTR) ? (ATTR_PTR)->GetItemByIndex(unIndex, pguidKey, pValue) : MF_E_SHUTDOWN; } \
    HRESULT STDMETHODCALLTYPE CopyAllItems(IMFAttributes* pDest) override { return (ATTR_PTR) ? (ATTR_PTR)->CopyAllItems(pDest) : MF_E_SHUTDOWN; }

// ---- Pixel helpers (Standby frame, NV12 copy/letterbox, NV12 -> RGB32) ----

static inline uint8_t clamp_u8(int v) {
    if (v < 0) return 0;
    if (v > 255) return 255;
    return (uint8_t)v;
}

// Fill Carbon Dark (#171A20) standby NV12 frame into strided output buffer
static void FillStandbyNV12(uint8_t* dst, LONG pitch, uint32_t w, uint32_t h) {
    // Carbon Dark RGB(23, 26, 32) -> BT.709 limited: Y=38, U=131, V=126
    const uint8_t yVal = 38;
    const uint8_t uVal = 131;
    const uint8_t vVal = 126;

    for (uint32_t row = 0; row < h; ++row) {
        memset(dst + (size_t)row * (size_t)pitch, yVal, w);
    }
    uint8_t* uvDst = dst + (size_t)h * (size_t)pitch;
    for (uint32_t row = 0; row < h / 2; ++row) {
        uint8_t* line = uvDst + (size_t)row * (size_t)pitch;
        for (uint32_t x = 0; x + 1 < w; x += 2) {
            line[x] = uVal;
            line[x + 1] = vVal;
        }
    }
}

// Fill Carbon Dark (#171A20) standby RGB32 (BGRA) frame
static void FillStandbyRGB32(uint8_t* dst, LONG pitch, uint32_t w, uint32_t h) {
    for (uint32_t row = 0; row < h; ++row) {
        uint8_t* line = dst + (size_t)row * (size_t)pitch;
        for (uint32_t x = 0; x < w; ++x) {
            line[x * 4 + 0] = 32;  // B
            line[x * 4 + 1] = 26;  // G
            line[x * 4 + 2] = 23;  // R
            line[x * 4 + 3] = 255; // A
        }
    }
}

// Copy or aspect-preserving letterbox packed NV12 (srcW x srcH) into strided NV12 (dstW x dstH)
static void WriteNV12ToStrided(
    const uint8_t* src, uint32_t srcW, uint32_t srcH,
    uint8_t* dst, LONG dstPitch, uint32_t dstW, uint32_t dstH)
{
    const uint8_t* srcY = src;
    const uint8_t* srcUV = src + (size_t)srcW * (size_t)srcH;
    uint8_t* dstY = dst;
    uint8_t* dstUV = dst + (size_t)dstH * (size_t)dstPitch;

    if (srcW == dstW && srcH == dstH) {
        for (uint32_t y = 0; y < dstH; ++y) {
            memcpy(dstY + (size_t)y * (size_t)dstPitch, srcY + (size_t)y * srcW, dstW);
        }
        for (uint32_t y = 0; y < dstH / 2; ++y) {
            memcpy(dstUV + (size_t)y * (size_t)dstPitch, srcUV + (size_t)y * srcW, dstW);
        }
        return;
    }

    // Broadcast black fill (Y=16, UV=128)
    for (uint32_t y = 0; y < dstH; ++y) {
        memset(dstY + (size_t)y * (size_t)dstPitch, 16, dstW);
    }
    for (uint32_t y = 0; y < dstH / 2; ++y) {
        memset(dstUV + (size_t)y * (size_t)dstPitch, 128, dstW);
    }

    // Compute aspect-preserving fit rectangle (even aligned)
    uint64_t lhs = (uint64_t)srcW * dstH;
    uint64_t rhs = (uint64_t)dstW * srcH;
    uint32_t fitW = dstW;
    uint32_t fitH = dstH;
    if (lhs > rhs) {
        fitW = dstW;
        fitH = (uint32_t)(((uint64_t)dstW * srcH) / srcW);
    } else if (lhs < rhs) {
        fitH = dstH;
        fitW = (uint32_t)(((uint64_t)dstH * srcW) / srcH);
    }
    fitW &= ~1u;
    fitH &= ~1u;
    if (fitW < 2) fitW = 2;
    if (fitH < 2) fitH = 2;
    uint32_t offX = ((dstW - fitW) / 2) & ~1u;
    uint32_t offY = ((dstH - fitH) / 2) & ~1u;

    // Nearest-neighbor fast scale for Y and UV planes
    for (uint32_t dy = 0; dy < fitH; ++dy) {
        uint32_t sy = (uint32_t)(((uint64_t)dy * srcH) / fitH);
        const uint8_t* sRow = srcY + (size_t)sy * srcW;
        uint8_t* dRow = dstY + (size_t)(offY + dy) * (size_t)dstPitch + offX;
        for (uint32_t dx = 0; dx < fitW; ++dx) {
            uint32_t sx = (uint32_t)(((uint64_t)dx * srcW) / fitW);
            dRow[dx] = sRow[sx];
        }
    }
    for (uint32_t dy = 0; dy < fitH / 2; ++dy) {
        uint32_t sy = (uint32_t)(((uint64_t)dy * (srcH / 2)) / (fitH / 2));
        const uint8_t* sRow = srcUV + (size_t)sy * srcW;
        uint8_t* dRow = dstUV + (size_t)(offY / 2 + dy) * (size_t)dstPitch + offX;
        for (uint32_t dx = 0; dx < fitW / 2; ++dx) {
            uint32_t sx = (uint32_t)(((uint64_t)dx * (srcW / 2)) / (fitW / 2));
            dRow[dx * 2 + 0] = sRow[sx * 2 + 0];
            dRow[dx * 2 + 1] = sRow[sx * 2 + 1];
        }
    }
}

// Convert packed NV12 (srcW x srcH) to strided RGB32 (BGRA, dstW x dstH)
static void WriteNV12ToRGB32(
    const uint8_t* src, uint32_t srcW, uint32_t srcH,
    uint8_t* dst, LONG dstPitch, uint32_t dstW, uint32_t dstH)
{
    const uint8_t* srcY = src;
    const uint8_t* srcUV = src + (size_t)srcW * (size_t)srcH;

    // Black background
    for (uint32_t y = 0; y < dstH; ++y) {
        uint8_t* row = dst + (size_t)y * (size_t)dstPitch;
        memset(row, 0, (size_t)dstW * 4);
    }

    uint64_t lhs = (uint64_t)srcW * dstH;
    uint64_t rhs = (uint64_t)dstW * srcH;
    uint32_t fitW = dstW;
    uint32_t fitH = dstH;
    if (lhs > rhs) {
        fitW = dstW;
        fitH = (uint32_t)(((uint64_t)dstW * srcH) / srcW);
    } else if (lhs < rhs) {
        fitH = dstH;
        fitW = (uint32_t)(((uint64_t)dstH * srcW) / srcH);
    }
    fitW &= ~1u;
    fitH &= ~1u;
    if (fitW < 2) fitW = 2;
    if (fitH < 2) fitH = 2;
    uint32_t offX = ((dstW - fitW) / 2) & ~1u;
    uint32_t offY = ((dstH - fitH) / 2) & ~1u;

    for (uint32_t dy = 0; dy < fitH; ++dy) {
        uint32_t sy = (uint32_t)(((uint64_t)dy * srcH) / fitH);
        const uint8_t* yRow = srcY + (size_t)sy * srcW;
        const uint8_t* uvRow = srcUV + (size_t)(sy / 2) * srcW;
        uint8_t* dRow = dst + (size_t)(offY + dy) * (size_t)dstPitch + (size_t)offX * 4;
        for (uint32_t dx = 0; dx < fitW; ++dx) {
            uint32_t sx = (uint32_t)(((uint64_t)dx * srcW) / fitW);
            int c = (int)yRow[sx] - 16;
            int d = (int)uvRow[(sx & ~1u) + 0] - 128;
            int e = (int)uvRow[(sx & ~1u) + 1] - 128;
            int r = (298 * c + 409 * e + 128) >> 8;
            int g = (298 * c - 100 * d - 208 * e + 128) >> 8;
            int b = (298 * c + 516 * d + 128) >> 8;
            dRow[dx * 4 + 0] = clamp_u8(b);
            dRow[dx * 4 + 1] = clamp_u8(g);
            dRow[dx * 4 + 2] = clamp_u8(r);
            dRow[dx * 4 + 3] = 255;
        }
    }
}

// ---- Exact pipe read helper (interruptible via stopEvent) ----

static bool ReadPipeFull(HANDLE hPipe, HANDLE hStopEvent, void* buf, uint32_t len) {
    uint8_t* p = (uint8_t*)buf;
    uint32_t remaining = len;
    while (remaining > 0) {
        OVERLAPPED ov = {};
        ov.hEvent = CreateEventW(NULL, TRUE, FALSE, NULL);
        if (!ov.hEvent) return false;

        DWORD got = 0;
        BOOL ok = ReadFile(hPipe, p, remaining, &got, &ov);
        if (!ok) {
            DWORD err = GetLastError();
            if (err == ERROR_IO_PENDING) {
                HANDLE waits[2] = { hStopEvent, ov.hEvent };
                DWORD w = WaitForMultipleObjects(2, waits, FALSE, INFINITE);
                if (w != WAIT_OBJECT_0 + 1) {
                    CancelIoEx(hPipe, &ov);
                    GetOverlappedResult(hPipe, &ov, &got, TRUE);
                    CloseHandle(ov.hEvent);
                    return false;
                }
                if (!GetOverlappedResult(hPipe, &ov, &got, FALSE)) {
                    CloseHandle(ov.hEvent);
                    return false;
                }
            } else {
                CloseHandle(ov.hEvent);
                return false;
            }
        }
        CloseHandle(ov.hEvent);
        if (got == 0) return false;
        p += got;
        remaining -= got;
    }
    return true;
}

// ---- MediaType constructor helper ----

static HRESULT CreateVideoMediaType(
    REFGUID subtype, uint32_t width, uint32_t height, uint32_t fps, IMFMediaType** ppType)
{
    IMFMediaType* mt = NULL;
    HRESULT hr = MFCreateMediaType(&mt);
    if (FAILED(hr)) return hr;

    mt->SetGUID(MF_MT_MAJOR_TYPE, MFMediaType_Video);
    mt->SetGUID(MF_MT_SUBTYPE, subtype);
    mt->SetUINT32(MF_MT_INTERLACE_MODE, MFVideoInterlace_Progressive);
    mt->SetUINT32(MF_MT_ALL_SAMPLES_INDEPENDENT, TRUE);
    mt->SetUINT32(MF_MT_FIXED_SIZE_SAMPLES, TRUE);
    MFSetAttributeSize(mt, MF_MT_FRAME_SIZE, width, height);
    MFSetAttributeRatio(mt, MF_MT_FRAME_RATE, fps, 1);
    MFSetAttributeRatio(mt, MF_MT_FRAME_RATE_RANGE_MIN, 15, 1);
    MFSetAttributeRatio(mt, MF_MT_FRAME_RATE_RANGE_MAX, fps, 1);
    MFSetAttributeRatio(mt, MF_MT_PIXEL_ASPECT_RATIO, 1, 1);

    if (IsEqualGUID(subtype, MFVideoFormat_NV12)) {
        uint32_t sampleSize = width * height * 3 / 2;
        mt->SetUINT32(MF_MT_DEFAULT_STRIDE, width);
        mt->SetUINT32(MF_MT_SAMPLE_SIZE, sampleSize);
        mt->SetUINT32(MF_MT_AVG_BITRATE, (UINT32)((uint64_t)sampleSize * 8 * fps));
    } else {
        uint32_t stride = width * 4;
        uint32_t sampleSize = stride * height;
        mt->SetUINT32(MF_MT_DEFAULT_STRIDE, stride);
        mt->SetUINT32(MF_MT_SAMPLE_SIZE, sampleSize);
        mt->SetUINT32(MF_MT_AVG_BITRATE, (UINT32)((uint64_t)sampleSize * 8 * fps));
    }

    *ppType = mt;
    return S_OK;
}

// ---- Forward declarations ----

class YoriMediaSource;

// ---- YoriMediaStream ----

class YoriMediaStream final :
    public YoriIMFMediaStream2,
    public IMFAttributes,
    public IKsControl,
    protected AttributesBase
{
private:
    volatile LONG m_refCount = 1;
    SRWLOCK m_lock = SRWLOCK_INIT;
    SRWLOCK m_frameLock = SRWLOCK_INIT;

    IMFMediaSource* m_source = NULL;
    IMFStreamDescriptor* m_descriptor = NULL;
    IMFMediaEventQueue* m_queue = NULL;
    IMFVideoSampleAllocatorEx* m_allocator = NULL;

    DWORD m_streamId = 0;
    YoriMFStreamState m_state = YoriMF_STREAM_STATE_STOPPED;
    GUID m_activeSubtype = MFVideoFormat_NV12;
    uint32_t m_activeWidth = 1920;
    uint32_t m_activeHeight = 1080;
    uint32_t m_activeFps = 30;

    // Latest frame received from yoricamera.exe over named pipe
    uint8_t* m_frameBuf = NULL;
    uint32_t m_frameCap = 0;
    uint32_t m_frameW = 0;
    uint32_t m_frameH = 0;
    uint64_t m_frameSeq = 0;
    ULONGLONG m_lastFrameTick = 0;

    // Async request queue (small ring buffer of pToken pointers)
    static const size_t REQ_QUEUE_CAP = 32;
    IUnknown* m_reqQueue[REQ_QUEUE_CAP] = {};
    size_t m_reqHead = 0;
    size_t m_reqTail = 0;
    size_t m_reqCount = 0;

    HANDLE m_hStopEvent = NULL;
    HANDLE m_hFrameEvent = NULL;
    HANDLE m_hReqEvent = NULL;
    HANDLE m_hPipeThread = NULL;
    HANDLE m_hDeliveryThread = NULL;

    void ClearRequestQueueLocked() {
        while (m_reqCount > 0) {
            IUnknown* tok = m_reqQueue[m_reqHead];
            m_reqQueue[m_reqHead] = NULL;
            m_reqHead = (m_reqHead + 1) % REQ_QUEUE_CAP;
            m_reqCount--;
            if (tok) tok->Release();
        }
    }

    void StopWorkers() {
        if (m_hStopEvent) SetEvent(m_hStopEvent);
        if (m_hPipeThread) {
            WaitForSingleObject(m_hPipeThread, 3000);
            CloseHandle(m_hPipeThread);
            m_hPipeThread = NULL;
        }
        if (m_hDeliveryThread) {
            WaitForSingleObject(m_hDeliveryThread, 3000);
            CloseHandle(m_hDeliveryThread);
            m_hDeliveryThread = NULL;
        }
        if (m_hStopEvent) { CloseHandle(m_hStopEvent); m_hStopEvent = NULL; }
        if (m_hFrameEvent) { CloseHandle(m_hFrameEvent); m_hFrameEvent = NULL; }
        if (m_hReqEvent) { CloseHandle(m_hReqEvent); m_hReqEvent = NULL; }

        AcquireSRWLockExclusive(&m_lock);
        ClearRequestQueueLocked();
        ReleaseSRWLockExclusive(&m_lock);
    }

    static DWORD WINAPI PipeThreadProc(LPVOID param) {
        ((YoriMediaStream*)param)->PipeLoop();
        return 0;
    }

    static DWORD WINAPI DeliveryThreadProc(LPVOID param) {
        ((YoriMediaStream*)param)->DeliveryLoop();
        return 0;
    }

    void PipeLoop() {
        uint8_t* tmpBuf = NULL;
        uint32_t tmpCap = 0;

        while (WaitForSingleObject(m_hStopEvent, 0) != WAIT_OBJECT_0) {
            HANDLE hPipe = CreateFileW(
                YORI_VCAM_PIPE_NAME_W,
                GENERIC_READ,
                0,
                NULL,
                OPEN_EXISTING,
                FILE_FLAG_OVERLAPPED,
                NULL);

            if (hPipe == INVALID_HANDLE_VALUE) {
                WaitForSingleObject(m_hStopEvent, 150);
                continue;
            }

            while (WaitForSingleObject(m_hStopEvent, 0) != WAIT_OBJECT_0) {
                YoriVcamFrameHeader hdr = {};
                if (!ReadPipeFull(hPipe, m_hStopEvent, &hdr, sizeof(hdr))) {
                    break;
                }
                if (hdr.magic != YORI_VCAM_FRAME_MAGIC ||
                    hdr.width < 2 || hdr.height < 2 ||
                    (hdr.width & 1u) != 0 || (hdr.height & 1u) != 0 ||
                    hdr.width > YORI_VCAM_MAX_WIDTH || hdr.height > YORI_VCAM_MAX_HEIGHT) {
                    break;
                }
                uint32_t expectedLen = hdr.width * hdr.height * 3u / 2u;
                if (hdr.payload_len != expectedLen || expectedLen > YORI_VCAM_MAX_PAYLOAD) {
                    break;
                }
                if (tmpCap < expectedLen) {
                    uint8_t* nb = (uint8_t*)realloc(tmpBuf, expectedLen);
                    if (!nb) break;
                    tmpBuf = nb;
                    tmpCap = expectedLen;
                }
                if (!ReadPipeFull(hPipe, m_hStopEvent, tmpBuf, expectedLen)) {
                    break;
                }

                AcquireSRWLockExclusive(&m_frameLock);
                if (m_frameCap < expectedLen) {
                    uint8_t* nb = (uint8_t*)realloc(m_frameBuf, expectedLen);
                    if (nb) {
                        m_frameBuf = nb;
                        m_frameCap = expectedLen;
                    }
                }
                if (m_frameBuf && m_frameCap >= expectedLen) {
                    memcpy(m_frameBuf, tmpBuf, expectedLen);
                    m_frameW = hdr.width;
                    m_frameH = hdr.height;
                    m_frameSeq++;
                    m_lastFrameTick = GetTickCount64();
                }
                ReleaseSRWLockExclusive(&m_frameLock);
                SetEvent(m_hFrameEvent);
            }

            CloseHandle(hPipe);
            WaitForSingleObject(m_hStopEvent, 100);
        }

        if (tmpBuf) free(tmpBuf);
    }

    void DeliveryLoop() {
        uint64_t lastDeliveredSeq = 0;
        ULONGLONG lastDeliverTick = 0;

        while (true) {
            HANDLE waits[2] = { m_hStopEvent, m_hReqEvent };
            DWORD w = WaitForMultipleObjects(2, waits, FALSE, INFINITE);
            if (w == WAIT_OBJECT_0) break;

            // Pop one pending sample request token
            IUnknown* token = NULL;
            bool hasReq = false;
            AcquireSRWLockExclusive(&m_lock);
            if (m_reqCount > 0) {
                token = m_reqQueue[m_reqHead];
                m_reqQueue[m_reqHead] = NULL;
                m_reqHead = (m_reqHead + 1) % REQ_QUEUE_CAP;
                m_reqCount--;
                hasReq = true;
                if (m_reqCount == 0) ResetEvent(m_hReqEvent);
            } else {
                ResetEvent(m_hReqEvent);
            }
            uint32_t fps = m_activeFps ? m_activeFps : 30;
            uint32_t outW = m_activeWidth;
            uint32_t outH = m_activeHeight;
            GUID subtype = m_activeSubtype;
            ReleaseSRWLockExclusive(&m_lock);

            if (!hasReq) continue;

            // Check if a brand-new live frame is already ready; otherwise wait up to 1 frame interval
            DWORD intervalMs = (fps >= 60) ? 16 : 33;
            AcquireSRWLockShared(&m_frameLock);
            uint64_t curSeq = m_frameSeq;
            ReleaseSRWLockShared(&m_frameLock);

            if (curSeq == lastDeliveredSeq) {
                ULONGLONG now = GetTickCount64();
                DWORD waitMs = intervalMs;
                if (lastDeliverTick != 0 && now >= lastDeliverTick) {
                    ULONGLONG elapsed = now - lastDeliverTick;
                    waitMs = (elapsed >= intervalMs) ? 1 : (DWORD)(intervalMs - elapsed);
                }
                HANDLE fwaits[2] = { m_hStopEvent, m_hFrameEvent };
                DWORD fw = WaitForMultipleObjects(2, fwaits, FALSE, waitMs);
                if (fw == WAIT_OBJECT_0) {
                    if (token) token->Release();
                    break;
                }
            }

            // Produce and queue sample
            AcquireSRWLockShared(&m_lock);
            IMFVideoSampleAllocatorEx* alloc = m_allocator;
            IMFMediaEventQueue* queue = m_queue;
            bool running = (m_state == YoriMF_STREAM_STATE_RUNNING);
            if (alloc) alloc->AddRef();
            if (queue) queue->AddRef();
            ReleaseSRWLockShared(&m_lock);

            if (running && alloc && queue) {
                IMFSample* sample = NULL;
                HRESULT hr = alloc->AllocateSample(&sample);
                if (SUCCEEDED(hr) && sample) {
                    IMFMediaBuffer* buf = NULL;
                    if (SUCCEEDED(sample->GetBufferByIndex(0, &buf)) && buf) {
                        IMF2DBuffer2* buf2d = NULL;
                        BYTE* scanline = NULL;
                        LONG pitch = 0;
                        BYTE* bufStart = NULL;
                        DWORD bufLen = 0;
                        bool locked2d = false;
                        bool locked1d = false;

                        if (SUCCEEDED(buf->QueryInterface(IID_IMF2DBuffer2, (void**)&buf2d)) && buf2d) {
                            if (SUCCEEDED(buf2d->Lock2DSize(MF2DBuffer_LockFlags_Write, &scanline, &pitch, &bufStart, &bufLen))) {
                                locked2d = true;
                            }
                        }
                        if (!locked2d) {
                            DWORD maxLen = 0, curLen = 0;
                            if (SUCCEEDED(buf->Lock(&scanline, &maxLen, &curLen))) {
                                locked1d = true;
                                pitch = IsEqualGUID(subtype, MFVideoFormat_NV12) ? (LONG)outW : (LONG)(outW * 4);
                                bufLen = maxLen;
                            }
                        }

                        if (locked2d || locked1d) {
                            AcquireSRWLockShared(&m_frameLock);
                            ULONGLONG now = GetTickCount64();
                            bool liveFresh = (m_frameBuf != NULL && m_frameW >= 2 && m_frameH >= 2 &&
                                              (now - m_lastFrameTick) < 4000);
                            if (liveFresh) {
                                if (IsEqualGUID(subtype, MFVideoFormat_NV12)) {
                                    WriteNV12ToStrided(m_frameBuf, m_frameW, m_frameH, scanline, pitch, outW, outH);
                                } else {
                                    WriteNV12ToRGB32(m_frameBuf, m_frameW, m_frameH, scanline, pitch, outW, outH);
                                }
                                lastDeliveredSeq = m_frameSeq;
                            } else {
                                if (IsEqualGUID(subtype, MFVideoFormat_NV12)) {
                                    FillStandbyNV12(scanline, pitch, outW, outH);
                                } else {
                                    FillStandbyRGB32(scanline, pitch, outW, outH);
                                }
                            }
                            ReleaseSRWLockShared(&m_frameLock);

                            if (locked2d) {
                                buf2d->Unlock2D();
                            } else {
                                DWORD expected = IsEqualGUID(subtype, MFVideoFormat_NV12)
                                    ? (outW * outH * 3u / 2u) : (outW * outH * 4u);
                                buf->SetCurrentLength(expected <= bufLen ? expected : bufLen);
                                buf->Unlock();
                            }
                        }

                        if (buf2d) buf2d->Release();
                        buf->Release();
                    }

                    sample->SetSampleTime(MFGetSystemTime());
                    sample->SetSampleDuration(10000000LL / (LONGLONG)fps);
                    if (token) {
                        sample->SetUnknown(MFSampleExtension_Token, token);
                    }
                    queue->QueueEventParamUnk(MEMediaSample, GUID_NULL, S_OK, sample);
                    sample->Release();
                    lastDeliverTick = GetTickCount64();
                }
            }

            if (alloc) alloc->Release();
            if (queue) queue->Release();
            if (token) token->Release();
        }
    }

public:
    YoriMediaStream() { DllAddRef(); }

    ~YoriMediaStream() {
        Shutdown();
        if (m_frameBuf) { free(m_frameBuf); m_frameBuf = NULL; }
        DllRelease();
    }

    HRESULT Initialize(IMFMediaSource* source, DWORD streamId) {
        if (!source) return E_POINTER;
        HRESULT hr = InitAttributes();
        if (FAILED(hr)) return hr;

        m_source = source;
        m_source->AddRef();
        m_streamId = streamId;

        m_attrs->SetGUID(YORI_MF_DEVICESTREAM_STREAM_CATEGORY, PINNAME_VIDEO_CAPTURE);
        m_attrs->SetUINT32(YORI_MF_DEVICESTREAM_STREAM_ID, streamId);
        m_attrs->SetUINT32(YORI_MF_DEVICESTREAM_FRAMESERVER_SHARED, 1);
        m_attrs->SetUINT32(YORI_MF_DEVICESTREAM_ATTRIBUTE_FRAMESOURCE_TYPES, YoriMFFrameSourceTypes_Color);

        hr = MFCreateEventQueue(&m_queue);
        if (FAILED(hr)) return hr;

        IMFMediaType* types[5] = {};
        hr = CreateVideoMediaType(MFVideoFormat_NV12, 1920, 1080, 30, &types[0]);
        if (SUCCEEDED(hr)) hr = CreateVideoMediaType(MFVideoFormat_NV12, 1920, 1080, 60, &types[1]);
        if (SUCCEEDED(hr)) hr = CreateVideoMediaType(MFVideoFormat_NV12, 1280, 720, 30, &types[2]);
        if (SUCCEEDED(hr)) hr = CreateVideoMediaType(MFVideoFormat_NV12, 1280, 720, 60, &types[3]);
        if (SUCCEEDED(hr)) hr = CreateVideoMediaType(MFVideoFormat_RGB32, 1920, 1080, 30, &types[4]);

        if (SUCCEEDED(hr)) {
            hr = MFCreateStreamDescriptor(streamId, 5, types, &m_descriptor);
        }
        if (SUCCEEDED(hr)) {
            IMFMediaTypeHandler* handler = NULL;
            hr = m_descriptor->GetMediaTypeHandler(&handler);
            if (SUCCEEDED(hr) && handler) {
                hr = handler->SetCurrentMediaType(types[0]);
                handler->Release();
            }
        }
        for (int i = 0; i < 5; ++i) {
            if (types[i]) types[i]->Release();
        }
        return hr;
    }

    HRESULT SetAllocator(IUnknown* allocator) {
        if (!allocator) return E_POINTER;
        AcquireSRWLockExclusive(&m_lock);
        if (m_allocator) { m_allocator->Release(); m_allocator = NULL; }
        HRESULT hr = allocator->QueryInterface(IID_IMFVideoSampleAllocatorEx, (void**)&m_allocator);
        ReleaseSRWLockExclusive(&m_lock);
        return hr;
    }

    YoriMFSampleAllocatorUsage GetAllocatorUsage() const {
        return YoriMFSampleAllocatorUsage_UsesProvidedAllocator;
    }

    HRESULT SetD3DManager(IUnknown* /*manager*/) {
        // Keep CPU memory allocator path so NV12/RGB32 Lock2D works identically for
        // UWP Windows Camera, OBS Studio, Discord, Chrome/Edge, and ffmpeg.
        return S_OK;
    }

    HRESULT StartStream(IMFMediaType* type) {
        AcquireSRWLockExclusive(&m_lock);
        if (!m_queue || !m_allocator) {
            ReleaseSRWLockExclusive(&m_lock);
            return MF_E_SHUTDOWN;
        }
        if (type) {
            GUID sub = GUID_NULL;
            if (SUCCEEDED(type->GetGUID(MF_MT_SUBTYPE, &sub))) {
                m_activeSubtype = sub;
            }
            UINT32 w = 0, h = 0;
            if (SUCCEEDED(MFGetAttributeSize(type, MF_MT_FRAME_SIZE, &w, &h)) && w >= 2 && h >= 2) {
                m_activeWidth = w;
                m_activeHeight = h;
            }
            UINT32 num = 30, den = 1;
            if (SUCCEEDED(MFGetAttributeRatio(type, MF_MT_FRAME_RATE, &num, &den)) && den > 0) {
                m_activeFps = num / den;
                if (m_activeFps == 0) m_activeFps = 30;
            }
        }
        HRESULT hr = m_allocator->InitializeSampleAllocator(8, type);
        if (FAILED(hr)) {
            ReleaseSRWLockExclusive(&m_lock);
            return hr;
        }
        m_state = YoriMF_STREAM_STATE_RUNNING;

        if (!m_hStopEvent) m_hStopEvent = CreateEventW(NULL, TRUE, FALSE, NULL);
        else ResetEvent(m_hStopEvent);
        if (!m_hFrameEvent) m_hFrameEvent = CreateEventW(NULL, FALSE, FALSE, NULL);
        if (!m_hReqEvent) m_hReqEvent = CreateEventW(NULL, TRUE, FALSE, NULL);

        if (!m_hPipeThread) {
            m_hPipeThread = CreateThread(NULL, 0, PipeThreadProc, this, 0, NULL);
        }
        if (!m_hDeliveryThread) {
            m_hDeliveryThread = CreateThread(NULL, 0, DeliveryThreadProc, this, 0, NULL);
        }

        hr = m_queue->QueueEventParamVar(MEStreamStarted, GUID_NULL, S_OK, NULL);
        ReleaseSRWLockExclusive(&m_lock);
        return hr;
    }

    HRESULT StopStream() {
        AcquireSRWLockExclusive(&m_lock);
        if (!m_queue) {
            ReleaseSRWLockExclusive(&m_lock);
            return MF_E_SHUTDOWN;
        }
        m_state = YoriMF_STREAM_STATE_STOPPED;
        ReleaseSRWLockExclusive(&m_lock);

        StopWorkers();

        AcquireSRWLockExclusive(&m_lock);
        if (m_allocator) m_allocator->UninitializeSampleAllocator();
        HRESULT hr = m_queue ? m_queue->QueueEventParamVar(MEStreamStopped, GUID_NULL, S_OK, NULL) : S_OK;
        ReleaseSRWLockExclusive(&m_lock);
        return hr;
    }

    void Shutdown() {
        StopWorkers();
        AcquireSRWLockExclusive(&m_lock);
        if (m_queue) { m_queue->Shutdown(); m_queue->Release(); m_queue = NULL; }
        if (m_allocator) { m_allocator->UninitializeSampleAllocator(); m_allocator->Release(); m_allocator = NULL; }
        if (m_descriptor) { m_descriptor->Release(); m_descriptor = NULL; }
        if (m_source) { m_source->Release(); m_source = NULL; }
        ReleaseAttributes();
        m_state = YoriMF_STREAM_STATE_STOPPED;
        ReleaseSRWLockExclusive(&m_lock);
    }

    // IUnknown
    HRESULT STDMETHODCALLTYPE QueryInterface(REFIID riid, void** ppv) override {
        if (!ppv) return E_POINTER;
        *ppv = NULL;
        if (IsEqualIID(riid, IID_IUnknown) ||
            IsEqualIID(riid, IID_IMFMediaEventGenerator) ||
            IsEqualIID(riid, IID_IMFMediaStream) ||
            IsEqualIID(riid, YORI_IID_IMFMediaStream2)) {
            *ppv = static_cast<YoriIMFMediaStream2*>(this);
        } else if (IsEqualIID(riid, IID_IMFAttributes)) {
            *ppv = static_cast<IMFAttributes*>(this);
        } else if (IsEqualIID(riid, IID_IKsControl)) {
            *ppv = static_cast<IKsControl*>(this);
        } else {
            return E_NOINTERFACE;
        }
        AddRef();
        return S_OK;
    }

    ULONG STDMETHODCALLTYPE AddRef() override { return (ULONG)InterlockedIncrement(&m_refCount); }
    ULONG STDMETHODCALLTYPE Release() override {
        ULONG c = (ULONG)InterlockedDecrement(&m_refCount);
        if (c == 0) delete this;
        return c;
    }

    // IMFMediaEventGenerator
    HRESULT STDMETHODCALLTYPE GetEvent(DWORD dwFlags, IMFMediaEvent** ppEvent) override {
        if (!ppEvent) return E_POINTER;
        *ppEvent = NULL;
        AcquireSRWLockShared(&m_lock);
        IMFMediaEventQueue* q = m_queue;
        if (q) q->AddRef();
        ReleaseSRWLockShared(&m_lock);
        if (!q) return MF_E_SHUTDOWN;
        HRESULT hr = q->GetEvent(dwFlags, ppEvent);
        q->Release();
        return hr;
    }

    HRESULT STDMETHODCALLTYPE BeginGetEvent(IMFAsyncCallback* pCallback, IUnknown* punkState) override {
        AcquireSRWLockShared(&m_lock);
        HRESULT hr = m_queue ? m_queue->BeginGetEvent(pCallback, punkState) : MF_E_SHUTDOWN;
        ReleaseSRWLockShared(&m_lock);
        return hr;
    }

    HRESULT STDMETHODCALLTYPE EndGetEvent(IMFAsyncResult* pResult, IMFMediaEvent** ppEvent) override {
        if (!ppEvent) return E_POINTER;
        *ppEvent = NULL;
        AcquireSRWLockShared(&m_lock);
        HRESULT hr = m_queue ? m_queue->EndGetEvent(pResult, ppEvent) : MF_E_SHUTDOWN;
        ReleaseSRWLockShared(&m_lock);
        return hr;
    }

    HRESULT STDMETHODCALLTYPE QueueEvent(MediaEventType met, REFGUID guidExtendedType, HRESULT hrStatus, const PROPVARIANT* pvValue) override {
        AcquireSRWLockShared(&m_lock);
        HRESULT hr = m_queue ? m_queue->QueueEventParamVar(met, guidExtendedType, hrStatus, pvValue) : MF_E_SHUTDOWN;
        ReleaseSRWLockShared(&m_lock);
        return hr;
    }

    // IMFMediaStream
    HRESULT STDMETHODCALLTYPE GetMediaSource(IMFMediaSource** ppMediaSource) override {
        if (!ppMediaSource) return E_POINTER;
        *ppMediaSource = NULL;
        AcquireSRWLockShared(&m_lock);
        if (!m_source) { ReleaseSRWLockShared(&m_lock); return MF_E_SHUTDOWN; }
        *ppMediaSource = m_source;
        m_source->AddRef();
        ReleaseSRWLockShared(&m_lock);
        return S_OK;
    }

    HRESULT STDMETHODCALLTYPE GetStreamDescriptor(IMFStreamDescriptor** ppStreamDescriptor) override {
        if (!ppStreamDescriptor) return E_POINTER;
        *ppStreamDescriptor = NULL;
        AcquireSRWLockShared(&m_lock);
        if (!m_descriptor) { ReleaseSRWLockShared(&m_lock); return MF_E_SHUTDOWN; }
        *ppStreamDescriptor = m_descriptor;
        m_descriptor->AddRef();
        ReleaseSRWLockShared(&m_lock);
        return S_OK;
    }

    HRESULT STDMETHODCALLTYPE RequestSample(IUnknown* pToken) override {
        AcquireSRWLockExclusive(&m_lock);
        if (!m_queue || !m_allocator) {
            ReleaseSRWLockExclusive(&m_lock);
            return MF_E_SHUTDOWN;
        }
        if (m_state != YoriMF_STREAM_STATE_RUNNING) {
            ReleaseSRWLockExclusive(&m_lock);
            return MF_E_MEDIA_SOURCE_WRONGSTATE;
        }
        if (m_reqCount < REQ_QUEUE_CAP) {
            if (pToken) pToken->AddRef();
            m_reqQueue[m_reqTail] = pToken;
            m_reqTail = (m_reqTail + 1) % REQ_QUEUE_CAP;
            m_reqCount++;
            if (m_hReqEvent) SetEvent(m_hReqEvent);
        }
        ReleaseSRWLockExclusive(&m_lock);
        return S_OK;
    }

    // IMFMediaStream2
    HRESULT STDMETHODCALLTYPE SetStreamState(YoriMFStreamState value) override {
        if (m_state == value) return S_OK;
        switch (value) {
            case YoriMF_STREAM_STATE_PAUSED:
                if (m_state != YoriMF_STREAM_STATE_RUNNING) return MF_E_INVALID_STATE_TRANSITION;
                m_state = value;
                return S_OK;
            case YoriMF_STREAM_STATE_RUNNING:
                return StartStream(NULL);
            case YoriMF_STREAM_STATE_STOPPED:
                return StopStream();
            default:
                return MF_E_INVALID_STATE_TRANSITION;
        }
    }

    HRESULT STDMETHODCALLTYPE GetStreamState(YoriMFStreamState* value) override {
        if (!value) return E_POINTER;
        *value = m_state;
        return S_OK;
    }

    // IKsControl
    HRESULT STDMETHODCALLTYPE KsProperty(PKSPROPERTY Property, ULONG PropertyLength, LPVOID /*PropertyData*/, ULONG /*DataLength*/, ULONG* BytesReturned) override {
        if (!Property || !BytesReturned) return E_POINTER;
        (void)PropertyLength;
        *BytesReturned = 0;
        return HRESULT_FROM_WIN32(ERROR_SET_NOT_FOUND);
    }
    HRESULT STDMETHODCALLTYPE KsMethod(PKSMETHOD Method, ULONG MethodLength, LPVOID /*MethodData*/, ULONG /*DataLength*/, ULONG* BytesReturned) override {
        if (!Method || !BytesReturned) return E_POINTER;
        (void)MethodLength;
        *BytesReturned = 0;
        return HRESULT_FROM_WIN32(ERROR_SET_NOT_FOUND);
    }
    HRESULT STDMETHODCALLTYPE KsEvent(PKSEVENT /*Event*/, ULONG /*EventLength*/, LPVOID /*EventData*/, ULONG /*DataLength*/, ULONG* BytesReturned) override {
        if (!BytesReturned) return E_POINTER;
        *BytesReturned = 0;
        return HRESULT_FROM_WIN32(ERROR_SET_NOT_FOUND);
    }

    // IMFAttributes forwarding
    IMPLEMENT_MF_ATTRIBUTES_FORWARDING(m_attrs)
};

// ---- YoriMediaSource ----

class YoriMediaSource final :
    public IMFMediaSourceEx,
    public IMFAttributes,
    public IMFGetService,
    public IKsControl,
    public YoriIMFSampleAllocatorControl,
    protected AttributesBase
{
private:
    volatile LONG m_refCount = 1;
    SRWLOCK m_lock = SRWLOCK_INIT;

    YoriMediaStream* m_stream = NULL;
    IMFMediaEventQueue* m_queue = NULL;
    IMFPresentationDescriptor* m_descriptor = NULL;

    void AttachSensorProfiles() {
        HMODULE hSg = LoadLibraryW(L"mfsensorgroup.dll");
        if (!hSg) return;
        auto fnCreateCol = (PFN_MFCreateSensorProfileCollection)GetProcAddress(hSg, "MFCreateSensorProfileCollection");
        auto fnCreateProf = (PFN_MFCreateSensorProfile)GetProcAddress(hSg, "MFCreateSensorProfile");
        if (fnCreateCol && fnCreateProf) {
            YoriIMFSensorProfileCollection* col = NULL;
            if (SUCCEEDED(fnCreateCol(&col)) && col) {
                YoriIMFSensorProfile* pLegacy = NULL;
                if (SUCCEEDED(fnCreateProf(YORI_KSCAMERAPROFILE_Legacy, 0, NULL, &pLegacy)) && pLegacy) {
                    pLegacy->AddProfileFilter(0, L"((RES==;FRT<=30,1;SUT==))");
                    col->AddProfile(pLegacy);
                    pLegacy->Release();
                }
                YoriIMFSensorProfile* pHfr = NULL;
                if (SUCCEEDED(fnCreateProf(YORI_KSCAMERAPROFILE_HighFrameRate, 0, NULL, &pHfr)) && pHfr) {
                    pHfr->AddProfileFilter(0, L"((RES==;FRT>=60,1;SUT==))");
                    col->AddProfile(pHfr);
                    pHfr->Release();
                }
                m_attrs->SetUnknown(YORI_MF_DEVICEMFT_SENSORPROFILE_COLLECTION, col);
                col->Release();
            }
        }
        FreeLibrary(hSg);
    }

public:
    YoriMediaSource() { DllAddRef(); }

    ~YoriMediaSource() {
        Shutdown();
        DllRelease();
    }

    HRESULT Initialize(IMFAttributes* parentAttrs) {
        HRESULT hr = InitAttributes();
        if (FAILED(hr)) return hr;

        if (parentAttrs) {
            parentAttrs->CopyAllItems(m_attrs);
        }

        m_stream = new YoriMediaStream();
        hr = m_stream->Initialize(this, 0);
        if (FAILED(hr)) return hr;

        AttachSensorProfiles();

        IMFStreamDescriptor* desc = NULL;
        hr = m_stream->GetStreamDescriptor(&desc);
        if (FAILED(hr)) return hr;

        hr = MFCreatePresentationDescriptor(1, &desc, &m_descriptor);
        desc->Release();
        if (FAILED(hr)) return hr;

        hr = MFCreateEventQueue(&m_queue);
        return hr;
    }

    // IUnknown
    HRESULT STDMETHODCALLTYPE QueryInterface(REFIID riid, void** ppv) override {
        if (!ppv) return E_POINTER;
        *ppv = NULL;
        if (IsEqualIID(riid, IID_IUnknown) ||
            IsEqualIID(riid, IID_IMFMediaEventGenerator) ||
            IsEqualIID(riid, IID_IMFMediaSource) ||
            IsEqualIID(riid, IID_IMFMediaSourceEx)) {
            *ppv = static_cast<IMFMediaSourceEx*>(this);
        } else if (IsEqualIID(riid, IID_IMFAttributes)) {
            *ppv = static_cast<IMFAttributes*>(this);
        } else if (IsEqualIID(riid, IID_IMFGetService)) {
            *ppv = static_cast<IMFGetService*>(this);
        } else if (IsEqualIID(riid, IID_IKsControl)) {
            *ppv = static_cast<IKsControl*>(this);
        } else if (IsEqualIID(riid, YORI_IID_IMFSampleAllocatorControl)) {
            *ppv = static_cast<YoriIMFSampleAllocatorControl*>(this);
        } else {
            return E_NOINTERFACE;
        }
        AddRef();
        return S_OK;
    }

    ULONG STDMETHODCALLTYPE AddRef() override { return (ULONG)InterlockedIncrement(&m_refCount); }
    ULONG STDMETHODCALLTYPE Release() override {
        ULONG c = (ULONG)InterlockedDecrement(&m_refCount);
        if (c == 0) delete this;
        return c;
    }

    // IMFMediaEventGenerator
    HRESULT STDMETHODCALLTYPE GetEvent(DWORD dwFlags, IMFMediaEvent** ppEvent) override {
        if (!ppEvent) return E_POINTER;
        *ppEvent = NULL;
        AcquireSRWLockShared(&m_lock);
        IMFMediaEventQueue* q = m_queue;
        if (q) q->AddRef();
        ReleaseSRWLockShared(&m_lock);
        if (!q) return MF_E_SHUTDOWN;
        HRESULT hr = q->GetEvent(dwFlags, ppEvent);
        q->Release();
        return hr;
    }
    HRESULT STDMETHODCALLTYPE BeginGetEvent(IMFAsyncCallback* pCallback, IUnknown* punkState) override {
        AcquireSRWLockShared(&m_lock);
        HRESULT hr = m_queue ? m_queue->BeginGetEvent(pCallback, punkState) : MF_E_SHUTDOWN;
        ReleaseSRWLockShared(&m_lock);
        return hr;
    }
    HRESULT STDMETHODCALLTYPE EndGetEvent(IMFAsyncResult* pResult, IMFMediaEvent** ppEvent) override {
        if (!ppEvent) return E_POINTER;
        *ppEvent = NULL;
        AcquireSRWLockShared(&m_lock);
        HRESULT hr = m_queue ? m_queue->EndGetEvent(pResult, ppEvent) : MF_E_SHUTDOWN;
        ReleaseSRWLockShared(&m_lock);
        return hr;
    }
    HRESULT STDMETHODCALLTYPE QueueEvent(MediaEventType met, REFGUID guidExtendedType, HRESULT hrStatus, const PROPVARIANT* pvValue) override {
        AcquireSRWLockShared(&m_lock);
        HRESULT hr = m_queue ? m_queue->QueueEventParamVar(met, guidExtendedType, hrStatus, pvValue) : MF_E_SHUTDOWN;
        ReleaseSRWLockShared(&m_lock);
        return hr;
    }

    // IMFMediaSource
    HRESULT STDMETHODCALLTYPE GetCharacteristics(DWORD* pdwCharacteristics) override {
        if (!pdwCharacteristics) return E_POINTER;
        *pdwCharacteristics = MFMEDIASOURCE_IS_LIVE;
        return S_OK;
    }

    HRESULT STDMETHODCALLTYPE CreatePresentationDescriptor(IMFPresentationDescriptor** ppPresentationDescriptor) override {
        if (!ppPresentationDescriptor) return E_POINTER;
        *ppPresentationDescriptor = NULL;
        AcquireSRWLockShared(&m_lock);
        HRESULT hr = m_descriptor ? m_descriptor->Clone(ppPresentationDescriptor) : MF_E_SHUTDOWN;
        ReleaseSRWLockShared(&m_lock);
        return hr;
    }

    HRESULT STDMETHODCALLTYPE Start(IMFPresentationDescriptor* pPresentationDescriptor, const GUID* pguidTimeFormat, const PROPVARIANT* pvarStartPosition) override {
        if (!pPresentationDescriptor || !pvarStartPosition) return E_POINTER;
        if (pguidTimeFormat && !IsEqualGUID(*pguidTimeFormat, GUID_NULL)) return E_INVALIDARG;

        AcquireSRWLockExclusive(&m_lock);
        if (!m_queue || !m_descriptor || !m_stream) {
            ReleaseSRWLockExclusive(&m_lock);
            return MF_E_SHUTDOWN;
        }

        DWORD count = 0;
        HRESULT hr = pPresentationDescriptor->GetStreamDescriptorCount(&count);
        if (FAILED(hr) || count != 1) {
            ReleaseSRWLockExclusive(&m_lock);
            return FAILED(hr) ? hr : E_INVALIDARG;
        }

        BOOL selected = FALSE;
        IMFStreamDescriptor* desc = NULL;
        hr = pPresentationDescriptor->GetStreamDescriptorByIndex(0, &selected, &desc);
        if (FAILED(hr)) {
            ReleaseSRWLockExclusive(&m_lock);
            return hr;
        }

        BOOL thisSelected = FALSE;
        IMFStreamDescriptor* thisDesc = NULL;
        m_descriptor->GetStreamDescriptorByIndex(0, &thisSelected, &thisDesc);
        if (thisDesc) thisDesc->Release();

        YoriMFStreamState st = YoriMF_STREAM_STATE_STOPPED;
        m_stream->GetStreamState(&st);
        if (thisSelected && st == YoriMF_STREAM_STATE_STOPPED) thisSelected = FALSE;
        else if (!thisSelected && st != YoriMF_STREAM_STATE_STOPPED) thisSelected = TRUE;

        if (selected != thisSelected) {
            if (selected) {
                m_descriptor->SelectStream(0);
                m_queue->QueueEventParamUnk(MENewStream, GUID_NULL, S_OK, static_cast<IMFMediaStream*>(m_stream));

                IMFMediaTypeHandler* handler = NULL;
                IMFMediaType* curType = NULL;
                if (SUCCEEDED(desc->GetMediaTypeHandler(&handler)) && handler) {
                    handler->GetCurrentMediaType(&curType);
                    handler->Release();
                }
                hr = m_stream->StartStream(curType);
                if (curType) curType->Release();
            } else {
                m_descriptor->DeselectStream(0);
                hr = m_stream->StopStream();
            }
        }
        desc->Release();

        if (SUCCEEDED(hr)) {
            PROPVARIANT pv;
            PropVariantInit(&pv);
            pv.vt = VT_I8;
            pv.hVal.QuadPart = MFGetSystemTime();
            hr = m_queue->QueueEventParamVar(MESourceStarted, GUID_NULL, S_OK, &pv);
            PropVariantClear(&pv);
        }

        ReleaseSRWLockExclusive(&m_lock);
        return hr;
    }

    HRESULT STDMETHODCALLTYPE Stop() override {
        AcquireSRWLockExclusive(&m_lock);
        if (!m_queue || !m_descriptor || !m_stream) {
            ReleaseSRWLockExclusive(&m_lock);
            return MF_E_SHUTDOWN;
        }
        YoriMediaStream* strm = m_stream;
        strm->AddRef();
        ReleaseSRWLockExclusive(&m_lock);

        strm->StopStream();
        strm->Release();

        AcquireSRWLockExclusive(&m_lock);
        if (m_descriptor) m_descriptor->DeselectStream(0);
        HRESULT hr = S_OK;
        if (m_queue) {
            PROPVARIANT pv;
            PropVariantInit(&pv);
            pv.vt = VT_I8;
            pv.hVal.QuadPart = MFGetSystemTime();
            hr = m_queue->QueueEventParamVar(MESourceStopped, GUID_NULL, S_OK, &pv);
            PropVariantClear(&pv);
        }
        ReleaseSRWLockExclusive(&m_lock);
        return hr;
    }

    HRESULT STDMETHODCALLTYPE Pause() override {
        return MF_E_INVALID_STATE_TRANSITION;
    }

    HRESULT STDMETHODCALLTYPE Shutdown() override {
        AcquireSRWLockExclusive(&m_lock);
        IMFMediaEventQueue* q = m_queue; m_queue = NULL;
        YoriMediaStream* strm = m_stream; m_stream = NULL;
        IMFPresentationDescriptor* desc = m_descriptor; m_descriptor = NULL;
        ReleaseAttributes();
        ReleaseSRWLockExclusive(&m_lock);

        if (q) { q->Shutdown(); q->Release(); }
        if (strm) { strm->Shutdown(); strm->Release(); }
        if (desc) { desc->Release(); }
        return S_OK;
    }

    // IMFMediaSourceEx
    HRESULT STDMETHODCALLTYPE GetSourceAttributes(IMFAttributes** ppAttributes) override {
        if (!ppAttributes) return E_POINTER;
        *ppAttributes = static_cast<IMFAttributes*>(this);
        AddRef();
        return S_OK;
    }

    HRESULT STDMETHODCALLTYPE GetStreamAttributes(DWORD dwStreamIdentifier, IMFAttributes** ppAttributes) override {
        if (!ppAttributes) return E_POINTER;
        *ppAttributes = NULL;
        if (dwStreamIdentifier != 0) return E_FAIL;
        AcquireSRWLockShared(&m_lock);
        if (!m_stream) { ReleaseSRWLockShared(&m_lock); return MF_E_SHUTDOWN; }
        *ppAttributes = static_cast<IMFAttributes*>(m_stream);
        m_stream->AddRef();
        ReleaseSRWLockShared(&m_lock);
        return S_OK;
    }

    HRESULT STDMETHODCALLTYPE SetD3DManager(IUnknown* pManager) override {
        if (!pManager) return E_POINTER;
        AcquireSRWLockShared(&m_lock);
        HRESULT hr = m_stream ? m_stream->SetD3DManager(pManager) : MF_E_SHUTDOWN;
        ReleaseSRWLockShared(&m_lock);
        return hr;
    }

    // IMFGetService
    HRESULT STDMETHODCALLTYPE GetService(REFGUID /*guidService*/, REFIID /*riid*/, LPVOID* ppvObject) override {
        if (ppvObject) *ppvObject = NULL;
        return MF_E_UNSUPPORTED_SERVICE;
    }

    // IMFSampleAllocatorControl
    HRESULT STDMETHODCALLTYPE SetDefaultAllocator(DWORD dwOutputStreamID, IUnknown* pAllocator) override {
        if (!pAllocator) return E_POINTER;
        if (dwOutputStreamID != 0) return E_FAIL;
        AcquireSRWLockShared(&m_lock);
        HRESULT hr = m_stream ? m_stream->SetAllocator(pAllocator) : MF_E_SHUTDOWN;
        ReleaseSRWLockShared(&m_lock);
        return hr;
    }

    HRESULT STDMETHODCALLTYPE GetAllocatorUsage(DWORD dwOutputStreamID, DWORD* pdwInputStreamID, YoriMFSampleAllocatorUsage* peUsage) override {
        if (!pdwInputStreamID || !peUsage) return E_POINTER;
        if (dwOutputStreamID != 0) return E_FAIL;
        *pdwInputStreamID = 0;
        *peUsage = YoriMFSampleAllocatorUsage_UsesProvidedAllocator;
        return S_OK;
    }

    // IKsControl
    HRESULT STDMETHODCALLTYPE KsProperty(PKSPROPERTY Property, ULONG PropertyLength, LPVOID /*PropertyData*/, ULONG /*DataLength*/, ULONG* BytesReturned) override {
        if (!Property || !BytesReturned) return E_POINTER;
        (void)PropertyLength;
        *BytesReturned = 0;
        return HRESULT_FROM_WIN32(ERROR_SET_NOT_FOUND);
    }
    HRESULT STDMETHODCALLTYPE KsMethod(PKSMETHOD Method, ULONG MethodLength, LPVOID /*MethodData*/, ULONG /*DataLength*/, ULONG* BytesReturned) override {
        if (!Method || !BytesReturned) return E_POINTER;
        (void)MethodLength;
        *BytesReturned = 0;
        return HRESULT_FROM_WIN32(ERROR_SET_NOT_FOUND);
    }
    HRESULT STDMETHODCALLTYPE KsEvent(PKSEVENT /*Event*/, ULONG /*EventLength*/, LPVOID /*EventData*/, ULONG /*DataLength*/, ULONG* BytesReturned) override {
        if (!BytesReturned) return E_POINTER;
        *BytesReturned = 0;
        return HRESULT_FROM_WIN32(ERROR_SET_NOT_FOUND);
    }

    // IMFAttributes forwarding
    IMPLEMENT_MF_ATTRIBUTES_FORWARDING(m_attrs)
};

// ---- YoriActivator (IMFActivate) ----

class YoriActivator final :
    public IMFActivate,
    protected AttributesBase
{
private:
    volatile LONG m_refCount = 1;
    YoriMediaSource* m_source = NULL;

public:
    YoriActivator() { DllAddRef(); }

    ~YoriActivator() {
        if (m_source) { m_source->Release(); m_source = NULL; }
        DllRelease();
    }

    HRESULT Initialize() {
        HRESULT hr = InitAttributes();
        if (FAILED(hr)) return hr;

        m_attrs->SetUINT32(YORI_MF_VIRTUALCAMERA_PROVIDE_ASSOCIATED_CAMERA_SOURCES, 1);
        m_attrs->SetGUID(MFT_TRANSFORM_CLSID_Attribute, CLSID_YoriCameraVcam);

        m_source = new YoriMediaSource();
        hr = m_source->Initialize(m_attrs);
        return hr;
    }

    // IUnknown
    HRESULT STDMETHODCALLTYPE QueryInterface(REFIID riid, void** ppv) override {
        if (!ppv) return E_POINTER;
        *ppv = NULL;
        if (IsEqualIID(riid, IID_IUnknown) ||
            IsEqualIID(riid, IID_IMFAttributes) ||
            IsEqualIID(riid, IID_IMFActivate)) {
            *ppv = static_cast<IMFActivate*>(this);
            AddRef();
            return S_OK;
        }
        return E_NOINTERFACE;
    }
    ULONG STDMETHODCALLTYPE AddRef() override { return (ULONG)InterlockedIncrement(&m_refCount); }
    ULONG STDMETHODCALLTYPE Release() override {
        ULONG c = (ULONG)InterlockedDecrement(&m_refCount);
        if (c == 0) delete this;
        return c;
    }

    // IMFActivate
    HRESULT STDMETHODCALLTYPE ActivateObject(REFIID riid, void** ppv) override {
        if (!ppv) return E_POINTER;
        *ppv = NULL;
        if (!m_source) return MF_E_SHUTDOWN;
        return m_source->QueryInterface(riid, ppv);
    }
    HRESULT STDMETHODCALLTYPE ShutdownObject() override { return S_OK; }
    HRESULT STDMETHODCALLTYPE DetachObject() override {
        if (m_source) { m_source->Release(); m_source = NULL; }
        return S_OK;
    }

    // IMFAttributes forwarding
    IMPLEMENT_MF_ATTRIBUTES_FORWARDING(m_attrs)
};

// ---- IClassFactory ----

class YoriClassFactory final : public IClassFactory {
private:
    volatile LONG m_refCount = 1;

public:
    YoriClassFactory() { DllAddRef(); }
    ~YoriClassFactory() { DllRelease(); }

    HRESULT STDMETHODCALLTYPE QueryInterface(REFIID riid, void** ppv) override {
        if (!ppv) return E_POINTER;
        *ppv = NULL;
        if (IsEqualIID(riid, IID_IUnknown) || IsEqualIID(riid, IID_IClassFactory)) {
            *ppv = static_cast<IClassFactory*>(this);
            AddRef();
            return S_OK;
        }
        return E_NOINTERFACE;
    }
    ULONG STDMETHODCALLTYPE AddRef() override { return (ULONG)InterlockedIncrement(&m_refCount); }
    ULONG STDMETHODCALLTYPE Release() override {
        ULONG c = (ULONG)InterlockedDecrement(&m_refCount);
        if (c == 0) delete this;
        return c;
    }

    HRESULT STDMETHODCALLTYPE CreateInstance(IUnknown* pUnkOuter, REFIID riid, void** ppvObject) override {
        if (!ppvObject) return E_POINTER;
        *ppvObject = NULL;
        if (pUnkOuter) return CLASS_E_NOAGGREGATION;

        YoriActivator* act = new YoriActivator();
        HRESULT hr = act->Initialize();
        if (SUCCEEDED(hr)) {
            hr = act->QueryInterface(riid, ppvObject);
        }
        act->Release();
        return hr;
    }

    HRESULT STDMETHODCALLTYPE LockServer(BOOL fLock) override {
        if (fLock) DllAddRef();
        else DllRelease();
        return S_OK;
    }
};

// ---- DLL Entrypoints & COM Registration ----

extern "C" {

BOOL WINAPI DllMain(HINSTANCE hInstance, DWORD dwReason, LPVOID /*lpReserved*/) {
    if (dwReason == DLL_PROCESS_ATTACH) {
        g_hModule = hInstance;
        DisableThreadLibraryCalls(hInstance);
    }
    return TRUE;
}

STDAPI DllCanUnloadNow() {
    return (g_dllRefCount == 0) ? S_OK : S_FALSE;
}

STDAPI DllGetClassObject(REFCLSID rclsid, REFIID riid, LPVOID* ppv) {
    if (!ppv) return E_POINTER;
    *ppv = NULL;
    if (!IsEqualCLSID(rclsid, CLSID_YoriCameraVcam)) {
        return CLASS_E_CLASSNOTAVAILABLE;
    }
    YoriClassFactory* cf = new YoriClassFactory();
    HRESULT hr = cf->QueryInterface(riid, ppv);
    cf->Release();
    return hr;
}

STDAPI DllRegisterServer() {
    wchar_t modulePath[MAX_PATH] = {};
    DWORD len = GetModuleFileNameW(g_hModule, modulePath, MAX_PATH);
    if (len == 0 || len >= MAX_PATH) return HRESULT_FROM_WIN32(GetLastError());

    wchar_t keyPath[256] = {};
    wsprintfW(keyPath, L"SOFTWARE\\Classes\\CLSID\\%s\\InprocServer32", CLSID_YORICAMERA_VCAM_STR);

    HKEY hKey = NULL;
    LSTATUS st = RegCreateKeyExW(
        HKEY_LOCAL_MACHINE, keyPath, 0, NULL, 0, KEY_WRITE, NULL, &hKey, NULL);
    if (st != ERROR_SUCCESS) return HRESULT_FROM_WIN32(st);

    st = RegSetValueExW(
        hKey, NULL, 0, REG_SZ, (const BYTE*)modulePath, (DWORD)((wcslen(modulePath) + 1) * sizeof(wchar_t)));
    if (st == ERROR_SUCCESS) {
        const wchar_t* tm = L"Both";
        st = RegSetValueExW(
            hKey, L"ThreadingModel", 0, REG_SZ, (const BYTE*)tm, (DWORD)((wcslen(tm) + 1) * sizeof(wchar_t)));
    }
    RegCloseKey(hKey);
    return (st == ERROR_SUCCESS) ? S_OK : HRESULT_FROM_WIN32(st);
}

STDAPI DllUnregisterServer() {
    wchar_t keyPath[256] = {};
    wsprintfW(keyPath, L"SOFTWARE\\Classes\\CLSID\\%s", CLSID_YORICAMERA_VCAM_STR);
    LSTATUS st = RegDeleteTreeW(HKEY_LOCAL_MACHINE, keyPath);
    if (st == ERROR_FILE_NOT_FOUND) return S_OK;
    return (st == ERROR_SUCCESS) ? S_OK : HRESULT_FROM_WIN32(st);
}

} // extern "C"
