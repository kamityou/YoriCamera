const std = @import("std");
const c = @import("c");
const protocol = @import("protocol.zig");
const yuv = @import("yuv.zig");

pub const InitError = error{
    CodecNotFound,
    CodecOpenFailed,
    OutOfMemory,
};

pub const DecodeError = error{
    OutOfMemory,
    SendPacketFailed,
    ReceiveFrameFailed,
    SwscaleInitFailed,
    SwscaleConvertFailed,
    InvalidFrameDimensions,
} || yuv.PlaneError;

pub const FeedStatus = enum {
    cached_config,
    dropped_waiting_config,
    dropped_waiting_keyframe,
    decoded,
};

pub const FeedResult = struct {
    status: FeedStatus,
    frames_decoded: u32 = 0,
};

pub const DecodedFrame = struct {
    width: u32,
    height: u32,
    pts_us: u64,
    rotation: protocol.Rotation,
    yuv420: []const u8,
    used_swscale: bool,
    zero_copy: bool,
};

/// Pure state machine implementing docs/protocol.md §3.2 CONFIG/KEYFRAME gating.
pub const StreamGate = struct {
    has_config: bool = false,
    has_keyframe: bool = false,

    pub const Decision = enum {
        cache_config_only,
        drop_waiting_config,
        drop_waiting_keyframe,
        decode_with_cached_config,
        decode_direct,
    };

    pub fn decide(self: *StreamGate, flags: u8) Decision {
        const is_config = (flags & protocol.flag_config) != 0;
        const is_keyframe = (flags & protocol.flag_keyframe) != 0;

        if (is_config and !is_keyframe) {
            self.has_config = true;
            // Wait for the matching IDR keyframe before decoding with new SPS/PPS.
            self.has_keyframe = false;
            return .cache_config_only;
        }

        if (is_config and is_keyframe) {
            self.has_config = true;
            self.has_keyframe = true;
            return .decode_direct;
        }

        if (!self.has_config) {
            return .drop_waiting_config;
        }

        if (!self.has_keyframe) {
            if (is_keyframe) {
                self.has_keyframe = true;
                return .decode_with_cached_config;
            }
            return .drop_waiting_keyframe;
        }

        return .decode_direct;
    }

    pub fn reset(self: *StreamGate) void {
        self.has_config = false;
        self.has_keyframe = false;
    }
};

