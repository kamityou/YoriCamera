const std = @import("std");

test {
    std.testing.refAllDecls(@import("protocol.zig"));
    std.testing.refAllDecls(@import("nv12.zig"));
    std.testing.refAllDecls(@import("cli.zig"));
}
