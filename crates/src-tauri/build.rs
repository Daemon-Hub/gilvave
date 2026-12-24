use std::{env, fs, path::PathBuf};

fn main() {
    println!("cargo:rerun-if-env-changed=GILVAVE_EXTRA_CA_PEM");

    let out_dir = PathBuf::from(env::var_os("OUT_DIR").unwrap_or_default());
    let dest = out_dir.join("extra_ca.pem");

    if let Some(ca_path) = env::var_os("GILVAVE_EXTRA_CA_PEM")
        && !ca_path.is_empty()
    {
        write_extra_ca(&PathBuf::from(&ca_path), &dest, "GILVAVE_EXTRA_CA_PEM");
    } else if env::var("CARGO_CFG_TARGET_OS").as_deref() == Ok("android")
        && let Some(manifest_dir) = env::var_os("CARGO_MANIFEST_DIR")
    {
        // TODO(security): Remove this dev fallback before production release, aligned with
        // res/xml/network_security_config.xml moving @raw/local_ca into <debug-overrides>.
        let android_ca =
            PathBuf::from(manifest_dir).join("gen/android/app/src/main/res/raw/local_ca.crt");
        if android_ca.exists() {
            write_extra_ca(&android_ca, &dest, "res/raw/local_ca.crt");
        } else {
            let _ = fs::write(&dest, b"");
        }
    } else {
        let _ = fs::write(&dest, b"");
    }

    tauri_build::build()
}

fn write_extra_ca(src: &PathBuf, dest: &PathBuf, label: &str) {
    println!("cargo:rerun-if-changed={}", src.display());
    match fs::read(src) {
        Ok(bytes) => {
            if let Err(err) = fs::write(dest, bytes) {
                println!(
                    "cargo:warning=Failed to write extra_ca.pem from {}: {err}",
                    src.display()
                );
            }
        }
        Err(err) => {
            println!(
                "cargo:warning=Failed to read {label} ({}): {err}",
                src.display()
            );
            let _ = fs::write(dest, b"");
        }
    }
}
