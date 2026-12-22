const std = @import("std");
const c = @import("c");
const yuv = @import("yuv.zig");

pub const FitRect = struct {
    width: u32,
    height: u32,
    offset_x: u32,
    offset_y: u32,
};

pub const ScaleError = error{
    InvalidDimensions,
    SwscaleInitFailed,
    SwscaleConvertFailed,
    OutOfMemory,
};

/// Computes an aspect-ratio-preserving centered rectangle inside `(dst_w, dst_h)` with all
/// dimensions and offsets aligned to multiples of 2 for exact YUV420P chroma alignment.
pub fn computeFitRect(src_w: u32, src_h: u32, dst_w: u32, dst_h: u32) FitRect {
    const lhs = @as(u64, src_w) * @as(u64, dst_h);
    const rhs = @as(u64, dst_w) * @as(u64, src_h);

    if (lhs == rhs) {
        return .{ .width = dst_w, .height = dst_h, .offset_x = 0, .offset_y = 0 };
    }

    if (lhs > rhs) {
        // Source is wider than canvas -> fit width, letterbox top/bottom.
        const raw_h = (@as(u64, dst_w) * @as(u64, src_h) + (@as(u64, src_w) / 2)) / @as(u64, src_w);
        const fit_h = alignEvenClamped(raw_h, dst_h);
        const off_y = ((dst_h - fit_h) / 2) & ~@as(u32, 1);
        return .{ .width = dst_w, .height = fit_h, .offset_x = 0, .offset_y = off_y };
    } else {
        // Source is taller than canvas -> fit height, pillarbox left/right.
        const raw_w = (@as(u64, dst_h) * @as(u64, src_w) + (@as(u64, src_h) / 2)) / @as(u64, src_h);
        const fit_w = alignEvenClamped(raw_w, dst_w);
        const off_x = ((dst_w - fit_w) / 2) & ~@as(u32, 1);
        return .{ .width = fit_w, .height = dst_h, .offset_x = off_x, .offset_y = 0 };
    }
}

fn alignEvenClamped(value: u64, max_even: u32) u32 {
    const clamped: u32 = @intCast(@min(@max(value, 2), @as(u64, max_even)));
    const even = clamped & ~@as(u32, 1);
    return @max(even, 2);
}

/// Real-time YUV420P scaler/letterboxer backed by `libswscale`.
/// Allows seamless live resolution (720p <-> 1080p) and orientation (Portrait <-> Landscape)
/// updates even while OBS / Discord / a browser holds `/dev/video10` locked to a fixed canvas.
pub const CanvasScaler = struct {
    gpa: std.mem.Allocator,
    sws_ctx: ?*c.SwsContext = null,
    cached_src_w: u32 = 0,
    cached_src_h: u32 = 0,
    cached_fit_w: u32 = 0,
    cached_fit_h: u32 = 0,
    out_buf: std.ArrayList(u8) = .empty,

    pub fn init(gpa: std.mem.Allocator) CanvasScaler {
        return .{ .gpa = gpa };
    }

    pub fn deinit(self: *CanvasScaler) void {
        if (self.sws_ctx) |ctx| {
            c.sws_freeContext(ctx);
            self.sws_ctx = null;
        }
        self.out_buf.deinit(self.gpa);
    }

    /// Fits a tightly packed YUV420P frame `(src_w, src_h)` into `(dst_w, dst_h)`.
    /// When dimensions already match, returns `src_yuv420` directly with zero copy.
    pub fn fitToCanvas(
        self: *CanvasScaler,
        src_yuv420: []const u8,
        src_w: u32,
        src_h: u32,
        dst_w: u32,
        dst_h: u32,
    ) ScaleError![]const u8 {
        if (src_w == dst_w and src_h == dst_h) {
            return src_yuv420;
        }
        if (src_w < 2 or src_h < 2 or dst_w < 2 or dst_h < 2 or
            (src_w % 2) != 0 or (src_h % 2) != 0 or (dst_w % 2) != 0 or (dst_h % 2) != 0)
        {
            return error.InvalidDimensions;
        }

        const expected_src = yuv.frameByteLen(src_w, src_h);
        if (src_yuv420.len < expected_src) {
            return error.InvalidDimensions;
        }

        const dst_total = yuv.frameByteLen(dst_w, dst_h);
        try self.out_buf.resize(self.gpa, dst_total);

        const rect = computeFitRect(src_w, src_h, dst_w, dst_h);

        const dst_y_len = @as(usize, dst_w) * @as(usize, dst_h);
        const dst_uv_len = dst_y_len / 4;
        const dst_y = self.out_buf.items[0..dst_y_len];
        const dst_u = self.out_buf.items[dst_y_len .. dst_y_len + dst_uv_len];
        const dst_v = self.out_buf.items[dst_y_len + dst_uv_len .. dst_total];

        // Fill broadcast black (Y=16, U=128, V=128) only when letterboxing or pillarboxing.
        if (rect.width != dst_w or rect.height != dst_h) {
            @memset(dst_y, 16);
            @memset(dst_u, 128);
            @memset(dst_v, 128);
        }

        if (self.sws_ctx == null or
            self.cached_src_w != src_w or
            self.cached_src_h != src_h or
            self.cached_fit_w != rect.width or
            self.cached_fit_h != rect.height)
        {
            const new_ctx: *c.SwsContext = @as(?*c.SwsContext, c.sws_getCachedContext(
                self.sws_ctx,
                @intCast(src_w),
                @intCast(src_h),
                c.AV_PIX_FMT_YUV420P,
                @intCast(rect.width),
                @intCast(rect.height),
                c.AV_PIX_FMT_YUV420P,
                c.SWS_BILINEAR,
                null,
                null,
                null,
            )) orelse return error.SwscaleInitFailed;
            self.sws_ctx = new_ctx;
            self.cached_src_w = src_w;
            self.cached_src_h = src_h;
            self.cached_fit_w = rect.width;
            self.cached_fit_h = rect.height;
        }

        const src_y_len = @as(usize, src_w) * @as(usize, src_h);
        const src_uv_len = src_y_len / 4;
        const src_ptrs = [4][*c]const u8{
            src_yuv420.ptr,
            src_yuv420.ptr + src_y_len,
            src_yuv420.ptr + src_y_len + src_uv_len,
            null,
        };
        const src_strides = [4]c_int{
            @intCast(src_w),
            @intCast(src_w / 2),
            @intCast(src_w / 2),
            0,
        };

        const y_off = @as(usize, rect.offset_y) * @as(usize, dst_w) + @as(usize, rect.offset_x);
        const uv_off = @as(usize, rect.offset_y / 2) * @as(usize, dst_w / 2) + @as(usize, rect.offset_x / 2);
        const dst_ptrs = [4][*c]u8{
            dst_y.ptr + y_off,
            dst_u.ptr + uv_off,
            dst_v.ptr + uv_off,
            null,
        };
        const dst_strides = [4]c_int{
            @intCast(dst_w),
            @intCast(dst_w / 2),
            @intCast(dst_w / 2),
            0,
        };

        const out_h = c.sws_scale(
            self.sws_ctx,
            &src_ptrs,
            &src_strides,
            0,
            @intCast(src_h),
            &dst_ptrs,
            &dst_strides,
        );
        if (out_h <= 0) {
            return error.SwscaleConvertFailed;
        }

        return self.out_buf.items;
    }
};

