const std = @import("std");
const protocol = @import("protocol.zig");

pub const Dimensions = struct {
    width: u32,
    height: u32,

    pub fn byteSize(self: Dimensions) usize {
        return @as(usize, self.width) * @as(usize, self.height) * 3 / 2;
    }
};

pub fn rotatedDimensions(width: u32, height: u32, rotation: protocol.Rotation) Dimensions {
    return switch (rotation) {
        .deg0, .deg180 => .{ .width = width, .height = height },
        .deg90, .deg270 => .{ .width = height, .height = width },
    };
}

/// Rotate packed NV12 (Y plane followed by interleaved U,V plane) clockwise by 0/90/180/270 deg.
/// `src_w` and `src_h` must be even and >= 2.
pub fn rotateNv12(
    src: []const u8,
    src_w: u32,
    src_h: u32,
    rotation: protocol.Rotation,
    dst: []u8,
) Dimensions {
    const out = rotatedDimensions(src_w, src_h, rotation);
    const sw: usize = src_w;
    const sh: usize = src_h;
    const dw: usize = out.width;
    const dh: usize = out.height;

    const src_y = src[0 .. sw * sh];
    const src_uv = src[sw * sh .. sw * sh + sw * (sh / 2)];
    const dst_y = dst[0 .. dw * dh];
    const dst_uv = dst[dw * dh .. dw * dh + dw * (dh / 2)];

    switch (rotation) {
        .deg0 => {
            @memcpy(dst[0 .. sw * sh * 3 / 2], src[0 .. sw * sh * 3 / 2]);
        },
        .deg90 => {
            // (x, y) -> (sh - 1 - y, x)
            for (0..sh) |y| {
                const srow = src_y[y * sw ..][0..sw];
                const dx = sh - 1 - y;
                for (0..sw) |x| {
                    dst_y[x * dw + dx] = srow[x];
                }
            }
            const cuv_sw = sw / 2;
            const cuv_sh = sh / 2;
            const cuv_dw = dw / 2;
            for (0..cuv_sh) |cy| {
                const srow = src_uv[cy * sw ..][0..sw];
                const dcx = cuv_sh - 1 - cy;
                for (0..cuv_sw) |cx| {
                    const dst_idx = (cx * cuv_dw + dcx) * 2;
                    dst_uv[dst_idx] = srow[cx * 2];
                    dst_uv[dst_idx + 1] = srow[cx * 2 + 1];
                }
            }
        },
        .deg180 => {
            // (x, y) -> (sw - 1 - x, sh - 1 - y)
            for (0..sh) |y| {
                const srow = src_y[y * sw ..][0..sw];
                const drow = dst_y[(sh - 1 - y) * dw ..][0..dw];
                for (0..sw) |x| {
                    drow[sw - 1 - x] = srow[x];
                }
            }
            const cuv_sw = sw / 2;
            const cuv_sh = sh / 2;
            for (0..cuv_sh) |cy| {
                const srow = src_uv[cy * sw ..][0..sw];
                const drow = dst_uv[(cuv_sh - 1 - cy) * dw ..][0..dw];
                for (0..cuv_sw) |cx| {
                    const dcx = cuv_sw - 1 - cx;
                    drow[dcx * 2] = srow[cx * 2];
                    drow[dcx * 2 + 1] = srow[cx * 2 + 1];
                }
            }
        },
        .deg270 => {
            // (x, y) -> (y, sw - 1 - x)
            for (0..sh) |y| {
                const srow = src_y[y * sw ..][0..sw];
                for (0..sw) |x| {
                    const dy = sw - 1 - x;
                    dst_y[dy * dw + y] = srow[x];
                }
            }
            const cuv_sw = sw / 2;
            const cuv_sh = sh / 2;
            const cuv_dw = dw / 2;
            for (0..cuv_sh) |cy| {
                const srow = src_uv[cy * sw ..][0..sw];
                for (0..cuv_sw) |cx| {
                    const dcy = cuv_sw - 1 - cx;
                    const dst_idx = (dcy * cuv_dw + cy) * 2;
                    dst_uv[dst_idx] = srow[cx * 2];
                    dst_uv[dst_idx + 1] = srow[cx * 2 + 1];
                }
            }
        },
    }

    return out;
}

pub const FitRect = struct {
    x: u32,
    y: u32,
    width: u32,
    height: u32,
};

/// Compute aspect-preserving, even-aligned fit rectangle inside canvas (canvas_w x canvas_h).
pub fn computeFitRect(src_w: u32, src_h: u32, canvas_w: u32, canvas_h: u32) FitRect {
    const lhs: u64 = @as(u64, src_w) * @as(u64, canvas_h);
    const rhs: u64 = @as(u64, canvas_w) * @as(u64, src_h);

    var fit_w: u32 = canvas_w;
    var fit_h: u32 = canvas_h;
    if (lhs > rhs) {
        fit_w = canvas_w;
        fit_h = @intCast((@as(u64, canvas_w) * @as(u64, src_h)) / @as(u64, src_w));
    } else if (lhs < rhs) {
        fit_h = canvas_h;
        fit_w = @intCast((@as(u64, canvas_h) * @as(u64, src_w)) / @as(u64, src_h));
    }

    fit_w &= ~@as(u32, 1);
    fit_h &= ~@as(u32, 1);
    if (fit_w < 2) fit_w = 2;
    if (fit_h < 2) fit_h = 2;
    if (fit_w > canvas_w) fit_w = canvas_w & ~@as(u32, 1);
    if (fit_h > canvas_h) fit_h = canvas_h & ~@as(u32, 1);

    const off_x = ((canvas_w - fit_w) / 2) & ~@as(u32, 1);
    const off_y = ((canvas_h - fit_h) / 2) & ~@as(u32, 1);
    return .{ .x = off_x, .y = off_y, .width = fit_w, .height = fit_h };
}

