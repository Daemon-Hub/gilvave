//! Mobile gestures: Android hardware back button handler and touch swipe navigation.

use gilvave_core::dto::servers::channels::ChannelView;
use sycamore::prelude::*;
use wasm_bindgen::{JsCast, prelude::Closure};

use crate::components::common::{
    ChannelContext, CreateServerContext, ServerContext, UiModalContext, VoiceContext,
    uses_mobile_layout,
};

pub(crate) fn setup_android_back_button(
    modal_ctx: UiModalContext,
    chan_ctx: ChannelContext,
    create_srv_ctx: CreateServerContext,
    voice_ctx: VoiceContext,
) {
    if let Some(window) = web_sys::window() {
        let on_android_back = Closure::<dyn Fn() -> bool>::new(move || {
            // Priority 0: Lightbox photo viewer & Fullscreen video player
            if modal_ctx.active_fullscreen_video.with(|v| v.is_some()) {
                modal_ctx.active_fullscreen_video.set(None);
                return true;
            }
            if modal_ctx.lightbox_image.with(|img| img.is_some()) {
                modal_ctx.lightbox_image.set(None);
                return true;
            }
            if voice_ctx.is_capture_picker_open.get() {
                voice_ctx.is_capture_picker_open.set(false);
                return true;
            }
            if voice_ctx.is_quality_menu_open.get() {
                voice_ctx.is_quality_menu_open.set(false);
                return true;
            }
            if modal_ctx.image_crop.with_untracked(Option::is_some) {
                modal_ctx.image_crop.set(None);
                return true;
            }
            if modal_ctx.settings_save.get_untracked().saving() {
                return true;
            }
            if modal_ctx.search_open.get() {
                modal_ctx.search_open.set(false);
                return true;
            }
            // Priority 1: Message editing/replying/forwarding/editor modals
            if modal_ctx.is_message_editor_open.get() {
                modal_ctx.is_message_editor_open.set(false);
                return true;
            }
            if modal_ctx.is_forward_modal_open.get() {
                modal_ctx.is_forward_modal_open.set(false);
                return true;
            }
            // Priority 2: Full modals & overlays
            if create_srv_ctx.is_modal_open.get() {
                create_srv_ctx.is_modal_open.set(false);
                return true;
            }
            if modal_ctx.is_theme_json_editor_open.get() {
                modal_ctx.is_theme_json_editor_open.set(false);
                return true;
            }
            if modal_ctx.is_theme_catalog_open.get() {
                modal_ctx.is_theme_catalog_open.set(false);
                return true;
            }
            if modal_ctx.is_create_channel_open.get() {
                modal_ctx.is_create_channel_open.set(false);
                return true;
            }
            if modal_ctx.is_server_settings_open.get() {
                if modal_ctx.server_tab.get().is_some() && uses_mobile_layout() {
                    modal_ctx.server_tab.set(None);
                } else {
                    modal_ctx.is_server_settings_open.set(false);
                }
                return true;
            }
            if modal_ctx.is_server_overview_open.get() {
                modal_ctx.is_server_overview_open.set(false);
                return true;
            }
            if modal_ctx.is_profile_settings_open.get() {
                if modal_ctx.show_logout_confirm.get() {
                    modal_ctx.show_logout_confirm.set(false);
                } else if modal_ctx.settings_tab.get().is_some() && uses_mobile_layout() {
                    modal_ctx.settings_tab.set(None);
                } else {
                    modal_ctx.is_profile_settings_open.set(false);
                }
                return true;
            }
            if modal_ctx.editing_message.with(Option::is_some) {
                modal_ctx.editing_message.set(None);
                return true;
            }
            if modal_ctx.replying_to.with(Option::is_some) {
                modal_ctx.replying_to.set(None);
                return true;
            }
            // Priority 3: Active DM chat -> back to chats list
            if modal_ctx.selected_dm_name.with(|dm| dm.is_some()) {
                modal_ctx.selected_dm_name.set(None);
                return true;
            }
            // Priority 4: Active server channel -> back to channels list
            if chan_ctx.current.with(|c| c.is_some()) {
                chan_ctx.current.set(None);
                return true;
            }
            // Already at the top-level list: do not consume, allow Android to exit/minimize
            false
        });
        let on_esc_key =
            Closure::<dyn Fn(web_sys::KeyboardEvent)>::new(move |e: web_sys::KeyboardEvent| {
                if e.key() == "Escape" {
                    if modal_ctx.image_crop.with_untracked(Option::is_some) {
                        modal_ctx.image_crop.set(None);
                        return;
                    }
                    if modal_ctx.search_open.get_untracked() {
                        modal_ctx.search_open.set(false);
                        return;
                    }
                    if modal_ctx.active_fullscreen_video.with(|v| v.is_some()) {
                        modal_ctx.active_fullscreen_video.set(None);
                        return;
                    }
                    if modal_ctx.lightbox_image.with(|img| img.is_some()) {
                        modal_ctx.lightbox_image.set(None);
                    }
                }
            });
        let _ =
            window.add_event_listener_with_callback("keydown", on_esc_key.as_ref().unchecked_ref());

        let _ = js_sys::Reflect::set(
            &window,
            &wasm_bindgen::JsValue::from_str("__onAndroidBackPressed"),
            on_android_back.as_ref().unchecked_ref(),
        );
        on_cleanup(move || {
            let _ = window.remove_event_listener_with_callback(
                "keydown",
                on_esc_key.as_ref().unchecked_ref(),
            );
            let key = wasm_bindgen::JsValue::from_str("__onAndroidBackPressed");
            if js_sys::Reflect::get(&window, &key)
                .is_ok_and(|current| current == *on_android_back.as_ref())
            {
                let _ = js_sys::Reflect::delete_property(&window, &key);
            }
        });
    }
}

