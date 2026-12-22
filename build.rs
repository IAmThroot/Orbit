fn main() {
    let config = slint_build::CompilerConfiguration::new()
        .with_style("material".into());
    slint_build::compile_with_config("ui/app.slint", config)
        .expect("failed to compile ui/app.slint");

    // Windows: set MPV_LIB_DIR to the folder holding mpv.lib (or mpv.lib inside lib/).
    println!("cargo:rerun-if-env-changed=MPV_LIB_DIR");
    let target_os = std::env::var("CARGO_CFG_TARGET_OS").unwrap_or_default();
    if let Ok(dir) = std::env::var("MPV_LIB_DIR") {
        let p = std::path::Path::new(&dir);
        println!("cargo:rustc-link-search=native={}", p.display());
        let lib_sub = p.join("lib");
        if lib_sub.is_dir() {
            println!("cargo:rustc-link-search=native={}", lib_sub.display());
        }
        if target_os == "windows" && !p.join("mpv.lib").exists() && !lib_sub.join("mpv.lib").exists() {
            println!(
                "cargo:warning=mpv.lib not found in MPV_LIB_DIR ({}). Generate it from mpv.def using: lib /def:mpv.def /out:mpv.lib /machine:x64",
                p.display()
            );
        }
    } else if target_os == "windows" {
        println!(
            "cargo:warning=MPV_LIB_DIR is not set. Set MPV_LIB_DIR to the folder containing mpv.lib before building on Windows."
        );
    }
    println!("cargo:rustc-link-lib=mpv");

    if target_os == "windows" {
        if let Ok(out_dir) = std::env::var("OUT_DIR") {
            let out = std::path::Path::new(&out_dir);
            let rc_path = out.join("orbit.rc");
            let res_path = out.join("orbit.res");
            let ico = std::fs::canonicalize("assets/icons/orbit.ico")
                .unwrap_or_else(|_| std::path::PathBuf::from("assets/icons/orbit.ico"));
            let ico_str = ico.to_string_lossy().replace('\\', "\\\\");
            let _ = std::fs::write(&rc_path, format!("1 ICON \"{ico_str}\"\n"));
            let ok = std::process::Command::new("rc.exe")
                .args(["/nologo", "/fo"])
                .arg(&res_path)
                .arg(&rc_path)
                .status()
                .is_ok_and(|s| s.success());
            if ok && res_path.exists() {
                println!("cargo:rustc-link-arg-bins={}", res_path.display());
            } else {
                println!("cargo:warning=rc.exe not found; orbit.exe will rely on installer orbit.ico");
            }
        }
    }
}
