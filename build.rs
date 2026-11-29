use std::{env, fs, path::PathBuf, process::Command};

fn main() {
    println!("cargo:rerun-if-changed=assets/mandalens-sombre.ico");
    if env::var("CARGO_CFG_TARGET_OS").as_deref() != Ok("windows")
        || env::var("CARGO_CFG_TARGET_ENV").as_deref() != Ok("msvc")
    {
        return;
    }
    let out = PathBuf::from(env::var_os("OUT_DIR").unwrap_or_default());
    let resource = out.join("mandalens.res");
    let script = out.join("mandalens.rc");
    let Some(icon) = fs::canonicalize("assets/mandalens-sombre.ico").ok() else {
        println!("cargo:warning=Icône Windows MandaLens introuvable");
        return;
    };
    let path = icon.display().to_string();
    let path = path.strip_prefix(r"\\?\").unwrap_or(&path);
    let payload = format!("1 ICON \"{}\"", path.replace('\\', "\\\\"));
    if fs::write(&script, payload).is_err() {
        return;
    }
    let kit =
        env::var_os("ProgramFiles(x86)").map(|p| PathBuf::from(p).join("Windows Kits/10/bin"));
    let sdk = kit.and_then(|p| fs::read_dir(p).ok()).and_then(|entries| {
        entries
            .filter_map(Result::ok)
            .map(|e| e.path().join("x64/rc.exe"))
            .filter(|p| p.is_file())
            .max()
    });
    let rc = sdk.unwrap_or_else(|| PathBuf::from("rc.exe"));
    let mut output_arg = std::ffi::OsString::from("/fo");
    output_arg.push(&resource);
    if Command::new(rc)
        .arg("/nologo")
        .arg(output_arg)
        .arg(script)
        .status()
        .is_ok_and(|status| status.success())
    {
        println!("cargo:rustc-link-arg-bin=mandalens={}", resource.display());
    } else {
        println!("cargo:warning=Compilation de la ressource d’icône Windows indisponible");
    }
}
