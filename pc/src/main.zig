const std = @import("std");
const c = @import("c");
const protocol = @import("protocol.zig");
const yuv = @import("yuv.zig");
const cli = @import("cli.zig");
const adb = @import("adb.zig");
const v4l2 = @import("v4l2.zig");
const canvas = @import("canvas.zig");
const decoder_mod = @import("decoder.zig");
const standby = @import("standby.zig");

const Io = std.Io;
const net = Io.net;

const SessionOutcome = enum {
    stopped,
    instant_eof,
    disconnected,
    protocol_error,
    decode_error,
    v4l2_error,
};

const SessionResult = struct {
    outcome: SessionOutcome,
    frames_written: u64 = 0,
};

pub fn main(init: std.process.Init) !u8 {
    const io = init.io;
    const gpa = init.gpa;

    var err_buf: [2048]u8 = undefined;
    var stderr_writer = Io.File.writer(.stderr(), io, &err_buf);
    const stderr = &stderr_writer.interface;
    defer stderr.flush() catch {};

    var arg_it = std.process.Args.Iterator.init(init.minimal.args);
    const cfg = cli.parseIterator(&arg_it, true) catch |err| {
        logf(stderr, "yoricamera: argument error: {s}\n\n{s}", .{ @errorName(err), cli.usage_text });
        return 2;
    };

    var out_buf: [2048]u8 = undefined;
    var stdout_writer = Io.File.writer(.stdout(), io, &out_buf);
    const stdout = &stdout_writer.interface;
    defer stdout.flush() catch {};

    if (cfg.show_help) {
        try stdout.writeAll(cli.usage_text);
        try stdout.flush();
        return 0;
    }

    if (c.yc_install_signal_handlers() != 0) {
        logf(stderr, "yoricamera: failed to install POSIX signal handlers\n", .{});
        emitStatusSimple(stdout, cfg.status_json, "error", "failed to install POSIX signal handlers");
        return 1;
    }

    var open_errno: c_int = 0;
    var v4l2_dev = v4l2.Device.open(cfg.device, &open_errno) catch |err| {
        switch (err) {
            error.OpenFailed => {
                logf(
                    stderr,
                    "yoricamera: failed to open '{s}' (errno={d}).\n" ++
                        "Hint: load v4l2loopback first:\n" ++
                        "  pkexec modprobe v4l2loopback video_nr=10 card_label=\"YoriCamera\" exclusive_caps=1\n",
                    .{ cfg.device, open_errno },
                );
                emitStatusSimple(stdout, cfg.status_json, "error", "failed to open v4l2loopback device");
            },
            error.NotOutputDevice => {
                logf(
                    stderr,
                    "yoricamera: '{s}' does not advertise V4L2_CAP_VIDEO_OUTPUT (is it a physical webcam instead of v4l2loopback?).\n",
                    .{cfg.device},
                );
                emitStatusSimple(stdout, cfg.status_json, "error", "device is not v4l2loopback output");
            },
            error.QueryCapsFailed => {
                logf(
                    stderr,
                    "yoricamera: VIDIOC_QUERYCAP failed on '{s}' (errno={d}).\n",
                    .{ cfg.device, open_errno },
                );
                emitStatusSimple(stdout, cfg.status_json, "error", "VIDIOC_QUERYCAP failed");
            },
        }
        return 1;
    };
    defer v4l2_dev.close();

    const preview_srv: ?*anyopaque = if (cfg.preview_socket) |p| c.yc_preview_start(p.ptr) else null;
    defer if (preview_srv) |srv| c.yc_preview_stop(srv);

    logf(
        stderr,
        "yoricamera: device={s} port={d} adb={s}{s}\n",
        .{
            cfg.device,
            cfg.port,
            if (cfg.no_adb) "disabled" else "auto",
            if (cfg.verbose) " verbose=on" else "",
        },
    );

    var standby_cache = standby.StandbyCache.init(gpa);
    defer standby_cache.deinit();

    // Immediately publish a YoriCamera standby frame so OBS/Discord see YoriCamera
    // cleanly even before a smartphone is plugged in.
    publishStandbyFrame(&v4l2_dev, preview_srv, &standby_cache);

    var backoff_ms: i64 = 1000;
    var waiting_app_logged = false;
    var adb_err_logged = false;
    var conn_err_logged = false;

    while (c.yc_should_stop() == 0) {
        if (!cfg.no_adb) {
            const fwd = adb.runForward(gpa, io, cfg.port, cfg.serial) catch |err| {
                if (!adb_err_logged or cfg.verbose) {
                    logf(stderr, "yoricamera: failed to execute 'adb': {s}; retrying...\n", .{@errorName(err)});
                    emitStatusSimple(stdout, cfg.status_json, "waiting_device", "adb not found or failed");
                    adb_err_logged = true;
                }
                sleepInterruptibleWithStandby(io, backoff_ms, &v4l2_dev, preview_srv, &standby_cache);
                backoff_ms = @min(backoff_ms + 500, 3000);
                continue;
            };

            switch (fwd) {
                .ok => {
                    if (cfg.verbose or adb_err_logged) {
                        logf(stderr, "yoricamera: adb forward tcp:{d} -> localabstract:{s} ready\n", .{ cfg.port, protocol.socket_name });
                    }
                    adb_err_logged = false;
                },
                .failed => |fail| {
                    defer fail.deinit(gpa);
                    if (!adb_err_logged or cfg.verbose) {
                        const detail = std.mem.trim(u8, fail.stderr, " \t\r\n");
                        if (detail.len > 0) {
                            logf(stderr, "yoricamera: adb forward failed ({s}); waiting for USB device...\n", .{detail});
                            emitStatusSimple(stdout, cfg.status_json, "waiting_device", detail);
                        } else {
                            logf(stderr, "yoricamera: adb forward failed (exit={?d}); waiting for USB device...\n", .{fail.exit_code});
                            emitStatusSimple(stdout, cfg.status_json, "waiting_device", "waiting for Android USB device");
                        }
                        adb_err_logged = true;
                    }
                    waiting_app_logged = false;
                    sleepInterruptibleWithStandby(io, backoff_ms, &v4l2_dev, preview_srv, &standby_cache);
                    backoff_ms = @min(backoff_ms + 500, 3000);
                    continue;
                },
            }
        }

        if (c.yc_should_stop() != 0) break;

        const addr: net.IpAddress = .{ .ip4 = net.Ip4Address.loopback(cfg.port) };
        const stream = addr.connect(io, .{
            .mode = .stream,
            .protocol = .tcp,
        }) catch |err| {
            if (c.yc_should_stop() != 0) break;
            if (!conn_err_logged or cfg.verbose) {
                logf(stderr, "yoricamera: TCP connect 127.0.0.1:{d} failed ({s}); retrying...\n", .{ cfg.port, @errorName(err) });
                conn_err_logged = true;
            }
            sleepInterruptibleWithStandby(io, backoff_ms, &v4l2_dev, preview_srv, &standby_cache);
            backoff_ms = @min(backoff_ms + 500, 3000);
            continue;
        };

        conn_err_logged = false;
        _ = c.yc_socket_enable_keepalive(stream.socket.handle);
        c.yc_set_active_socket(stream.socket.handle);

        const session = runSession(gpa, io, stream, &v4l2_dev, preview_srv, cfg, stdout, stderr);

        c.yc_set_active_socket(-1);
        stream.close(io);

        if (session.frames_written > 0) {
            backoff_ms = 1000;
            waiting_app_logged = false;
        }

        if (c.yc_should_stop() != 0 or session.outcome == .stopped) {
            break;
        }

        switch (session.outcome) {
            .instant_eof => {
                if (!waiting_app_logged or cfg.verbose) {
                    logf(stderr, "yoricamera: connected to 127.0.0.1:{d} but got immediate EOF — waiting for Android app on @{s}...\n", .{ cfg.port, protocol.socket_name });
                    emitStatusSimple(stdout, cfg.status_json, "waiting_app", "waiting for YoriCamera app");
                    waiting_app_logged = true;
                }
                sleepInterruptibleWithStandby(io, 1000, &v4l2_dev, preview_srv, &standby_cache);
            },
            .disconnected, .protocol_error, .decode_error, .v4l2_error => {
                waiting_app_logged = false;
                logf(stderr, "yoricamera: session ended ({s}, frames={d}); reconnecting in {d}ms...\n", .{
                    @tagName(session.outcome),
                    session.frames_written,
                    backoff_ms,
                });
                emitStatusSimple(stdout, cfg.status_json, "waiting_app", @tagName(session.outcome));
                sleepInterruptibleWithStandby(io, backoff_ms, &v4l2_dev, preview_srv, &standby_cache);
                backoff_ms = @min(backoff_ms + 500, 3000);
            },
            .stopped => break,
        }
    }

    emitStatusSimple(stdout, cfg.status_json, "stopped", null);
    logf(stderr, "yoricamera: stopped cleanly.\n", .{});
    return 0;
}

