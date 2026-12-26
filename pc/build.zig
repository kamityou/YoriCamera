const std = @import("std");
const Translator = @import("translate_c").Translator;

pub fn build(b: *std.Build) void {
    const target = b.standardTargetOptions(.{});
    const optimize = b.standardOptimizeOption(.{});

    const translate_c = b.dependency("translate_c", .{});
    const translator: Translator = .init(translate_c, .{
        .c_source_file = b.path("src/c.h"),
        .target = target,
        .optimize = optimize,
    });

    const root_mod = b.createModule(.{
        .root_source_file = b.path("src/main.zig"),
        .target = target,
        .optimize = optimize,
        .link_libc = true,
        .strip = (optimize != .debug),
    });
    root_mod.addImport("c", translator.mod);
    root_mod.addCSourceFile(.{
        .file = b.path("src/c_helpers.c"),
        .flags = &.{"-std=c11"},
    });

    // FFmpeg libraries (on CachyOS/Arch, headers and pkg-config ship with `ffmpeg`)
    root_mod.linkSystemLibrary("avcodec", .{});
    root_mod.linkSystemLibrary("avutil", .{});
    root_mod.linkSystemLibrary("swscale", .{});

    const exe = b.addExecutable(.{
        .name = "yoricamera",
        .root_module = root_mod,
    });
    b.installArtifact(exe);

    const run_cmd = b.addRunArtifact(exe);
    run_cmd.step.dependOn(b.getInstallStep());
    run_cmd.addPassthruArgs();
    b.step("run", "Run yoricamera CLI").dependOn(&run_cmd.step);

    const unit_tests = b.addTest(.{ .root_module = root_mod });
    const run_unit_tests = b.addRunArtifact(unit_tests);
    b.step("test", "Run unit tests").dependOn(&run_unit_tests.step);
}
