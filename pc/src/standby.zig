const std = @import("std");

/// Generates and caches a YoriCamera branded standby screen in tightly packed YUV420P (I420).
/// Matches the Windows `win/src/standby_logo.h` design (Carbon Dark vignette + precision lens
/// emblem + Electric Blue core/pip + "YORICAMERA" / "WAITING FOR USB CAMERA").
pub const StandbyCache = struct {
    gpa: std.mem.Allocator,
    width: u32 = 0,
    height: u32 = 0,
    i420: []u8 = &.{},

    pub fn init(gpa: std.mem.Allocator) StandbyCache {
        return .{ .gpa = gpa };
    }

    pub fn deinit(self: *StandbyCache) void {
        if (self.i420.len > 0) {
            self.gpa.free(self.i420);
            self.i420 = &.{};
        }
        self.width = 0;
        self.height = 0;
    }

    pub fn getFrame(self: *StandbyCache, width: u32, height: u32) ![]const u8 {
        if (self.width == width and self.height == height and self.i420.len > 0) {
            return self.i420;
        }
        const frame = try renderStandbyI420(self.gpa, width, height);
        if (self.i420.len > 0) self.gpa.free(self.i420);
        self.i420 = frame;
        self.width = width;
        self.height = height;
        return self.i420;
    }
};

const Glyph5x7 = struct {
    ch: u8,
    rows: [7]u8,
};

const glyphs = [_]Glyph5x7{
    .{ .ch = 'A', .rows = .{ 0x0E, 0x11, 0x11, 0x1F, 0x11, 0x11, 0x11 } },
    .{ .ch = 'B', .rows = .{ 0x1E, 0x11, 0x11, 0x1E, 0x11, 0x11, 0x1E } },
    .{ .ch = 'C', .rows = .{ 0x0E, 0x11, 0x10, 0x10, 0x10, 0x11, 0x0E } },
    .{ .ch = 'E', .rows = .{ 0x1F, 0x10, 0x10, 0x1E, 0x10, 0x10, 0x1F } },
    .{ .ch = 'F', .rows = .{ 0x1F, 0x10, 0x10, 0x1E, 0x10, 0x10, 0x10 } },
    .{ .ch = 'G', .rows = .{ 0x0E, 0x11, 0x10, 0x17, 0x11, 0x11, 0x0F } },
    .{ .ch = 'I', .rows = .{ 0x0E, 0x04, 0x04, 0x04, 0x04, 0x04, 0x0E } },
    .{ .ch = 'M', .rows = .{ 0x11, 0x1B, 0x15, 0x15, 0x11, 0x11, 0x11 } },
    .{ .ch = 'N', .rows = .{ 0x11, 0x19, 0x15, 0x13, 0x11, 0x11, 0x11 } },
    .{ .ch = 'O', .rows = .{ 0x0E, 0x11, 0x11, 0x11, 0x11, 0x11, 0x0E } },
    .{ .ch = 'R', .rows = .{ 0x1E, 0x11, 0x11, 0x1E, 0x14, 0x12, 0x11 } },
    .{ .ch = 'S', .rows = .{ 0x0F, 0x10, 0x10, 0x0E, 0x01, 0x01, 0x1E } },
    .{ .ch = 'T', .rows = .{ 0x1F, 0x04, 0x04, 0x04, 0x04, 0x04, 0x04 } },
    .{ .ch = 'U', .rows = .{ 0x11, 0x11, 0x11, 0x11, 0x11, 0x11, 0x0E } },
    .{ .ch = 'W', .rows = .{ 0x11, 0x11, 0x11, 0x15, 0x15, 0x1B, 0x11 } },
    .{ .ch = 'Y', .rows = .{ 0x11, 0x11, 0x0A, 0x04, 0x04, 0x04, 0x04 } },
    .{ .ch = ' ', .rows = .{ 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00 } },
};

fn findGlyph(ch: u8) ?[7]u8 {
    for (glyphs) |g| {
        if (g.ch == ch) return g.rows;
    }
    return null;
}

inline fn clamp01(v: f32) f32 {
    return std.math.clamp(v, 0.0, 1.0);
}

inline fn clampU8(v: i32) u8 {
    return @intCast(std.math.clamp(v, 0, 255));
}

inline fn blendRgb(r: *f32, g: *f32, b: *f32, sr: f32, sg: f32, sb: f32, a: f32) void {
    const sa = clamp01(a);
    if (sa <= 0.0) return;
    r.* = r.* * (1.0 - sa) + sr * sa;
    g.* = g.* * (1.0 - sa) + sg * sa;
    b.* = b.* * (1.0 - sa) + sb * sa;
}

