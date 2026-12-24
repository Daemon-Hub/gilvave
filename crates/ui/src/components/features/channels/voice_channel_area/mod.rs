//! Voice channel interactive area with pre-connect stage and connected participant room dock.

mod capture_picker_modal;
mod header;
mod room_dock;
mod welcome_card;

pub(crate) use capture_picker_modal::CapturePickerModal;
pub(crate) use header::VoiceHeader;
pub(crate) use room_dock::ConnectedRoom;
pub(crate) use welcome_card::PreConnectCard;

use crate::components::common::{
    ChannelContext, ServerContext, UiModalContext, UserProfileContext, VoiceConnectionStatus,
    VoiceContext, classes,
};
use crate::components::ui::context_menu::show_toast;
use crate::voice::{VoiceManager, native_bridge};
use sycamore::prelude::*;

#[component]
pub fn VoiceChannelArea() -> View {
    let channel_context = use_context::<ChannelContext>();
    let server_context = use_context::<ServerContext>();
    let user_profile = use_context::<UserProfileContext>();
    let voice_context = use_context::<VoiceContext>();
    let modal_context = use_context::<UiModalContext>();
    let show_proxy_voice_warn = create_signal(false);

    let is_connected = create_signal(false);
    let is_reconnecting = create_memo(move || {
        let current_cid = channel_context.current.with(|c| c.as_ref().map(|ch| ch.id));
        current_cid.is_some()
            && current_cid == voice_context.current_channel_id.get()
            && voice_context.connection_status.get() == VoiceConnectionStatus::Reconnecting
    });

    create_effect(move || {
        let current_cid = channel_context.current.with(|c| c.as_ref().map(|ch| ch.id));
        let voice_cid = voice_context.current_channel_id.get();
        let status = voice_context.connection_status.get();
        let connected = current_cid.is_some()
            && current_cid == voice_cid
            && matches!(
                status,
                VoiceConnectionStatus::Connected | VoiceConnectionStatus::Reconnecting
            );
        is_connected.set(connected);
    });

    let channel_name = create_memo(move || {
        channel_context.current.with(|c| {
            c.as_ref()
                .map_or_else(|| "Голосовой канал".into(), |ch| ch.name.clone())
        })
    });

    let server_name = create_memo(move || {
        server_context
            .current
            .with(|s| s.as_ref().map_or_else(String::new, |srv| srv.name.clone()))
    });

    let on_back = move |_| {
        channel_context.current.set(None);
    };

    let start_voice_connect = move |allow_direct_media: bool| {
        if let Some(ch) = channel_context.current.get_clone() {
            wasm_bindgen_futures::spawn_local(async move {
                let res = if allow_direct_media {
                    VoiceManager::connect_allowing_direct_media(ch.id, voice_context, user_profile)
                        .await
                } else {
                    VoiceManager::connect(ch.id, voice_context, user_profile).await
                };
                if let Err(e) = res {
                    web_sys::console::error_1(&format!("[VOICE] Connect error: {e}").into());
                    show_toast(
                        &modal_context,
                        true,
                        "Не удалось подключиться к голосовому каналу.".into(),
                    );
                }
            });
        }
    };

    let on_connect = move |_| {
        if VoiceManager::needs_direct_media_confirmation() {
            show_proxy_voice_warn.set(true);
            return;
        }
        if VoiceManager::will_use_direct_media_under_proxy() {
            show_toast(
                &modal_context,
                false,
                "TURN-сервер для прокси недоступен: медиатрафик звонка идёт напрямую по UDP."
                    .into(),
            );
        }
        start_voice_connect(false);
    };

    let on_disconnect = move |_| {
        let uid = user_profile.user_id.get();
        if let Some(uid) = uid {
            voice_context.channel_participants.update(|map| {
                for list in map.values_mut() {
                    list.retain(|p| p.user_id != uid);
                }
            });
        }
        wasm_bindgen_futures::spawn_local(async move {
            VoiceManager::disconnect(voice_context, uid).await;
        });
    };

    let on_toggle_mic = move |_| {
        let new_muted = !user_profile.is_muted.get();
        VoiceManager::set_muted(new_muted, voice_context, user_profile);
    };

    let on_toggle_deafen = move |_| {
        let new_deafened = !user_profile.is_deafened.get();
        VoiceManager::set_deafened(new_deafened, voice_context, user_profile);
    };

    let on_toggle_camera = move |_| {
        wasm_bindgen_futures::spawn_local(async move {
            if let Err(e) = VoiceManager::toggle_camera(voice_context).await {
                web_sys::console::error_1(&format!("[VOICE] Camera toggle error: {e}").into());
                show_toast(
                    &modal_context,
                    true,
                    "Не удалось получить доступ к камере.".into(),
                );
            }
        });
    };

    let on_toggle_screen = move |_| {
        wasm_bindgen_futures::spawn_local(async move {
            if voice_context.is_screen_sharing.get_untracked() {
                if let Err(e) = VoiceManager::stop_screen_share(voice_context).await {
                    web_sys::console::error_1(&format!("[VOICE] Screen share error: {e}").into());
                    show_toast(
                        &modal_context,
                        true,
                        "Не удалось остановить демонстрацию экрана.".into(),
                    );
                }
                return;
            }

            if native_bridge::has_android_native_media() {
                if let Err(e) = VoiceManager::start_screen_share_with_target(
                    voice_context,
                    Some("android:screen".to_string()),
                )
                .await
                {
                    web_sys::console::error_1(
                        &format!("[VOICE] Android screen share error: {e}").into(),
                    );
                    show_toast(
                        &modal_context,
                        true,
                        "Не удалось запустить демонстрацию экрана.".into(),
                    );
                }
                return;
            }

            let use_native_picker = crate::utils::is_tauri()
                && matches!(
                    native_bridge::get_media_capability().await,
                    gilvave_core::dto::voice::MediaBackendCapability::NativeFull
                        | gilvave_core::dto::voice::MediaBackendCapability::NativeScreenCapture
                )
                && crate::voice::native_stream_bridge::supports_native_stream_bridge();

            if use_native_picker {
                match native_bridge::list_capture_targets().await {
                    Ok(targets) if !targets.is_empty() => {
                        voice_context.capture_targets.set(targets);
                        voice_context.is_capture_picker_open.set(true);
                    }
                    Ok(_) => {
                        show_toast(
                            &modal_context,
                            true,
                            "Не найдены доступные экраны или окна для захвата.".into(),
                        );
                    }
                    Err(err) => {
                        web_sys::console::error_1(
                            &format!("[VOICE] Failed to list capture targets: {err}").into(),
                        );
                        show_toast(
                            &modal_context,
                            true,
                            "Не удалось получить список экранов и окон.".into(),
                        );
                    }
                }
                return;
            }

            if let Err(e) = VoiceManager::toggle_screen_share(voice_context).await {
                web_sys::console::error_1(&format!("[VOICE] Screen share error: {e}").into());
                show_toast(
                    &modal_context,
                    true,
                    "Не удалось запустить демонстрацию экрана.".into(),
                );
            }
        });
    };

    view! {
        div(class="voice-channel-area") {
            VoiceHeader(
                channel_name=channel_name,
                server_name=server_name,
                is_connected=is_connected,
                is_reconnecting=is_reconnecting,
                on_back=on_back,
            )

            div(
                class=classes(vec![
                    "voice-body".into(),
                    ("connected", is_connected.into()).into(),
                ])
            ) {
                (if is_connected.get() {
                    view! {
                        ConnectedRoom(
                            on_toggle_mic=on_toggle_mic,
                            on_toggle_deafen=on_toggle_deafen,
                            on_toggle_camera=on_toggle_camera,
                            on_toggle_screen=on_toggle_screen,
                            on_disconnect=on_disconnect,
                        )
                    }
                } else {
                    view! {
                        PreConnectCard(
                            channel_name=channel_name,
                            on_connect=on_connect,
                        )
                    }
                })
            }

            CapturePickerModal()

            (if show_proxy_voice_warn.get() {
                view! {
                    div(
                        class="island-confirm-overlay",
                        on:click=move |e: web_sys::MouseEvent| {
                            e.stop_propagation();
                            show_proxy_voice_warn.set(false);
                        },
                    ) {
                        div(
                            class="island-confirm-card",
                            on:click=move |e: web_sys::MouseEvent| e.stop_propagation(),
                        ) {
                            div(class="island-confirm-header") {
                                span(class="island-confirm-title") { "Предупреждение о прокси в голосовом звонке" }
                            }
                            p(class="island-confirm-desc") {
                                "Включён строгий режим прокси, но голосовой и видео-трафик WebRTC не может пройти через прокси (на Android WebView или без внешнего TURN-сервера TCP/TLS). При подключении медиатрафик пойдёт напрямую по UDP, что может раскрыть ваш IP-адрес."
                            }
                            div(class="island-confirm-actions") {
                                button(
                                    r#type="button",
                                    class="island-confirm-btn cancel-btn",
                                    on:click=move |_| show_proxy_voice_warn.set(false),
                                ) { "Отмена" }
                                button(
                                    r#type="button",
                                    class="island-confirm-btn danger-btn",
                                    on:click=move |_| {
                                        show_proxy_voice_warn.set(false);
                                        start_voice_connect(true);
                                    },
                                ) { "Подключиться напрямую (UDP)" }
                            }
                        }
                    }
                }
            } else {
                view! {}
            })
        }
    }
}