// -----------------------------------------------------------------------------
// Unit tests
// -----------------------------------------------------------------------------

test "computeFitRect handles same-aspect, letterbox, and pillarbox with even alignment" {
    // 720p portrait -> 1080p portrait: exact aspect match -> full frame
    const same = computeFitRect(720, 1280, 1080, 1920);
    try std.testing.expectEqual(FitRect{ .width = 1080, .height = 1920, .offset_x = 0, .offset_y = 0 }, same);

    // 1080p landscape -> 1080p portrait canvas: letterbox top/bottom
    const lb = computeFitRect(1920, 1080, 1080, 1920);
    try std.testing.expectEqual(@as(u32, 1080), lb.width);
    try std.testing.expectEqual(@as(u32, 608), lb.height);
    try std.testing.expectEqual(@as(u32, 0), lb.offset_x);
    try std.testing.expectEqual(@as(u32, 656), lb.offset_y);
    try std.testing.expectEqual(@as(u32, 0), lb.height % 2);
    try std.testing.expectEqual(@as(u32, 0), lb.offset_y % 2);

    // 1080p portrait -> 1080p landscape canvas: pillarbox left/right
    const pb = computeFitRect(1080, 1920, 1920, 1080);
    try std.testing.expectEqual(@as(u32, 608), pb.width);
    try std.testing.expectEqual(@as(u32, 1080), pb.height);
    try std.testing.expectEqual(@as(u32, 656), pb.offset_x);
    try std.testing.expectEqual(@as(u32, 0), pb.offset_y);
    try std.testing.expectEqual(@as(u32, 0), pb.width % 2);
    try std.testing.expectEqual(@as(u32, 0), pb.offset_x % 2);
}

test "CanvasScaler scales and letterboxes YUV420P cleanly via libswscale" {
    const gpa = std.testing.allocator;
    var scaler = CanvasScaler.init(gpa);
    defer scaler.deinit();

    // Constant bright cyan-ish 64x36 source (Y=200, U=180, V=90)
    const src_len = yuv.frameByteLen(64, 36);
    const src = try gpa.alloc(u8, src_len);
    defer gpa.free(src);
    const src_y_len: usize = 64 * 36;
    const src_uv_len: usize = src_y_len / 4;
    @memset(src[0..src_y_len], 200);
    @memset(src[src_y_len .. src_y_len + src_uv_len], 180);
    @memset(src[src_y_len + src_uv_len .. src_len], 90);

    // Fit 64x36 landscape into 36x64 portrait -> letterbox bars top/bottom (Y=16, U=128, V=128)
    const out = try scaler.fitToCanvas(src, 64, 36, 36, 64);
    try std.testing.expectEqual(yuv.frameByteLen(36, 64), out.len);

    // Top row must be broadcast black letterbox bar
    try std.testing.expectEqual(@as(u8, 16), out[0]);
    try std.testing.expectEqual(@as(u8, 128), out[36 * 64]);
    try std.testing.expectEqual(@as(u8, 128), out[36 * 64 + (36 * 64) / 4]);

    // Center pixel must contain scaled source (~200)
    const center_y = out[32 * 36 + 18];
    try std.testing.expect(center_y >= 195 and center_y <= 205);
}