const FrameOutputCtx = struct {
    io: Io,
    v4l2_dev: *v4l2.Device,
    scaler: *canvas.CanvasScaler,
    preview_srv: ?*anyopaque,
    stdout: *Io.Writer,
    stderr: *Io.Writer,
    status_json: bool,
    verbose: bool,
    frames_written: u64 = 0,
    window_frames: u64 = 0,
    last_stat_ts: Io.Timestamp,
    last_rotation: ?protocol.Rotation = null,
};

fn onDecodedFrame(ctx: *FrameOutputCtx, frame: decoder_mod.DecodedFrame) anyerror!void {
    const target = try ctx.v4l2_dev.negotiateFormat(frame.width, frame.height);
    const out_yuv = try ctx.scaler.fitToCanvas(
        frame.yuv420,
        frame.width,
        frame.height,
        target.width,
        target.height,
    );
    try ctx.v4l2_dev.writeRawFrame(out_yuv);
    if (ctx.preview_srv) |srv| {
        c.yc_preview_publish_i420(srv, out_yuv.ptr, target.width, target.height, frame.pts_us);
    }
    ctx.frames_written += 1;
    ctx.window_frames += 1;

    const rot_changed = ctx.last_rotation == null or ctx.last_rotation.? != frame.rotation;
    ctx.last_rotation = frame.rotation;

    if (ctx.status_json) {
        const now_ts = Io.Clock.awake.now(ctx.io);
        const elapsed_ns = ctx.last_stat_ts.durationTo(now_ts).nanoseconds;
        if (ctx.frames_written == 1 or target.format_changed or rot_changed or elapsed_ns >= std.time.ns_per_s) {
            const fps: f64 = if (elapsed_ns > 0 and ctx.frames_written > 1)
                @as(f64, @floatFromInt(ctx.window_frames)) * 1e9 / @as(f64, @floatFromInt(elapsed_ns))
            else
                0.0;
            emitStatusStreaming(
                ctx.stdout,
                frame.width,
                frame.height,
                target.width,
                target.height,
                frame.rotation.degrees(),
                fps,
            );
            if (elapsed_ns >= std.time.ns_per_s) {
                ctx.window_frames = 0;
                ctx.last_stat_ts = now_ts;
            }
        }
    }

    if (target.format_changed) {
        if (target.consumer_locked) {
            logf(
                ctx.stderr,
                "yoricamera: consumer active at {d}x{d} YU12 -> live-fitting incoming {d}x{d} (rot={d}deg)\n",
                .{
                    target.width,
                    target.height,
                    frame.width,
                    frame.height,
                    frame.rotation.degrees(),
                },
            );
        } else {
            logf(
                ctx.stderr,
                "yoricamera: V4L2 format set -> {d}x{d} YU12 (bytesperline={d}, sizeimage={d}, rot={d}deg, swscale={}, zero_copy={})\n",
                .{
                    target.width,
                    target.height,
                    ctx.v4l2_dev.bytesperline,
                    ctx.v4l2_dev.sizeimage,
                    frame.rotation.degrees(),
                    frame.used_swscale,
                    frame.zero_copy,
                },
            );
        }
    } else if (ctx.verbose and (rot_changed or ctx.frames_written == 1 or (ctx.frames_written % 60) == 0)) {
        logf(
            ctx.stderr,
            "yoricamera: frame #{d} {d}x{d}->{d}x{d} rot={d}deg pts={d}us swscale={} zero_copy={}\n",
            .{
                ctx.frames_written,
                frame.width,
                frame.height,
                target.width,
                target.height,
                frame.rotation.degrees(),
                frame.pts_us,
                frame.used_swscale,
                frame.zero_copy,
            },
        );
    }
}

