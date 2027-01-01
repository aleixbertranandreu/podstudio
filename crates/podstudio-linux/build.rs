//! Builds the sound plugin that PipeWire loads. The app carries it inside: see
//! src/sound.rs.

use std::env;
use std::path::PathBuf;
use std::process::Command;

fn main() {
    println!("cargo::rerun-if-changed=sound/plugin.rs");
    println!("cargo::rerun-if-changed=../podstudio-dsp/src/lib.rs");
    println!("cargo::rerun-if-changed=../podstudio-dsp/src/ears.bin");
    if env::var("CARGO_CFG_TARGET_OS").as_deref() != Ok("linux") {
        return;
    }
    let out = PathBuf::from(env::var_os("OUT_DIR").unwrap()).join("sound.so");
    let mut cmd = Command::new(env::var_os("RUSTC").unwrap());
    // Always optimized: it runs for every sound.
    cmd.args(["--edition=2021", "--crate-type=cdylib", "--crate-name=podstudio_sound"])
        .args(["-Copt-level=3", "-Cpanic=abort", "-Cstrip=symbols", "--target"])
        .arg(env::var_os("TARGET").unwrap());
    if let Some(linker) = env::var_os("RUSTC_LINKER") {
        cmd.arg(format!("-Clinker={}", linker.to_string_lossy()));
    }
    let status = cmd.arg("-o").arg(&out).arg("sound/plugin.rs").status();
    assert!(status.is_ok_and(|s| s.success()), "couldn't build the sound plugin");
}
