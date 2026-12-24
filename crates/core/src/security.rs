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

#[cfg(not(target_os = "android"))]
pub fn get_proxy_password() -> Result<Option<String>, String> {
    match get_keyring("proxy_password")?.get_password() {
        Ok(val) if val.is_empty() => Ok(None),
        Ok(val) => Ok(Some(val)),
        Err(keyring::Error::NoEntry) => Ok(None),
        Err(e) => Err(format!("Failed to read proxy_password from keyring: {e}")),
    }
}

#[cfg(not(target_os = "android"))]
pub fn set_proxy_password(password: Option<&str>) -> Result<(), String> {
    let entry = get_keyring("proxy_password")?;
    match password {
        None | Some("") => match entry.delete_credential() {
            Ok(()) | Err(keyring::Error::NoEntry) => Ok(()),
            Err(e) => Err(format!("Failed to delete proxy_password from keyring: {e}")),
        },
        Some(secret) => entry
            .set_password(secret)
            .map_err(|e| format!("Failed to store proxy_password in keyring: {e}")),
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
static PROXY_PASSWORD: RwLock<Option<String>> = RwLock::new(None);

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

#[cfg(target_os = "android")]
pub fn get_proxy_password() -> Result<Option<String>, String> {
    PROXY_PASSWORD
        .read()
        .map(|p| p.clone())
        .map_err(|e| format!("Proxy password lock poisoned: {e}"))
}

#[cfg(target_os = "android")]
pub fn set_proxy_password(password: Option<&str>) -> Result<(), String> {
    let mut lock = PROXY_PASSWORD
        .write()
        .map_err(|e| format!("Proxy password lock poisoned: {e}"))?;
    *lock = password.filter(|s| !s.is_empty()).map(str::to_string);
    Ok(())
}
