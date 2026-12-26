const std = @import("std");
const cli = @import("cli.zig");
const protocol = @import("protocol.zig");
const nv12 = @import("nv12.zig");

const YoriWinRuntime = opaque {};
const YoriH264Decoder = opaque {};

const YoriDecodedFrame = extern struct {
    nv12_data: ?[*]const u8,
    width: u32,
    height: u32,
    pts_us: i64,
};

extern "c" fn yori_win_global_init() i32;
extern "c" fn yori_win_global_shutdown() void;
extern "c" fn yori_win_stop_requested() i32;
extern "c" fn yori_win_sleep_ms(ms: u32) void;

extern "c" fn yori_win_runtime_start(
    friendly_name_utf8: [*:0]const u8,
    all_users: i32,
    err_buf: [*]u8,
    err_buf_len: usize,
) ?*YoriWinRuntime;
extern "c" fn yori_win_runtime_publish_nv12(
    rt: *YoriWinRuntime,
    nv12_data: [*]const u8,
    width: u32,
    height: u32,
    pts_us: u64,
) void;
extern "c" fn yori_win_runtime_stop(rt: *YoriWinRuntime) void;

extern "c" fn yori_win_adb_forward(
    adb_path_utf8: ?[*:0]const u8,
    serial_utf8: ?[*:0]const u8,
    port: u16,
    err_buf: [*]u8,
    err_buf_len: usize,
) i32;

extern "c" fn yori_win_tcp_connect_local(port: u16) usize;
extern "c" fn yori_win_tcp_read_exact(sock: usize, dst: [*]u8, len: usize) i32;
extern "c" fn yori_win_tcp_close(sock: usize) void;

extern "c" fn yori_h264_decoder_create(err_buf: [*]u8, err_buf_len: usize) ?*YoriH264Decoder;
extern "c" fn yori_h264_decoder_destroy(dec: *YoriH264Decoder) void;
extern "c" fn yori_h264_decoder_flush(dec: *YoriH264Decoder) void;
extern "c" fn yori_h264_decoder_decode(
    dec: *YoriH264Decoder,
    annexb_data: [*]const u8,
    annexb_len: usize,
    pts_us: i64,
    out_frame: *YoriDecodedFrame,
) i32;

fn dupeZ(gpa: std.mem.Allocator, s: []const u8) ![:0]u8 {
    const out = try gpa.allocSentinel(u8, s.len, 0);
    @memcpy(out, s);
    return out;
}

fn cSlice(buf: []const u8) []const u8 {
    if (std.mem.findScalar(u8, buf, 0)) |nul| {
        return buf[0..nul];
    }
    return buf;
}

fn writeJsonEscaped(w: *std.Io.Writer, text: []const u8) void {
    for (text) |ch| {
        switch (ch) {
            '"' => w.writeAll("\\\"") catch {},
            '\\' => w.writeAll("\\\\") catch {},
            '\n' => w.writeAll(" ") catch {},
            '\r' => {},
            else => w.writeByte(ch) catch {},
        }
    }
}

fn emitStatusSimple(w: *std.Io.Writer, enabled: bool, state: []const u8, detail: ?[]const u8) void {
    if (!enabled) return;
    w.print("{{\"type\":\"status\",\"state\":\"{s}\"", .{state}) catch return;
    if (detail) |d| {
        w.writeAll(",\"detail\":\"") catch return;
        writeJsonEscaped(w, d);
        w.writeAll("\"") catch return;
    }
    w.writeAll("}\n") catch return;
    w.flush() catch {};
}

fn emitStatusStreaming(
    w: *std.Io.Writer,
    src_w: u32,
    src_h: u32,
    canvas_w: u32,
    canvas_h: u32,
    rot_deg: u16,
    fps: f64,
) void {
    w.print(
        "{{\"type\":\"status\",\"state\":\"streaming\",\"src_width\":{d},\"src_height\":{d},\"canvas_width\":{d},\"canvas_height\":{d},\"rotation\":{d},\"fps\":{d:.1}}}\n",
        .{ src_w, src_h, canvas_w, canvas_h, rot_deg, fps },
    ) catch return;
    w.flush() catch {};
}

