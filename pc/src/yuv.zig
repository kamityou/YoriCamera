const std = @import("std");
const protocol = @import("protocol.zig");

pub const Rotation = protocol.Rotation;

pub const Dimensions = struct {
    width: u32,
    height: u32,
};

pub const PlaneError = error{
    InvalidDimensions,
    StrideTooSmall,
    BufferTooSmall,
};

pub const Yuv420Planes = struct {
    y: [*]const u8,
    u: [*]const u8,
    v: [*]const u8,
    y_stride: usize,
    u_stride: usize,
    v_stride: usize,
    width: u32,
    height: u32,
};

pub fn rotatedDimensions(width: u32, height: u32, rotation: Rotation) Dimensions {
    return switch (rotation) {
        .deg0, .deg180 => .{ .width = width, .height = height },
        .deg90, .deg270 => .{ .width = height, .height = width },
    };
}

pub fn frameByteLen(width: u32, height: u32) usize {
    const y_len = @as(usize, width) * @as(usize, height);
    return y_len + (y_len / 2);
}

/// Packs (removing any line padding) and applies clockwise `rotation` to a planar YUV420P frame,
/// writing tightly packed YU12 (Y, U, V) planes into `dst`.
pub fn packAndRotate(src: Yuv420Planes, rotation: Rotation, dst: []u8) PlaneError!Dimensions {
    if (src.width < 2 or src.height < 2 or (src.width % 2) != 0 or (src.height % 2) != 0) {
        return error.InvalidDimensions;
    }

    const w: usize = src.width;
    const h: usize = src.height;
    const cw: usize = w / 2;
    const ch: usize = h / 2;

    if (src.y_stride < w or src.u_stride < cw or src.v_stride < cw) {
        return error.StrideTooSmall;
    }

    const out_dims = rotatedDimensions(src.width, src.height, rotation);
    const out_y_len = @as(usize, out_dims.width) * @as(usize, out_dims.height);
    const out_uv_len = out_y_len / 4;
    const total_len = out_y_len + 2 * out_uv_len;

    if (dst.len < total_len) {
        return error.BufferTooSmall;
    }

    const dst_y = dst[0..out_y_len];
    const dst_u = dst[out_y_len .. out_y_len + out_uv_len];
    const dst_v = dst[out_y_len + out_uv_len .. total_len];

    transformPlane(src.y, src.y_stride, w, h, rotation, dst_y);
    transformPlane(src.u, src.u_stride, cw, ch, rotation, dst_u);
    transformPlane(src.v, src.v_stride, cw, ch, rotation, dst_v);

    return out_dims;
}

const tile_size: usize = 16;

fn transformPlane(
    src: [*]const u8,
    src_stride: usize,
    sw: usize,
    sh: usize,
    rotation: Rotation,
    dst: []u8,
) void {
    switch (rotation) {
        .deg0 => {
            if (src_stride == sw) {
                @memcpy(dst[0 .. sw * sh], src[0 .. sw * sh]);
            } else {
                for (0..sh) |y| {
                    const s_row = src[y * src_stride ..][0..sw];
                    const d_row = dst[y * sw ..][0..sw];
                    @memcpy(d_row, s_row);
                }
            }
        },
        .deg180 => {
            for (0..sh) |dy| {
                const sy = sh - 1 - dy;
                const s_row = src[sy * src_stride ..][0..sw];
                const d_row = dst[dy * sw ..][0..sw];
                for (0..sw) |dx| {
                    d_row[dx] = s_row[sw - 1 - dx];
                }
            }
        },
        .deg90 => {
            // Clockwise 90 deg: output dims (ow = sh, oh = sw)
            // dst[dy * sh + dx] = src[(sh - 1 - dx) * src_stride + dy]
            const ow = sh;
            const oh = sw;
            var by: usize = 0;
            while (by < oh) : (by += tile_size) {
                const y_end = @min(by + tile_size, oh);
                var bx: usize = 0;
                while (bx < ow) : (bx += tile_size) {
                    const x_end = @min(bx + tile_size, ow);
                    for (by..y_end) |dy| {
                        const d_row = dst[dy * ow ..];
                        for (bx..x_end) |dx| {
                            const sy = sh - 1 - dx;
                            d_row[dx] = src[sy * src_stride + dy];
                        }
                    }
                }
            }
        },
        .deg270 => {
            // Clockwise 270 deg (90 deg CCW): output dims (ow = sh, oh = sw)
            // dst[dy * sh + dx] = src[dx * src_stride + (sw - 1 - dy)]
            const ow = sh;
            const oh = sw;
            var by: usize = 0;
            while (by < oh) : (by += tile_size) {
                const y_end = @min(by + tile_size, oh);
                var bx: usize = 0;
                while (bx < ow) : (bx += tile_size) {
                    const x_end = @min(bx + tile_size, ow);
                    for (by..y_end) |dy| {
                        const sx = sw - 1 - dy;
                        const d_row = dst[dy * ow ..];
                        for (bx..x_end) |dx| {
                            d_row[dx] = src[dx * src_stride + sx];
                        }
                    }
                }
            }
        },
    }
}

