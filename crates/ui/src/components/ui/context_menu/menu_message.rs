//! Contextual menu items for message bubbles (reply, edit, forward, delete, copy, user actions).

use std::rc::Rc;
#[cfg(target_arch = "wasm32")]
use wasm_bindgen::JsCast;
use web_sys::Element;

use super::clipboard::copy_to_clipboard;
#[cfg(target_arch = "wasm32")]
use super::clipboard::show_toast;
use super::types::ContextMenuItem;
use crate::components::common::{
    ChannelContext, ServerContext, UiModalContext, UserProfileContext,
};
use gilvave_core::ids::MessageId;

#[allow(dead_code)]
pub(crate) fn build_message_menu(
    msg_el: &Element,
    clicked_el: &Element,
    selected_text: &str,
    modal_ctx: Option<&UiModalContext>,
    channel_ctx: Option<&ChannelContext>,
    server_ctx: Option<&ServerContext>,
    user_ctx: Option<&UserProfileContext>,
) -> Option<Vec<ContextMenuItem>> {
    let channel = *channel_ctx?;
    let msg_id_str = msg_el.get_attribute("data-message-id")?;
    let id = MessageId::try_from(msg_id_str.as_str()).ok()?;
    let message = Rc::new(
        channel
            .messages
            .with_untracked(|rows| rows.iter().find(|row| row.id == id).cloned())?,
    );
    let channel_id = message.channel_id;
    let author_name = &message.author_name;
    let author_id = message.author_id;
    let is_author = user_ctx.is_some_and(|user| {
        (author_id.is_some() && user.user_id.get_untracked() == author_id)
            || user
                .username
                .with_untracked(|name| !name.is_empty() && name == author_name)
    });
    let local = !message.delivery.is_confirmed();
    let pending = message.delivery.is_pending();
    let mut items = Vec::with_capacity(8);

    // 1) Ответить (Reply)
    if !local && let Some(m_ctx) = modal_ctx {
        let target_msg = Rc::clone(&message);
        let replying_sig = m_ctx.replying_to;
        let editing_sig = m_ctx.editing_message;
        items.push(ContextMenuItem {
            label: "Ответить".to_string(),
            icon: "reply",
            shortcut: None,
            danger: false,
            separator_above: false,
            on_click: Rc::new(move || {
                editing_sig.set(None);
                replying_sig.set(Some((*target_msg).clone()));
                #[cfg(target_arch = "wasm32")]
                if let Some(window) = web_sys::window()
                    && let Some(doc) = window.document()
                    && let Ok(Some(editor)) = doc.query_selector(".chat-input")
                    && let Ok(html_el) = editor.dyn_into::<web_sys::HtmlElement>()
                {
                    crate::components::common::focus_editor_at_end(&html_el);
                }
            }),
        });
    }

    // 2) Изменить (Edit) - only if author
    if is_author
        && !local
        && let Some(m_ctx) = modal_ctx
    {
        let target_msg = Rc::clone(&message);
        let editing_sig = m_ctx.editing_message;
        let replying_sig = m_ctx.replying_to;
        let draft_sig = m_ctx.draft_message;
        let pending_att_sig = m_ctx.pending_attachments;
        let pending_del_sig = m_ctx.pending_deleted_file_ids;
        items.push(ContextMenuItem {
            label: "Изменить".to_string(),
            icon: "edit",
            shortcut: Some("E"),
            danger: false,
            separator_above: false,
            on_click: Rc::new(move || {
                replying_sig.set(None);
                pending_del_sig.set(Vec::new());
                editing_sig.set(Some((*target_msg).clone()));

                let (clean_text, parsed_attachments) =
                    crate::components::common::media::extract_attachments_from_markdown(
                        &target_msg.content,
                    );

                draft_sig.set(clean_text.clone());
                pending_att_sig.set(parsed_attachments);

                #[cfg(target_arch = "wasm32")]
                if let Some(window) = web_sys::window()
                    && let Some(doc) = window.document()
                    && let Ok(Some(editor)) = doc.query_selector(".chat-input")
                    && let Ok(html_el) = editor.dyn_into::<web_sys::HtmlElement>()
                {
                    crate::components::common::sync_editor_content(&html_el, &clean_text);
                    if clean_text.is_empty() {
                        let _ = html_el.set_attribute("data-empty", "true");
                    } else {
                        let _ = html_el.remove_attribute("data-empty");
                    }
                    crate::components::common::focus_editor_at_end(&html_el);
                }
            }),
        });
    }

    // 3) Переслать (Forward)
    if !local && let Some(m_ctx) = modal_ctx {
        let target_msg = Rc::clone(&message);
        let fwd_msg_sig = m_ctx.forwarding_message;
        let fwd_open_sig = m_ctx.is_forward_modal_open;
        items.push(ContextMenuItem {
            label: "Переслать".to_string(),
            icon: "forward",
            shortcut: None,
            danger: false,
            separator_above: false,
            on_click: Rc::new(move || {
                fwd_msg_sig.set(Some((*target_msg).clone()));
                fwd_open_sig.set(true);
            }),
        });
    }

    // 4) Добавить в друзья / Написать сообщение - if another user's message
    if !is_author && let Some(target_uid) = author_id {
        let is_friend = user_ctx.is_some_and(|u| {
            u.friends.with(|list| {
                list.iter().any(|f| {
                    f.id == target_uid
                        || (!author_name.is_empty() && f.username.eq_ignore_ascii_case(author_name))
                })
            })
        });

        if !is_friend {
            #[allow(unused_variables)]
            let m_ctx_clone = modal_ctx.cloned();
            #[allow(unused_variables)]
            let a_name_clone = author_name.clone();
            items.push(ContextMenuItem {
                label: "Добавить в друзья".to_string(),
                icon: "user_plus",
                shortcut: None,
                danger: false,
                separator_above: !items.is_empty(),
                on_click: Rc::new(move || {
                    #[cfg(target_arch = "wasm32")]
                    {
                        let m_ctx = m_ctx_clone;
                        let target_display = if !a_name_clone.is_empty() {
                            format!("@{a_name_clone}")
                        } else {
                            "пользователю".to_string()
                        };
                        wasm_bindgen_futures::spawn_local(async move {
                            use gilvave_core::dto::users::friends::SendFriendRequest;
                            let req = SendFriendRequest {
                                user_id: Some(target_uid),
                                username: None,
                            };
                            match crate::http::api::Api::send_friend_request(&req).await {
                                Ok(res) => {
                                    if let Some(m) = m_ctx.as_ref() {
                                        show_toast(m, false, res.message);
                                    }
                                }
                                Err(err) => {
                                    if let Some(m) = m_ctx.as_ref() {
                                        show_toast(
                                            m,
                                            true,
                                            format!(
                                                "Не удалось отправить запрос {}: {}",
                                                target_display, err.1
                                            ),
                                        );
                                    }
                                }
                            }
                        });
                    }
                }),
            });
        } else if let Some(m_ctx) = modal_ctx {
            let dm_name_sig = m_ctx.selected_dm_name;
            let home_tab_sig = m_ctx.home_tab;
            let s_ctx = server_ctx.cloned();
            let name_for_dm = author_name.clone();
            items.push(ContextMenuItem {
                label: "Написать сообщение".to_string(),
                icon: "message",
                shortcut: None,
                danger: false,
                separator_above: !items.is_empty(),
                on_click: Rc::new(move || {
                    if let Some(sc) = s_ctx.as_ref() {
                        sc.current.set(None);
                    }
                    if !name_for_dm.is_empty() {
                        dm_name_sig.set(Some(name_for_dm.clone()));
                    }
                    home_tab_sig.set(crate::components::common::HomeTab::Chats);
                }),
            });
        }
    }

    // 5) Сохранить в загрузки (если кликнули по файлу или в сообщении есть вложение)
    let target_file = if let Ok(Some(file_el)) = clicked_el.closest(".chat-message-file") {
        let f_name = file_el.get_attribute("data-filename").unwrap_or_default();
        let f_id = file_el.get_attribute("data-file-id").unwrap_or_default();
        let f_url = file_el.get_attribute("data-file-url").unwrap_or_default();
        if !f_name.is_empty() {
            Some((f_name, f_id, f_url))
        } else {
            None
        }
    } else {
        let (_, atts) =
            crate::components::common::media::extract_message_media_and_text(&message.content);
        atts.into_iter().next().map(|a| match a {
            crate::components::common::media::ParsedAttachment::File { name, file_id, url } => (
                name,
                file_id.map(|id| id.to_string()).unwrap_or_default(),
                url,
            ),
            crate::components::common::media::ParsedAttachment::Video { name, url } => {
                (name, String::new(), url)
            }
            crate::components::common::media::ParsedAttachment::Image { name, url } => {
                (name, String::new(), url)
            }
        })
    };

    #[allow(unused_variables)]
    if let Some((f_name, f_id, f_url)) = target_file {
        #[allow(unused_variables)]
        let m_ctx_opt = modal_ctx.cloned();
        items.push(ContextMenuItem {
            label: "Сохранить в загрузки".to_string(),
            icon: "download",
            shortcut: None,
            danger: false,
            separator_above: !items.is_empty(),
            on_click: Rc::new(move || {
                #[cfg(target_arch = "wasm32")]
                {
                    let m_ctx = m_ctx_opt;
                    let fid = f_id.clone();
                    let fname = f_name.clone();
                    let furl = f_url.clone();
                    wasm_bindgen_futures::spawn_local(async move {
                        match crate::components::common::media::save_file_to_downloads_async(
                            &fid, &fname, &furl,
                        )
                        .await
                        {
                            Ok(_) => {
                                if let Some(m) = m_ctx.as_ref() {
                                    if m.file_cache_rev.is_alive() {
                                        m.file_cache_rev.update(|v| *v = v.wrapping_add(1));
                                    }
                                    show_toast(
                                        m,
                                        false,
                                        format!("Файл «{fname}» сохранён в Загрузки"),
                                    );
                                }
                            }
                            Err(err) => {
                                if let Some(m) = m_ctx.as_ref() {
                                    show_toast(
                                        m,
                                        true,
                                        format!("Не удалось сохранить файл: {err}"),
                                    );
                                }
                            }
                        }
                    });
                }
            }),
        });
    }

    // 6) Копировать текст
    let selected = (!selected_text.is_empty()).then(|| selected_text.to_owned());
    items.push(ContextMenuItem {
        label: "Копировать текст".to_string(),
        icon: "copy",
        shortcut: Some("Ctrl+C"),
        danger: false,
        separator_above: !items.is_empty(),
        on_click: Rc::new(move || {
            copy_to_clipboard(selected.as_deref().unwrap_or(&message.content))
        }),
    });

    // 6) Копировать ID сообщения
    items.push(ContextMenuItem {
        label: "Копировать ID сообщения".to_string(),
        icon: "info",
        shortcut: None,
        danger: false,
        separator_above: false,
        on_click: Rc::new(move || copy_to_clipboard(&msg_id_str)),
    });

    // 7) Копировать ID автора
    if let Some(a_id) = author_id {
        let a_id_str = a_id.to_string();
        items.push(ContextMenuItem {
            label: "Копировать ID автора".to_string(),
            icon: "info",
            shortcut: None,
            danger: false,
            separator_above: false,
            on_click: Rc::new(move || copy_to_clipboard(&a_id_str)),
        });
    }

    // 8) Удалить (Delete) - only if author
    if is_author && !pending {
        items.push(ContextMenuItem {
            label: "Удалить".to_string(),
            icon: "trash",
            shortcut: None,
            danger: true,
            separator_above: !items.is_empty(),
            on_click: Rc::new(move || {
                if local {
                    channel.messages.update(|list| list.retain(|m| m.id != id));
                } else {
                    wasm_bindgen_futures::spawn_local(async move {
                        let _ = crate::gateway::service::WsService::message_delete(channel_id, id)
                            .await;
                    });
                }
            }),
        });
    }

    Some(items)
}
