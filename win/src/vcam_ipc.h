#pragma once

#include <stdint.h>

// Named pipe used to stream NV12 frames from yoricamera.exe (Session 1 user)
// to YoriCameraVcam.dll inside Windows Camera Frame Server (Session 0, LOCAL SERVICE).
// Using a Named Pipe avoids needing SeCreateGlobalPrivilege (so non-admin users can run yoricamera.exe).

#define YORI_VCAM_PIPE_NAME_W L"\\\\.\\pipe\\YoriCameraVideo"

// SDDL granting:
//   LS = NT AUTHORITY\LOCAL SERVICE (FrameServer service) -> Read/Write
//   SY = LOCAL SYSTEM -> Read/Write
//   BA = Built-in Administrators -> Full Access
//   OW = Owner Rights (creator user) -> Full Access
//   AU = Authenticated Users -> Read/Write (for in-proc clients like DirectShow/MF in user session)
#define YORI_VCAM_PIPE_SDDL_W L"D:(A;;GRGW;;;LS)(A;;GRGW;;;SY)(A;;GA;;;BA)(A;;GA;;;OW)(A;;GRGW;;;AU)"

#define YORI_VCAM_FRAME_MAGIC 0x4D435259u // 'YRCM' little-endian
#define YORI_VCAM_MAX_WIDTH   3840u
#define YORI_VCAM_MAX_HEIGHT  2160u
#define YORI_VCAM_MAX_PAYLOAD (YORI_VCAM_MAX_WIDTH * YORI_VCAM_MAX_HEIGHT * 3u / 2u)

#pragma pack(push, 1)
typedef struct YoriVcamFrameHeader {
    uint32_t magic;       // YORI_VCAM_FRAME_MAGIC
    uint32_t width;       // Even width in pixels
    uint32_t height;      // Even height in pixels
    uint32_t payload_len; // Must equal width * height * 3 / 2 (packed NV12)
    uint64_t pts_us;      // Presentation timestamp (microseconds)
} YoriVcamFrameHeader;
#pragma pack(pop)
