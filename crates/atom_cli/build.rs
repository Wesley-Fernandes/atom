use std::path::{Path, PathBuf};
use std::process::Command;

fn find_rc() -> Option<PathBuf> {
    if let Some(p) = std::env::var_os("RC") {
        let p = PathBuf::from(p);
        if p.is_file() {
            return Some(p);
        }
    }
    if let Some(kits) = std::env::var_os("ProgramFiles(x86)") {
        let bin = PathBuf::from(kits)
            .join("Windows Kits")
            .join("10")
            .join("bin");
        if let Ok(entries) = std::fs::read_dir(&bin) {
            let mut versions: Vec<PathBuf> = entries
                .filter_map(|e| e.ok().map(|e| e.path()))
                .filter(|p| p.is_dir())
                .collect();
            versions.sort();
            versions.reverse();
            for version in versions {
                for arch in ["x64", "x86", "arm64"] {
                    let cand = version.join(arch).join("rc.exe");
                    if cand.is_file() {
                        return Some(cand);
                    }
                }
            }
        }
    }
    for dir in std::env::split_paths(&std::env::var_os("PATH").unwrap_or_default()) {
        let cand = dir.join("rc.exe");
        if cand.is_file() {
            return Some(cand);
        }
    }
    None
}

fn main() {
    let manifest_dir = PathBuf::from(std::env::var("CARGO_MANIFEST_DIR").unwrap());
    let ico = manifest_dir
        .join("..")
        .join("..")
        .join("scripts")
        .join("logo.ico");
    println!("cargo:rerun-if-changed={}", ico.display());
    println!("cargo:rerun-if-changed=build.rs");

    if std::env::var("CARGO_CFG_TARGET_OS").as_deref() != Ok("windows") {
        return;
    }
    if !ico.is_file() {
        println!(
            "cargo:warning=icone nao encontrado em {}; executavel ficara sem icone",
            ico.display()
        );
        return;
    }

    let Some(rc) = find_rc() else {
        println!("cargo:warning=rc.exe nao encontrado; executavel ficara sem icone");
        return;
    };

    let out_dir = PathBuf::from(std::env::var("OUT_DIR").unwrap());
    let rc_file = out_dir.join("atom_icon.rc");
    let res_file = out_dir.join("atom_icon.res");

    let ico_escaped = ico.to_string_lossy().replace('\\', "\\\\");
    if let Err(err) = std::fs::write(&rc_file, format!("1 ICON \"{ico_escaped}\"\n")) {
        println!("cargo:warning=falha ao gravar .rc: {err}");
        return;
    }

    let status = Command::new(&rc)
        .arg("/nologo")
        .arg("/fo")
        .arg(&res_file)
        .arg(&rc_file)
        .status();

    match status {
        Ok(s) if s.success() && Path::new(&res_file).is_file() => {
            println!("cargo:rustc-link-arg={}", res_file.display());
        }
        Ok(s) => println!(
            "cargo:warning=rc.exe falhou (codigo {:?}); executavel ficara sem icone",
            s.code()
        ),
        Err(err) => println!("cargo:warning=falha ao executar rc.exe: {err}"),
    }
}
