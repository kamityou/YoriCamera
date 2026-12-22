#pragma once

#include <stdint.h>
#include <stddef.h>

#ifdef __cplusplus
extern "C" {
#endif

typedef struct YoriWinRuntime YoriWinRuntime;
typedef struct YoriH264Decoder YoriH264Decoder;

typedef struct YoriDecodedFrame {
    const uint8_t* nv12_data; // Packed NV12: Y (width*height) + UV (width*height/2)
    uint32_t width;
    uint32_t height;
    int64_t pts_us;
} YoriDecodedFrame;

// ---- Global Ctrl+C / lifecycle ----

// Install Ctrl+C / Ctrl+Break / Close console handler and initialize COM + MF + Winsock.
// Returns 0 on success, non-zero HRESULT/error otherwise.
int32_t yori_win_global_init(void);
void yori_win_global_shutdown(void);

// Returns 1 if Ctrl+C / shutdown was requested, 0 otherwise.
int32_t yori_win_stop_requested(void);

// Interruptible sleep in milliseconds (returns early if stop requested).
void yori_win_sleep_ms(uint32_t ms);

// ---- Virtual Camera Host + Named Pipe Frame Server ----

// Starts the named pipe server (\\.\pipe\YoriCameraVideo) and registers/starts
// the Windows 11 virtual camera with the given UTF-8 friendly name (e.g. "YoriCamera").
// Returns NULL on failure and writes a human-readable error message to err_buf.
YoriWinRuntime* yori_win_runtime_start(
    const char* friendly_name_utf8,
    int32_t all_users,
    char* err_buf,
    size_t err_buf_len);

// Publishes a packed NV12 frame (width * height * 3 / 2 bytes) to connected virtual camera clients.
// Never blocks on slow or disconnected pipe consumers.
void yori_win_runtime_publish_nv12(
    YoriWinRuntime* rt,
    const uint8_t* nv12_data,
    uint32_t width,
    uint32_t height,
    uint64_t pts_us);

// Removes the virtual camera, stops the pipe server, and frees resources.
void yori_win_runtime_stop(YoriWinRuntime* rt);

// ---- ADB Forward Helper ----

// Runs: <adb> [-s <serial>] forward tcp:<port> localabstract:yoricamera_video
// If adb_path_utf8 is NULL or empty, auto-discovers adb.exe on PATH, C:\ADB\adb.exe,
// or %LOCALAPPDATA%\Android\Sdk\platform-tools\adb.exe.
// Returns 0 on success, non-zero otherwise (details written to err_buf).
int32_t yori_win_adb_forward(
    const char* adb_path_utf8,
    const char* serial_utf8,
    uint16_t port,
    char* err_buf,
    size_t err_buf_len);

// ---- Winsock TCP Client (127.0.0.1:<port>) ----

// Connects to 127.0.0.1:<port> with TCP_NODELAY and recv timeout (5000ms).
// Returns opaque socket handle (>0) or 0 on failure.
uintptr_t yori_win_tcp_connect_local(uint16_t port);

// Reads exactly `len` bytes from socket. Returns 1 on success, 0 on EOF/error/stop.
int32_t yori_win_tcp_read_exact(uintptr_t sock, uint8_t* dst, size_t len);

void yori_win_tcp_close(uintptr_t sock);

// ---- Windows Built-in H.264 MFT Decoder (CLSID_MSH264DecoderMFT -> NV12) ----

YoriH264Decoder* yori_h264_decoder_create(char* err_buf, size_t err_buf_len);
void yori_h264_decoder_destroy(YoriH264Decoder* dec);

// Flushes internal decoder reference frames (call on new CONFIG / reconnect).
void yori_h264_decoder_flush(YoriH264Decoder* dec);

// Feeds one H.264 Annex-B access unit (SPS/PPS and/or IDR/P slice) and retrieves
// a decoded packed NV12 frame if ready.
// Returns:
//   1  = frame decoded and populated in `out_frame` (valid until next call on `dec`)
//   0  = accepted input, no output frame yet (e.g. buffering/config)
//  -1  = fatal decode error (caller should reset/reconnect)
int32_t yori_h264_decoder_decode(
    YoriH264Decoder* dec,
    const uint8_t* annexb_data,
    size_t annexb_len,
    int64_t pts_us,
    YoriDecodedFrame* out_frame);

#ifdef __cplusplus
}
#endif