fn runSession(
    gpa: std.mem.Allocator,
    io: Io,
    stream: net.Stream,
    v4l2_dev: *v4l2.Device,
    preview_srv: ?*anyopaque,
    cfg: cli.Config,
    stdout: *Io.Writer,
    stderr: *Io.Writer,
) SessionResult {
    var dec = decoder_mod.Decoder.init(gpa, cfg.verbose) catch |err| {
        logf(stderr, "yoricamera: failed to initialize H.264 decoder: {s}\n", .{@errorName(err)});
        return .{ .outcome = .decode_error };
    };
    defer dec.deinit();

    var rx_buf: [64 * 1024]u8 = undefined;
    var stream_reader = stream.reader(io, &rx_buf);
    const reader = &stream_reader.interface;

    var payload_buf: std.ArrayList(u8) = .empty;
    defer payload_buf.deinit(gpa);

    var canvas_scaler = canvas.CanvasScaler.init(gpa);
    defer canvas_scaler.deinit();

    var frame_ctx: FrameOutputCtx = .{
        .io = io,
        .v4l2_dev = v4l2_dev,
        .scaler = &canvas_scaler,
        .preview_srv = preview_srv,
        .stdout = stdout,
        .stderr = stderr,
        .status_json = cfg.status_json,
        .verbose = cfg.verbose,
        .last_stat_ts = Io.Clock.awake.now(io),
    };

    var packets_rx: u64 = 0;
    var consecutive_decode_errors: u32 = 0;

    while (c.yc_should_stop() == 0) {
        const header = protocol.readPacket(reader, gpa, &payload_buf) catch |err| {
            if (c.yc_should_stop() != 0) {
                return .{ .outcome = .stopped, .frames_written = frame_ctx.frames_written };
            }
            switch (err) {
                error.EndOfStream => {
                    if (packets_rx == 0) {
                        return .{ .outcome = .instant_eof, .frames_written = 0 };
                    }
                    if (cfg.verbose) {
                        logf(stderr, "yoricamera: stream EOF after {d} packets\n", .{packets_rx});
                    }
                    return .{ .outcome = .disconnected, .frames_written = frame_ctx.frames_written };
                },
                error.InvalidPayloadLength, error.InvalidRotation => {
                    logf(stderr, "yoricamera: protocol violation ({s}); resetting connection\n", .{@errorName(err)});
                    return .{ .outcome = .protocol_error, .frames_written = frame_ctx.frames_written };
                },
                error.ReadFailed => {
                    if (stream_reader.err) |io_err| {
                        logf(stderr, "yoricamera: socket read error ({s})\n", .{@errorName(io_err)});
                    } else {
                        logf(stderr, "yoricamera: socket read failed\n", .{});
                    }
                    return .{ .outcome = .disconnected, .frames_written = frame_ctx.frames_written };
                },
                error.OutOfMemory => {
                    logf(stderr, "yoricamera: out of memory allocating packet buffer\n", .{});
                    return .{ .outcome = .disconnected, .frames_written = frame_ctx.frames_written };
                },
            }
        };

        packets_rx += 1;
        if (packets_rx == 1) {
            logf(stderr, "yoricamera: stream connected (127.0.0.1:{d})\n", .{cfg.port});
        }

        const feed = dec.decodePacket(header, payload_buf.items, &frame_ctx, onDecodedFrame) catch |err| {
            if (c.yc_should_stop() != 0 or err == error.Interrupted) {
                return .{ .outcome = .stopped, .frames_written = frame_ctx.frames_written };
            }
            switch (err) {
                error.DeviceBusy => {
                    logf(
                        stderr,
                        "yoricamera: VIDIOC_S_FMT on '{s}' returned EBUSY (a consumer app holds the device open during format change). Close OBS/browser or reload v4l2loopback.\n",
                        .{v4l2_dev.path},
                    );
                    return .{ .outcome = .v4l2_error, .frames_written = frame_ctx.frames_written };
                },
                error.SetFormatFailed, error.NegotiatedFormatMismatch, error.WriteFailed => {
                    logf(stderr, "yoricamera: V4L2 output error ({s}, errno={d})\n", .{ @errorName(err), v4l2_dev.last_errno });
                    return .{ .outcome = .v4l2_error, .frames_written = frame_ctx.frames_written };
                },
                error.SendPacketFailed, error.ReceiveFrameFailed => {
                    var av_err_buf: [128]u8 = undefined;
                    const msg = dec.formatLastAvError(&av_err_buf);
                    logf(stderr, "yoricamera: H.264 decode error ({s}: {s})\n", .{ @errorName(err), msg });
                    consecutive_decode_errors += 1;
                    // Re-gate on next keyframe; if errors persist, reconnect so Android re-sends CONFIG + IDR.
                    dec.gate.has_keyframe = false;
                    if (consecutive_decode_errors >= 5) {
                        return .{ .outcome = .decode_error, .frames_written = frame_ctx.frames_written };
                    }
                    continue;
                },
                else => {
                    logf(stderr, "yoricamera: decoder pipeline error ({s})\n", .{@errorName(err)});
                    return .{ .outcome = .decode_error, .frames_written = frame_ctx.frames_written };
                },
            }
        };

        if (feed.status == .decoded) {
            consecutive_decode_errors = 0;
        } else if (cfg.verbose) {
            logf(stderr, "yoricamera: packet #{d} len={d} flags=0x{x:0>2} rot={d}deg -> {s}\n", .{
                packets_rx,
                header.payload_len,
                header.flags,
                header.rotation.degrees(),
                @tagName(feed.status),
            });
        }
    }

    return .{ .outcome = .stopped, .frames_written = frame_ctx.frames_written };
}