fn drawTextRgb(
    rgb: []u8,
    w: u32,
    h: u32,
    text: []const u8,
    center_y: f32,
    scale: i32,
    gap: i32,
    cr: u8,
    cg: u8,
    cb: u8,
) void {
    if (text.len == 0 or scale < 1) return;
    const glyph_w = 5 * scale;
    const glyph_h = 7 * scale;
    const step = glyph_w + gap;
    const total_w: i32 = @as(i32, @intCast(text.len)) * step - gap;
    const start_x: i32 = @divTrunc(@as(i32, @intCast(w)) - total_w, 2);
    const start_y: i32 = @intFromFloat(center_y - @as(f32, @floatFromInt(glyph_h)) * 0.5);

    for (text, 0..) |ch, i| {
        const rows = findGlyph(ch) orelse continue;
        const gx = start_x + @as(i32, @intCast(i)) * step;
        for (rows, 0..) |bits, ry| {
            var rx: usize = 0;
            while (rx < 5) : (rx += 1) {
                const shift: u3 = @intCast(4 - rx);
                if ((bits & (@as(u8, 1) << shift)) == 0) continue;
                const px0 = gx + @as(i32, @intCast(rx)) * scale;
                const py0 = start_y + @as(i32, @intCast(ry)) * scale;
                var dy: i32 = 0;
                while (dy < scale) : (dy += 1) {
                    const py = py0 + dy;
                    if (py < 0 or py >= @as(i32, @intCast(h))) continue;
                    const row_off: usize = @as(usize, @intCast(py)) * @as(usize, w) * 3;
                    var dx: i32 = 0;
                    while (dx < scale) : (dx += 1) {
                        const px = px0 + dx;
                        if (px < 0 or px >= @as(i32, @intCast(w))) continue;
                        const off = row_off + @as(usize, @intCast(px)) * 3;
                        rgb[off + 0] = cr;
                        rgb[off + 1] = cg;
                        rgb[off + 2] = cb;
                    }
                }
            }
        }
    }
}

