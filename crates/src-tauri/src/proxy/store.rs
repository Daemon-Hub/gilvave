use std::{
    fs,
    io::Write,
    path::{Path, PathBuf},
};

use gilvave_core::proxy::{ProxyMode, ProxyPasswordChange, ProxySecret};

use crate::DbState;

const PROXY_CONFIG_FILENAME: &str = "proxy_settings.json";
const ANDROID_BRIDGE_PORT_FILENAME: &str = "proxy_bridge_port";
#[cfg(target_os = "android")]
const ANDROID_DB_PROXY_PASSWORD_KEY: &str = "proxy_password";

pub fn config_file_path(config_dir: &Path) -> PathBuf {
    config_dir.join(PROXY_CONFIG_FILENAME)
}

pub fn android_port_file_path(data_dir: &Path) -> PathBuf {
    data_dir.join(ANDROID_BRIDGE_PORT_FILENAME)
}

pub fn load_mode(path: &Path) -> ProxyMode {
    let Ok(bytes) = fs::read(path) else {
        return ProxyMode::System;
    };
    match serde_json::from_slice::<ProxyMode>(&bytes) {
        Ok(mode) => mode,
        Err(err) => {
            tracing::warn!(?err, "Invalid proxy_settings.json; falling back to System");
            ProxyMode::System
        }
    }
}

pub fn save_mode_atomic(path: &Path, mode: &ProxyMode) -> Result<(), String> {
    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent)
            .map_err(|e| format!("Failed creating proxy config directory: {e}"))?;
    }
    let json = serde_json::to_vec_pretty(mode)
        .map_err(|e| format!("Failed serializing proxy mode: {e}"))?;
    let tmp_path = path.with_extension("json.tmp");
    {
        let mut file = fs::File::create(&tmp_path)
            .map_err(|e| format!("Failed creating temp proxy config: {e}"))?;
        file.write_all(&json)
            .map_err(|e| format!("Failed writing temp proxy config: {e}"))?;
        file.sync_all()
            .map_err(|e| format!("Failed syncing temp proxy config: {e}"))?;
    }
    fs::rename(&tmp_path, path).map_err(|e| format!("Failed replacing proxy config: {e}"))?;
    Ok(())
}

pub fn load_password(db: &DbState) -> Option<ProxySecret> {
    #[cfg(not(target_os = "android"))]
    {
        let _ = db;
        match gilvave_core::security::get_proxy_password() {
            Ok(Some(raw)) => ProxySecret::try_new(raw).ok(),
            Ok(None) => None,
            Err(err) => {
                tracing::warn!(?err, "Failed reading proxy password from OS keyring");
                None
            }
        }
    }

    #[cfg(target_os = "android")]
    {
        // TODO(security): Encrypt proxy_password via Android Keystore AES-GCM instead of SQLite
        // plaintext, aligned with migrating Android auth tokens out of SQLite.
        if let Ok(guard) = db.lock()
            && let Some(ref conn) = *guard
            && let Ok(Some(raw)) = crate::database::get_token(conn, ANDROID_DB_PROXY_PASSWORD_KEY)
            && !raw.is_empty()
        {
            return ProxySecret::try_new(raw).ok();
        }
        None
    }
}

pub fn apply_password_change(
    db: &DbState,
    existing: Option<&ProxySecret>,
    change: &ProxyPasswordChange,
) -> Result<Option<ProxySecret>, String> {
    match change {
        ProxyPasswordChange::Keep => Ok(existing.cloned()),
        ProxyPasswordChange::Clear => {
            if existing.is_some() {
                persist_password(db, None)?;
            }
            Ok(None)
        }
        ProxyPasswordChange::Set(secret) => {
            persist_password(db, Some(secret.expose()))?;
            Ok(Some(secret.clone()))
        }
    }
}

fn persist_password(db: &DbState, value: Option<&str>) -> Result<(), String> {
    #[cfg(not(target_os = "android"))]
    {
        let _ = db;
        gilvave_core::security::set_proxy_password(value)
    }

    #[cfg(target_os = "android")]
    {
        let guard = db
            .lock()
            .map_err(|_| "Database mutex poisoned while storing proxy password".to_string())?;
        let Some(ref conn) = *guard else {
            if value.is_none() {
                return Ok(());
            }
            return Err("Local storage unavailable for proxy password".to_string());
        };
        crate::database::set_token(
            conn,
            ANDROID_DB_PROXY_PASSWORD_KEY,
            value.unwrap_or_default(),
        )
        .map_err(|e| format!("Failed saving proxy password: {e}"))
    }
}

#[cfg(target_os = "android")]
pub fn write_android_bridge_port(path: &Path, port: Option<u16>) {
    match port {
        Some(p) => {
            if let Some(parent) = path.parent() {
                let _ = fs::create_dir_all(parent);
            }
            if let Err(err) = fs::write(path, p.to_string()) {
                tracing::warn!(?err, "Failed writing proxy_bridge_port file");
            }
        }
        None => {
            if path.exists()
                && let Err(err) = fs::remove_file(path)
            {
                tracing::warn!(?err, "Failed removing proxy_bridge_port file");
            }
        }
    }
}
