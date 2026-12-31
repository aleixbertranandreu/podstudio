//! Builds the Spatial Audio plugin that PipeWire loads. The app carries it inside: see
//! src/spatial.rs.

use std::env;
use std::path::PathBuf;
use std::process::Command;

fn main() {
    println!("cargo::rerun-if-changed=spatial/plugin.rs");
    println!("cargo::rerun-if-changed=spatial/ears.bin");
    if env::var("CARGO_CFG_TARGET_OS").as_deref() != Ok("linux") {
        return;
    }
    let out = PathBuf::from(env::var_os("OUT_DIR").unwrap()).join("spatial.so");
    let mut cmd = Command::new(env::var_os("RUSTC").unwrap());
    // Always optimized: it runs for every sound.
    cmd.args(["--edition=2021", "--crate-type=cdylib", "--crate-name=podstudio_spatial"])
        .args(["-Copt-level=3", "-Cpanic=abort", "-Cstrip=symbols", "--target"])
        .arg(env::var_os("TARGET").unwrap());
    if let Some(linker) = env::var_os("RUSTC_LINKER") {
        cmd.arg(format!("-Clinker={}", linker.to_string_lossy()));
    }
    let status = cmd.arg("-o").arg(&out).arg("spatial/plugin.rs").status();
    assert!(status.is_ok_and(|s| s.success()), "couldn't build the Spatial Audio plugin");
}
