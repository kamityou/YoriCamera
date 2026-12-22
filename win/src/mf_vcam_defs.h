#pragma once

// Exact Windows 11 Media Foundation Virtual Camera & FrameServer definitions
// missing from MinGW-w64 headers bundled with Zig 0.17.1.
// All IIDs, GUIDs, enums, and COM vtables match Windows SDK 10.0.22621+ / Win32 metadata.

#include <windows.h>
#include <mfapi.h>
#include <mfidl.h>
#include <mfobjects.h>
#include <mftransform.h>
#include <mferror.h>
#include <ks.h>
#include <ksmedia.h>
#include <ksproxy.h>

// ---- Virtual Camera Enums ----

typedef enum _MFVirtualCameraType {
    MFVirtualCameraType_SoftwareCameraSource = 0,
} MFVirtualCameraType;

typedef enum _MFVirtualCameraLifetime {
    MFVirtualCameraLifetime_Session = 0,
    MFVirtualCameraLifetime_System = 1,
} MFVirtualCameraLifetime;

typedef enum _MFVirtualCameraAccess {
    MFVirtualCameraAccess_CurrentUser = 0,
    MFVirtualCameraAccess_AllUsers = 1,
} MFVirtualCameraAccess;

typedef enum _YoriMFFrameSourceTypes {
    YoriMFFrameSourceTypes_Color = 0x0001,
    YoriMFFrameSourceTypes_Infrared = 0x0002,
    YoriMFFrameSourceTypes_Depth = 0x0004,
    YoriMFFrameSourceTypes_Image = 0x0008,
    YoriMFFrameSourceTypes_Custom = 0x0080,
} YoriMFFrameSourceTypes;

typedef enum _YoriMFStreamState {
    YoriMF_STREAM_STATE_STOPPED = 0,
    YoriMF_STREAM_STATE_PAUSED = 1,
    YoriMF_STREAM_STATE_RUNNING = 2,
} YoriMFStreamState;

typedef enum _YoriMFSampleAllocatorUsage {
    YoriMFSampleAllocatorUsage_UsesProvidedAllocator = 0,
    YoriMFSampleAllocatorUsage_UsesCustomAllocator = 1,
    YoriMFSampleAllocatorUsage_DoesNotAllocate = 2,
} YoriMFSampleAllocatorUsage;

typedef struct _YoriSensorProfileId {
    GUID Type;
    UINT32 Index;
    UINT32 Unused;
} YoriSensorProfileId;

// ---- GUIDs ----

// YoriCamera Virtual Camera MediaSource Activator CLSID:
// {7A4B9E21-3C84-4D5E-9F12-6B8A4C2E1179}
static const GUID CLSID_YoriCameraVcam = {
    0x7a4b9e21, 0x3c84, 0x4d5e, {0x9f, 0x12, 0x6b, 0x8a, 0x4c, 0x2e, 0x11, 0x79}
};
static const wchar_t* const CLSID_YORICAMERA_VCAM_STR = L"{7A4B9E21-3C84-4D5E-9F12-6B8A4C2E1179}";

// Interface IIDs
static const GUID YORI_IID_IMFVirtualCamera = {
    0x1c08a864, 0xef6c, 0x4c75, {0xaf, 0x59, 0x5f, 0x2d, 0x68, 0xda, 0x95, 0x63}
};
static const GUID YORI_IID_IMFMediaStream2 = {
    0xc5bc37d6, 0x75c7, 0x46a1, {0xa1, 0x32, 0x81, 0xb5, 0xf7, 0x23, 0xc2, 0x0f}
};
static const GUID YORI_IID_IMFSampleAllocatorControl = {
    0xda62b958, 0x3a38, 0x4a97, {0xbd, 0x27, 0x14, 0x9c, 0x64, 0x0c, 0x07, 0x71}
};
static const GUID YORI_IID_IMFSensorProfile = {
    0x22f765d1, 0x8dab, 0x4107, {0x84, 0x6d, 0x56, 0xba, 0xf7, 0x22, 0x15, 0xe7}
};
static const GUID YORI_IID_IMFSensorProfileCollection = {
    0xc95ea55b, 0x0187, 0x48be, {0x93, 0x53, 0x8d, 0x25, 0x07, 0x66, 0x23, 0x51}
};