fn handles_touch_locally(event: &web_sys::TouchEvent) -> bool {
    let Some(target) = event
        .target()
        .and_then(|t| t.dyn_into::<web_sys::Element>().ok())
    else {
        return true;
    };
    if target.closest("input, textarea, select, [contenteditable], button, video, audio, [role=slider], [data-no-swipe]")
        .ok().flatten().is_some() {
        return true;
    }
    // Decide ownership at touchstart, including when a nested scroller is at an edge.
    let mut ancestor = Some(target);
    while let Some(element) = ancestor {
        if element.class_list().contains("home-panel-container") {
            break;
        }
        if element.scroll_width() > element.client_width() + 1
            && let Some(style) =
                web_sys::window().and_then(|win| win.get_computed_style(&element).ok().flatten())
            && matches!(
                style.get_property_value("overflow-x").as_deref(),
                Ok("auto" | "scroll" | "overlay")
            )
        {
            return true;
        }
        ancestor = element.parent_element();
    }
    false
}

fn navigation_swipe(dx: f64, dy: f64) -> bool {
    dx.abs() >= 60.0 && dx.abs() > 1.4 * dy.abs()
}

pub(crate) fn use_swipe_gestures(
    channel_context: ChannelContext,
    ui_modal_context: UiModalContext,
    server_context: ServerContext,
) -> (
    impl Fn(web_sys::TouchEvent) + Copy + 'static,
    impl Fn(web_sys::TouchEvent) + Copy + 'static,
    impl Fn(web_sys::TouchEvent) + Copy + 'static,
) {
    let last_selected_channel = create_signal::<Option<ChannelView>>(None);
    let last_selected_dm = create_signal::<Option<String>>(None);

    create_effect(move || {
        if let Some(ch) = channel_context.current.get_clone() {
            last_selected_channel.set(Some(ch));
        }
    });

    create_effect(move || {
        if let Some(dm) = ui_modal_context.selected_dm_name.get_clone() {
            last_selected_dm.set(Some(dm));
        }
    });

    let start = create_signal(None);
    let on_touch_cancel = move |_: web_sys::TouchEvent| start.set_silent(None);
    let on_touch_start = move |e: web_sys::TouchEvent| {
        start.set_silent(None);
        if e.touches().length() != 1 || !uses_mobile_layout() || handles_touch_locally(&e) {
            return;
        }
        if let Some(touch) = e.touches().get(0) {
            start.set_silent(Some((
                touch.identifier(),
                touch.client_x(),
                touch.client_y(),
            )));
        }
    };
    let on_touch_end = move |e: web_sys::TouchEvent| {
        let Some((id, x, y)) = start.replace_silent(None) else {
            return;
        };
        if e.touches().length() == 0
            && let Some(touch) = e.changed_touches().get(0)
            && touch.identifier() == id
        {
            let dx = f64::from(touch.client_x()) - f64::from(x);
            let dy = f64::from(touch.client_y()) - f64::from(y);
            if navigation_swipe(dx, dy) {
                let is_in_server = server_context.current.with(|c| c.is_some());
                let is_in_channel = channel_context.current.with(|c| c.is_some());
                let is_in_dm = ui_modal_context.selected_dm_name.with(|dm| dm.is_some());

                if dx > 0.0 {
                    // Swipe right -> return from active chat to channel/chats list
                    if is_in_dm {
                        ui_modal_context.selected_dm_name.set(None);
                    } else if is_in_channel {
                        channel_context.current.set(None);
                    }
                } else {
                    // Swipe left -> return to active chat from channel/chats list
                    if is_in_server && !is_in_channel {
                        let last = last_selected_channel.get_clone().filter(|ch| {
                            channel_context
                                .text
                                .with_untracked(|list| list.iter().any(|c| c.id == ch.id))
                                || channel_context
                                    .voice
                                    .with_untracked(|list| list.iter().any(|c| c.id == ch.id))
                        });
                        if let Some(ch) = last.or_else(|| {
                            channel_context
                                .text
                                .with_untracked(|list| list.first().cloned())
                        }) {
                            channel_context.current.set(Some(ch));
                        }
                    } else if !is_in_server
                        && !is_in_dm
                        && let Some(dm) = last_selected_dm.get_clone()
                    {
                        ui_modal_context.selected_dm_name.set(Some(dm));
                    }
                }
            }
        }
    };

    (on_touch_start, on_touch_end, on_touch_cancel)
}

#[cfg(test)]
mod tests {
    use super::navigation_swipe;

    #[test]
    fn only_long_horizontal_swipes_navigate() {
        assert!(!navigation_swipe(59.0, 0.0));
        assert!(!navigation_swipe(80.0, 65.0));
        assert!(navigation_swipe(60.0, 1.0));
        assert!(navigation_swipe(-90.0, -12.0));
    }
}
