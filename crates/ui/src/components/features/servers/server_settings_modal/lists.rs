use crate::{
    components::{
        common::{ChannelContext, ServerContext, UiModalContext},
        features::members::member_item::MemberItem,
        ui::{
            context_menu::show_toast,
            icons::{CheckIcon, CloseSmallIcon, EditIcon, HashIcon, PlusIcon, Volume2Icon},
        },
    },
    http::api::Api,
};
use gilvave_core::{
    dto::servers::{ChannelType, ChannelView},
    ids::{ServerId, UserId},
};
use sycamore::prelude::*;
use wasm_bindgen_futures::spawn_local;

#[component(inline_props)]
pub(super) fn ServerMembers(owner_id: UserId) -> View {
    let servers = use_context::<ServerContext>();
    let filter = create_signal(String::new());
    let visible = create_memo(move || {
        let term = filter.with(|s| s.trim().to_lowercase());
        servers.members.with(|list| {
            list.iter()
                .filter(|m| {
                    term.is_empty()
                        || m.username.to_lowercase().contains(&term)
                        || m.display_name().to_lowercase().contains(&term)
                })
                .cloned()
                .collect::<Vec<_>>()
        })
    });
    view! {
        label(class="edit-field") {
            span { "Поиск по имени" small { (visible.with(Vec::len)) } }
            input(r#type="search", placeholder="Имя пользователя",bind:value=filter)
        }
        div(class="settings-list") {
            Keyed(list=visible,key=std::rc::Rc::clone,view=move |member| {
                let id=member.user_id;
                let online=create_selector(move || servers.online_users.with(|set|set.contains(&id)));
                view! {
                    div(class="settings-row") {
                        (move || {
                            let member = member.clone();
                            let is_online = online.get();
                            view! { MemberItem(member_view=member, is_online=is_online) }
                        })
                        (if id==owner_id {view!{ small { "Владелец" } }}else{view!{}})
                    }
                }
            })
            (if visible.with(Vec::is_empty) {view!{p { "Участники не найдены" }}}else{view!{}})
        }
    }
}

#[component(inline_props)]
pub(super) fn ServerChannels(server_id: ServerId, owner: bool) -> View {
    let channels = use_context::<ChannelContext>();
    let modal = use_context::<UiModalContext>();
    let create = move |_| {
        modal.create_channel_type.set(ChannelType::TEXT);
        modal.is_create_channel_open.set(true);
    };
    view! {
        (if owner { view!{ button(r#type="button",class="settings-add",on:click=create) {PlusIcon() "Создать канал"} } }else{view!{}})
        ([("Текстовые",channels.text),("Голосовые",channels.voice)].into_iter().map(|(label,list)|view! {
            div(class="settings-list") {
                h4 { (label) }
                Keyed(list=list,key=|c|(c.id,c.name.clone()), view=move |channel| view!{ ChannelRow(channel=channel, owner=owner, server_id=server_id) })
                (if list.with(Vec::is_empty) {view!{p { "Пока нет каналов" }}}else{view!{}})
            }
        }).collect::<Vec<View>>())
    }
}

#[component(inline_props)]
fn ChannelRow(channel: ChannelView, owner: bool, server_id: ServerId) -> View {
    let channels = use_context::<ChannelContext>();
    let servers = use_context::<ServerContext>();
    let modal = use_context::<UiModalContext>();
    let id = channel.id;
    let voice = channel.r#type == ChannelType::VOICE;
    let editing = create_signal(false);
    let saving = create_signal(false);
    let draft = create_signal(channel.name.clone());
    let original = create_signal(channel.name);
    let start = move |_| {
        draft.set(original.get_clone_untracked());
        editing.set(true);
    };
    let save = move |e: web_sys::SubmitEvent| {
        e.prevent_default();
        let name = draft.with_untracked(|v| v.trim().to_owned());
        if name.is_empty() || saving.get_untracked() {
            return;
        }
        if original.with_untracked(|v| v == &name) {
            editing.set(false);
            return;
        }
        saving.set(true);
        spawn_local(async move {
            let result = Api::rename_channel(server_id, id, &name).await;
            if !servers.current.is_alive()
                || !servers
                    .current
                    .with_untracked(|s| s.as_ref().is_some_and(|s| s.id == server_id))
            {
                return;
            }
            if saving.is_alive() {
                saving.set(false);
            }
            let Ok(updated) = result else {
                show_toast(&modal, true, "Не удалось переименовать канал".into());
                return;
            };
            if editing.is_alive() {
                editing.set(false);
            }
            channels.store_channel(server_id, updated).await;
        });
    };
    view! {
        div(class="settings-row") {
            (if voice {view!{Volume2Icon()}}else{view!{HashIcon()}})
            (if editing.get(){view!{
                form(on:submit=save) {
                    input(r#type="text",aria-label="Название канала",required=true,maxlength="100",bind:value=draft)
                    button(r#type="submit",aria-label="Сохранить название",disabled=saving) { CheckIcon() }
                    button(r#type="button",aria-label="Отменить переименование",on:click=move |_|editing.set(false),disabled=saving) { CloseSmallIcon() }
                }
            }}else{view!{
                span { (original.get_clone()) }
                (if owner {view!{ button(r#type="button",title="Переименовать",aria-label="Переименовать канал",on:click=start) { EditIcon() } }}else{view!{}})
            }})
        }
    }
}