// FrameServer & DeviceStream attribute GUIDs
static const GUID YORI_MF_DEVICESTREAM_STREAM_CATEGORY = {
    0x2939e7b8, 0xa62e, 0x4579, {0xb6, 0x74, 0xd4, 0x07, 0x3d, 0xfa, 0xbb, 0xba}
};
static const GUID YORI_MF_DEVICESTREAM_STREAM_ID = {
    0x11bd5120, 0xd124, 0x446b, {0x88, 0xe6, 0x17, 0x06, 0x02, 0x57, 0xff, 0xf9}
};
static const GUID YORI_MF_DEVICESTREAM_FRAMESERVER_SHARED = {
    0x1cb378e9, 0xb279, 0x41d4, {0xaf, 0x97, 0x34, 0xa2, 0x43, 0xe6, 0x83, 0x20}
};
static const GUID YORI_MF_DEVICESTREAM_ATTRIBUTE_FRAMESOURCE_TYPES = {
    0x17145fd1, 0x1b2b, 0x423c, {0x80, 0x01, 0x2b, 0x68, 0x33, 0xed, 0x35, 0x88}
};
static const GUID YORI_MF_DEVICEMFT_SENSORPROFILE_COLLECTION = {
    0x36ebdc44, 0xb12c, 0x441b, {0x89, 0xf4, 0x08, 0xb2, 0xf4, 0x1a, 0x9c, 0xfc}
};
static const GUID YORI_MF_VIRTUALCAMERA_PROVIDE_ASSOCIATED_CAMERA_SOURCES = {
    0xf0273718, 0x4a4d, 0x4ac5, {0xa1, 0x5d, 0x30, 0x5e, 0xb5, 0xe9, 0x06, 0x67}
};
static const GUID YORI_KSCAMERAPROFILE_Legacy = {
    0xb4894d81, 0x62b7, 0x4eec, {0x87, 0x40, 0x80, 0x65, 0x8c, 0x4a, 0x9d, 0x3e}
};
static const GUID YORI_KSCAMERAPROFILE_HighFrameRate = {
    0x566e6113, 0x8c35, 0x48e7, {0xb8, 0x9f, 0xd2, 0x3f, 0xdc, 0x12, 0x19, 0xdc}
};

// ---- COM Interfaces ----

struct YoriIMFMediaStream2 : public IMFMediaStream {
    virtual HRESULT STDMETHODCALLTYPE SetStreamState(YoriMFStreamState value) = 0;
    virtual HRESULT STDMETHODCALLTYPE GetStreamState(YoriMFStreamState* value) = 0;
};

struct YoriIMFSampleAllocatorControl : public IUnknown {
    virtual HRESULT STDMETHODCALLTYPE SetDefaultAllocator(DWORD dwOutputStreamID, IUnknown* pAllocator) = 0;
    virtual HRESULT STDMETHODCALLTYPE GetAllocatorUsage(DWORD dwOutputStreamID, DWORD* pdwInputStreamID, YoriMFSampleAllocatorUsage* peUsage) = 0;
};

struct YoriIMFSensorProfile : public IUnknown {
    virtual HRESULT STDMETHODCALLTYPE GetProfileId(YoriSensorProfileId* pId) = 0;
    virtual HRESULT STDMETHODCALLTYPE AddProfileFilter(UINT32 StreamId, LPCWSTR wzFilterSetString) = 0;
    virtual HRESULT STDMETHODCALLTYPE IsMediaTypeSupported(UINT32 StreamId, IMFMediaType* pMediaType, BOOL* pfSupported) = 0;
    virtual HRESULT STDMETHODCALLTYPE AddBlockedControl(LPCWSTR wzBlockedControl) = 0;
};

