const std = @import("std");
const protocol = @import("protocol.zig");

pub const ForwardOutcome = union(enum) {
    ok,
    failed: Failure,

    pub const Failure = struct {
        exit_code: ?u8,
        stderr: []u8,

        pub fn deinit(self: Failure, gpa: std.mem.Allocator) void {
            gpa.free(self.stderr);
        }
    };
};

/// Executes `adb [-s <serial>] forward tcp:<port> localabstract:yoricamera_video`.
pub fn runForward(
    gpa: std.mem.Allocator,
    io: std.Io,
    port: u16,
    serial: ?[]const u8,
) !ForwardOutcome {
    var tcp_buf: [32]u8 = undefined;
    const tcp_spec = std.fmt.bufPrint(&tcp_buf, "tcp:{d}", .{port}) catch unreachable;
    const remote_spec = "localabstract:" ++ protocol.socket_name;

    var argv_buf: [6][]const u8 = undefined;
    var argv_len: usize = 0;

    argv_buf[argv_len] = "adb";
    argv_len += 1;

    if (serial) |s| {
        argv_buf[argv_len] = "-s";
        argv_len += 1;
        argv_buf[argv_len] = s;
        argv_len += 1;
    }

    argv_buf[argv_len] = "forward";
    argv_len += 1;
    argv_buf[argv_len] = tcp_spec;
    argv_len += 1;
    argv_buf[argv_len] = remote_spec;
    argv_len += 1;

    const result = try std.process.run(gpa, io, .{
        .argv = argv_buf[0..argv_len],
    });
    gpa.free(result.stdout);

    switch (result.term) {
        .exited => |code| {
            if (code == 0) {
                gpa.free(result.stderr);
                return .ok;
            }
            return .{ .failed = .{ .exit_code = code, .stderr = result.stderr } };
        },
        else => {
            return .{ .failed = .{ .exit_code = null, .stderr = result.stderr } };
        },
    }
}
