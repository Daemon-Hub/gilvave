//! Contextual menu items for server icons and channel tree items.

use super::clipboard::copy_to_clipboard;
use super::types::ContextMenuItem;
use crate::components::common::{ChannelContext, ServerContext, UiModalContext};
use std::rc::Rc;
use web_sys::Element;

#[allow(dead_code)]
pub(crate) fn build_dm_menu(
    dm_el: &Element,
    modal_ctx: Option<&UiModalContext>,
    channel_ctx: Option<&ChannelContext>,
) -> Option<Vec<ContextMenuItem>> {
    let ch_id_str = dm_el.get_attribute("data-channel-id").unwrap_or_default();
    let ch_name = dm_el.get_attribute("data-channel-name").unwrap_or_default();
    let u_name = dm_el.get_attribute("data-username").unwrap_or_default();
    let ch_id = gilvave_core::ids::ChannelId::try_from(ch_id_str.as_str()).ok()?;

    let mut items = Vec::new();

    // 1. Open chat
    if let Some(m_ctx) = modal_ctx {
        let dm_name = format!("@{ch_name}");
        let c_ctx = channel_ctx.cloned();
        let m_ctx_clone = *m_ctx;
        let name_open = dm_name.clone();
        items.push(ContextMenuItem {
            label: "Открыть чат".to_string(),
            icon: "message",
            shortcut: None,
            danger: false,
            separator_above: false,
            on_click: Rc::new(move || {
                if let Some(c) = c_ctx.as_ref() {
                    c.current
                        .set(Some(gilvave_core::dto::servers::channels::ChannelView {
                            id: ch_id,
                            name: name_open.clone(),
                            r#type: gilvave_core::dto::servers::channels::ChannelType::DIRECT,
                            position: 0,
                        }));
                }
                m_ctx_clone.selected_dm_name.set(Some(name_open.clone()));
                m_ctx_clone
                    .home_tab
                    .set(crate::components::common::HomeTab::Chats);
            }),
        });
    }

    // 2. Copy username
    if !u_name.is_empty() {
        let u_copy = format!("@{u_name}");
        items.push(ContextMenuItem {
            label: "Копировать имя пользователя".to_string(),
            icon: "copy",
            shortcut: None,
            danger: false,
            separator_above: false,
            on_click: Rc::new(move || copy_to_clipboard(&u_copy)),
        });
    }

    // 3. Clear chat (red danger button)
    let m_ctx = modal_ctx.copied();
    items.push(ContextMenuItem {
        label: "Очистить чат".to_string(),
        icon: "trash",
        shortcut: None,
        danger: true,
        separator_above: true,
        on_click: Rc::new(move || {
            let modal = m_ctx;
            wasm_bindgen_futures::spawn_local(async move {
                if crate::gateway::service::WsService::clear_channel_messages(ch_id)
                    .await
                    .is_err()
                    && let Some(modal) = modal
                {
                    super::clipboard::show_toast(&modal, true, "Не удалось очистить чат".into());
                }
            });
        }),
    });

    Some(items)
}

#[allow(dead_code)]
pub(crate) fn build_channel_menu(ch_el: &Element) -> Vec<ContextMenuItem> {
    let mut items = Vec::new();
    let ch_id = ch_el.get_attribute("data-channel-id").unwrap_or_default();
    let ch_name = ch_el.get_attribute("data-channel-name").unwrap_or_default();

    let n_copy = ch_name.clone();
    items.push(ContextMenuItem {
        label: format!("Скопировать #{n_copy}"),
        icon: "channel",
        shortcut: None,
        danger: false,
        separator_above: false,
        on_click: Rc::new(move || copy_to_clipboard(&n_copy)),
    });

    let id_copy = ch_id;
    items.push(ContextMenuItem {
        label: "Скопировать ID канала".to_string(),
        icon: "info",
        shortcut: None,
        danger: false,
        separator_above: false,
        on_click: Rc::new(move || copy_to_clipboard(&id_copy)),
    });

    items
}

#[allow(dead_code)]
pub(crate) fn build_server_menu(
    s_el: &Element,
    modal_ctx: Option<&UiModalContext>,
    server_ctx: Option<&ServerContext>,
    channel_ctx: Option<&ChannelContext>,
) -> Vec<ContextMenuItem> {
    let mut items = Vec::new();
    let s_id = s_el.get_attribute("data-server-id").unwrap_or_default();

    if let (Ok(id), Some(&modal), Some(&servers), Some(&channels)) = (
        gilvave_core::ids::ServerId::try_from(s_id.as_str()),
        modal_ctx,
        server_ctx,
        channel_ctx,
    ) && servers
        .list
        .with_untracked(|list| list.iter().any(|srv| srv.id == id))
    {
        use crate::components::features::servers::server_actions::{ServerTarget, open_server};
        items.push(ContextMenuItem {
            label: "Настройки сервера".to_string(),
            icon: "settings",
            shortcut: None,
            danger: false,
            separator_above: false,
            on_click: Rc::new(move || {
                modal.is_server_overview_open.set(false);
                open_server(id, servers, channels, modal, ServerTarget::Settings);
            }),
        });
    }

    let id_copy = s_id;
    items.push(ContextMenuItem {
        label: "Скопировать ID сервера".to_string(),
        icon: "info",
        shortcut: None,
        danger: false,
        separator_above: false,
        on_click: Rc::new(move || copy_to_clipboard(&id_copy)),
    });

    items
}