pub const Decoder = struct {
    gpa: std.mem.Allocator,
    codec_ctx: *c.AVCodecContext,
    packet: *c.AVPacket,
    frame: *c.AVFrame,

    sws_ctx: ?*c.SwsContext = null,
    sws_frame: ?*c.AVFrame = null,
    sws_src_w: c_int = 0,
    sws_src_h: c_int = 0,
    sws_src_fmt: c_int = -1,

    gate: StreamGate = .{},
    ever_decoded: bool = false,
    pending_config: std.ArrayList(u8) = .empty,
    combined_buf: std.ArrayList(u8) = .empty,
    yuv_out_buf: std.ArrayList(u8) = .empty,

    last_av_err: c_int = 0,

    pub fn init(gpa: std.mem.Allocator, verbose: bool) InitError!Decoder {
        c.av_log_set_level(if (verbose) c.AV_LOG_WARNING else c.AV_LOG_ERROR);

        const codec = c.avcodec_find_decoder(c.AV_CODEC_ID_H264) orelse return error.CodecNotFound;

        const codec_ctx: *c.AVCodecContext = @as(?*c.AVCodecContext, c.avcodec_alloc_context3(codec)) orelse return error.OutOfMemory;
        errdefer {
            var ptr: [*c]c.AVCodecContext = codec_ctx;
            c.avcodec_free_context(&ptr);
        }

        // Low-latency H.264 decoding: disable frame-level multithreading delay and propagate opaque rotation.
        codec_ctx.flags |= c.AV_CODEC_FLAG_LOW_DELAY | c.AV_CODEC_FLAG_COPY_OPAQUE;
        codec_ctx.thread_type = c.FF_THREAD_SLICE;

        const open_rc = c.avcodec_open2(codec_ctx, codec, null);
        if (open_rc < 0) {
            return error.CodecOpenFailed;
        }

        const packet: *c.AVPacket = @as(?*c.AVPacket, c.av_packet_alloc()) orelse return error.OutOfMemory;
        errdefer {
            var ptr: [*c]c.AVPacket = packet;
            c.av_packet_free(&ptr);
        }

        const frame: *c.AVFrame = @as(?*c.AVFrame, c.av_frame_alloc()) orelse return error.OutOfMemory;
        errdefer {
            var ptr: [*c]c.AVFrame = frame;
            c.av_frame_free(&ptr);
        }

        return .{
            .gpa = gpa,
            .codec_ctx = codec_ctx,
            .packet = packet,
            .frame = frame,
        };
    }

    pub fn deinit(self: *Decoder) void {
        if (self.sws_ctx) |ctx| {
            c.sws_freeContext(ctx);
            self.sws_ctx = null;
        }
        if (self.sws_frame) |f| {
            var ptr: [*c]c.AVFrame = f;
            c.av_frame_free(&ptr);
            self.sws_frame = null;
        }
        {
            var ptr: [*c]c.AVFrame = self.frame;
            c.av_frame_free(&ptr);
        }
        {
            var ptr: [*c]c.AVPacket = self.packet;
            c.av_packet_free(&ptr);
        }
        {
            var ptr: [*c]c.AVCodecContext = self.codec_ctx;
            c.avcodec_free_context(&ptr);
        }
        self.pending_config.deinit(self.gpa);
        self.combined_buf.deinit(self.gpa);
        self.yuv_out_buf.deinit(self.gpa);
    }

    pub fn formatLastAvError(self: *const Decoder, buf: []u8) []const u8 {
        if (buf.len == 0) return "";
        _ = c.yc_averror_to_string(self.last_av_err, buf.ptr, buf.len);
        const len = std.mem.findScalar(u8, buf, 0) orelse buf.len;
        return buf[0..len];
    }

    /// Feeds one protocol packet into the H.264 decoder, invoking `onFrame` for each decoded frame.
    pub fn decodePacket(
        self: *Decoder,
        header: protocol.PacketHeader,
        payload: []const u8,
        ctx: anytype,
        comptime onFrame: fn (@TypeOf(ctx), DecodedFrame) anyerror!void,
    ) anyerror!FeedResult {
        switch (self.gate.decide(header.flags)) {
            .cache_config_only => {
                self.pending_config.clearRetainingCapacity();
                try self.pending_config.appendSlice(self.gpa, payload);
                if (self.ever_decoded) {
                    // Flush stale DPB reference frames cleanly on mid-stream SPS/PPS (resolution) change.
                    c.avcodec_flush_buffers(self.codec_ctx);
                }
                return .{ .status = .cached_config };
            },
            .drop_waiting_config => return .{ .status = .dropped_waiting_config },
            .drop_waiting_keyframe => return .{ .status = .dropped_waiting_keyframe },
            .decode_with_cached_config => {},
            .decode_direct => {
                // Combined CONFIG|KEYFRAME carries its own SPS/PPS; discard older standalone config.
                if (header.isConfig()) {
                    self.pending_config.clearRetainingCapacity();
                    if (self.ever_decoded) {
                        c.avcodec_flush_buffers(self.codec_ctx);
                    }
                }
            },
        }

        const input_bytes: []const u8 = blk: {
            if (self.pending_config.items.len > 0) {
                self.combined_buf.clearRetainingCapacity();
                try self.combined_buf.ensureTotalCapacity(self.gpa, self.pending_config.items.len + payload.len);
                self.combined_buf.appendSliceAssumeCapacity(self.pending_config.items);
                self.combined_buf.appendSliceAssumeCapacity(payload);
                self.pending_config.clearRetainingCapacity();
                break :blk self.combined_buf.items;
            }
            break :blk payload;
        };

        c.av_packet_unref(self.packet);
        const pkt_size: c_int = std.math.cast(c_int, input_bytes.len) orelse return error.OutOfMemory;
        if (c.av_new_packet(self.packet, pkt_size) < 0) {
            return error.OutOfMemory;
        }
        defer c.av_packet_unref(self.packet);

        @memcpy(self.packet.data[0..input_bytes.len], input_bytes);
        const pts: i64 = @intCast(@min(header.pts_us, @as(u64, std.math.maxInt(i64))));
        self.packet.pts = pts;
        self.packet.dts = pts;
        if (header.isKeyframe()) {
            self.packet.flags |= c.AV_PKT_FLAG_KEY;
        }
        // Encode rotation as non-null pointer tag (1..4) so AV_CODEC_FLAG_COPY_OPAQUE propagates it.
        self.packet.@"opaque" = @ptrFromInt(@as(usize, @intFromEnum(header.rotation)) + 1);

        const send_rc = c.avcodec_send_packet(self.codec_ctx, self.packet);
        if (send_rc < 0) {
            self.last_av_err = send_rc;
            return error.SendPacketFailed;
        }

        const eagain = c.yc_averror_eagain();
        const eof = c.yc_averror_eof();
        var frames_decoded: u32 = 0;

        while (true) {
            const recv_rc = c.avcodec_receive_frame(self.codec_ctx, self.frame);
            if (recv_rc == eagain or recv_rc == eof) {
                break;
            }
            if (recv_rc < 0) {
                self.last_av_err = recv_rc;
                return error.ReceiveFrameFailed;
            }
            defer c.av_frame_unref(self.frame);

            const frame_rot = extractRotation(self.frame.@"opaque", header.rotation);
            const frame_pts: u64 = if (self.frame.pts >= 0) @intCast(self.frame.pts) else header.pts_us;

            const prepared = try self.prepareOutputFrame(self.frame, frame_rot, frame_pts);
            self.ever_decoded = true;
            try onFrame(ctx, prepared);
            frames_decoded += 1;
        }

        return .{
            .status = .decoded,
            .frames_decoded = frames_decoded,
        };
    }

    fn extractRotation(opaque_ptr: ?*anyopaque, fallback: protocol.Rotation) protocol.Rotation {
        const ptr = opaque_ptr orelse return fallback;
        const val = @intFromPtr(ptr);
        if (val >= 1 and val <= 4) {
            return protocol.Rotation.fromByte(@intCast(val - 1)) catch fallback;
        }
        return fallback;
    }

    fn prepareOutputFrame(
        self: *Decoder,
        src_frame: *const c.AVFrame,
        rotation: protocol.Rotation,
        pts_us: u64,
    ) DecodeError!DecodedFrame {
        if (src_frame.width < 2 or src_frame.height < 2) {
            return error.InvalidFrameDimensions;
        }
        const src_w: u32 = @intCast(src_frame.width);
        const src_h: u32 = @intCast(src_frame.height);
        if ((src_w % 2) != 0 or (src_h % 2) != 0) {
            return error.InvalidFrameDimensions;
        }

        var yuv_frame: *const c.AVFrame = src_frame;
        var used_swscale = false;

        if (src_frame.format != c.AV_PIX_FMT_YUV420P) {
            yuv_frame = try self.convertToYuv420p(src_frame);
            used_swscale = true;
        }

        const y_ptr: [*]const u8 = @as(?[*]const u8, yuv_frame.data[0]) orelse return error.InvalidFrameDimensions;
        const u_ptr: [*]const u8 = @as(?[*]const u8, yuv_frame.data[1]) orelse return error.InvalidFrameDimensions;
        const v_ptr: [*]const u8 = @as(?[*]const u8, yuv_frame.data[2]) orelse return error.InvalidFrameDimensions;
        if (yuv_frame.linesize[0] < 0 or yuv_frame.linesize[1] < 0 or yuv_frame.linesize[2] < 0) {
            return error.StrideTooSmall;
        }

        const y_stride: usize = @intCast(yuv_frame.linesize[0]);
        const u_stride: usize = @intCast(yuv_frame.linesize[1]);
        const v_stride: usize = @intCast(yuv_frame.linesize[2]);

        const y_len = @as(usize, src_w) * @as(usize, src_h);
        const uv_len = y_len / 4;
        const total_len = y_len + 2 * uv_len;

        // Zero-copy fast path when already YUV420P, 0 deg, tight strides, and contiguous Y-U-V planes.
        if (rotation == .deg0 and
            y_stride == src_w and
            u_stride == src_w / 2 and
            v_stride == src_w / 2 and
            @intFromPtr(u_ptr) == @intFromPtr(y_ptr) + y_len and
            @intFromPtr(v_ptr) == @intFromPtr(u_ptr) + uv_len)
        {
            return .{
                .width = src_w,
                .height = src_h,
                .pts_us = pts_us,
                .rotation = rotation,
                .yuv420 = y_ptr[0..total_len],
                .used_swscale = used_swscale,
                .zero_copy = true,
            };
        }

        try self.yuv_out_buf.resize(self.gpa, total_len);
        const out_dims = try yuv.packAndRotate(.{
            .y = y_ptr,
            .u = u_ptr,
            .v = v_ptr,
            .y_stride = y_stride,
            .u_stride = u_stride,
            .v_stride = v_stride,
            .width = src_w,
            .height = src_h,
        }, rotation, self.yuv_out_buf.items);

        return .{
            .width = out_dims.width,
            .height = out_dims.height,
            .pts_us = pts_us,
            .rotation = rotation,
            .yuv420 = self.yuv_out_buf.items,
            .used_swscale = used_swscale,
            .zero_copy = false,
        };
    }

    fn convertToYuv420p(self: *Decoder, src: *const c.AVFrame) DecodeError!*const c.AVFrame {
        const needs_realloc = self.sws_frame == null or
            self.sws_src_w != src.width or
            self.sws_src_h != src.height or
            self.sws_src_fmt != src.format;

        if (needs_realloc) {
            const new_ctx: *c.SwsContext = @as(?*c.SwsContext, c.sws_getCachedContext(
                self.sws_ctx,
                src.width,
                src.height,
                src.format,
                src.width,
                src.height,
                c.AV_PIX_FMT_YUV420P,
                c.SWS_BILINEAR,
                null,
                null,
                null,
            )) orelse return error.SwscaleInitFailed;
            self.sws_ctx = new_ctx;

            if (self.sws_frame) |old| {
                var ptr: [*c]c.AVFrame = old;
                c.av_frame_free(&ptr);
                self.sws_frame = null;
            }

            const dst: *c.AVFrame = @as(?*c.AVFrame, c.av_frame_alloc()) orelse return error.OutOfMemory;
            dst.format = c.AV_PIX_FMT_YUV420P;
            dst.width = src.width;
            dst.height = src.height;
            // Align=1 guarantees tightly packed contiguous Y-U-V planes for zero-copy when deg0.
            if (c.av_frame_get_buffer(dst, 1) < 0) {
                var ptr: [*c]c.AVFrame = dst;
                c.av_frame_free(&ptr);
                return error.OutOfMemory;
            }

            self.sws_frame = dst;
            self.sws_src_w = src.width;
            self.sws_src_h = src.height;
            self.sws_src_fmt = src.format;
        }

        const dst = self.sws_frame.?;
        const scaled_h = c.sws_scale(
            self.sws_ctx,
            &src.data,
            &src.linesize,
            0,
            src.height,
            &dst.data,
            &dst.linesize,
        );
        if (scaled_h <= 0) {
            return error.SwscaleConvertFailed;
        }
        return dst;
    }
};

