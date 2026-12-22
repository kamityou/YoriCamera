const std = @import("std");

pub const header_size: usize = 14;
pub const max_payload_len: u32 = 16 * 1024 * 1024; // 16 MiB (docs/protocol.md §2.1)

pub const flag_config: u8 = 0x01;
pub const flag_keyframe: u8 = 0x02;

pub const Rotation = enum(u8) {
    deg0 = 0,
    deg90 = 1,
    deg180 = 2,
    deg270 = 3,

    pub fn fromByte(b: u8) ProtocolError!Rotation {
        return switch (b) {
            0 => .deg0,
            1 => .deg90,
            2 => .deg180,
            3 => .deg270,
            else => error.InvalidRotation,
        };
    }

    pub fn degrees(self: Rotation) u16 {
        return switch (self) {
            .deg0 => 0,
            .deg90 => 90,
            .deg180 => 180,
            .deg270 => 270,
        };
    }
};

pub const ProtocolError = error{
    InvalidPayloadLength,
    InvalidRotation,
};

pub const PacketHeader = struct {
    payload_len: u32,
    pts_us: u64,
    flags: u8,
    rotation: Rotation,

    pub fn isConfig(self: PacketHeader) bool {
        return (self.flags & flag_config) != 0;
    }

    pub fn isKeyframe(self: PacketHeader) bool {
        return (self.flags & flag_keyframe) != 0;
    }

    pub fn parse(raw: *const [header_size]u8) ProtocolError!PacketHeader {
        const payload_len = std.mem.readInt(u32, raw[0..4], .big);
        if (payload_len == 0 or payload_len > max_payload_len) {
            return error.InvalidPayloadLength;
        }
        const pts_us = std.mem.readInt(u64, raw[4..12], .big);
        const flags = raw[12];
        const rotation = try Rotation.fromByte(raw[13]);

        return .{
            .payload_len = payload_len,
            .pts_us = pts_us,
            .flags = flags,
            .rotation = rotation,
        };
    }

    pub fn serialize(self: PacketHeader, out: *[header_size]u8) void {
        std.mem.writeInt(u32, out[0..4], self.payload_len, .big);
        std.mem.writeInt(u64, out[4..12], self.pts_us, .big);
        out[12] = self.flags;
        out[13] = @intFromEnum(self.rotation);
    }
};

test "PacketHeader parse valid big-endian header and ignore reserved bits" {
    var raw: [header_size]u8 = undefined;
    std.mem.writeInt(u32, raw[0..4], 4096, .big);
    std.mem.writeInt(u64, raw[4..12], 0x0102_0304_0506_0708, .big);
    raw[12] = flag_config | flag_keyframe | 0x80; // reserved bit 7 ignored
    raw[13] = 3; // 270 deg CW

    const h = try PacketHeader.parse(&raw);
    try std.testing.expectEqual(@as(u32, 4096), h.payload_len);
    try std.testing.expectEqual(@as(u64, 0x0102_0304_0506_0708), h.pts_us);
    try std.testing.expect(h.isConfig());
    try std.testing.expect(h.isKeyframe());
    try std.testing.expectEqual(Rotation.deg270, h.rotation);
}

test "PacketHeader rejects zero, oversized payload, and invalid rotation" {
    var raw: [header_size]u8 = @splat(0);
    try std.testing.expectError(error.InvalidPayloadLength, PacketHeader.parse(&raw));

    std.mem.writeInt(u32, raw[0..4], max_payload_len + 1, .big);
    try std.testing.expectError(error.InvalidPayloadLength, PacketHeader.parse(&raw));

    std.mem.writeInt(u32, raw[0..4], 128, .big);
    raw[13] = 4;
    try std.testing.expectError(error.InvalidRotation, PacketHeader.parse(&raw));
}
