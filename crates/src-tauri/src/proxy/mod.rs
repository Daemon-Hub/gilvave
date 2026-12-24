pub mod bridge;
pub mod peer_check;
pub mod policy;
pub mod status;
pub mod store;
pub mod upstream;

#[cfg(test)]
mod tests;

use std::{
    path::PathBuf,
    sync::{Arc, Mutex},
    time::{Duration, Instant},
};

use gilvave_core::{
    error::{ErrorCode, ErrorInfo},
    proxy::{
        ManualProxy, ProxyMode, ProxyPasswordChange, ProxySaveResult, ProxySecret,
        ProxySettingsView, ProxyStatus, ProxyTestResult,
    },
};
use tauri::{AppHandle, Emitter};
use tokio::sync::watch;

use crate::DbState;

use self::{
    bridge::{BridgeHandle, start_bridge},
    policy::TargetPolicy,
    status::test_proxy_connection,
    store::{
        android_port_file_path, apply_password_change, config_file_path, load_mode, load_password,
        save_mode_atomic,
    },
    upstream::ResolvedUpstream,
};

const TEST_RATE_LIMIT_INTERVAL: Duration = Duration::from_secs(2);

pub struct ProxyRuntimeState(pub Arc<ProxyManager>);

#[cfg(not(target_os = "android"))]
#[derive(Clone, Copy, PartialEq, Eq)]
enum ModeKind {
    System,
    Direct,
    Manual,
}

#[cfg(not(target_os = "android"))]
impl From<&ProxyMode> for ModeKind {
    fn from(mode: &ProxyMode) -> Self {
        match mode {
            ProxyMode::System => Self::System,
            ProxyMode::Direct => Self::Direct,
            ProxyMode::Manual(_) => Self::Manual,
        }
    }
}

struct ProxyInner {
    mode: ProxyMode,
    password: Option<ProxySecret>,
    #[cfg(not(target_os = "android"))]
    startup_mode_kind: ModeKind,
    bridge: Option<BridgeHandle>,
    status: ProxyStatus,
    last_test_at: Option<Instant>,
}

pub struct ProxyManager {
    config_path: PathBuf,
    android_port_path: PathBuf,
    policy: Arc<TargetPolicy>,
    upstream_tx: watch::Sender<Option<ResolvedUpstream>>,
    upstream_rx: watch::Receiver<Option<ResolvedUpstream>>,
    inner: Mutex<ProxyInner>,
    status_sink: Arc<Mutex<Option<AppHandle>>>,
}

impl ProxyManager {
    pub fn initialize(
        config_dir: PathBuf,
        data_dir: PathBuf,
        db: &DbState,
    ) -> Result<Arc<Self>, String> {
        let config_path = config_file_path(&config_dir);
        let android_port_path = android_port_file_path(&data_dir);
        let mode = load_mode(&config_path);
        let password = load_password(db);
        #[cfg(not(target_os = "android"))]
        let startup_mode_kind = ModeKind::from(&mode);

        let initial_upstream = match &mode {
            ProxyMode::Manual(manual) => {
                Some(ResolvedUpstream::from_manual(manual, password.clone()))
            }
            ProxyMode::System | ProxyMode::Direct => None,
        };
        let (upstream_tx, upstream_rx) = watch::channel(initial_upstream);
        let policy = Arc::new(TargetPolicy::from_compiled_endpoints());
        let status_sink: Arc<Mutex<Option<AppHandle>>> = Arc::new(Mutex::new(None));

        let initial_status = match &mode {
            ProxyMode::Manual(_) => ProxyStatus::Connecting,
            ProxyMode::System | ProxyMode::Direct => ProxyStatus::Inactive,
        };

        let manager = Arc::new(Self {
            config_path,
            android_port_path,
            policy,
            upstream_tx,
            upstream_rx,
            inner: Mutex::new(ProxyInner {
                mode: mode.clone(),
                password,
                #[cfg(not(target_os = "android"))]
                startup_mode_kind,
                bridge: None,
                status: initial_status,
                last_test_at: None,
            }),
            status_sink,
        });

        let bridge_port = if matches!(mode, ProxyMode::Manual(_)) {
            let handle = manager.spawn_bridge()?;
            let port = handle.port;
            if let Ok(mut guard) = manager.inner.lock() {
                guard.bridge = Some(handle);
            }
            Some(port)
        } else {
            None
        };

        #[cfg(target_os = "android")]
        store::write_android_bridge_port(&manager.android_port_path, bridge_port);
        #[cfg(not(target_os = "android"))]
        let _ = (bridge_port, &manager.android_port_path);

        Ok(manager)
    }

    pub fn attach_app_handle(&self, app_handle: AppHandle) {
        if let Ok(mut sink) = self.status_sink.lock() {
            *sink = Some(app_handle);
        }
    }

    pub fn startup_config(&self) -> (ProxyMode, Option<u16>) {
        let Ok(guard) = self.inner.lock() else {
            return (ProxyMode::System, None);
        };
        let port = guard.bridge.as_ref().map(|b| b.port);
        (guard.mode.clone(), port)
    }

    pub fn settings_view(&self) -> ProxySettingsView {
        let Ok(guard) = self.inner.lock() else {
            return ProxySettingsView {
                mode: ProxyMode::System,
                has_password: false,
                platform_supported: true,
                is_active_bridge: false,
                bridge_port: None,
            };
        };
        ProxySettingsView {
            mode: guard.mode.clone(),
            has_password: guard.password.is_some(),
            platform_supported: true,
            is_active_bridge: guard.bridge.is_some(),
            bridge_port: guard.bridge.as_ref().map(|b| b.port),
        }
    }

