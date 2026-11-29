//! Builds the Go server and hands its path to `include_bytes!` in
//! `src/server.rs`, so `ttrpg-core.exe` carries the server inside.
//!
//! Set `TTRPG_CORE_SERVER_BIN` to a prebuilt server binary to skip `go build`
//! (CI builds the server once and reuses it).

use std::env;
use std::path::PathBuf;
use std::process::Command;

fn main() {
    println!("cargo:rerun-if-env-changed=TTRPG_CORE_SERVER_BIN");
    let out = PathBuf::from(env::var("OUT_DIR").expect("OUT_DIR is set by cargo"));
    let target_os = env::var("CARGO_CFG_TARGET_OS").expect("CARGO_CFG_TARGET_OS is set by cargo");
    let exe = if target_os == "windows" {
        "ttrpg-core-server.exe"
    } else {
        "ttrpg-core-server"
    };
    let dest = out.join(exe);

    if let Ok(prebuilt) = env::var("TTRPG_CORE_SERVER_BIN") {
        println!("cargo:rerun-if-changed={prebuilt}");
        std::fs::copy(&prebuilt, &dest)
            .unwrap_or_else(|err| panic!("copy server binary {prebuilt}: {err}"));
    } else {
        build_server(&target_os, &dest);
    }
    println!(
        "cargo:rustc-env=TTRPG_CORE_SERVER_BIN_PATH={}",
        dest.display()
    );
}

fn build_server(target_os: &str, dest: &PathBuf) {
    let manifest = PathBuf::from(env::var("CARGO_MANIFEST_DIR").expect("set by cargo"));
    let root = manifest
        .parent()
        .expect("client/ lives inside the repository");
    for path in [
        "cmd",
        "internal",
        "web/dist",
        "web/embed.go",
        "go.mod",
        "go.sum",
    ] {
        println!("cargo:rerun-if-changed={}", root.join(path).display());
    }

    let goos = match target_os {
        "macos" => "darwin",
        other => other,
    };
    let goarch = match env::var("CARGO_CFG_TARGET_ARCH").as_deref() {
        Ok("x86_64") => "amd64",
        Ok("aarch64") => "arm64",
        Ok(other) => panic!("unsupported target architecture {other}"),
        Err(err) => panic!("CARGO_CFG_TARGET_ARCH: {err}"),
    };

    let status = Command::new("go")
        .current_dir(root)
        .env("CGO_ENABLED", "0")
        .env("GOOS", goos)
        .env("GOARCH", goarch)
        .args([
            "build",
            "-trimpath",
            "-buildvcs=false",
            "-ldflags",
            "-s -w",
            "-o",
        ])
        .arg(dest)
        .arg("./cmd/ttrpg-core-server")
        .status()
        .unwrap_or_else(|err| {
            panic!("run `go build` for the embedded server (is Go installed?): {err}")
        });
    assert!(status.success(), "`go build` of the embedded server failed");
}