// -----------------------------------------------------------------------------
// Unit tests
// -----------------------------------------------------------------------------

test "packAndRotate handles all 4 rotations with padded strides on 6x4 YUV420P" {
    // 6x4 Y plane with stride 10 (4 bytes padding per row)
    var y_src: [4 * 10]u8 = @splat(0xFF);
    for (0..4) |y| {
        for (0..6) |x| {
            y_src[y * 10 + x] = @intCast(y * 10 + x);
        }
    }
    // 3x2 U plane with stride 5
    var u_src: [2 * 5]u8 = @splat(0xEE);
    const u_vals = [2][3]u8{
        .{ 1, 2, 3 },
        .{ 4, 5, 6 },
    };
    for (0..2) |y| {
        for (0..3) |x| u_src[y * 5 + x] = u_vals[y][x];
    }
    // 3x2 V plane with stride 7
    var v_src: [2 * 7]u8 = @splat(0xDD);
    const v_vals = [2][3]u8{
        .{ 11, 12, 13 },
        .{ 14, 15, 16 },
    };
    for (0..2) |y| {
        for (0..3) |x| v_src[y * 7 + x] = v_vals[y][x];
    }

    const src: Yuv420Planes = .{
        .y = &y_src,
        .u = &u_src,
        .v = &v_src,
        .y_stride = 10,
        .u_stride = 5,
        .v_stride = 7,
        .width = 6,
        .height = 4,
    };

    var out: [frameByteLen(6, 4)]u8 = undefined;

    // 0 deg: 6x4
    {
        const d = try packAndRotate(src, .deg0, &out);
        try std.testing.expectEqual(Dimensions{ .width = 6, .height = 4 }, d);
        try std.testing.expectEqual(@as(u8, 0), out[0]);
        try std.testing.expectEqual(@as(u8, 35), out[23]); // y=3, x=5 -> 35
        try std.testing.expectEqualSlices(u8, &.{ 1, 2, 3, 4, 5, 6 }, out[24..30]);
        try std.testing.expectEqualSlices(u8, &.{ 11, 12, 13, 14, 15, 16 }, out[30..36]);
    }

    // 90 deg CW: 4x6
    // U (3x2) -> 2x3:
    //   [4, 1]
    //   [5, 2]
    //   [6, 3]
    {
        const d = try packAndRotate(src, .deg90, &out);
        try std.testing.expectEqual(Dimensions{ .width = 4, .height = 6 }, d);
        try std.testing.expectEqual(@as(u8, 30), out[0]); // (sx=0, sy=3)
        try std.testing.expectEqual(@as(u8, 0), out[3]); // (sx=0, sy=0)
        try std.testing.expectEqual(@as(u8, 35), out[5 * 4 + 0]); // (sx=5, sy=3)
        try std.testing.expectEqual(@as(u8, 5), out[5 * 4 + 3]); // (sx=5, sy=0)
        try std.testing.expectEqualSlices(u8, &.{ 4, 1, 5, 2, 6, 3 }, out[24..30]);
        try std.testing.expectEqualSlices(u8, &.{ 14, 11, 15, 12, 16, 13 }, out[30..36]);
    }

    // 180 deg: 6x4
    // U -> [6, 5, 4, 3, 2, 1]
    {
        const d = try packAndRotate(src, .deg180, &out);
        try std.testing.expectEqual(Dimensions{ .width = 6, .height = 4 }, d);
        try std.testing.expectEqual(@as(u8, 35), out[0]);
        try std.testing.expectEqual(@as(u8, 0), out[23]);
        try std.testing.expectEqualSlices(u8, &.{ 6, 5, 4, 3, 2, 1 }, out[24..30]);
        try std.testing.expectEqualSlices(u8, &.{ 16, 15, 14, 13, 12, 11 }, out[30..36]);
    }

    // 270 deg CW (90 CCW): 4x6
    // U (3x2) -> 2x3:
    //   [3, 6]
    //   [2, 5]
    //   [1, 4]
    {
        const d = try packAndRotate(src, .deg270, &out);
        try std.testing.expectEqual(Dimensions{ .width = 4, .height = 6 }, d);
        try std.testing.expectEqual(@as(u8, 5), out[0]); // (sx=5, sy=0)
        try std.testing.expectEqual(@as(u8, 35), out[3]); // (sx=5, sy=3)
        try std.testing.expectEqual(@as(u8, 0), out[5 * 4 + 0]); // (sx=0, sy=0)
        try std.testing.expectEqual(@as(u8, 30), out[5 * 4 + 3]); // (sx=0, sy=3)
        try std.testing.expectEqualSlices(u8, &.{ 3, 6, 2, 5, 1, 4 }, out[24..30]);
        try std.testing.expectEqualSlices(u8, &.{ 13, 16, 12, 15, 11, 14 }, out[30..36]);
    }
}