pub fn renderStandbyI420(gpa: std.mem.Allocator, width: u32, height: u32) ![]u8 {
    std.debug.assert(width >= 2 and height >= 2 and (width & 1) == 0 and (height & 1) == 0);
    const w_usize: usize = width;
    const h_usize: usize = height;
    const rgb = try gpa.alloc(u8, w_usize * h_usize * 3);
    defer gpa.free(rgb);

    const wf: f32 = @floatFromInt(width);
    const hf: f32 = @floatFromInt(height);
    const min_dim = @min(wf, hf);
    const cx = wf * 0.5;
    const cy = hf * 0.42;
    const emblem_s = min_dim * 0.30;

    const tile_r = 0.46 * emblem_s;
    const outer_r = 0.295 * emblem_s;
    const outer_half_w = 0.025 * emblem_s;
    const inner_r = 0.172 * emblem_s;
    const inner_half_w = 0.0155 * emblem_s;
    const core_r = 0.078 * emblem_s;
    const pip_x = cx + 0.255 * emblem_s;
    const pip_y = cy - 0.255 * emblem_s;
    const pip_r = 0.043 * emblem_s;
    const vignette_r = @max(wf, hf) * 0.62;

    var y: u32 = 0;
    while (y < height) : (y += 1) {
        const py: f32 = @as(f32, @floatFromInt(y)) + 0.5;
        const dy = py - cy;
        const vdy = py - hf * 0.5;
        const row_off = @as(usize, y) * w_usize * 3;
        var x: u32 = 0;
        while (x < width) : (x += 1) {
            const px: f32 = @as(f32, @floatFromInt(x)) + 0.5;
            const dx = px - cx;
            const vdx = px - cx;

            const vdist = @sqrt(vdx * vdx + vdy * vdy) / vignette_r;
            const vig = clamp01(1.0 - vdist * vdist * 0.45);
            var r: f32 = 20.0 + 11.0 * vig;
            var g: f32 = 23.0 + 13.0 * vig;
            var b: f32 = 29.0 + 16.0 * vig;

            const dist = @sqrt(dx * dx + dy * dy);
            if (dist < tile_r + 4.0) {
                const a_tile = clamp01(0.5 - (dist - tile_r));
                if (a_tile > 0.0) {
                    blendRgb(&r, &g, &b, 27.0, 31.0, 40.0, a_tile);
                    const a_rim = clamp01(0.5 - (@abs(dist - tile_r) - 0.9));
                    if (a_rim > 0.0) {
                        blendRgb(&r, &g, &b, 58.0, 65.0, 80.0, a_rim * 0.85);
                    }
                }

                const a_outer = clamp01(0.5 - (@abs(dist - outer_r) - outer_half_w));
                if (a_outer > 0.0) {
                    blendRgb(&r, &g, &b, 255.0, 255.0, 255.0, a_outer);
                }

                const a_inner = clamp01(0.5 - (@abs(dist - inner_r) - inner_half_w));
                if (a_inner > 0.0) {
                    blendRgb(&r, &g, &b, 208.0, 209.0, 210.0, a_inner);
                }

                const a_core = clamp01(0.5 - (dist - core_r));
                if (a_core > 0.0) {
                    const hdx = dx + core_r * 0.35;
                    const hdy = dy + core_r * 0.35;
                    const sheen = clamp01(1.0 - @sqrt(hdx * hdx + hdy * hdy) / (core_r * 1.15));
                    blendRgb(
                        &r,
                        &g,
                        &b,
                        62.0 + 45.0 * sheen,
                        106.0 + 41.0 * sheen,
                        225.0 + 30.0 * sheen,
                        a_core,
                    );
                }

                const pdx = px - pip_x;
                const pdy = py - pip_y;
                const a_pip = clamp01(0.5 - (@sqrt(pdx * pdx + pdy * pdy) - pip_r));
                if (a_pip > 0.0) {
                    blendRgb(&r, &g, &b, 62.0, 106.0, 225.0, a_pip);
                }
            }

            const off = row_off + @as(usize, x) * 3;
            rgb[off + 0] = clampU8(@intFromFloat(r + 0.5));
            rgb[off + 1] = clampU8(@intFromFloat(g + 0.5));
            rgb[off + 2] = clampU8(@intFromFloat(b + 0.5));
        }
    }

    const title_scale: i32 = @max(@as(i32, @intFromFloat(min_dim / 180.0 + 0.5)), 2);
    drawTextRgb(rgb, width, height, "YORICAMERA", hf * 0.65, title_scale, title_scale * 3, 244, 245, 247);

    const sub_scale: i32 = @max(@as(i32, @intFromFloat(min_dim / 360.0 + 0.5)), 1);
    drawTextRgb(rgb, width, height, "WAITING FOR USB CAMERA", hf * 0.73, sub_scale, sub_scale * 2, 142, 147, 156);

    const y_len = w_usize * h_usize;
    const uv_len = y_len / 4;
    const out = try gpa.alloc(u8, y_len + uv_len * 2);
    const y_plane = out[0..y_len];
    const u_plane = out[y_len .. y_len + uv_len];
    const v_plane = out[y_len + uv_len ..];

    for (0..h_usize) |row| {
        const src_row = rgb[row * w_usize * 3 .. (row + 1) * w_usize * 3];
        const y_row = y_plane[row * w_usize .. (row + 1) * w_usize];
        for (0..w_usize) |col| {
            const cr: i32 = src_row[col * 3 + 0];
            const cg: i32 = src_row[col * 3 + 1];
            const cb: i32 = src_row[col * 3 + 2];
            y_row[col] = clampU8(16 + ((66 * cr + 129 * cg + 25 * cb + 128) >> 8));
        }
    }

    const half_w = w_usize / 2;
    const half_h = h_usize / 2;
    for (0..half_h) |hy| {
        const r0 = rgb[(hy * 2) * w_usize * 3 ..];
        const r1 = rgb[(hy * 2 + 1) * w_usize * 3 ..];
        for (0..half_w) |hx| {
            const x0 = hx * 2;
            const x1 = x0 + 1;
            const cr: i32 = (@as(i32, r0[x0 * 3 + 0]) + @as(i32, r0[x1 * 3 + 0]) + @as(i32, r1[x0 * 3 + 0]) + @as(i32, r1[x1 * 3 + 0]) + 2) >> 2;
            const cg: i32 = (@as(i32, r0[x0 * 3 + 1]) + @as(i32, r0[x1 * 3 + 1]) + @as(i32, r1[x0 * 3 + 1]) + @as(i32, r1[x1 * 3 + 1]) + 2) >> 2;
            const cb: i32 = (@as(i32, r0[x0 * 3 + 2]) + @as(i32, r0[x1 * 3 + 2]) + @as(i32, r1[x0 * 3 + 2]) + @as(i32, r1[x1 * 3 + 2]) + 2) >> 2;
            const u = 128 + ((-38 * cr - 74 * cg + 112 * cb + 128) >> 8);
            const v = 128 + ((112 * cr - 94 * cg - 18 * cb + 128) >> 8);
            u_plane[hy * half_w + hx] = clampU8(u);
            v_plane[hy * half_w + hx] = clampU8(v);
        }
    }

    return out;
}

test "standby logo renders valid non-uniform I420 frame" {
    var cache = StandbyCache.init(std.testing.allocator);
    defer cache.deinit();

    const w: u32 = 320;
    const h: u32 = 180;
    const frame = try cache.getFrame(w, h);
    try std.testing.expectEqual(@as(usize, w * h * 3 / 2), frame.len);

    // Corner should be dark Carbon Dark background
    try std.testing.expect(frame[0] < 50);

    // Should contain bright white pixels from outer lens ring & wordmark
    var max_y: u8 = 0;
    for (frame[0 .. w * h]) |yv| {
        if (yv > max_y) max_y = yv;
    }
    try std.testing.expect(max_y > 200);

    // Second call returns cached slice without reallocating
    const frame2 = try cache.getFrame(w, h);
    try std.testing.expectEqual(frame.ptr, frame2.ptr);
}