fn publishStandbyFrame(
    v4l2_dev: *v4l2.Device,
    preview_srv: ?*anyopaque,
    standby_cache: *standby.StandbyCache,
) void {
    const req_w: u32 = if (v4l2_dev.width >= 2) v4l2_dev.width else 1920;
    const req_h: u32 = if (v4l2_dev.height >= 2) v4l2_dev.height else 1080;
    const target = v4l2_dev.negotiateFormat(req_w, req_h) catch return;
    const frame = standby_cache.getFrame(target.width, target.height) catch return;
    v4l2_dev.writeRawFrame(frame) catch {};
    if (preview_srv) |srv| {
        c.yc_preview_publish_i420(srv, frame.ptr, target.width, target.height, 0);
    }
}

fn sleepInterruptibleWithStandby(
    io: Io,
    total_ms: i64,
    v4l2_dev: *v4l2.Device,
    preview_srv: ?*anyopaque,
    standby_cache: *standby.StandbyCache,
) void {
    publishStandbyFrame(v4l2_dev, preview_srv, standby_cache);
    var remaining = total_ms;
    var since_frame: i64 = 0;
    while (remaining > 0 and c.yc_should_stop() == 0) {
        const step = @min(remaining, 100);
        io.sleep(Io.Duration.fromMilliseconds(step), .awake) catch {};
        remaining -= step;
        since_frame += step;
        if (since_frame >= 500 and c.yc_should_stop() == 0) {
            publishStandbyFrame(v4l2_dev, preview_srv, standby_cache);
            since_frame = 0;
        }
    }
}

fn logf(w: *Io.Writer, comptime fmt: []const u8, args: anytype) void {
    w.print(fmt, args) catch {};
    w.flush() catch {};
}

fn writeJsonEscaped(w: *Io.Writer, text: []const u8) void {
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

fn emitStatusSimple(w: *Io.Writer, enabled: bool, state: []const u8, detail: ?[]const u8) void {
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
    w: *Io.Writer,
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

test {
    _ = protocol;
    _ = yuv;
    _ = cli;
    _ = adb;
    _ = v4l2;
    _ = canvas;
    _ = decoder_mod;
    _ = standby;
}