test "tiled rotation group identities on non-tile-aligned 34x20 frame" {
    const gpa = std.testing.allocator;
    const w: u32 = 34;
    const h: u32 = 20;
    const total = frameByteLen(w, h);

    const orig = try gpa.alloc(u8, total);
    defer gpa.free(orig);
    for (orig, 0..) |*b, idx| {
        b.* = @truncate((idx * 37 + 13) & 0xFF);
    }

    const tmp1 = try gpa.alloc(u8, total);
    defer gpa.free(tmp1);
    const tmp2 = try gpa.alloc(u8, total);
    defer gpa.free(tmp2);

    const makePlanes = struct {
        fn f(buf: []const u8, pw: u32, ph: u32) Yuv420Planes {
            const y_len = @as(usize, pw) * @as(usize, ph);
            const uv_len = y_len / 4;
            return .{
                .y = buf.ptr,
                .u = buf.ptr + y_len,
                .v = buf.ptr + y_len + uv_len,
                .y_stride = pw,
                .u_stride = pw / 2,
                .v_stride = pw / 2,
                .width = pw,
                .height = ph,
            };
        }
    }.f;

    // 90 CW then 270 CW == identity
    const d90 = try packAndRotate(makePlanes(orig, w, h), .deg90, tmp1);
    try std.testing.expectEqual(Dimensions{ .width = h, .height = w }, d90);
    const d_back = try packAndRotate(makePlanes(tmp1, d90.width, d90.height), .deg270, tmp2);
    try std.testing.expectEqual(Dimensions{ .width = w, .height = h }, d_back);
    try std.testing.expectEqualSlices(u8, orig, tmp2);

    // 90 CW twice == 180
    const d90_2 = try packAndRotate(makePlanes(tmp1, d90.width, d90.height), .deg90, tmp2);
    try std.testing.expectEqual(Dimensions{ .width = w, .height = h }, d90_2);
    const tmp180 = try gpa.alloc(u8, total);
    defer gpa.free(tmp180);
    _ = try packAndRotate(makePlanes(orig, w, h), .deg180, tmp180);
    try std.testing.expectEqualSlices(u8, tmp180, tmp2);
}

test "packAndRotate rejects invalid dimensions, stride, and buffer size" {
    var buf: [64]u8 = @splat(0);
    const odd: Yuv420Planes = .{
        .y = &buf,
        .u = &buf,
        .v = &buf,
        .y_stride = 3,
        .u_stride = 2,
        .v_stride = 2,
        .width = 3,
        .height = 4,
    };
    try std.testing.expectError(error.InvalidDimensions, packAndRotate(odd, .deg0, &buf));

    const small_stride: Yuv420Planes = .{
        .y = &buf,
        .u = &buf,
        .v = &buf,
        .y_stride = 2,
        .u_stride = 2,
        .v_stride = 2,
        .width = 4,
        .height = 4,
    };
    try std.testing.expectError(error.StrideTooSmall, packAndRotate(small_stride, .deg0, &buf));

    const valid: Yuv420Planes = .{
        .y = &buf,
        .u = &buf,
        .v = &buf,
        .y_stride = 4,
        .u_stride = 2,
        .v_stride = 2,
        .width = 4,
        .height = 4,
    };
    var tiny: [10]u8 = undefined;
    try std.testing.expectError(error.BufferTooSmall, packAndRotate(valid, .deg0, &tiny));
}
