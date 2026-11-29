//! Contextual menu items for server icons and channel tree items.

use super::clipboard::copy_to_clipboard;
use super::types::ContextMenuItem;
use crate::components::common::{
    ChannelContext, ServerContext, UiModalContext, UserProfileContext,
};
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
    let c_ctx = channel_ctx.cloned();
    #[allow(unused_variables)]
    let m_ctx = modal_ctx.cloned();
    items.push(ContextMenuItem {
        label: "Очистить чат".to_string(),
        icon: "trash",
        shortcut: None,
        danger: true,
        separator_above: true,
        on_click: Rc::new(move || {
            if let Some(c) = c_ctx.as_ref()
                && c.current
                    .with(|cur| cur.as_ref().is_some_and(|ch| ch.id == ch_id))
            {
                c.messages.set(vec![]);
            }
            #[cfg(target_arch = "wasm32")]
            {
                let m = m_ctx;
                wasm_bindgen_futures::spawn_local(async move {
                    crate::cache::CacheService::clear_cached_messages(ch_id).await;
                    let _ = crate::gateway::service::WsService::clear_channel_messages(ch_id).await;
                    if let Some(m) = m.as_ref() {
                        super::clipboard::show_toast(m, false, "История чата очищена".to_string());
                    }
                });
            }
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
    user_ctx: Option<&UserProfileContext>,
) -> Vec<ContextMenuItem> {
    let mut items = Vec::new();
    let s_id = s_el.get_attribute("data-server-id").unwrap_or_default();

    let is_server_owner =
        if let Ok(s_id_typed) = gilvave_core::ids::ServerId::try_from(s_id.as_str()) {
            let from_list = server_ctx.is_some_and(|sc| {
                sc.list
                    .with(|list| list.iter().any(|s| s.id == s_id_typed && s.is_owner))
            });
            let from_curr = server_ctx.is_some_and(|sc| {
                sc.current.with(|curr| {
                    curr.as_ref().is_some_and(|curr| {
                        curr.id == s_id_typed
                            && (user_ctx.and_then(|u| u.user_id.get()) == Some(curr.owner_id))
                    })
                })
            });
            from_list || from_curr
        } else {
            false
        };

    if is_server_owner && let Some(m_ctx) = modal_ctx {
        let open_settings = m_ctx.is_server_settings_open;
        items.push(ContextMenuItem {
            label: "Настройки сервера".to_string(),
            icon: "settings",
            shortcut: None,
            danger: false,
            separator_above: false,
            on_click: Rc::new(move || open_settings.set(true)),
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
