#define _POSIX_C_SOURCE 200809L

#include "c.h"

#include <signal.h>
#include <string.h>
#include <sys/socket.h>

static volatile sig_atomic_t g_stop_requested = 0;
static volatile sig_atomic_t g_active_sock_fd = -1;

static void yc_signal_handler(int sig) {
    (void)sig;
    g_stop_requested = 1;
    int fd = (int)g_active_sock_fd;
    if (fd >= 0) {
        (void)shutdown(fd, SHUT_RDWR);
    }
}

int yc_install_signal_handlers(void) {
    struct sigaction sa;
    memset(&sa, 0, sizeof(sa));
    sa.sa_handler = yc_signal_handler;
    sigemptyset(&sa.sa_mask);
    sa.sa_flags = 0;

    if (sigaction(SIGINT, &sa, NULL) != 0) {
        return -1;
    }
    if (sigaction(SIGTERM, &sa, NULL) != 0) {
        return -1;
    }

    struct sigaction ign;
    memset(&ign, 0, sizeof(ign));
    ign.sa_handler = SIG_IGN;
    sigemptyset(&ign.sa_mask);
    if (sigaction(SIGPIPE, &ign, NULL) != 0) {
        return -1;
    }

    return 0;
}

int yc_should_stop(void) {
    return g_stop_requested != 0 ? 1 : 0;
}

void yc_set_active_socket(int fd) {
    g_active_sock_fd = (sig_atomic_t)fd;
}

int yc_averror_eagain(void) {
    return AVERROR(EAGAIN);
}

int yc_averror_eof(void) {
    return AVERROR_EOF;
}

int yc_averror_to_string(int errnum, char *buf, size_t buf_size) {
    return av_strerror(errnum, buf, buf_size);
}

int yc_get_errno(void) {
    return errno;
}

int yc_v4l2_open(const char *path) {
    return open(path, O_RDWR | O_CLOEXEC);
}

int yc_v4l2_close(int fd) {
    return close(fd);
}

int yc_v4l2_check_output_caps(int fd) {
    struct v4l2_capability cap;
    memset(&cap, 0, sizeof(cap));
    while (ioctl(fd, VIDIOC_QUERYCAP, &cap) != 0) {
        if (errno == EINTR && !g_stop_requested) {
            continue;
        }
        return -1;
    }

    uint32_t caps = (cap.capabilities & V4L2_CAP_DEVICE_CAPS)
                        ? cap.device_caps
                        : cap.capabilities;
    // With exclusive_caps=1, v4l2loopback hides V4L2_CAP_VIDEO_OUTPUT while
    // ready_for_capture == 1 (e.g., when OBS/Discord holds /dev/video10 open during
    // a CLI restart). Recognize the v4l2loopback driver explicitly so reconnects work.
    int is_loopback = (strncmp((const char *)cap.driver, "v4l2 loopback", 13) == 0);
    if ((caps & V4L2_CAP_VIDEO_OUTPUT) == 0 && !is_loopback) {
        return -2;
    }
    return 0;
}

int yc_v4l2_get_format_yuv420(
    int fd,
    uint32_t *out_width,
    uint32_t *out_height,
    uint32_t *out_bytesperline,
    uint32_t *out_sizeimage
) {
    // With exclusive_caps=1 while a consumer (OBS/Discord) holds /dev/video10 open,
    // v4l2loopback rejects VIDEO_OUTPUT ioctls with EINVAL and exposes the active format
    // only on VIDEO_CAPTURE. Try VIDEO_OUTPUT first, then fall back to VIDEO_CAPTURE.
    const uint32_t types[2] = {
        V4L2_BUF_TYPE_VIDEO_OUTPUT,
        V4L2_BUF_TYPE_VIDEO_CAPTURE,
    };
    for (int i = 0; i < 2; i++) {
        struct v4l2_format cur;
        memset(&cur, 0, sizeof(cur));
        cur.type = types[i];
        int rc = 0;
        while ((rc = ioctl(fd, VIDIOC_G_FMT, &cur)) != 0) {
            if (errno == EINTR && !g_stop_requested) {
                continue;
            }
            break;
        }
        if (rc == 0) {
            if (cur.fmt.pix.pixelformat != V4L2_PIX_FMT_YUV420 ||
                cur.fmt.pix.width < 2 ||
                cur.fmt.pix.height < 2) {
                return -2;
            }
            if (out_width != NULL) *out_width = cur.fmt.pix.width;
            if (out_height != NULL) *out_height = cur.fmt.pix.height;
            if (out_bytesperline != NULL) *out_bytesperline = cur.fmt.pix.bytesperline;
            if (out_sizeimage != NULL) *out_sizeimage = cur.fmt.pix.sizeimage;
            return 0;
        }
    }
    return -1;
}

