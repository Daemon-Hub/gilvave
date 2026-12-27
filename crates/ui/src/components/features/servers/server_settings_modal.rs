mod lists;

use crate::{
    cache::CacheService,
    components::{
        common::{Pictures, ServerContext, ServerTab, UiModalContext, UserProfileContext},
        features::identity::{Identity, IdentityCard, SaveActions, SaveState, SettingsIdentity},
        ui::{
            context_menu::show_toast,
            icons::{
                ArrowLeftIcon, CloseSmallIcon, GearIcon, GlobeIcon, HashIcon, LockIcon,
                PaletteIcon, UsersIcon,
            },
        },
    },
    http::api::Api,
};
use gilvave_core::dto::servers::UpdateServerInfo;
use lists::{ServerChannels, ServerMembers};
use sycamore::prelude::*;
use wasm_bindgen::JsCast;
use wasm_bindgen_futures::spawn_local;

impl ServerTab {
    const ALL: [Self; 5] = [
        Self::Overview,
        Self::Appearance,
        Self::Channels,
        Self::Members,
        Self::Access,
    ];
    fn label(self) -> &'static str {
        match self {
            Self::Overview => "Обзор",
            Self::Appearance => "Оформление",
            Self::Channels => "Каналы",
            Self::Members => "Участники",
            Self::Access => "Доступ",
        }
    }
    fn icon(self) -> View {
        match self {
            Self::Overview => view! {GearIcon()},
            Self::Appearance => view! {PaletteIcon()},
            Self::Channels => view! {HashIcon()},
            Self::Members => view! {UsersIcon()},
            Self::Access => view! {LockIcon()},
        }
    }
}