/// Scale packed NV12 (src_w x src_h) into a fixed canvas (canvas_w x canvas_h)
/// with broadcast-black (Y=16, UV=128) letterbox/pillarbox bars and bilinear Y interpolation.
pub fn fitNv12ToCanvas(
    src: []const u8,
    src_w: u32,
    src_h: u32,
    dst: []u8,
    canvas_w: u32,
    canvas_h: u32,
) void {
    const cw: usize = canvas_w;
    const ch: usize = canvas_h;
    const sw: usize = src_w;
    const sh: usize = src_h;

    if (src_w == canvas_w and src_h == canvas_h) {
        @memcpy(dst[0 .. cw * ch * 3 / 2], src[0 .. cw * ch * 3 / 2]);
        return;
    }

    const dst_y = dst[0 .. cw * ch];
    const dst_uv = dst[cw * ch .. cw * ch + cw * (ch / 2)];
    @memset(dst_y, 16);
    @memset(dst_uv, 128);

    const fit = computeFitRect(src_w, src_h, canvas_w, canvas_h);
    const fw: usize = fit.width;
    const fh: usize = fit.height;
    const ox: usize = fit.x;
    const oy: usize = fit.y;

    const src_y = src[0 .. sw * sh];
    const src_uv = src[sw * sh .. sw * sh + sw * (sh / 2)];

    // Bilinear fixed-point (16.16) scaling for Y plane (crisp text/edges on 720p -> 1080p!)
    const step_x: u32 = if (fw > 1) @intCast(((@as(u64, sw - 1) << 16)) / @as(u64, fw - 1)) else 0;
    const step_y: u32 = if (fh > 1) @intCast(((@as(u64, sh - 1) << 16)) / @as(u64, fh - 1)) else 0;

    var sy_fp: u32 = 0;
    for (0..fh) |dy| {
        const sy0: usize = sy_fp >> 16;
        const sy1: usize = @min(sy0 + 1, sh - 1);
        const fy: u32 = (sy_fp >> 8) & 0xFF;
        const iy: u32 = 256 - fy;
        const row0 = src_y[sy0 * sw ..][0..sw];
        const row1 = src_y[sy1 * sw ..][0..sw];
        const drow = dst_y[(oy + dy) * cw + ox ..][0..fw];

        var sx_fp: u32 = 0;
        for (0..fw) |dx| {
            const sx0: usize = sx_fp >> 16;
            const sx1: usize = @min(sx0 + 1, sw - 1);
            const fx: u32 = (sx_fp >> 8) & 0xFF;
            const ix: u32 = 256 - fx;

            const top = @as(u32, row0[sx0]) * ix + @as(u32, row0[sx1]) * fx;
            const bot = @as(u32, row1[sx0]) * ix + @as(u32, row1[sx1]) * fx;
            drow[dx] = @intCast((top * iy + bot * fy + 32768) >> 16);
            sx_fp += step_x;
        }
        sy_fp += step_y;
    }

    // Fast bilinear scaling for UV plane (preserving interleaved U,V pairs)
    const cuv_sw = sw / 2;
    const cuv_sh = sh / 2;
    const cuv_fw = fw / 2;
    const cuv_fh = fh / 2;
    const c_step_x: u32 = if (cuv_fw > 1) @intCast(((@as(u64, cuv_sw - 1) << 16)) / @as(u64, cuv_fw - 1)) else 0;
    const c_step_y: u32 = if (cuv_fh > 1) @intCast(((@as(u64, cuv_sh - 1) << 16)) / @as(u64, cuv_fh - 1)) else 0;

    var csy_fp: u32 = 0;
    for (0..cuv_fh) |dy| {
        const sy0: usize = csy_fp >> 16;
        const sy1: usize = @min(sy0 + 1, cuv_sh - 1);
        const fy: u32 = (csy_fp >> 8) & 0xFF;
        const iy: u32 = 256 - fy;
        const row0 = src_uv[sy0 * sw ..][0..sw];
        const row1 = src_uv[sy1 * sw ..][0..sw];
        const drow = dst_uv[(oy / 2 + dy) * cw + ox ..][0..fw];

        var csx_fp: u32 = 0;
        for (0..cuv_fw) |dx| {
            const sx0: usize = csx_fp >> 16;
            const sx1: usize = @min(sx0 + 1, cuv_sw - 1);
            const fx: u32 = (csx_fp >> 8) & 0xFF;
            const ix: u32 = 256 - fx;

            const u_top = @as(u32, row0[sx0 * 2]) * ix + @as(u32, row0[sx1 * 2]) * fx;
            const u_bot = @as(u32, row1[sx0 * 2]) * ix + @as(u32, row1[sx1 * 2]) * fx;
            const v_top = @as(u32, row0[sx0 * 2 + 1]) * ix + @as(u32, row0[sx1 * 2 + 1]) * fx;
            const v_bot = @as(u32, row1[sx0 * 2 + 1]) * ix + @as(u32, row1[sx1 * 2 + 1]) * fx;

            drow[dx * 2] = @intCast((u_top * iy + u_bot * fy + 32768) >> 16);
            drow[dx * 2 + 1] = @intCast((v_top * iy + v_bot * fy + 32768) >> 16);
            csx_fp += c_step_x;
        }
        csy_fp += c_step_y;
    }
}