int yc_v4l2_set_format_yuv420(
    int fd,
    uint32_t width,
    uint32_t height,
    uint32_t *out_width,
    uint32_t *out_height,
    uint32_t *out_bytesperline,
    uint32_t *out_sizeimage
) {
    struct v4l2_format fmt;
    memset(&fmt, 0, sizeof(fmt));
    fmt.type = V4L2_BUF_TYPE_VIDEO_OUTPUT;
    fmt.fmt.pix.width = width;
    fmt.fmt.pix.height = height;
    fmt.fmt.pix.pixelformat = V4L2_PIX_FMT_YUV420;
    fmt.fmt.pix.field = V4L2_FIELD_NONE;
    fmt.fmt.pix.bytesperline = width;
    fmt.fmt.pix.sizeimage = (width * height * 3u) / 2u;

    while (ioctl(fd, VIDIOC_S_FMT, &fmt) != 0) {
        if (errno == EINTR && !g_stop_requested) {
            continue;
        }
        if (errno == EBUSY || errno == EINVAL) {
            // With exclusive_caps=1, v4l2loopback may return EINVAL or EBUSY on S_FMT(OUTPUT)
            // while a consumer holds /dev/video10 open. Query the active YU12 format and return it
            // so the caller can either reuse it directly or live-scale into the locked canvas.
            uint32_t cur_w = 0, cur_h = 0, cur_bpl = 0, cur_size = 0;
            if (yc_v4l2_get_format_yuv420(fd, &cur_w, &cur_h, &cur_bpl, &cur_size) == 0) {
                if (out_width != NULL) *out_width = cur_w;
                if (out_height != NULL) *out_height = cur_h;
                if (out_bytesperline != NULL) *out_bytesperline = cur_bpl;
                if (out_sizeimage != NULL) *out_sizeimage = cur_size;
                return 0;
            }
        }
        return -1;
    }

    if (fmt.fmt.pix.pixelformat != V4L2_PIX_FMT_YUV420 ||
        fmt.fmt.pix.width < 2 ||
        fmt.fmt.pix.height < 2) {
        return -2;
    }

    // Note: Per V4L2 spec (and v4l2loopback 0.15.x when a consumer holds the device open),
    // VIDIOC_S_FMT may succeed (rc == 0) while clamping width/height to the consumer's locked
    // canvas dimensions. Always return the actual negotiated dimensions to the caller!
    if (out_width != NULL) *out_width = fmt.fmt.pix.width;
    if (out_height != NULL) *out_height = fmt.fmt.pix.height;
    if (out_bytesperline != NULL) *out_bytesperline = fmt.fmt.pix.bytesperline;
    if (out_sizeimage != NULL) *out_sizeimage = fmt.fmt.pix.sizeimage;
    return 0;
}

ssize_t yc_v4l2_write_all(int fd, const uint8_t *data, size_t len) {
    size_t written = 0;
    while (written < len) {
        ssize_t n = write(fd, data + written, len - written);
        if (n < 0) {
            if (errno == EINTR && !g_stop_requested) {
                continue;
            }
            return -1;
        }
        if (n == 0) {
            errno = EIO;
            return -1;
        }
        written += (size_t)n;
    }
    return (ssize_t)written;
}

int yc_socket_enable_keepalive(int fd) {
    int opt = 1;
    return setsockopt(fd, SOL_SOCKET, SO_KEEPALIVE, &opt, sizeof(opt));
}