// -----------------------------------------------------------------------------
// Unit tests
// -----------------------------------------------------------------------------

test "StreamGate enforces CONFIG + KEYFRAME handshake and combined 0x03 packets" {
    // Separate CONFIG then KEYFRAME
    var g: StreamGate = .{};
    try std.testing.expectEqual(StreamGate.Decision.drop_waiting_config, g.decide(0x00));
    try std.testing.expectEqual(StreamGate.Decision.drop_waiting_config, g.decide(protocol.flag_keyframe));
    try std.testing.expectEqual(StreamGate.Decision.cache_config_only, g.decide(protocol.flag_config));
    try std.testing.expectEqual(StreamGate.Decision.drop_waiting_keyframe, g.decide(0x00));
    try std.testing.expectEqual(StreamGate.Decision.decode_with_cached_config, g.decide(protocol.flag_keyframe));
    try std.testing.expectEqual(StreamGate.Decision.decode_direct, g.decide(0x00));

    // Mid-stream CONFIG resets keyframe wait until matching IDR arrives
    try std.testing.expectEqual(StreamGate.Decision.cache_config_only, g.decide(protocol.flag_config));
    try std.testing.expectEqual(StreamGate.Decision.drop_waiting_keyframe, g.decide(0x00));
    try std.testing.expectEqual(StreamGate.Decision.decode_with_cached_config, g.decide(protocol.flag_keyframe));

    // Combined CONFIG | KEYFRAME (0x03) on fresh connection decodes immediately
    var g2: StreamGate = .{};
    try std.testing.expectEqual(StreamGate.Decision.decode_direct, g2.decide(protocol.flag_config | protocol.flag_keyframe));
    try std.testing.expectEqual(StreamGate.Decision.decode_direct, g2.decide(0x00));
}

test "Decoder initializes and tears down H.264 low-delay context cleanly" {
    var dec = try Decoder.init(std.testing.allocator, false);
    defer dec.deinit();
    try std.testing.expect((dec.codec_ctx.flags & c.AV_CODEC_FLAG_LOW_DELAY) != 0);
}
