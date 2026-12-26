#define _POSIX_C_SOURCE 200809L

#include "c.h"

#include <poll.h>
#include <pthread.h>
#include <signal.h>
#include <stdlib.h>
#include <string.h>
#include <sys/socket.h>
#include <sys/time.h>
#include <sys/un.h>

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

/* ---- Non-blocking Unix domain socket preview frame server (I420 / 'Y420') ---- */

#define YC_PREVIEW_MAGIC_I420 0x30323459u /* 'Y420' little-endian */
#define YC_PREVIEW_MAX_BYTES  (3840u * 2160u * 3u / 2u)

typedef struct __attribute__((packed)) {
    uint32_t magic;
    uint32_t width;
    uint32_t height;
    uint32_t payload_len;
    uint64_t pts_us;
} yc_preview_header_t;

typedef struct {
    int listen_fd;
    char path[108];
    pthread_t thread;
    int thread_started;

    pthread_mutex_t mu;
    pthread_cond_t cv;
    int stopping;
    uint8_t *frame_buf;
    size_t frame_cap;
    uint32_t frame_w;
    uint32_t frame_h;
    uint64_t frame_pts;
    uint64_t frame_seq;
} yc_preview_server_t;

static int yc_send_all_nosig(int fd, const void *buf, size_t len) {
    const uint8_t *p = (const uint8_t *)buf;
    size_t sent = 0;
    while (sent < len) {
        ssize_t n = send(fd, p + sent, len - sent, MSG_NOSIGNAL);
        if (n < 0) {
            if (errno == EINTR) continue;
            return -1;
        }
        if (n == 0) return -1;
        sent += (size_t)n;
    }
    return 0;
}

static void *yc_preview_thread(void *arg) {
    yc_preview_server_t *srv = (yc_preview_server_t *)arg;
    uint8_t *local_buf = NULL;
    size_t local_cap = 0;
    int client_fd = -1;
    uint64_t last_sent_seq = 0;

    while (1) {
        pthread_mutex_lock(&srv->mu);
        int stopping = srv->stopping;
        pthread_mutex_unlock(&srv->mu);
        if (stopping) break;

        if (client_fd < 0) {
            struct pollfd pfd;
            pfd.fd = srv->listen_fd;
            pfd.events = POLLIN;
            pfd.revents = 0;
            int pr = poll(&pfd, 1, 150);
            if (pr <= 0) continue;
            int fd = accept(srv->listen_fd, NULL, NULL);
            if (fd < 0) continue;

            struct timeval tv;
            tv.tv_sec = 0;
            tv.tv_usec = 250000;
            setsockopt(fd, SOL_SOCKET, SO_SNDTIMEO, &tv, sizeof(tv));
            int sndbuf = 4 * 1024 * 1024;
            setsockopt(fd, SOL_SOCKET, SO_SNDBUF, &sndbuf, sizeof(sndbuf));
            client_fd = fd;
            last_sent_seq = 0;
        }

        yc_preview_header_t hdr;
        memset(&hdr, 0, sizeof(hdr));
        size_t payload_len = 0;

        pthread_mutex_lock(&srv->mu);
        while (!srv->stopping && srv->frame_seq == last_sent_seq) {
            struct timespec ts;
            clock_gettime(CLOCK_REALTIME, &ts);
            ts.tv_nsec += 150000000L;
            if (ts.tv_nsec >= 1000000000L) {
                ts.tv_sec += 1;
                ts.tv_nsec -= 1000000000L;
            }
            pthread_cond_timedwait(&srv->cv, &srv->mu, &ts);
        }
        if (srv->stopping) {
            pthread_mutex_unlock(&srv->mu);
            break;
        }
        if (srv->frame_buf && srv->frame_w >= 2 && srv->frame_h >= 2) {
            payload_len = (size_t)srv->frame_w * (size_t)srv->frame_h * 3u / 2u;
            if (local_cap < payload_len) {
                uint8_t *nb = (uint8_t *)realloc(local_buf, payload_len);
                if (nb) {
                    local_buf = nb;
                    local_cap = payload_len;
                } else {
                    payload_len = 0;
                }
            }
            if (payload_len > 0 && local_buf) {
                memcpy(local_buf, srv->frame_buf, payload_len);
                hdr.magic = YC_PREVIEW_MAGIC_I420;
                hdr.width = srv->frame_w;
                hdr.height = srv->frame_h;
                hdr.payload_len = (uint32_t)payload_len;
                hdr.pts_us = srv->frame_pts;
                last_sent_seq = srv->frame_seq;
            }
        }
        pthread_mutex_unlock(&srv->mu);

        if (payload_len > 0 && local_buf) {
            if (yc_send_all_nosig(client_fd, &hdr, sizeof(hdr)) != 0 ||
                yc_send_all_nosig(client_fd, local_buf, payload_len) != 0) {
                close(client_fd);
                client_fd = -1;
            }
        }
    }

    if (client_fd >= 0) close(client_fd);
    free(local_buf);
    return NULL;
}

