use std::env;
use std::path::PathBuf;
use std::process::Command;

fn main() {
    println!("cargo:rerun-if-changed=assets/yoricamera.rc");
    println!("cargo:rerun-if-changed=../assets/yoricamera.ico");

    if env::var("CARGO_CFG_TARGET_OS").as_deref() != Ok("windows") {
        return;
    }

    let manifest_dir = PathBuf::from(env::var("CARGO_MANIFEST_DIR").unwrap());
    let out_dir = PathBuf::from(env::var("OUT_DIR").unwrap());
    let rc_file = manifest_dir.join("assets").join("yoricamera.rc");
    let res_file = out_dir.join("yoricamera.res");
    let obj_file = out_dir.join("yoricamera_res.o");

    // 1. Prefer llvm-rc + llvm-cvtres (clean Linux->Windows cross-compile and Windows LLVM).
    let rc_ok = Command::new("llvm-rc")
        .arg("/FO")
        .arg(&res_file)
        .arg(&rc_file)
        .status()
        .map(|s| s.success())
        .unwrap_or(false);

    if rc_ok {
        let cvt_ok = Command::new("llvm-cvtres")
            .arg("/MACHINE:X64")
            .arg(format!("/OUT:{}", obj_file.display()))
            .arg(&res_file)
            .status()
            .map(|s| s.success())
            .unwrap_or(false);
        if cvt_ok {
            println!("cargo:rustc-link-arg={}", obj_file.display());
            return;
        }
    }

    // 2. Fallback: windres (MinGW)
    for windres in ["x86_64-w64-mingw32-windres", "windres"] {
        let ok = Command::new(windres)
            .arg("-O")
            .arg("coff")
            .arg("-i")
            .arg(&rc_file)
            .arg("-o")
            .arg(&obj_file)
            .status()
            .map(|s| s.success())
            .unwrap_or(false);
        if ok {
            println!("cargo:rustc-link-arg={}", obj_file.display());
            return;
        }
    }

    // 3. Fallback: zig rc (generates .res which lld-link accepts directly)
    let zig_ok = Command::new("zig")
        .arg("rc")
        .arg("/FO")
        .arg(&res_file)
        .arg(&rc_file)
        .status()
        .map(|s| s.success())
        .unwrap_or(false);
    if zig_ok {
        println!("cargo:rustc-link-arg={}", res_file.display());
        return;
    }

    panic!("Failed to compile Windows icon resource (tried llvm-rc+llvm-cvtres, windres, zig rc)");
}