test "rotateNv12 preserves Y and interleaved UV pairs for 90, 180, 270" {
    // 4x2 NV12 frame:
    // Y: [ 1,  2,  3,  4 ]
    //    [ 5,  6,  7,  8 ]
    // UV (2x1 chroma pairs): [(10,20), (30,40)]
    const src = [_]u8{
        1, 2, 3, 4,
        5, 6, 7, 8,
        10, 20, 30, 40,
    };

    // 90 deg CW -> 2x4:
    // Y: [5,1], [6,2], [7,3], [8,4]
    // UV (1x2 chroma pairs): [(10,20)], [(30,40)]
    var dst90: [12]u8 = undefined;
    const dim90 = rotateNv12(&src, 4, 2, .deg90, &dst90);
    try std.testing.expectEqual(@as(u32, 2), dim90.width);
    try std.testing.expectEqual(@as(u32, 4), dim90.height);
    try std.testing.expectEqualSlices(u8, &.{ 5, 1, 6, 2, 7, 3, 8, 4, 10, 20, 30, 40 }, &dst90);

    // 180 deg -> 4x2:
    // Y: [8,7,6,5], [4,3,2,1]
    // UV: [(30,40), (10,20)]
    var dst180: [12]u8 = undefined;
    const dim180 = rotateNv12(&src, 4, 2, .deg180, &dst180);
    try std.testing.expectEqual(@as(u32, 4), dim180.width);
    try std.testing.expectEqual(@as(u32, 2), dim180.height);
    try std.testing.expectEqualSlices(u8, &.{ 8, 7, 6, 5, 4, 3, 2, 1, 30, 40, 10, 20 }, &dst180);

    // 270 deg CW -> 2x4:
    // Y: [4,8], [3,7], [2,6], [1,5]
    // UV: [(30,40)], [(10,20)]
    var dst270: [12]u8 = undefined;
    const dim270 = rotateNv12(&src, 4, 2, .deg270, &dst270);
    try std.testing.expectEqual(@as(u32, 2), dim270.width);
    try std.testing.expectEqual(@as(u32, 4), dim270.height);
    try std.testing.expectEqualSlices(u8, &.{ 4, 8, 3, 7, 2, 6, 1, 5, 30, 40, 10, 20 }, &dst270);
}

test "computeFitRect pillarboxes portrait 1080x1920 into 1920x1080 landscape canvas" {
    const r = computeFitRect(1080, 1920, 1920, 1080);
    try std.testing.expectEqual(@as(u32, 1080), r.height);
    try std.testing.expectEqual(@as(u32, 606), r.width);
    try std.testing.expectEqual(@as(u32, 0), r.y);
    try std.testing.expectEqual(@as(u32, 656), r.x);
    try std.testing.expectEqual(@as(u32, 0), r.width % 2);
    try std.testing.expectEqual(@as(u32, 0), r.x % 2);
}

test "fitNv12ToCanvas fills pillarbox bars with broadcast black and scales content cleanly" {
    // 2x4 portrait uniform frame (Y=200, U=90, V=170) into 4x4 canvas -> fit 2x4 centered at x=0 or x=1 (even -> x=0? wait: (4-2)/2 = 1 -> even-aligned 0, let's use 8x4 canvas so off_x=2!)
    var src: [2 * 4 * 3 / 2]u8 = undefined;
    @memset(src[0..8], 200);
    src[8] = 90;
    src[9] = 170;
    src[10] = 90;
    src[11] = 170;

    var dst: [8 * 4 * 3 / 2]u8 = undefined;
    fitNv12ToCanvas(&src, 2, 4, &dst, 8, 4);

    // Left bar (x=0, y=0) should be Y=16, UV=(128,128)
    try std.testing.expectEqual(@as(u8, 16), dst[0]);
    try std.testing.expectEqual(@as(u8, 128), dst[32]);
    try std.testing.expectEqual(@as(u8, 128), dst[33]);

    // Centered video (x=2, y=0) should be Y=200, UV=(90,170)
    try std.testing.expectEqual(@as(u8, 200), dst[2]);
    try std.testing.expectEqual(@as(u8, 90), dst[32 + 2]);
    try std.testing.expectEqual(@as(u8, 170), dst[32 + 3]);
}