void *yc_preview_start(const char *socket_path) {
    if (!socket_path || socket_path[0] == '\0') return NULL;
    if (strlen(socket_path) >= sizeof(((struct sockaddr_un *)0)->sun_path)) return NULL;

    int fd = socket(AF_UNIX, SOCK_STREAM, 0);
    if (fd < 0) return NULL;
    fcntl(fd, F_SETFD, FD_CLOEXEC);

    struct sockaddr_un addr;
    memset(&addr, 0, sizeof(addr));
    addr.sun_family = AF_UNIX;
    strncpy(addr.sun_path, socket_path, sizeof(addr.sun_path) - 1);

    unlink(socket_path);
    if (bind(fd, (struct sockaddr *)&addr, sizeof(addr)) != 0) {
        close(fd);
        return NULL;
    }
    if (listen(fd, 2) != 0) {
        close(fd);
        unlink(socket_path);
        return NULL;
    }

    yc_preview_server_t *srv = (yc_preview_server_t *)calloc(1, sizeof(yc_preview_server_t));
    if (!srv) {
        close(fd);
        unlink(socket_path);
        return NULL;
    }
    srv->listen_fd = fd;
    strncpy(srv->path, socket_path, sizeof(srv->path) - 1);
    pthread_mutex_init(&srv->mu, NULL);
    pthread_cond_init(&srv->cv, NULL);

    if (pthread_create(&srv->thread, NULL, yc_preview_thread, srv) != 0) {
        pthread_cond_destroy(&srv->cv);
        pthread_mutex_destroy(&srv->mu);
        close(fd);
        unlink(socket_path);
        free(srv);
        return NULL;
    }
    srv->thread_started = 1;
    return srv;
}

void yc_preview_publish_i420(
    void *handle,
    const uint8_t *i420_data,
    uint32_t width,
    uint32_t height,
    uint64_t pts_us
) {
    if (!handle || !i420_data || width < 2 || height < 2) return;
    size_t need = (size_t)width * (size_t)height * 3u / 2u;
    if (need > YC_PREVIEW_MAX_BYTES) return;

    yc_preview_server_t *srv = (yc_preview_server_t *)handle;
    pthread_mutex_lock(&srv->mu);
    if (!srv->stopping) {
        if (srv->frame_cap < need) {
            uint8_t *nb = (uint8_t *)realloc(srv->frame_buf, need);
            if (nb) {
                srv->frame_buf = nb;
                srv->frame_cap = need;
            }
        }
        if (srv->frame_buf && srv->frame_cap >= need) {
            memcpy(srv->frame_buf, i420_data, need);
            srv->frame_w = width;
            srv->frame_h = height;
            srv->frame_pts = pts_us;
            srv->frame_seq++;
            pthread_cond_broadcast(&srv->cv);
        }
    }
    pthread_mutex_unlock(&srv->mu);
}

void yc_preview_stop(void *handle) {
    if (!handle) return;
    yc_preview_server_t *srv = (yc_preview_server_t *)handle;

    pthread_mutex_lock(&srv->mu);
    srv->stopping = 1;
    pthread_cond_broadcast(&srv->cv);
    pthread_mutex_unlock(&srv->mu);

    if (srv->thread_started) {
        pthread_join(srv->thread, NULL);
    }
    if (srv->listen_fd >= 0) {
        close(srv->listen_fd);
    }
    if (srv->path[0] != '\0') {
        unlink(srv->path);
    }
    free(srv->frame_buf);
    pthread_cond_destroy(&srv->cv);
    pthread_mutex_destroy(&srv->mu);
    free(srv);
}
