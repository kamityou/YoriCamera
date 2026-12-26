const std = @import("std");

pub fn build(b: *std.Build) void {
    // Default target to x86_64-windows-gnu so `zig build` cross-compiles cleanly from Linux too.
    const target = b.standardTargetOptions(.{
        .default_target = .{
            .cpu_arch = .x86_64,
            .os_tag = .windows,
            .abi = .gnu,
        },
    });
    const optimize = b.standardOptimizeOption(.{});

    // ---- 1. YoriCameraVcam.dll (Windows 11 Media Foundation Virtual Camera COM InprocServer32) ----
    const dll_mod = b.createModule(.{
        .target = target,
        .optimize = optimize,
        .link_libc = true,
        .link_libcpp = true,
    });
    dll_mod.addCSourceFile(.{
        .file = b.path("src/vcam_dll.cpp"),
        .flags = &.{
            "-std=c++20",
            "-fno-exceptions",
            "-fno-rtti",
            "-Wall",
            "-Wextra",
        },
    });
    dll_mod.linkSystemLibrary("ole32", .{});
    dll_mod.linkSystemLibrary("advapi32", .{});
    dll_mod.linkSystemLibrary("mfplat", .{});
    dll_mod.linkSystemLibrary("mf", .{});
    dll_mod.linkSystemLibrary("mfuuid", .{});
    dll_mod.linkSystemLibrary("propsys", .{});
    dll_mod.linkSystemLibrary("user32", .{});

    const vcam_dll = b.addLibrary(.{
        .name = "YoriCameraVcam",
        .linkage = .dynamic,
        .root_module = dll_mod,
        .win32_module_definition = b.path("src/vcam_dll.def"),
    });
    b.installArtifact(vcam_dll);

    // ---- 2. yoricamera.exe (Windows 11 CLI: ADB -> H.264 MFT -> NV12 rotate/scale -> Virtual Camera) ----
    const cli_mod = b.createModule(.{
        .root_source_file = b.path("src/main.zig"),
        .target = target,
        .optimize = optimize,
        .link_libc = true,
        .link_libcpp = true,
    });
    cli_mod.addCSourceFile(.{
        .file = b.path("src/win_backend.cpp"),
        .flags = &.{
            "-std=c++20",
            "-fno-exceptions",
            "-fno-rtti",
            "-Wall",
            "-Wextra",
        },
    });
    cli_mod.addWin32ResourceFile(.{
        .file = b.path("src/yoricamera.rc"),
    });
    cli_mod.linkSystemLibrary("ole32", .{});
    cli_mod.linkSystemLibrary("oleaut32", .{});
    cli_mod.linkSystemLibrary("advapi32", .{});
    cli_mod.linkSystemLibrary("ws2_32", .{});
    cli_mod.linkSystemLibrary("mfplat", .{});
    cli_mod.linkSystemLibrary("mf", .{});
    cli_mod.linkSystemLibrary("mfuuid", .{});
    cli_mod.linkSystemLibrary("strmiids", .{});

    const cli_exe = b.addExecutable(.{
        .name = "yoricamera",
        .root_module = cli_mod,
    });
    b.installArtifact(cli_exe);

    // ---- 3. Host-native pure Zig unit tests (protocol, NV12 rotation/scaling, CLI parser) ----
    const test_mod = b.createModule(.{
        .root_source_file = b.path("src/tests.zig"),
        .target = b.graph.host,
        .optimize = optimize,
    });
    const unit_tests = b.addTest(.{ .root_module = test_mod });
    const run_unit_tests = b.addRunArtifact(unit_tests);
    b.step("test", "Run pure-Zig unit tests (protocol, NV12, CLI)").dependOn(&run_unit_tests.step);
}
