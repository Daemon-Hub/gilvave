use sycamore::prelude::*;
use wasm_bindgen_futures::spawn_local;

use crate::{
    components::{
        common::{ChannelContext, SaveState, ServerContext, UiModalContext},
        ui::icons::{CloseSmallIcon, HashIcon, Volume2Icon},
    },
    http::api::Api,
};
use gilvave_core::dto::servers::channels::{ChannelCreateInfo, ChannelType};

#[component]
pub fn CreateChannelModal() -> View {
    let modal_context = use_context::<UiModalContext>();
    let channel_context = use_context::<ChannelContext>();
    let server_context = use_context::<ServerContext>();

    let channel_name = create_signal(String::new());

    let state = create_signal(SaveState::Editing);
    let close = move |_| {
        if !state.get_untracked().saving() {
            modal_context.is_create_channel_open.set(false);
        }
    };
    let handle_create = move |event: web_sys::SubmitEvent| {
        event.prevent_default();
        let kind = modal_context.create_channel_type.get_untracked();
        let name = channel_name.with_untracked(|s| match kind {
            ChannelType::TEXT => s.trim().to_lowercase().replace(' ', "-"),
            _ => s.trim().to_owned(),
        });
        if name.is_empty() || state.get_untracked().saving() {
            return;
        }
        let Some(server_id) = server_context
            .current
            .with_untracked(|s| s.as_ref().map(|srv| srv.id))
        else {
            return;
        };
        state.set(SaveState::Saving);
        spawn_local(async move {
            let info = ChannelCreateInfo { name, r#type: kind };
            let result = Api::create_channel(server_id, info).await;
            if !server_context.current.is_alive()
                || !server_context
                    .current
                    .with_untracked(|s| s.as_ref().is_some_and(|s| s.id == server_id))
            {
                return;
            }
            match result {
                Ok(channel) => {
                    if state.is_alive() {
                        modal_context.is_create_channel_open.set(false);
                    }
                    channel_context.store_channel(server_id, channel).await;
                }
                Err(_) if state.is_alive() => state.set(SaveState::Failed(
                    "Не удалось создать канал. Проверьте название и попробуйте ещё раз.",
                )),
                Err(_) => {}
            }
        });
    };

    let is_text_type =
        create_memo(move || modal_context.create_channel_type.get() == ChannelType::TEXT);
    let is_voice_type =
        create_memo(move || modal_context.create_channel_type.get() == ChannelType::VOICE);

    let text_option_class = move || {
        if is_text_type.get() {
            "type-option active"
        } else {
            "type-option"
        }
    };

    let voice_option_class = move || {
        if is_voice_type.get() {
            "type-option active"
        } else {
            "type-option"
        }
    };

    view! {
        div(
            class="server-modal-overlay", data-no-swipe="",
            on:click=close,
        ) {
            div(
                class="server-modal create-channel-modal",role="dialog",aria-modal="true",aria-labelledby="create-channel-title",
                on:click=move |e: web_sys::MouseEvent| e.stop_propagation(),
            ) {
                div(class="server-modal-header") {
                    span(id="create-channel-title") { "Создать канал" }
                    button(class="modal-close-icon-btn", on:click=close, title="Закрыть",aria-label="Закрыть",disabled=move || state.get().saving()) { CloseSmallIcon() }
                }

                form(class="create-channel-body",on:submit=handle_create) {
                    div(class="channel-type-selector") {
                        span(class="type-label") { "Тип канала" }
                        button(
                            r#type="button", class=text_option_class, aria-pressed=move || is_text_type.get().to_string(),
                            disabled=move || state.get().saving(),
                            on:click=move |_| modal_context.create_channel_type.set(ChannelType::TEXT),
                        ) {
                            span(class="type-icon") { HashIcon() }
                            span(class="type-info") {
                                span(class="type-title") { "Текстовый" }
                                span(class="type-desc") { "Публикуйте сообщения, изображения, ссылки и мемы" }
                            }
                        }

                        button(
                            r#type="button", class=voice_option_class, aria-pressed=move || is_voice_type.get().to_string(),
                            disabled=move || state.get().saving(),
                            on:click=move |_| modal_context.create_channel_type.set(ChannelType::VOICE),
                        ) {
                            span(class="type-icon") { Volume2Icon() }
                            span(class="type-info") {
                                span(class="type-title") { "Голосовой" }
                                span(class="type-desc") { "Общайтесь голосом, видео и демонстрируйте экран" }
                            }
                        }
                    }

                    div(class="input-group") {
                        label(r#for="new-channel-name") { "Название канала" }
                        div(class="channel-name-input-wrapper") {
                            span(class="channel-prefix") {
                                (if is_text_type.get() {
                                    view! { HashIcon() }
                                } else {
                                    view! { Volume2Icon() }
                                })
                            }
                            input(
                                r#type="text",
                                id="new-channel-name",maxlength="100",required=true,disabled=move || state.get().saving(),
                                placeholder=move || if is_text_type.get() {"новый-канал"} else {"Встреча команды"},
                                bind:value=channel_name,
                            )
                        }
                    }

                    (if let SaveState::Failed(message)=state.get(){view!{p(class="edit-error",role="alert"){(message)}}}else{view!{}})
                    div(class="create-form-actions modal-footer-buttons") {
                        button(class="back-btn", r#type="button",disabled=move || state.get().saving(),on:click=close) { "Отмена" }
                        button(
                            class="submit-btn create-submit",
                            r#type="submit",disabled=move || state.get().saving() || channel_name.with(|s|s.trim().is_empty()),
                        ) { (if state.get().saving() {"Создаём…"} else {"Создать канал"}) }
                    }
                }
            }
        }
    }
}
