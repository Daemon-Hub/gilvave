use gilvave_core::{
    dto::servers::{Server, ServerCreateInfo, ServerSmallPart},
    ids::ServerId,
};
use sycamore::prelude::*;

use crate::{
    components::common::{ChannelContext, ServerContext, UiModalContext},
    http::api::Api,
};

pub fn select_server(server_id: ServerId) {
    open_server(
        server_id,
        use_context(),
        use_context(),
        use_context(),
        ServerTarget::Channels,
    );
}

#[derive(Clone, Copy, PartialEq)]
pub(crate) enum ServerTarget {
    Channels,
    Settings,
}

pub(crate) fn open_server(
    server_id: ServerId,
    context: ServerContext,
    channels: ChannelContext,
    modal: UiModalContext,
    target: ServerTarget,
) {
    let selected = context.current.with_untracked(|s| {
        s.as_ref()
            .filter(|srv| srv.id == server_id)
            .map(|srv| srv.owner_id)
    });
    if let Some(owner) = selected
        && owner != gilvave_core::ids::UserId::nil()
    {
        match target {
            ServerTarget::Channels => channels.current.set(None),
            ServerTarget::Settings => modal.is_server_settings_open.set(true),
        }
        return;
    }
    if selected.is_none() {
        let Some(small) = context
            .list
            .with_untracked(|l| l.iter().find(|s| s.id == server_id).cloned())
        else {
            return;
        };
        modal.selected_dm_name.set(None);
        channels.current.set(None);
        channels.messages.set(Vec::new());
        context.current.set(Some(Server {
            id: small.id,
            owner_id: gilvave_core::ids::UserId::nil(),
            name: small.name,
            description: String::new(),
            icon_url: small.icon_url,
            cover: String::new(),
            is_public: false,
            members_count: 1,
            created_at: time::OffsetDateTime::UNIX_EPOCH,
        }));
    }
    wasm_bindgen_futures::spawn_local(async move {
        let result = Api::get_server_by_id(server_id).await;
        if !context.current.is_alive()
            || !context
                .current
                .with_untracked(|s| s.as_ref().is_some_and(|srv| srv.id == server_id))
        {
            return;
        }
        match result {
            Ok(server) => {
                context.current.set(Some(server));
                if target == ServerTarget::Settings
                    && !modal.is_profile_settings_open.get_untracked()
                {
                    modal.is_server_settings_open.set(true);
                }
            }
            Err(_) => crate::components::ui::context_menu::show_toast(
                &modal,
                true,
                "Не удалось загрузить настройки сервера".into(),
            ),
        }
    });
}

pub(super) fn create_server(
    server_list: Signal<Vec<ServerSmallPart>>,
    server_info: ServerCreateInfo,
) {
    wasm_bindgen_futures::spawn_local(async move {
        if let Ok(server) = Api::create_server(server_info).await {
            #[cfg(target_arch = "wasm32")]
            super::server_overview_modal::add_owned_server_id(server.id);

            server_list.update(|list| {
                list.push(ServerSmallPart {
                    id: server.id,
                    name: server.name,
                    icon_url: server.icon_url,
                    is_owner: true,
                })
            });
        }
    });
}
