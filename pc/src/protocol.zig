const std = @import("std");

/// Single Source of Truth: docs/protocol.md (v1)
pub const socket_name = "yoricamera_video";
pub const default_port: u16 = 12345;

pub const header_len: usize = 14;
pub const min_payload_len: u32 = 1;
pub const max_payload_len: u32 = 16 * 1024 * 1024; // 16 MiB

pub const flag_config: u8 = 0x01;
pub const flag_keyframe: u8 = 0x02;

/// Clockwise rotation angle required on the Linux PC side to make the image upright.
pub const Rotation = enum(u8) {
    deg0 = 0,
    deg90 = 1,
    deg180 = 2,
    deg270 = 3,

    pub fn fromByte(raw: u8) ParseError!Rotation {
        return switch (raw) {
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

pub const ParseError = error{
    InvalidPayloadLength,
    InvalidRotation,
};

pub const ReadPacketError = ParseError || std.Io.Reader.Error || std.mem.Allocator.Error;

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

    pub fn decode(raw: [header_len]u8) ParseError!PacketHeader {
        const payload_len = std.mem.readInt(u32, raw[0..4], .big);
        if (payload_len < min_payload_len or payload_len > max_payload_len) {
            return error.InvalidPayloadLength;
        }

        const pts_us = std.mem.readInt(u64, raw[4..12], .big);
        // Reserved bits (0xFC) are intentionally preserved/ignored for forward compatibility.
        const flags = raw[12];
        const rotation = try Rotation.fromByte(raw[13]);

        return .{
            .payload_len = payload_len,
            .pts_us = pts_us,
            .flags = flags,
            .rotation = rotation,
        };
    }

    pub fn encode(self: PacketHeader) [header_len]u8 {
        var raw: [header_len]u8 = undefined;
        std.mem.writeInt(u32, raw[0..4], self.payload_len, .big);
        std.mem.writeInt(u64, raw[4..12], self.pts_us, .big);
        raw[12] = self.flags;
        raw[13] = @intFromEnum(self.rotation);
        return raw;
    }
};

/// Reads one complete YoriCamera video packet (14-byte BE header + exact payload_len bytes)
/// from `reader` into `payload_buf`, reusing `payload_buf` capacity across calls.
pub fn readPacket(
    reader: *std.Io.Reader,
    gpa: std.mem.Allocator,
    payload_buf: *std.ArrayList(u8),
) ReadPacketError!PacketHeader {
    var raw_header: [header_len]u8 = undefined;
    try reader.readSliceAll(&raw_header);

    const header = try PacketHeader.decode(raw_header);

    try payload_buf.resize(gpa, header.payload_len);
    try reader.readSliceAll(payload_buf.items);

    return header;
}

// -----------------------------------------------------------------------------
// Unit tests
// -----------------------------------------------------------------------------

test "PacketHeader decode and encode big-endian" {
    const raw = [header_len]u8{
        0x00, 0x01, 0x02, 0x03, // payload_len = 66051
        0x01, 0x02, 0x03, 0x04, 0x05, 0x06, 0x07, 0x08, // pts_us
        flag_config | flag_keyframe | 0xFC, // known + reserved bits
        3, // 270 deg CW
    };

    const hdr = try PacketHeader.decode(raw);
    try std.testing.expectEqual(@as(u32, 0x00010203), hdr.payload_len);
    try std.testing.expectEqual(@as(u64, 0x0102030405060708), hdr.pts_us);
    try std.testing.expect(hdr.isConfig());
    try std.testing.expect(hdr.isKeyframe());
    try std.testing.expectEqual(Rotation.deg270, hdr.rotation);
    try std.testing.expectEqual(@as(u16, 270), hdr.rotation.degrees());

    const reencoded = hdr.encode();
    try std.testing.expectEqualSlices(u8, &raw, &reencoded);
}

test "PacketHeader validates payload_len bounds and rotation" {
    // payload_len == 0 -> invalid
    var raw = (PacketHeader{
        .payload_len = 1,
        .pts_us = 0,
        .flags = 0,
        .rotation = .deg0,
    }).encode();
    std.mem.writeInt(u32, raw[0..4], 0, .big);
    try std.testing.expectError(error.InvalidPayloadLength, PacketHeader.decode(raw));

    // payload_len == max_payload_len -> valid
    std.mem.writeInt(u32, raw[0..4], max_payload_len, .big);
    const max_hdr = try PacketHeader.decode(raw);
    try std.testing.expectEqual(max_payload_len, max_hdr.payload_len);

    // payload_len == max_payload_len + 1 -> invalid
    std.mem.writeInt(u32, raw[0..4], max_payload_len + 1, .big);
    try std.testing.expectError(error.InvalidPayloadLength, PacketHeader.decode(raw));

    // rotation == 4 -> invalid
    std.mem.writeInt(u32, raw[0..4], 16, .big);
    raw[13] = 4;
    try std.testing.expectError(error.InvalidRotation, PacketHeader.decode(raw));

    // rotation == 255 -> invalid
    raw[13] = 255;
    try std.testing.expectError(error.InvalidRotation, PacketHeader.decode(raw));
}

test "readPacket reassembles fragmented reads across multiple packets" {
    const gpa = std.testing.allocator;

    const p1_data = [_]u8{ 0x00, 0x00, 0x00, 0x01, 0x67, 0x42 };
    const p2_data = [_]u8{ 0x00, 0x00, 0x00, 0x01, 0x65, 0x88, 0x99, 0xAA, 0xBB };

    const h1: PacketHeader = .{
        .payload_len = p1_data.len,
        .pts_us = 1000,
        .flags = flag_config,
        .rotation = .deg90,
    };
    const h2: PacketHeader = .{
        .payload_len = p2_data.len,
        .pts_us = 34333,
        .flags = flag_keyframe,
        .rotation = .deg180,
    };

    var wire: std.ArrayList(u8) = .empty;
    defer wire.deinit(gpa);
    try wire.appendSlice(gpa, &h1.encode());
    try wire.appendSlice(gpa, &p1_data);
    try wire.appendSlice(gpa, &h2.encode());
    try wire.appendSlice(gpa, &p2_data);

    // Chunked custom std.Io.Reader yielding at most 3 bytes per readVec call
    const ChunkedReader = struct {
        data: []const u8,
        pos: usize = 0,
        max_chunk: usize,
        interface: std.Io.Reader,

        fn streamFn(r: *std.Io.Reader, w: *std.Io.Writer, limit: std.Io.Limit) std.Io.Reader.StreamError!usize {
            const self: *@This() = @fieldParentPtr("interface", r);
            if (self.pos >= self.data.len) return error.EndOfStream;
            const remaining = self.data.len - self.pos;
            const n = limit.minInt(@min(remaining, self.max_chunk));
            if (n == 0) return 0;
            const written = try w.write(self.data[self.pos .. self.pos + n]);
            self.pos += written;
            return written;
        }
    };

    var reader_buf: [7]u8 = undefined;
    var chunked: ChunkedReader = .{
        .data = wire.items,
        .max_chunk = 3,
        .interface = .{
            .vtable = &.{ .stream = ChunkedReader.streamFn },
            .buffer = &reader_buf,
            .seek = 0,
            .end = 0,
        },
    };

    var payload: std.ArrayList(u8) = .empty;
    defer payload.deinit(gpa);

    const r1 = try readPacket(&chunked.interface, gpa, &payload);
    try std.testing.expectEqual(h1, r1);
    try std.testing.expectEqualSlices(u8, &p1_data, payload.items);

    const r2 = try readPacket(&chunked.interface, gpa, &payload);
    try std.testing.expectEqual(h2, r2);
    try std.testing.expectEqualSlices(u8, &p2_data, payload.items);

    try std.testing.expectError(error.EndOfStream, readPacket(&chunked.interface, gpa, &payload));
}

test "readPacket returns EndOfStream on truncated payload" {
    const gpa = std.testing.allocator;
    const h: PacketHeader = .{
        .payload_len = 10,
        .pts_us = 42,
        .flags = flag_keyframe,
        .rotation = .deg0,
    };

    var wire: [header_len + 4]u8 = undefined;
    @memcpy(wire[0..header_len], &h.encode());
    @memset(wire[header_len..], 0xAB);

    var reader: std.Io.Reader = .fixed(&wire);
    var payload: std.ArrayList(u8) = .empty;
    defer payload.deinit(gpa);

    try std.testing.expectError(error.EndOfStream, readPacket(&reader, gpa, &payload));
}
