const std = @import("std");

pub const Options = struct {
    port: u16 = 12345,
    width: u32 = 1920,
    height: u32 = 1080,
    name: []const u8 = "YoriCamera",
    serial: ?[]const u8 = null,
    adb_path: ?[]const u8 = null,
    no_adb: bool = false,
    all_users: bool = false,
    status_json: bool = false,
    verbose: bool = false,
    show_help: bool = false,
};

pub const ParseError = error{
    MissingValue,
    InvalidPort,
    InvalidDimension,
    UnknownFlag,
};

pub const usage_text =
    \\YoriCamera Windows 11 CLI (USB ADB -> Windows 11 Native Virtual Camera)
    \\
    \\Usage:
    \\  yoricamera.exe [options]
    \\
    \\Options:
    \\  -p, --port <PORT>       Local TCP port for ADB forward (default: 12345)
    \\  -s, --serial <SERIAL>   Target Android device serial for `adb -s`
    \\      --width <W>         Output canvas width, even >= 160 (default: 1920)
    \\      --height <H>        Output canvas height, even >= 120 (default: 1080)
    \\      --name <NAME>       Virtual camera friendly name (default: YoriCamera)
    \\      --adb <PATH>        Explicit path to adb.exe (default: auto-detect)
    \\      --no-adb            Skip running `adb forward` automatically
    \\      --all-users         Register virtual camera for all users (requires Admin)
    \\      --status-json       Emit machine-readable NDJSON status events on stdout
    \\  -v, --verbose           Enable periodic FPS and packet diagnostics
    \\  -h, --help              Show this help message
    \\
;

pub fn parseArgs(args: []const []const u8) ParseError!Options {
    var opts: Options = .{};
    var i: usize = 0;
    while (i < args.len) : (i += 1) {
        const arg = args[i];
        if (std.mem.eql(u8, arg, "-h") or std.mem.eql(u8, arg, "--help")) {
            opts.show_help = true;
            return opts;
        } else if (std.mem.eql(u8, arg, "-v") or std.mem.eql(u8, arg, "--verbose")) {
            opts.verbose = true;
        } else if (std.mem.eql(u8, arg, "--no-adb")) {
            opts.no_adb = true;
        } else if (std.mem.eql(u8, arg, "--all-users")) {
            opts.all_users = true;
        } else if (std.mem.eql(u8, arg, "--status-json")) {
            opts.status_json = true;
        } else if (std.mem.eql(u8, arg, "-p") or std.mem.eql(u8, arg, "--port")) {
            i += 1;
            if (i >= args.len) return error.MissingValue;
            const p = std.fmt.parseInt(u16, args[i], 10) catch return error.InvalidPort;
            if (p == 0) return error.InvalidPort;
            opts.port = p;
        } else if (std.mem.eql(u8, arg, "-s") or std.mem.eql(u8, arg, "--serial")) {
            i += 1;
            if (i >= args.len) return error.MissingValue;
            opts.serial = args[i];
        } else if (std.mem.eql(u8, arg, "--width")) {
            i += 1;
            if (i >= args.len) return error.MissingValue;
            const w = std.fmt.parseInt(u32, args[i], 10) catch return error.InvalidDimension;
            if (w < 160 or w > 3840 or (w & 1) != 0) return error.InvalidDimension;
            opts.width = w;
        } else if (std.mem.eql(u8, arg, "--height")) {
            i += 1;
            if (i >= args.len) return error.MissingValue;
            const h = std.fmt.parseInt(u32, args[i], 10) catch return error.InvalidDimension;
            if (h < 120 or h > 2160 or (h & 1) != 0) return error.InvalidDimension;
            opts.height = h;
        } else if (std.mem.eql(u8, arg, "--name")) {
            i += 1;
            if (i >= args.len) return error.MissingValue;
            if (args[i].len == 0) return error.MissingValue;
            opts.name = args[i];
        } else if (std.mem.eql(u8, arg, "--adb")) {
            i += 1;
            if (i >= args.len) return error.MissingValue;
            opts.adb_path = args[i];
        } else {
            return error.UnknownFlag;
        }
    }
    return opts;
}

test "parseArgs defaults and custom flags" {
    const def = try parseArgs(&.{});
    try std.testing.expectEqual(@as(u16, 12345), def.port);
    try std.testing.expectEqual(@as(u32, 1920), def.width);
    try std.testing.expectEqual(@as(u32, 1080), def.height);
    try std.testing.expectEqualStrings("YoriCamera", def.name);
    try std.testing.expect(!def.no_adb);

    const custom = try parseArgs(&.{
        "--port", "23456",
        "-s", "ZY32MV2LSF",
        "--width", "1280",
        "--height", "720",
        "--name", "YoriCam2",
        "--adb", "C:\\ADB\\adb.exe",
        "--status-json",
        "--verbose",
    });
    try std.testing.expectEqual(@as(u16, 23456), custom.port);
    try std.testing.expectEqualStrings("ZY32MV2LSF", custom.serial.?);
    try std.testing.expectEqual(@as(u32, 1280), custom.width);
    try std.testing.expectEqual(@as(u32, 720), custom.height);
    try std.testing.expectEqualStrings("YoriCam2", custom.name);
    try std.testing.expectEqualStrings("C:\\ADB\\adb.exe", custom.adb_path.?);
    try std.testing.expect(custom.status_json);
    try std.testing.expect(custom.verbose);
}

test "parseArgs rejects invalid port, odd dimensions, and unknown flags" {
    try std.testing.expectError(error.InvalidPort, parseArgs(&.{ "--port", "0" }));
    try std.testing.expectError(error.InvalidDimension, parseArgs(&.{ "--width", "1921" }));
    try std.testing.expectError(error.UnknownFlag, parseArgs(&.{"--bogus"}));
}