#[component]
pub fn ServerSettingsModal() -> View {
    let modal = use_context::<UiModalContext>();
    let servers = use_context::<ServerContext>();
    let user = use_context::<UserProfileContext>();
    let Some(server) = servers.current.get_clone_untracked() else {
        return view! {};
    };
    let sid = server.id;
    let owner = user.user_id.get_untracked() == Some(server.owner_id);
    let owner_id = server.owner_id;
    let tab = modal.server_tab;
    tab.set_silent(None);
    modal.toast_message.set(None);
    let current = create_selector(move || tab.get().unwrap_or(ServerTab::Overview));
    let name = create_signal(server.name.clone());
    let description = create_signal(server.description.clone());
    let public = create_signal(server.is_public);
    let pictures = Pictures::new(server.icon_url, server.cover);
    let state = modal.settings_save;
    state.set_silent(SaveState::Editing);
    let body = create_node_ref();
    let select = move |next| {
        if state.get_untracked().saving() {
            return;
        }
        if let Some(el) = body.try_get() {
            el.unchecked_into::<web_sys::HtmlElement>()
                .set_scroll_top(0);
        }
        tab.set(next);
    };
    let close = move || {
        if !state.get_untracked().saving() {
            modal.is_server_settings_open.set(false);
        }
    };
    let name_changed = create_selector(move || name.with(|s| s.trim() != server.name));
    let description_changed =
        create_selector(move || description.with(|s| s != &server.description));
    let dirty = create_selector(move || {
        pictures.changed()
            || public.get() != server.is_public
            || name_changed.get()
            || description_changed.get()
    });
    let subtitle = create_selector(move || {
        let access = if public.get() {
            "Публичный"
        } else {
            "Приватный"
        };
        format!("{access} · Участников {}", server.members_count)
    });
    let submit = move |event: web_sys::SubmitEvent| {
        event.prevent_default();
        if !owner || !dirty.get_untracked() || state.get_untracked().saving() {
            return;
        }
        let title = name.with_untracked(|s| s.trim().to_owned());
        if title.is_empty() || title.chars().nth(100).is_some() {
            state.set(SaveState::Failed(
                "Введите название сервера от 1 до 100 символов",
            ));
            select(Some(ServerTab::Overview));
            return;
        }
        let mut info = UpdateServerInfo {
            name: name_changed.get_untracked().then_some(title),
            description: description_changed
                .get_untracked()
                .then(|| description.get_clone_untracked()),
            is_public: (public.get_untracked() != server.is_public).then(|| public.get_untracked()),
            ..Default::default()
        };
        state.set(SaveState::Saving);
        spawn_local(async move {
            if !name.is_alive() {
                return;
            }
            let result = pictures
                .save(async move |avatar, banner| {
                    (info.icon_url, info.cover) = (avatar, banner);
                    if !name.is_alive() || user.user_id.get_untracked() != Some(owner_id) {
                        return Ok(None);
                    }
                    Api::update_server(sid, &info).await.map(Some)
                })
                .await;
            if !user.user_id.is_alive() || user.user_id.get_untracked() != Some(owner_id) {
                return;
            }
            match result {
                Ok(Some(updated)) => {
                    servers.list.update(|list| {
                        if let Some(item) = list.iter_mut().find(|item| item.id == sid) {
                            item.name.clone_from(&updated.name);
                            item.icon_url.clone_from(&updated.icon_url);
                        }
                    });
                    if servers
                        .current
                        .with_untracked(|s| s.as_ref().is_some_and(|s| s.id == sid))
                    {
                        servers.current.set(Some(updated));
                    }
                    show_toast(&modal, false, "Настройки сервера сохранены".into());
                    if name.is_alive() {
                        state.set(SaveState::Editing);
                        modal.is_server_settings_open.set(false);
                    }
                    CacheService::sync_cached_servers(servers.list.get_clone_untracked()).await;
                }
                Err(err) if name.is_alive() => state.set(SaveState::failed(err.0)),
                _ => {}
            }
        });
    };
    view! {
        div(class="server-modal-overlay large",data-no-swipe="",on:click=move |_| {if !dirty.get_untracked(){ close(); }}) {
            div(class=move || if tab.get().is_some() {"server-modal profile-settings-modal server-settings-modal in-section"}else{"server-modal profile-settings-modal server-settings-modal"},
                role="dialog",aria-modal="true",aria-labelledby="server-settings-title",on:click=move |e:web_sys::MouseEvent| e.stop_propagation()) {
                div(class="profile-modal-top-bar") {
                    button(class="settings-back",r#type="button",aria-label="К разделам настроек сервера",on:click=move |_|select(None)) { ArrowLeftIcon() }
                    div(class="profile-modal-title",id="server-settings-title") { (tab.get().map_or("Настройки сервера",ServerTab::label)) }
                    button(class="modal-close-icon-btn",r#type="button",disabled=move || state.get().saving(),aria-label="Закрыть настройки сервера",on:click=move |_|close()) { CloseSmallIcon() }
                }
                div(class="profile-modal-layout") {
                    nav(class="profile-sidebar-tabs",aria-label="Разделы настроек сервера") {
                        SettingsIdentity(name=name,pictures=pictures)
                        h4 { "Настройки сервера" }
                        (ServerTab::ALL.into_iter().filter(|t|owner || !matches!(t,ServerTab::Appearance|ServerTab::Access)).map(|t|view!{
                            button(r#type="button",class=move || if current.get()==t {"profile-tab-item active"}else{"profile-tab-item"},
                                on:click=move |_|select(Some(t))) { (t.icon()) span { (t.label()) } }
                        }).collect::<Vec<View>>())
                        (if dirty.get() {view!{p(class="server-dirty") { "Есть несохранённые изменения" }}} else {view!{}})
                    }
                    div(class="profile-content-body", r#ref=body) {
                        h3(class="edit-title") { (current.get().label()) }
                        (match current.get() {
                            ServerTab::Members=>view!{ServerMembers(owner_id=owner_id)},
                            ServerTab::Channels=>view!{ServerChannels(owner=owner,server_id=sid)},
                            section=>view!{
                                form(class="identity-form",on:submit=submit) {
                                    fieldset(prop:disabled=move || wasm_bindgen::JsValue::from_bool(state.get().saving())) {
                                        IdentityCard(identity=Identity::Server,pictures=pictures,name=name,subtitle=subtitle,editable=owner && section==ServerTab::Appearance)
                                        (match section {
                                            ServerTab::Overview if owner=>view!{
                                                div(class="edit-fields") {
                                                    label(class="edit-field full") { span { "Название сервера" } input(r#type="text",maxlength="100",required=true,bind:value=name) }
                                                    label(class="edit-field full") {
                                                        span { "Описание" small { (format!("{}/1000",description.with(|s|s.chars().count()))) } }
                                                        textarea(rows="4",maxlength="1000",placeholder="Чем здесь занимаются и для кого этот сервер?",bind:value=description)
                                                    }
                                                }
                                            },
                                            ServerTab::Overview=>view!{ p(class="server-description") { (description.get_clone()) } },
                                            ServerTab::Access=>view!{
                                                div(class="access-options") {
                                                    ([(false,"Приватный","Сервер скрыт из каталога."),(true,"Публичный","Сервер виден в каталоге. Любой пользователь может присоединиться.")].into_iter().map(|(value,label,tip)|view!{
                                                        label {
                                                            (if value { view!{GlobeIcon()} } else { view!{LockIcon()} })
                                                            span { strong { (label) } small { (tip) } }
                                                            input(r#type="radio",name="server-access",checked=move || public.get()==value,on:change=move |_|public.set(value))
                                                        }
                                                    }).collect::<Vec<View>>())
                                                }
                                            },
                                            _=>view!{},
                                        })
                                    }
                                    (if owner { view!{ SaveActions(state=state,dirty=dirty,cancel=close) } }else{view!{}})
                                }
                            },
                        })
                    }
                }
            }
        }
    }
}
