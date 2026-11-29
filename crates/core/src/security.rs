#[cfg(not(target_os = "android"))]
use keyring::Entry;

#[cfg(not(target_os = "android"))]
fn get_keyring(key: &str) -> Result<Entry, String> {
    Entry::new("gilvave-app", key).map_err(|e| format!("Keyring init failed for {key}: {e}"))
}

#[cfg(not(target_os = "android"))]
pub fn get_access_token() -> Result<String, String> {
    match get_keyring("access_token")?.get_password() {
        Ok(val) => Ok(val),
        Err(keyring::Error::NoEntry) => Ok(String::new()),
        Err(e) => Err(format!("Failed to read access_token from keyring: {e}")),
    }
}

#[cfg(not(target_os = "android"))]
pub fn get_refresh_token() -> Result<String, String> {
    match get_keyring("refresh_token")?.get_password() {
        Ok(val) => Ok(val),
        Err(keyring::Error::NoEntry) => Ok(String::new()),
        Err(e) => Err(format!("Failed to read refresh_token from keyring: {e}")),
    }
}

#[cfg(not(target_os = "android"))]
pub fn set_access_token(token: &str) -> Result<(), String> {
    let entry = get_keyring("access_token")?;
    if token.is_empty() {
        match entry.delete_credential() {
            Ok(()) | Err(keyring::Error::NoEntry) => Ok(()),
            Err(e) => Err(format!("Failed to delete access_token from keyring: {e}")),
        }
    } else {
        entry
            .set_password(token)
            .map_err(|e| format!("Failed to store access_token in keyring: {e}"))
    }
}

#[cfg(not(target_os = "android"))]
pub fn set_refresh_token(token: &str) -> Result<(), String> {
    let entry = get_keyring("refresh_token")?;
    if token.is_empty() {
        match entry.delete_credential() {
            Ok(()) | Err(keyring::Error::NoEntry) => Ok(()),
            Err(e) => Err(format!("Failed to delete refresh_token from keyring: {e}")),
        }
    } else {
        entry
            .set_password(token)
            .map_err(|e| format!("Failed to store refresh_token in keyring: {e}"))
    }
}

// In-memory token storage for Android platform
#[cfg(target_os = "android")]
use std::sync::RwLock;

#[cfg(target_os = "android")]
static ACCESS_TOKEN: RwLock<String> = RwLock::new(String::new());

#[cfg(target_os = "android")]
static REFRESH_TOKEN: RwLock<String> = RwLock::new(String::new());

#[cfg(target_os = "android")]
pub fn get_access_token() -> Result<String, String> {
    ACCESS_TOKEN
        .read()
        .map(|t| t.clone())
        .map_err(|e| format!("Access token lock poisoned: {e}"))
}

#[cfg(target_os = "android")]
pub fn get_refresh_token() -> Result<String, String> {
    REFRESH_TOKEN
        .read()
        .map(|t| t.clone())
        .map_err(|e| format!("Refresh token lock poisoned: {e}"))
}

#[cfg(target_os = "android")]
pub fn set_access_token(token: &str) -> Result<(), String> {
    let mut lock = ACCESS_TOKEN
        .write()
        .map_err(|e| format!("Access token lock poisoned: {e}"))?;
    *lock = token.to_string();
    Ok(())
}

#[cfg(target_os = "android")]
pub fn set_refresh_token(token: &str) -> Result<(), String> {
    let mut lock = REFRESH_TOKEN
        .write()
        .map_err(|e| format!("Refresh token lock poisoned: {e}"))?;
    *lock = token.to_string();
    Ok(())
}
