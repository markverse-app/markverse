use std::{
    env,
    path::{Path, PathBuf},
    process::Command,
};

fn main() {
    println!("cargo:rerun-if-changed=build.rs");
    println!("cargo:rerun-if-changed=resources/markverse.rc");
    println!("cargo:rerun-if-changed=resources/markverse.ico");
    println!("cargo:rerun-if-changed=resources/markverse-doc.ico");

    if env::var("CARGO_CFG_TARGET_OS").as_deref() == Ok("windows") {
        // Match the native UI stack budget on macOS. Reserve address space;
        // Windows commits pages on demand rather than allocating 8 MiB upfront.
        let is_msvc = env::var("CARGO_CFG_TARGET_ENV").as_deref() == Ok("msvc");
        let stack_arg = if is_msvc {
            "/STACK:8388608"
        } else {
            "-Wl,--stack,8388608"
        };
        println!("cargo:rustc-link-arg={stack_arg}");

        if is_msvc && let Some(res_path) = compile_windows_resources() {
            println!("cargo:rustc-link-arg-bin=markverse={}", res_path.display());
        }
    }
}

fn compile_windows_resources() -> Option<PathBuf> {
    let manifest_dir = PathBuf::from(env::var("CARGO_MANIFEST_DIR").ok()?);
    let rc_file = manifest_dir.join("resources").join("markverse.rc");
    if !rc_file.is_file() {
        return None;
    }
    let out_dir = PathBuf::from(env::var("OUT_DIR").ok()?);
    let res_file = out_dir.join("markverse.res");
    let Some(rc_exe) = find_rc_exe() else {
        println!("cargo:warning=rc.exe not found; skipping markverse.rc (no icons/VERSIONINFO)");
        return None;
    };

    let pkg_ver = env::var("CARGO_PKG_VERSION").unwrap_or_else(|_| "0.1.0".into());
    let core_ver = pkg_ver.split('-').next().unwrap_or("0.1.0");
    let mut nums = core_ver.split('.').map(|s| s.parse::<u16>().unwrap_or(0));
    let major = nums.next().unwrap_or(0);
    let minor = nums.next().unwrap_or(1);
    let patch = nums.next().unwrap_or(0);

    let status = match Command::new(&rc_exe)
        .arg("/nologo")
        .arg(format!("/DMV_VER_MAJOR={major}"))
        .arg(format!("/DMV_VER_MINOR={minor}"))
        .arg(format!("/DMV_VER_PATCH={patch}"))
        .arg(format!("/DMV_VER_STR=\"{pkg_ver}\""))
        .arg("/fo")
        .arg(&res_file)
        .arg("/I")
        .arg(manifest_dir.join("resources"))
        .arg(&rc_file)
        .status()
    {
        Ok(status) => status,
        Err(err) => {
            println!("cargo:warning=failed to run rc.exe ({err}); skipping markverse.rc");
            return None;
        }
    };

    if status.success() && res_file.is_file() {
        Some(res_file)
    } else {
        println!("cargo:warning=rc.exe failed to compile resources/markverse.rc");
        None
    }
}

fn find_rc_exe() -> Option<PathBuf> {
    if Command::new("rc.exe")
        .arg("/?")
        .output()
        .is_ok_and(|o| o.status.success() || !o.stdout.is_empty() || !o.stderr.is_empty())
    {
        return Some(PathBuf::from("rc.exe"));
    }

    let arch_dir = match env::var("CARGO_CFG_TARGET_ARCH").as_deref() {
        Ok("aarch64") => "arm64",
        Ok("x86") => "x86",
        _ => "x64",
    };

    for root_var in ["ProgramFiles(x86)", "ProgramFiles"] {
        let Some(root) = env::var_os(root_var) else {
            continue;
        };
        let kits_bin = Path::new(&root).join("Windows Kits").join("10").join("bin");
        let Ok(entries) = std::fs::read_dir(&kits_bin) else {
            continue;
        };
        let mut versions: Vec<PathBuf> = entries
            .filter_map(|e| e.ok().map(|e| e.path()))
            .filter(|p| p.is_dir())
            .collect();
        versions.sort();
        for dir in versions.into_iter().rev() {
            let candidate = dir.join(arch_dir).join("rc.exe");
            if candidate.is_file() {
                return Some(candidate);
            }
        }
    }
    None
}