pub fn main(init: std.process.Init) !void {
    const gpa = init.gpa;
    const io = init.io;

    var out_buf: [2048]u8 = undefined;
    var stdout_w = std.Io.File.writer(.stdout(), io, &out_buf);
    const stdout = &stdout_w.interface;
    defer stdout.flush() catch {};

    var err_wbuf: [2048]u8 = undefined;
    var stderr_w = std.Io.File.writer(.stderr(), io, &err_wbuf);
    const stderr = &stderr_w.interface;
    defer stderr.flush() catch {};

    // Collect CLI args (skip argv[0])
    var arg_list: std.ArrayList([]const u8) = .empty;
    defer arg_list.deinit(gpa);
    var arg_iter = try init.minimal.args.iterateAllocator(gpa);
    defer arg_iter.deinit();
    _ = arg_iter.next();
    while (arg_iter.next()) |a| {
        try arg_list.append(gpa, a);
    }

    const opts = cli.parseArgs(arg_list.items) catch |err| {
        try stderr.print("error: {s}\n\n{s}", .{ @errorName(err), cli.usage_text });
        try stderr.flush();
        std.process.exit(2);
    };

    if (opts.show_help) {
        try stdout.writeAll(cli.usage_text);
        try stdout.flush();
        return;
    }

    const init_rc = yori_win_global_init();
    if (init_rc != 0) {
        try stderr.print("error: Windows Media Foundation / Winsock initialization failed (rc={d})\n", .{init_rc});
        try stderr.flush();
        std.process.exit(1);
    }
    defer yori_win_global_shutdown();

    const name_z = try dupeZ(gpa, opts.name);
    defer gpa.free(name_z);
    const serial_z: ?[:0]u8 = if (opts.serial) |s| try dupeZ(gpa, s) else null;
    defer if (serial_z) |s| gpa.free(s);
    const adb_z: ?[:0]u8 = if (opts.adb_path) |p| try dupeZ(gpa, p) else null;
    defer if (adb_z) |p| gpa.free(p);

    var err_msg: [512]u8 = @splat(0);
    const runtime = yori_win_runtime_start(
        name_z.ptr,
        if (opts.all_users) 1 else 0,
        &err_msg,
        err_msg.len,
    ) orelse {
        const msg = cSlice(&err_msg);
        try stderr.print("error: {s}\n", .{msg});
        try stderr.flush();
        emitStatusSimple(stdout, opts.status_json, "error", msg);
        std.process.exit(1);
    };
    defer yori_win_runtime_stop(runtime);

    err_msg = @splat(0);
    const decoder = yori_h264_decoder_create(&err_msg, err_msg.len) orelse {
        const msg = cSlice(&err_msg);
        try stderr.print("error: {s}\n", .{msg});
        try stderr.flush();
        emitStatusSimple(stdout, opts.status_json, "error", msg);
        std.process.exit(1);
    };
    defer yori_h264_decoder_destroy(decoder);

    try stderr.print(
        "[yoricamera] virtual camera \"{s}\" active ({d}x{d} NV12, port={d}). Press Ctrl+C to stop.\n",
        .{ opts.name, opts.width, opts.height, opts.port },
    );
    try stderr.flush();

    var payload_buf: std.ArrayList(u8) = .empty;
    defer payload_buf.deinit(gpa);
    var config_cache: std.ArrayList(u8) = .empty;
    defer config_cache.deinit(gpa);
    var au_buf: std.ArrayList(u8) = .empty;
    defer au_buf.deinit(gpa);
    var rot_buf: std.ArrayList(u8) = .empty;
    defer rot_buf.deinit(gpa);

    const canvas_bytes = (nv12.Dimensions{ .width = opts.width, .height = opts.height }).byteSize();
    const canvas_buf = try gpa.alloc(u8, canvas_bytes);
    defer gpa.free(canvas_buf);

    var backoff_ms: u32 = 400;
    var last_adb_err_logged = false;

    while (yori_win_stop_requested() == 0) {
        if (!opts.no_adb) {
            err_msg = @splat(0);
            const rc = yori_win_adb_forward(
                if (adb_z) |p| p.ptr else null,
                if (serial_z) |s| s.ptr else null,
                opts.port,
                &err_msg,
                err_msg.len,
            );
            if (rc != 0) {
                if (!last_adb_err_logged or opts.verbose) {
                    const msg = cSlice(&err_msg);
                    try stderr.print("[yoricamera] waiting for Android device ({s})\n", .{msg});
                    try stderr.flush();
                    emitStatusSimple(stdout, opts.status_json, "waiting_device", msg);
                    last_adb_err_logged = true;
                }
                yori_win_sleep_ms(backoff_ms);
                backoff_ms = @min(backoff_ms * 2, 2000);
                continue;
            }
            last_adb_err_logged = false;
        }

        const sock = yori_win_tcp_connect_local(opts.port);
        if (sock == 0) {
            if (opts.verbose) {
                try stderr.print("[yoricamera] waiting for YoriCamera app on 127.0.0.1:{d}...\n", .{opts.port});
                try stderr.flush();
            }
            emitStatusSimple(stdout, opts.status_json, "waiting_app", "waiting for YoriCamera app");
            yori_win_sleep_ms(backoff_ms);
            backoff_ms = @min(backoff_ms * 2, 1500);
            continue;
        }
        defer yori_win_tcp_close(sock);

        backoff_ms = 400;
        try stderr.print("[yoricamera] connected to Android stream (127.0.0.1:{d})\n", .{opts.port});
        try stderr.flush();

        yori_h264_decoder_flush(decoder);
        config_cache.clearRetainingCapacity();

        var seen_config = false;
        var seen_keyframe = false;
        var pending_config_prepend = false;

        var frames_total: u64 = 0;
        var frames_window: u64 = 0;
        var last_src_w: u32 = 0;
        var last_src_h: u32 = 0;
        var last_rot: protocol.Rotation = .deg0;
        var last_stat_ts = std.Io.Clock.awake.now(io);

        while (yori_win_stop_requested() == 0) {
            var raw_hdr: [protocol.header_size]u8 = undefined;
            if (yori_win_tcp_read_exact(sock, &raw_hdr, raw_hdr.len) == 0) {
                break;
            }

            const hdr = protocol.PacketHeader.parse(&raw_hdr) catch |err| {
                try stderr.print("[yoricamera] protocol error ({s}), reconnecting...\n", .{@errorName(err)});
                try stderr.flush();
                break;
            };

            try payload_buf.resize(gpa, hdr.payload_len);
            if (yori_win_tcp_read_exact(sock, payload_buf.items.ptr, hdr.payload_len) == 0) {
                break;
            }

            const payload = payload_buf.items;

            // Enforce docs/protocol.md §2.2 & §3.2 CONFIG -> KEYFRAME gating
            var feed_slice: []const u8 = payload;
            if (hdr.isConfig() and !hdr.isKeyframe()) {
                // Standalone SPS/PPS config packet
                if (seen_keyframe) {
                    yori_h264_decoder_flush(decoder);
                }
                config_cache.clearRetainingCapacity();
                try config_cache.appendSlice(gpa, payload);
                seen_config = true;
                seen_keyframe = false;
                pending_config_prepend = true;
                if (opts.verbose) {
                    try stderr.print("[yoricamera] received CONFIG ({d} bytes)\n", .{payload.len});
                    try stderr.flush();
                }
                continue;
            } else if (hdr.isConfig() and hdr.isKeyframe()) {
                // Combined SPS/PPS + IDR packet (flags = 0x03)
                if (seen_keyframe) {
                    yori_h264_decoder_flush(decoder);
                }
                seen_config = true;
                seen_keyframe = true;
                pending_config_prepend = false;
                feed_slice = payload;
            } else if (hdr.isKeyframe()) {
                if (!seen_config) continue;
                seen_keyframe = true;
                if (pending_config_prepend and config_cache.items.len > 0) {
                    au_buf.clearRetainingCapacity();
                    try au_buf.appendSlice(gpa, config_cache.items);
                    try au_buf.appendSlice(gpa, payload);
                    feed_slice = au_buf.items;
                    pending_config_prepend = false;
                }
            } else {
                if (!seen_config or !seen_keyframe) continue;
            }

            var decoded: YoriDecodedFrame = .{
                .nv12_data = null,
                .width = 0,
                .height = 0,
                .pts_us = 0,
            };
            const dec_rc = yori_h264_decoder_decode(
                decoder,
                feed_slice.ptr,
                feed_slice.len,
                @intCast(hdr.pts_us),
                &decoded,
            );
            if (dec_rc < 0) {
                if (opts.verbose) {
                    try stderr.print("[yoricamera] decoder error, flushing and waiting for next keyframe\n", .{});
                    try stderr.flush();
                }
                yori_h264_decoder_flush(decoder);
                seen_keyframe = false;
                pending_config_prepend = config_cache.items.len > 0;
                continue;
            }
            if (dec_rc == 0 or decoded.nv12_data == null or decoded.width < 2 or decoded.height < 2) {
                continue;
            }

            const src_dim: nv12.Dimensions = .{ .width = decoded.width, .height = decoded.height };
            const src_bytes = src_dim.byteSize();
            const src_nv12 = decoded.nv12_data.?[0..src_bytes];

            const rot_dim = nv12.rotatedDimensions(decoded.width, decoded.height, hdr.rotation);
            const rot_bytes = rot_dim.byteSize();

            var ready_nv12: []const u8 = src_nv12;
            if (hdr.rotation != .deg0) {
                try rot_buf.resize(gpa, rot_bytes);
                _ = nv12.rotateNv12(src_nv12, decoded.width, decoded.height, hdr.rotation, rot_buf.items);
                ready_nv12 = rot_buf.items[0..rot_bytes];
            }

            nv12.fitNv12ToCanvas(ready_nv12, rot_dim.width, rot_dim.height, canvas_buf, opts.width, opts.height);
            yori_win_runtime_publish_nv12(runtime, canvas_buf.ptr, opts.width, opts.height, hdr.pts_us);

            frames_total += 1;
            frames_window += 1;

            const dim_changed = decoded.width != last_src_w or decoded.height != last_src_h or hdr.rotation != last_rot;
            if (dim_changed) {
                last_src_w = decoded.width;
                last_src_h = decoded.height;
                last_rot = hdr.rotation;
                try stderr.print(
                    "[yoricamera] stream active: src={d}x{d} rot={d}deg -> canvas={d}x{d} NV12\n",
                    .{ decoded.width, decoded.height, hdr.rotation.degrees(), opts.width, opts.height },
                );
                try stderr.flush();
            }

            const now_ts = std.Io.Clock.awake.now(io);
            const elapsed_ns = last_stat_ts.durationTo(now_ts).nanoseconds;
            if (opts.status_json and (frames_total == 1 or dim_changed or elapsed_ns >= std.time.ns_per_s)) {
                const fps: f64 = if (elapsed_ns > 0 and frames_total > 1)
                    @as(f64, @floatFromInt(frames_window)) * 1e9 / @as(f64, @floatFromInt(elapsed_ns))
                else
                    0.0;
                emitStatusStreaming(
                    stdout,
                    decoded.width,
                    decoded.height,
                    opts.width,
                    opts.height,
                    hdr.rotation.degrees(),
                    fps,
                );
                if (elapsed_ns >= std.time.ns_per_s) {
                    if (opts.verbose) {
                        try stderr.print(
                            "[yoricamera] stats: {d:.1} fps (total={d}, src={d}x{d}, rot={d}deg)\n",
                            .{ fps, frames_total, decoded.width, decoded.height, hdr.rotation.degrees() },
                        );
                        try stderr.flush();
                    }
                    frames_window = 0;
                    last_stat_ts = now_ts;
                }
            } else if (opts.verbose and elapsed_ns >= 2 * std.time.ns_per_s) {
                const fps = @as(f64, @floatFromInt(frames_window)) * 1e9 / @as(f64, @floatFromInt(elapsed_ns));
                try stderr.print(
                    "[yoricamera] stats: {d:.1} fps (total={d}, src={d}x{d}, rot={d}deg)\n",
                    .{ fps, frames_total, decoded.width, decoded.height, hdr.rotation.degrees() },
                );
                try stderr.flush();
                frames_window = 0;
                last_stat_ts = now_ts;
            }
        }

        if (yori_win_stop_requested() == 0) {
            emitStatusSimple(stdout, opts.status_json, "waiting_app", "stream disconnected");
            try stderr.print("[yoricamera] stream disconnected, reconnecting...\n", .{});
            try stderr.flush();
            yori_win_sleep_ms(backoff_ms);
        }
    }

    emitStatusSimple(stdout, opts.status_json, "stopped", null);
    try stderr.print("[yoricamera] shutting down virtual camera...\n", .{});
    try stderr.flush();
}
