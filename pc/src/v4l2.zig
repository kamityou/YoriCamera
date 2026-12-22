const std = @import("std");
const c = @import("c");

pub const OpenError = error{
    OpenFailed,
    QueryCapsFailed,
    NotOutputDevice,
};

pub const FormatError = error{
    DeviceBusy,
    SetFormatFailed,
    NegotiatedFormatMismatch,
};

pub const WriteError = FormatError || error{
    WriteFailed,
    Interrupted,
};

pub const CanvasTarget = struct {
    width: u32,
    height: u32,
    format_changed: bool,
    consumer_locked: bool,
};

pub const Device = struct {
    fd: c_int,
    path: [:0]const u8,
    width: u32 = 0,
    height: u32 = 0,
    bytesperline: u32 = 0,
    sizeimage: u32 = 0,
    last_requested_w: u32 = 0,
    last_requested_h: u32 = 0,
    last_errno: c_int = 0,

    pub fn open(path: [:0]const u8, last_errno_out: ?*c_int) OpenError!Device {
        const fd = c.yc_v4l2_open(path.ptr);
        if (fd < 0) {
            if (last_errno_out) |out| out.* = c.yc_get_errno();
            return error.OpenFailed;
        }
        errdefer _ = c.yc_v4l2_close(fd);

        const cap_rc = c.yc_v4l2_check_output_caps(fd);
        if (cap_rc == -1) {
            if (last_errno_out) |out| out.* = c.yc_get_errno();
            return error.QueryCapsFailed;
        }
        if (cap_rc == -2) {
            return error.NotOutputDevice;
        }

        return .{
            .fd = fd,
            .path = path,
        };
    }

    pub fn close(self: *Device) void {
        if (self.fd >= 0) {
            _ = c.yc_v4l2_close(self.fd);
            self.fd = -1;
        }
    }

    /// Negotiates the output `V4L2_PIX_FMT_YUV420` canvas dimensions for an incoming frame.
    ///
    /// - When no consumer holds `/dev/video10` open, updates the native V4L2 format to `(frame_w, frame_h)`
    ///   (reopening the loopback writer fd once if needed to release `ready_for_capture`).
    /// - When a consumer (OBS / Discord / browser) actively holds `/dev/video10` open and `VIDIOC_S_FMT`
    ///   returns `EBUSY`, queries the active `YU12` canvas via `VIDIOC_G_FMT` and returns it with
    ///   `consumer_locked = true` so the caller can scale/letterbox in real time without dropping the stream.
    pub fn negotiateFormat(self: *Device, frame_w: u32, frame_h: u32) FormatError!CanvasTarget {
        if (self.fd < 0) {
            const new_fd = c.yc_v4l2_open(self.path.ptr);
            if (new_fd < 0) {
                self.last_errno = c.yc_get_errno();
                return error.SetFormatFailed;
            }
            self.fd = new_fd;
        }

        // Fast path: incoming frame already matches active V4L2 canvas.
        if (self.width == frame_w and self.height == frame_h) {
            self.last_requested_w = frame_w;
            self.last_requested_h = frame_h;
            return .{
                .width = self.width,
                .height = self.height,
                .format_changed = false,
                .consumer_locked = false,
            };
        }

        // Fast path: consumer already locked `/dev/video10` at `(self.width, self.height)` for this incoming size.
        if (self.width != 0 and self.last_requested_w == frame_w and self.last_requested_h == frame_h) {
            return .{
                .width = self.width,
                .height = self.height,
                .format_changed = false,
                .consumer_locked = true,
            };
        }

        var neg_w: u32 = 0;
        var neg_h: u32 = 0;
        var bpl: u32 = 0;
        var sizeimage: u32 = 0;
        var rc = c.yc_v4l2_set_format_yuv420(self.fd, frame_w, frame_h, &neg_w, &neg_h, &bpl, &sizeimage);

        // When no consumer is attached, v4l2loopback requires closing & reopening the producer fd
        // to change dimensions after frames were already written (otherwise VIDIOC_S_FMT either
        // fails with EBUSY/EINVAL or clamps width/height back to the previous dimensions).
        // When a consumer IS attached, closing & reopening the producer fd leaves the consumer
        // undisturbed (`open_count >= 1`) and `VIDIOC_S_FMT`/`VIDIOC_G_FMT` reports the consumer's
        // locked canvas dimensions so we can live-scale seamlessly into it.
        const needs_reopen = self.width != 0 and
            ((rc == 0 and (neg_w != frame_w or neg_h != frame_h)) or
            (rc == -1 and (c.yc_get_errno() == c.EBUSY or c.yc_get_errno() == c.EINVAL)));

        if (needs_reopen) {
            _ = c.yc_v4l2_close(self.fd);
            self.fd = -1;

            const new_fd = c.yc_v4l2_open(self.path.ptr);
            if (new_fd < 0) {
                self.last_errno = c.yc_get_errno();
                self.width = 0;
                self.height = 0;
                return error.SetFormatFailed;
            }
            self.fd = new_fd;
            rc = c.yc_v4l2_set_format_yuv420(self.fd, frame_w, frame_h, &neg_w, &neg_h, &bpl, &sizeimage);
        }

        if (rc == 0) {
            const locked = (neg_w != frame_w or neg_h != frame_h);
            const changed = (self.width != neg_w or self.height != neg_h or
                self.last_requested_w != frame_w or self.last_requested_h != frame_h);
            self.width = neg_w;
            self.height = neg_h;
            self.bytesperline = bpl;
            self.sizeimage = sizeimage;
            self.last_requested_w = frame_w;
            self.last_requested_h = frame_h;
            return .{
                .width = neg_w,
                .height = neg_h,
                .format_changed = changed,
                .consumer_locked = locked,
            };
        }

        if (rc == -1) {
            const err = c.yc_get_errno();
            self.last_errno = err;
            if (err == c.EBUSY) {
                return error.DeviceBusy;
            }
            return error.SetFormatFailed;
        }

        return error.NegotiatedFormatMismatch;
    }

    /// Writes a tightly packed `V4L2_PIX_FMT_YUV420` frame sized to `(self.width, self.height)`.
    pub fn writeRawFrame(self: *Device, yuv420: []const u8) WriteError!void {
        const written = c.yc_v4l2_write_all(self.fd, yuv420.ptr, yuv420.len);
        if (written < 0) {
            const err = c.yc_get_errno();
            self.last_errno = err;
            if (err == c.EINTR and c.yc_should_stop() != 0) {
                return error.Interrupted;
            }
            return error.WriteFailed;
        }
    }
};
