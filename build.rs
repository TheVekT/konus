use std::env;
use std::path::PathBuf;
use std::process::Command;

fn main() {
    println!("cargo:rerun-if-changed=assets/konus.rc");
    println!("cargo:rerun-if-changed=assets/icon.ico");

    let target_os = env::var("CARGO_CFG_TARGET_OS").unwrap_or_default();
    if target_os != "windows" {
        return;
    }

    let manifest_dir = PathBuf::from(env::var("CARGO_MANIFEST_DIR").unwrap());
    let rc_path = manifest_dir.join("assets").join("konus.rc");
    let out_dir = PathBuf::from(env::var("OUT_DIR").unwrap());
    let target_env = env::var("CARGO_CFG_TARGET_ENV").unwrap_or_default();

    if target_env == "gnu" {
        let obj_path = out_dir.join("konus_res.o");
        let windres_candidates = ["x86_64-w64-mingw32-windres", "windres"];
        let mut compiled = false;

        for bin in windres_candidates {
            let status = Command::new(bin)
                .arg("-I")
                .arg(manifest_dir.join("assets"))
                .arg("-i")
                .arg(&rc_path)
                .arg("-o")
                .arg(&obj_path)
                .arg("-O")
                .arg("coff")
                .status();

            if matches!(status, Ok(s) if s.success()) {
                println!("cargo:rustc-link-arg-bins={}", obj_path.display());
                compiled = true;
                break;
            }
        }

        if !compiled {
            println!("cargo:warning=windres not found; konus.exe will be built without embedded icon.");
        }
    } else if target_env == "msvc" {
        let res_path = out_dir.join("konus_res.res");
        let rc_exe = find_windows_rc().unwrap_or_else(|| PathBuf::from("rc.exe"));
        let status = Command::new(&rc_exe)
            .arg("/nologo")
            .arg("/I")
            .arg(manifest_dir.join("assets"))
            .arg("/fo")
            .arg(&res_path)
            .arg(&rc_path)
            .status();

        if matches!(status, Ok(s) if s.success()) {
            println!("cargo:rustc-link-arg-bins={}", res_path.display());
        } else {
            println!("cargo:warning=rc.exe not found; konus.exe will be built without embedded icon.");
        }
    }
}

fn find_windows_rc() -> Option<PathBuf> {
    if Command::new("rc.exe")
        .arg("/?")
        .stdout(std::process::Stdio::null())
        .stderr(std::process::Stdio::null())
        .status()
        .is_ok()
    {
        return Some(PathBuf::from("rc.exe"));
    }

    let kits_root = PathBuf::from(r"C:\Program Files (x86)\Windows Kits\10\bin");
    let mut candidates: Vec<PathBuf> = std::fs::read_dir(&kits_root)
        .ok()?
        .flatten()
        .map(|e| e.path())
        .filter(|p| p.is_dir())
        .collect();
    candidates.sort();
    candidates.reverse();

    for ver_dir in candidates {
        for arch in ["x64", "x86"] {
            let rc = ver_dir.join(arch).join("rc.exe");
            if rc.is_file() {
                return Some(rc);
            }
        }
    }
    None
}
