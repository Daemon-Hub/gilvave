mod commands;
mod connection;

use futures_channel::mpsc::UnboundedSender;
use futures_util::lock::Mutex;
use gilvave_core::dto::ws::ServerSend;
use std::sync::{
    Arc, LazyLock,
    atomic::{AtomicBool, AtomicU64},
};

pub(super) static IS_LISTENING: AtomicBool = AtomicBool::new(false);
pub(super) static LISTENER_GEN: AtomicU64 = AtomicU64::new(0);
pub(super) static SENDER: LazyLock<Arc<Mutex<Option<UnboundedSender<ServerSend>>>>> =
    LazyLock::new(|| Arc::new(Mutex::new(None)));

/// WebSocket gateway client managing lifecycle, reconnection, and outbound commands.
pub struct WsService;