    pub fn current_status(&self) -> ProxyStatus {
        self.inner
            .lock()
            .map(|g| g.status.clone())
            .unwrap_or(ProxyStatus::Inactive)
    }

    pub fn save_settings(
        self: &Arc<Self>,
        db: &DbState,
        new_mode: ProxyMode,
        password_change: ProxyPasswordChange,
    ) -> Result<ProxySaveResult, ErrorInfo> {
        let existing_password = self.inner.lock().map(|g| g.password.clone()).map_err(|_| {
            ErrorInfo::from_code(ErrorCode::CommandExecutionFailed, "Proxy lock poisoned")
        })?;

        let effective_password =
            apply_password_change(db, existing_password.as_ref(), &password_change)
                .map_err(|e| ErrorInfo::from_code(ErrorCode::CommandExecutionFailed, e))?;

        save_mode_atomic(&self.config_path, &new_mode).map_err(|e| {
            tracing::error!(?e, path = %self.config_path.display(), "Failed saving proxy settings");
            ErrorInfo::from_code(ErrorCode::CommandExecutionFailed, e)
        })?;
        tracing::info!(path = %self.config_path.display(), "Saved proxy settings");

        let new_upstream = match &new_mode {
            ProxyMode::Manual(manual) => Some(ResolvedUpstream::from_manual(
                manual,
                effective_password.clone(),
            )),
            ProxyMode::System | ProxyMode::Direct => None,
        };
        let _ = self.upstream_tx.send(new_upstream);

        let (restart_required, bridge_port, new_status) = {
            let mut guard = self.inner.lock().map_err(|_| {
                ErrorInfo::from_code(ErrorCode::CommandExecutionFailed, "Proxy lock poisoned")
            })?;

            guard.mode = new_mode.clone();
            guard.password = effective_password;

            #[cfg(target_os = "android")]
            let restart_required = false;
            #[cfg(not(target_os = "android"))]
            let restart_required = ModeKind::from(&new_mode) != guard.startup_mode_kind;

            if matches!(new_mode, ProxyMode::Manual(_)) {
                if guard.bridge.is_none() {
                    let handle = self
                        .spawn_bridge()
                        .map_err(|e| ErrorInfo::from_code(ErrorCode::CommandExecutionFailed, e))?;
                    guard.bridge = Some(handle);
                }
                guard.status = ProxyStatus::Connecting;
            } else {
                if let Some(handle) = guard.bridge.take() {
                    handle.shutdown();
                }
                guard.status = ProxyStatus::Inactive;
            }

            let port = guard.bridge.as_ref().map(|b| b.port);
            (restart_required, port, guard.status.clone())
        };

        #[cfg(target_os = "android")]
        store::write_android_bridge_port(&self.android_port_path, bridge_port);

        self.emit_status(new_status.clone());

        Ok(ProxySaveResult {
            restart_required,
            bridge_port,
            status: new_status,
        })
    }

    pub async fn test_connection(
        &self,
        manual: ManualProxy,
        password_change: ProxyPasswordChange,
    ) -> Result<ProxyTestResult, ErrorInfo> {
        let resolved_password = {
            let mut guard = self.inner.lock().map_err(|_| {
                ErrorInfo::from_code(ErrorCode::CommandExecutionFailed, "Proxy lock poisoned")
            })?;
            let now = Instant::now();
            if let Some(prev) = guard.last_test_at
                && now.duration_since(prev) < TEST_RATE_LIMIT_INTERVAL
            {
                return Err(ErrorInfo::from_code(
                    ErrorCode::ProxyUnreachable,
                    "Please wait a moment before testing proxy again",
                ));
            }
            guard.last_test_at = Some(now);

            match password_change {
                ProxyPasswordChange::Keep => guard.password.clone(),
                ProxyPasswordChange::Clear => None,
                ProxyPasswordChange::Set(secret) => Some(secret),
            }
        };

        let upstream = ResolvedUpstream::from_manual(&manual, resolved_password);
        let latency_ms = test_proxy_connection(&upstream).await?;
        Ok(ProxyTestResult { latency_ms })
    }

    fn spawn_bridge(self: &Arc<Self>) -> Result<BridgeHandle, String> {
        let weak = Arc::downgrade(self);
        let status_cb: Arc<dyn Fn(ProxyStatus) + Send + Sync> = Arc::new(move |status| {
            if let Some(mgr) = weak.upgrade() {
                mgr.update_status(status);
            }
        });
        start_bridge(
            self.upstream_rx.clone(),
            Arc::clone(&self.policy),
            status_cb,
        )
    }

    fn update_status(&self, new_status: ProxyStatus) {
        let changed = if let Ok(mut guard) = self.inner.lock() {
            if guard.status == new_status {
                false
            } else {
                guard.status = new_status.clone();
                true
            }
        } else {
            false
        };
        if changed {
            self.emit_status(new_status);
        }
    }

    fn emit_status(&self, status: ProxyStatus) {
        if let Ok(sink) = self.status_sink.lock()
            && let Some(ref app_handle) = *sink
        {
            let _ = app_handle.emit("proxy://status", &status);
        }
    }
}
