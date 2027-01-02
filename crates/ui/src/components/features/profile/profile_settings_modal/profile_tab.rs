use crate::{
    components::{
        common::{Pictures, ServerContext, UiModalContext, UserProfileContext, uses_mobile_layout},
        features::identity::{Identity, IdentityCard, SaveActions, SaveState},
        ui::context_menu::show_toast,
    },
    http::api::Api,
};
use gilvave_core::{dto::users::profile::UpdateProfileInfo, validation::validate_username};
use sycamore::prelude::*;
use wasm_bindgen_futures::spawn_local;

#[derive(Clone, Copy)]
pub struct ProfileDraft {
    pub username: Signal<String>,
    pub name: Signal<String>,
    bio: Signal<String>,
    pub pictures: Pictures,
    pub state: Signal<SaveState>,
}

impl ProfileDraft {
    pub fn new(user: UserProfileContext, state: Signal<SaveState>) -> Self {
        state.set_silent(SaveState::Editing);
        Self {
            username: create_signal(user.username.get_clone_untracked()),
            name: create_signal(user.display_name.get_clone_untracked()),
            bio: create_signal(user.bio.get_clone_untracked()),
            pictures: Pictures::new(
                user.avatar.get_clone_untracked(),
                user.banner.get_clone_untracked(),
            ),
            state,
        }
    }
    pub fn changed(self, user: UserProfileContext) -> bool {
        self.pictures.changed()
            || self
                .username
                .with(|v| user.username.with(|saved| v.trim() != saved))
            || self
                .name
                .with(|v| user.display_name.with(|saved| v.trim() != saved))
            || self.bio.with(|v| user.bio.with(|saved| v != saved))
    }
    fn reset(self, user: UserProfileContext) {
        use crate::components::common::Picture;
        self.username.set(user.username.get_clone_untracked());
        self.name.set(user.display_name.get_clone_untracked());
        self.bio.set(user.bio.get_clone_untracked());
        self.pictures
            .avatar
            .set(Picture::Saved(user.avatar.get_clone_untracked()));
        self.pictures
            .banner
            .set(Picture::Saved(user.banner.get_clone_untracked()));
        self.state.set(SaveState::Editing);
    }
}

#[component(inline_props)]
pub fn ProfileTab(draft: ProfileDraft, dirty: ReadSignal<bool>) -> View {
    let user = use_context::<UserProfileContext>();
    let modal = use_context::<UiModalContext>();
    let servers = use_context::<ServerContext>();
    let channels = use_context::<crate::components::common::ChannelContext>();
    let ProfileDraft {
        username,
        name,
        bio,
        pictures,
        state,
    } = draft;
    let subtitle = create_selector(move || username.with(|s| format!("@{}", s.trim())));
    let cancel = move || {
        if uses_mobile_layout() {
            draft.reset(user);
            modal.settings_tab.set(None);
        } else {
            modal.is_profile_settings_open.set(false);
        }
    };
    let submit = move |e: web_sys::SubmitEvent| {
        e.prevent_default();
        if state.get_untracked().saving() || !dirty.get_untracked() {
            return;
        }
        let Some(uid) = user.user_id.get_untracked() else {
            return;
        };
        let handle = username.with_untracked(|v| v.trim().to_owned());
        let changed = user.username.with_untracked(|old| *old != handle);
        if changed && let Err(message) = validate_username(&handle) {
            state.set(SaveState::Failed(message));
            return;
        }
        let display = name.with_untracked(|v| v.trim().to_owned());
        let mut info = UpdateProfileInfo {
            name: (changed || user.display_name.with_untracked(|s| *s != display)).then(|| {
                if display.is_empty() {
                    handle.clone()
                } else {
                    display
                }
            }),
            username: changed.then_some(handle),
            bio: bio.with_untracked(|v| user.bio.with_untracked(|s| (s != v).then(|| v.clone()))),
            ..Default::default()
        };
        state.set(SaveState::Saving);
        spawn_local(async move {
            if !username.is_alive() {
                return;
            }
            let result = pictures
                .save(async move |avatar, banner| {
                    (info.avatar, info.banner) = (avatar, banner);
                    if !username.is_alive() || user.user_id.get_untracked() != Some(uid) {
                        return Ok(None);
                    }
                    Api::update_profile(&info).await.map(Some)
                })
                .await;
            if !user.user_id.is_alive() || user.user_id.get_untracked() != Some(uid) {
                return;
            }
            match result {
                Ok(Some(updated)) => {
                    user.apply_profile(&updated);
                    let updated_display = if updated.profile.name.is_empty() {
                        updated.username.clone()
                    } else {
                        updated.profile.name.clone()
                    };
                    servers.members.update(|members| {
                        if let Some(me) = members.iter_mut().find(|m| m.user_id == uid) {
                            let me = std::rc::Rc::make_mut(me);
                            me.username.clone_from(&updated.username);
                            me.display_name.clone_from(&updated_display);
                            updated.avatar().clone_into(&mut me.avatar);
                        }
                    });
                    if channels.messages.is_alive() {
                        channels.messages.update(|msgs| {
                            for msg in msgs.iter_mut() {
                                if msg.author_id == Some(uid) {
                                    msg.author_name.clone_from(&updated_display);
                                }
                            }
                        });
                    }
                    show_toast(&modal, false, "Профиль обновлён".into());
                    if username.is_alive() {
                        state.set(SaveState::Editing);
                        cancel();
                    }
                }
                Err(err) if username.is_alive() => state.set(SaveState::failed(err.0)),
                _ => {}
            }
        });
    };
    view! {
        form(class="tab-pane identity-form",on:submit=submit) {
            h3(class="edit-title") { "Мой профиль" }
            fieldset(prop:disabled=move || wasm_bindgen::JsValue::from_bool(state.get().saving())) {
                IdentityCard(identity=Identity::User, pictures=pictures, name=name, subtitle=subtitle, editable=true)
                div(class="edit-fields") {
                    label(class="edit-field") {
                        span { "Отображаемое имя" }
                        input(r#type="text",maxlength="64",autocomplete="nickname",placeholder="Как вас называть",bind:value=name)
                    }
                    label(class="edit-field") {
                        span { "Имя пользователя" }
                        input(r#type="text",required=true,maxlength="32",autocomplete="username",bind:value=username)
                        small { "От 2 до 32 символов, без пробелов" }
                    }
                    label(class="edit-field full") {
                        span { "О себе" small { (format!("{}/500",bio.with(|b| b.chars().count()))) } }
                        textarea(rows="3",maxlength="500",placeholder="Расскажите о себе",bind:value=bio)
                    }
                }
            }
            SaveActions(state=state,dirty=dirty,cancel=cancel)
        }
    }
}