struct YoriIMFSensorProfileCollection : public IUnknown {
    virtual DWORD STDMETHODCALLTYPE GetProfileCount() = 0;
    virtual HRESULT STDMETHODCALLTYPE GetProfile(DWORD Index, YoriIMFSensorProfile** ppProfile) = 0;
    virtual HRESULT STDMETHODCALLTYPE AddProfile(YoriIMFSensorProfile* pProfile) = 0;
    virtual HRESULT STDMETHODCALLTYPE FindProfile(YoriSensorProfileId* ProfileId, YoriIMFSensorProfile** ppProfile) = 0;
    virtual void STDMETHODCALLTYPE RemoveProfileByIndex(DWORD Index) = 0;
    virtual void STDMETHODCALLTYPE RemoveProfile(YoriSensorProfileId* ProfileId) = 0;
};

struct YoriIMFCameraSyncObject : public IUnknown {
    virtual HRESULT STDMETHODCALLTYPE WaitOnSignal(DWORD timeOutInMs) = 0;
    virtual void STDMETHODCALLTYPE Shutdown() = 0;
};

struct YoriIMFVirtualCamera : public IMFAttributes {
    virtual HRESULT STDMETHODCALLTYPE AddDeviceSourceInfo(LPCWSTR DeviceSourceInfo) = 0;
    virtual HRESULT STDMETHODCALLTYPE AddProperty(const void* pKey, ULONG Type, const BYTE* pbData, ULONG cbData) = 0;
    virtual HRESULT STDMETHODCALLTYPE AddRegistryEntry(LPCWSTR EntryName, LPCWSTR SubkeyPath, DWORD dwRegType, const BYTE* pbData, ULONG cbData) = 0;
    virtual HRESULT STDMETHODCALLTYPE Start(IMFAsyncCallback* pCallback) = 0;
    virtual HRESULT STDMETHODCALLTYPE Stop() = 0;
    virtual HRESULT STDMETHODCALLTYPE Remove() = 0;
    virtual HRESULT STDMETHODCALLTYPE GetMediaSource(IMFMediaSource** ppMediaSource) = 0;
    virtual HRESULT STDMETHODCALLTYPE SendCameraProperty(REFGUID propertySet, ULONG propertyId, ULONG propertyFlags, void* propertyPayload, ULONG propertyPayloadLength, void* data, ULONG dataLength, ULONG* dataWritten) = 0;
    virtual HRESULT STDMETHODCALLTYPE CreateSyncEvent(REFGUID kseventSet, ULONG kseventId, ULONG kseventFlags, HANDLE eventHandle, YoriIMFCameraSyncObject** cameraSyncObject) = 0;
    virtual HRESULT STDMETHODCALLTYPE CreateSyncSemaphore(REFGUID kseventSet, ULONG kseventId, ULONG kseventFlags, HANDLE semaphoreHandle, LONG semaphoreAdjustment, YoriIMFCameraSyncObject** cameraSyncObject) = 0;
    virtual HRESULT STDMETHODCALLTYPE Shutdown() = 0;
};

// Function pointer typedefs for mfsensorgroup.dll dynamic loading
typedef HRESULT (WINAPI *PFN_MFCreateVirtualCamera)(
    MFVirtualCameraType type,
    MFVirtualCameraLifetime lifetime,
    MFVirtualCameraAccess access,
    LPCWSTR friendlyName,
    LPCWSTR sourceId,
    const GUID* categories,
    ULONG categoryCount,
    YoriIMFVirtualCamera** virtualCamera);

typedef HRESULT (WINAPI *PFN_MFCreateSensorProfileCollection)(
    YoriIMFSensorProfileCollection** ppSensorProfile);

typedef HRESULT (WINAPI *PFN_MFCreateSensorProfile)(
    REFGUID ProfileType,
    UINT32 ProfileIndex,
    LPCWSTR Constraints,
    YoriIMFSensorProfile** ppProfile);
