#pragma once

#include <errno.h>
#include <fcntl.h>
#include <stddef.h>
#include <stdint.h>
#include <sys/ioctl.h>
#include <sys/types.h>
#include <unistd.h>
#include <linux/videodev2.h>

#include <libavcodec/avcodec.h>
#include <libavutil/avutil.h>
#include <libavutil/error.h>
#include <libavutil/imgutils.h>
#include <libavutil/log.h>
#include <libswscale/swscale.h>

int yc_averror_eagain(void);
int yc_averror_eof(void);
int yc_averror_to_string(int errnum, char *buf, size_t buf_size);
int yc_get_errno(void);

int yc_v4l2_open(const char *path);
int yc_v4l2_close(int fd);
int yc_v4l2_check_output_caps(int fd);
int yc_v4l2_set_format_yuv420(
    int fd,
    uint32_t width,
    uint32_t height,
    uint32_t *out_width,
    uint32_t *out_height,
    uint32_t *out_bytesperline,
    uint32_t *out_sizeimage
);
int yc_v4l2_get_format_yuv420(
    int fd,
    uint32_t *out_width,
    uint32_t *out_height,
    uint32_t *out_bytesperline,
    uint32_t *out_sizeimage
);
ssize_t yc_v4l2_write_all(int fd, const uint8_t *data, size_t len);

int yc_socket_enable_keepalive(int fd);

int yc_install_signal_handlers(void);
int yc_should_stop(void);
void yc_set_active_socket(int fd);

void *yc_preview_start(const char *socket_path);
void yc_preview_publish_i420(
    void *handle,
    const uint8_t *i420_data,
    uint32_t width,
    uint32_t height,
    uint64_t pts_us
);
void yc_preview_stop(void *handle);
