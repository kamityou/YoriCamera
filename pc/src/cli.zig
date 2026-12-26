const std = @import("std");
const protocol = @import("protocol.zig");

pub const Config = struct {
    device: [:0]const u8 = "/dev/video10",
    port: u16 = protocol.default_port,
    serial: ?[]const u8 = null,
    preview_socket: ?[:0]const u8 = null,
    status_json: bool = false,
    verbose: bool = false,
    no_adb: bool = false,
    show_help: bool = false,
};

pub const ParseError = error{
    MissingValue,
    InvalidPort,
    InvalidDevice,
    InvalidSerial,
    UnknownOption,
};

pub const usage_text =
    \\Usage: yoricamera [options]
    \\
    \\Options:
    \\  --device <path>          Output V4L2 loopback device (default: /dev/video10)
    \\  --port <num>             Local TCP port for ADB forward (default: 12345)
    \\  --serial <id>            ADB device serial when multiple Android devices are connected
    \\  --preview-socket <path>  Optional Unix socket path for live GUI preview frames
    \\  --status-json            Emit machine-readable NDJSON status events on stdout
    \\  --verbose, -v            Enable verbose debug logging (frames, rotation, reconnect details)
    \\  --no-adb                 Skip automatic `adb forward` (connect directly to 127.0.0.1:<port>)
    \\  --help, -h               Show this help message
    \\
;

/// Parses CLI flags from any argument iterator whose `next()` yields `?[:0]const u8`
/// (with argv[0] already skipped or skipped by this helper when `skip_exe_name` is true).
pub fn parseIterator(it: anytype, skip_exe_name: bool) ParseError!Config {
    var cfg: Config = .{};
    if (skip_exe_name) {
        _ = it.next();
    }

    while (it.next()) |arg| {
        if (std.mem.eql(u8, arg, "--help") or std.mem.eql(u8, arg, "-h")) {
            cfg.show_help = true;
            return cfg;
        } else if (std.mem.eql(u8, arg, "--verbose") or std.mem.eql(u8, arg, "-v")) {
            cfg.verbose = true;
        } else if (std.mem.eql(u8, arg, "--no-adb")) {
            cfg.no_adb = true;
        } else if (std.mem.eql(u8, arg, "--status-json")) {
            cfg.status_json = true;
        } else if (std.mem.eql(u8, arg, "--preview-socket")) {
            const val = it.next() orelse return error.MissingValue;
            if (val.len == 0) return error.InvalidDevice;
            cfg.preview_socket = val;
        } else if (std.mem.startsWith(u8, arg, "--preview-socket=")) {
            const val = arg["--preview-socket=".len..];
            if (val.len == 0) return error.InvalidDevice;
            cfg.preview_socket = val;
        } else if (std.mem.eql(u8, arg, "--device")) {
            const val = it.next() orelse return error.MissingValue;
            if (val.len == 0) return error.InvalidDevice;
            cfg.device = val;
        } else if (std.mem.startsWith(u8, arg, "--device=")) {
            const val = arg["--device=".len..];
            if (val.len == 0) return error.InvalidDevice;
            cfg.device = val;
        } else if (std.mem.eql(u8, arg, "--port")) {
            const val = it.next() orelse return error.MissingValue;
            cfg.port = try parsePort(val);
        } else if (std.mem.startsWith(u8, arg, "--port=")) {
            cfg.port = try parsePort(arg["--port=".len..]);
        } else if (std.mem.eql(u8, arg, "--serial")) {
            const val = it.next() orelse return error.MissingValue;
            if (val.len == 0) return error.InvalidSerial;
            cfg.serial = val;
        } else if (std.mem.startsWith(u8, arg, "--serial=")) {
            const val = arg["--serial=".len..];
            if (val.len == 0) return error.InvalidSerial;
            cfg.serial = val;
        } else {
            return error.UnknownOption;
        }
    }

    return cfg;
}

fn parsePort(text: []const u8) ParseError!u16 {
    const port = std.fmt.parseInt(u16, text, 10) catch return error.InvalidPort;
    if (port == 0) return error.InvalidPort;
    return port;
}

// -----------------------------------------------------------------------------
// Unit tests
// -----------------------------------------------------------------------------

const SliceIterator = struct {
    items: []const [:0]const u8,
    index: usize = 0,

    pub fn next(self: *SliceIterator) ?[:0]const u8 {
        if (self.index >= self.items.len) return null;
        const item = self.items[self.index];
        self.index += 1;
        return item;
    }
};

test "CLI defaults" {
    var it: SliceIterator = .{ .items = &.{"yoricamera"} };
    const cfg = try parseIterator(&it, true);
    try std.testing.expectEqualStrings("/dev/video10", cfg.device);
    try std.testing.expectEqual(@as(u16, 12345), cfg.port);
    try std.testing.expectEqual(@as(?[]const u8, null), cfg.serial);
    try std.testing.expect(!cfg.verbose);
    try std.testing.expect(!cfg.no_adb);
    try std.testing.expect(!cfg.show_help);
}

test "CLI parses separate and inline flags" {
    var it1: SliceIterator = .{
        .items = &.{ "yoricamera", "--device", "/dev/video12", "--port", "23456", "--serial", "R5CT123", "--verbose", "--no-adb" },
    };
    const cfg1 = try parseIterator(&it1, true);
    try std.testing.expectEqualStrings("/dev/video12", cfg1.device);
    try std.testing.expectEqual(@as(u16, 23456), cfg1.port);
    try std.testing.expectEqualStrings("R5CT123", cfg1.serial.?);
    try std.testing.expect(cfg1.verbose);
    try std.testing.expect(cfg1.no_adb);

    var it2: SliceIterator = .{
        .items = &.{ "yoricamera", "--device=/dev/video9", "--port=5555", "--serial=ABC", "--preview-socket=/tmp/yori.sock", "--status-json", "-v" },
    };
    const cfg2 = try parseIterator(&it2, true);
    try std.testing.expectEqualStrings("/dev/video9", cfg2.device);
    try std.testing.expectEqual(@as(u16, 5555), cfg2.port);
    try std.testing.expectEqualStrings("ABC", cfg2.serial.?);
    try std.testing.expectEqualStrings("/tmp/yori.sock", cfg2.preview_socket.?);
    try std.testing.expect(cfg2.status_json);
    try std.testing.expect(cfg2.verbose);
}

test "CLI rejects invalid options and ports" {
    var bad_port0: SliceIterator = .{ .items = &.{ "yoricamera", "--port", "0" } };
    try std.testing.expectError(error.InvalidPort, parseIterator(&bad_port0, true));

    var bad_port_overflow: SliceIterator = .{ .items = &.{ "yoricamera", "--port=70000" } };
    try std.testing.expectError(error.InvalidPort, parseIterator(&bad_port_overflow, true));

    var missing: SliceIterator = .{ .items = &.{ "yoricamera", "--device" } };
    try std.testing.expectError(error.MissingValue, parseIterator(&missing, true));

    var unknown: SliceIterator = .{ .items = &.{ "yoricamera", "--bogus" } };
    try std.testing.expectError(error.UnknownOption, parseIterator(&unknown, true));

    var help: SliceIterator = .{ .items = &.{ "yoricamera", "-h" } };
    const help_cfg = try parseIterator(&help, true);
    try std.testing.expect(help_cfg.show_help);
}
