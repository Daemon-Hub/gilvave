use sycamore::prelude::*;
use wasm_bindgen::JsCast;

use crate::components::common::{
    UiModalContext,
    media::{ActiveFullscreenVideo, parse_file_id_from_url},
};

use super::super::chat_scroll::{
    ChannelScrollAnchor, apply_channel_scroll_anchor, find_top_visible_message,
};
use super::{create_alive_flag, format_time, resolve_canonical_media_url};

fn player_width(width: u32, height: u32) -> u32 {
    let ratio = f64::from(width) / f64::from(height.max(1));
    let max_height = if width >= height { 330.0 } else { 360.0 };
    (ratio * max_height).clamp(220.0, 420.0).round() as u32
}

#[derive(Clone, Copy)]
struct VideoCard {
    dimensions: Signal<Option<(u32, u32)>>,
    playing: Signal<bool>,
    muted: Signal<bool>,
    scrubbing: Signal<bool>,
    position: Signal<f64>,
}

impl VideoCard {
    // A portrait video can grow by more than one row when metadata arrives.
    // Capture the reader's anchor while the preview still has its original size.
    fn resize(self, video: &web_sys::HtmlVideoElement) {
        let size = (video.video_width(), video.video_height());
        if size.0 == 0 || size.1 == 0 || self.dimensions.get_untracked() == Some(size) {
            return;
        }
        let before = video
            .closest(".messages-list")
            .ok()
            .flatten()
            .and_then(|list| {
                let list = list.unchecked_into::<web_sys::HtmlElement>();
                let anchor = if list.scroll_height() - list.client_height() - list.scroll_top() <= 2
                {
                    ChannelScrollAnchor::Bottom
                } else {
                    let (id, offset) = find_top_visible_message(&list);
                    ChannelScrollAnchor::Message {
                        message_id: id?,
                        offset,
                    }
                };
                Some((list, anchor))
            });
        self.dimensions.set(Some(size));
        if let Some((list, anchor)) = before {
            apply_channel_scroll_anchor(&list, &anchor);
        }
    }
}

fn observe_video(card: NodeRef, nearby: Signal<bool>) {
    use web_sys::{IntersectionObserver, IntersectionObserverEntry, IntersectionObserverInit};

    let Some(node) = card.try_get() else {
        nearby.set(true);
        return;
    };
    let element = node.unchecked_ref::<web_sys::Element>();
    let options = IntersectionObserverInit::new();
    let list = element.closest(".messages-list").ok().flatten();
    options.set_root(list.as_ref());
    options.set_root_margin("420px 0px");
    let callback = wasm_bindgen::closure::Closure::<dyn Fn(js_sys::Array)>::new(
        move |entries: js_sys::Array| {
            if nearby.is_alive()
                && let Some(entry) = entries.iter().next_back()
            {
                let entry = entry.unchecked_ref::<IntersectionObserverEntry>();
                let visible = entry.is_intersecting();
                if nearby.get_untracked() != visible {
                    nearby.set(visible);
                }
            }
        },
    );
    let Ok(observer) =
        IntersectionObserver::new_with_options(callback.as_ref().unchecked_ref(), &options)
    else {
        nearby.set(true);
        return;
    };
    observer.observe(element);
    on_cleanup(move || {
        observer.disconnect();
        drop(callback);
    });
}

#[component(inline_props)]
pub fn InlineVideoPlayer(url: String, title: String, modal_ctx: UiModalContext) -> View {
    let node = create_node_ref();
    let nearby = create_signal(false);
    let focused = create_signal(false);
    let card = VideoCard {
        dimensions: create_signal(None),
        playing: create_signal(false),
        muted: create_signal(false),
        scrubbing: create_signal(false),
        position: create_signal(0.0),
    };
    on_mount(move || observe_video(node, nearby));
    // The card retains playback settings without keeping a paused decoder alive.
    let mounted = create_selector(move || {
        nearby.get() || card.playing.get() || card.scrubbing.get() || focused.get()
    });
    let class = move || {
        let mut class = String::from("chat-message-video-card custom-player");
        class.push_str(if card.playing.get() {
            " is-playing"
        } else {
            " is-paused"
        });
        if card.muted.get() {
            class.push_str(" is-muted");
        }
        class
    };
    let style = move || match card.dimensions.get() {
        Some((vw, vh)) => {
            let width = player_width(vw, vh);
            format!("width: {width}px; --video-ratio: {vw} / {vh}")
        }
        None => String::new(),
    };
    view! {
        div(
            ref=node, class=class, style=style,
            on:focusin=move |_| focused.set(true),
            on:focusout=move |event: web_sys::FocusEvent| {
                let next = event.related_target().and_then(|t| t.dyn_into::<web_sys::Node>().ok());
                if !node.try_get().is_some_and(|el| el.contains(next.as_ref())) {
                    focused.set(false);
                }
            },
        ) {
            (move || if mounted.get() {
                video_content(&url, &title, modal_ctx, card)
            } else {
                let label = title.to_owned();
                view! {
                    div(class="video-stage", role="group", aria-label=label)
                    div(class="video-custom-controls video-preview")
                }
            })
        }
    }
}

fn video_content(url: &str, title: &str, modal_ctx: UiModalContext, card: VideoCard) -> View {
    let video_ref = create_node_ref();
    let scrubber_ref = create_node_ref();
    let VideoCard {
        playing: is_playing,
        muted: is_muted,
        scrubbing: is_scrubbing,
        position: current_time,
        ..
    } = card;
    let duration = create_signal(0.0f64);
    on_mount(move || {
        if let Some(video) = video_ref.try_get() {
            let video = video.unchecked_into::<web_sys::HtmlVideoElement>();
            video.set_muted(is_muted.get_untracked());
            on_cleanup(move || {
                let _ = video.pause();
                let _ = video.remove_attribute("src");
                video.load();
            });
        }
    });

    let canonical_url = resolve_canonical_media_url(url);
    let fallback_file_url = parse_file_id_from_url(url)
        .map(|fid| format!("{}/files/{}", gilvave_core::settings::BASE_HTTP_URL, fid));

    let alive = create_alive_flag();
    let is_video_loading = create_signal(true);
    let is_video_error = create_signal(false);
    let retry_count = create_signal(0u32);
    let active_video_src = create_signal(canonical_url.clone());

    let url_for_fs = canonical_url.clone();
    let title_for_fs = title.to_owned();
    let title_for_error = title.to_owned();

    let alive_play = alive.clone();
    let toggle_play = move || {
        if !alive_play.get() || is_video_loading.get_untracked() || is_video_error.get_untracked() {
            return;
        }
        if let Some(video) = video_ref
            .try_get()
            .and_then(|n| n.dyn_into::<web_sys::HtmlVideoElement>().ok())
        {
            if is_playing.get_untracked() {
                let _ = video.pause();
            } else {
                let _ = video.play();
            }
        }
    };

    let alive_mute = alive.clone();
    let toggle_mute = move || {
        if !alive_mute.get() {
            return;
        }
        if let Some(video) = video_ref
            .try_get()
            .and_then(|n| n.dyn_into::<web_sys::HtmlVideoElement>().ok())
        {
            let next_muted = !video.muted();
            video.set_muted(next_muted);
        }
    };

    let alive_seek = alive.clone();
    let seek_to_ratio = move |ratio: f64| {
        if !alive_seek.get() {
            return;
        }
        let video_elem = video_ref
            .try_get()
            .and_then(|n| n.dyn_into::<web_sys::HtmlVideoElement>().ok());
        let mut dur = duration.get_untracked();
        if (dur <= 0.0 || dur.is_nan() || dur.is_infinite())
            && let Some(v) = &video_elem
        {
            let vd = v.duration();
            if vd > 0.0 && !vd.is_nan() && !vd.is_infinite() {
                dur = vd;
                duration.set(vd);
            }
        }
        if dur > 0.0 && !dur.is_nan() && !dur.is_infinite() {
            let target_time = (ratio * dur).clamp(0.0, dur);
            current_time.set(target_time);
            if let Some(video) = video_elem {
                video.set_current_time(target_time);
            }
        }
    };

    let alive_scrub = alive.clone();
    let on_scrubber_pointer = move |client_x: f64| {
        if !alive_scrub.get() {
            return;
        }
        if let Some(scrubber) = scrubber_ref
            .try_get()
            .and_then(|n| n.dyn_into::<web_sys::Element>().ok())
        {
            let rect = scrubber.get_bounding_client_rect();
            let width = rect.width();
            if width > 0.0 {
                let click_x = (client_x - rect.left()).clamp(0.0, width);
                let ratio = click_x / width;
                seek_to_ratio(ratio);
            }
        }
    };

    let alive_fs = alive.clone();
    let open_fullscreen = move |e: web_sys::MouseEvent| {
        e.stop_propagation();
        if !alive_fs.get() {
            return;
        }
        let cur = if let Some(video) = video_ref
            .try_get()
            .and_then(|n| n.dyn_into::<web_sys::HtmlVideoElement>().ok())
        {
            let _ = video.pause();
            video.current_time()
        } else {
            current_time.get_untracked()
        };

        modal_ctx
            .active_fullscreen_video
            .set(Some(ActiveFullscreenVideo {
                url: url_for_fs.clone(),
                title: title_for_fs.clone(),
                initial_time: cur,
            }));
    };

    let alive_dims = alive.clone();
    let check_video_dims = move || {
        if !alive_dims.get() {
            return;
        }
        if let Some(v) = video_ref
            .try_get()
            .and_then(|n| n.dyn_into::<web_sys::HtmlVideoElement>().ok())
        {
            card.resize(&v);
            let d = v.duration();
            if d > 0.0 && d.is_finite() && duration.get_untracked() != d {
                duration.set(d);
            }
        }
    };
    let loaded = {
        let alive = alive.clone();
        let check_video_dims = check_video_dims.clone();
        move |_| {
            if alive.get() {
                check_video_dims();
                retry_count.set(0);
                if is_video_loading.get_untracked() {
                    is_video_loading.set(false);
                    is_video_error.set(false);
                }
            }
        }
    };

    let fill_style = move || {
        let dur = duration.get();
        let cur = current_time.get();
        let pct = if dur > 0.0 && !dur.is_nan() && !dur.is_infinite() {
            (cur / dur * 100.0).clamp(0.0, 100.0)
        } else {
            0.0
        };
        format!("width: {pct:.1}%;")
    };

    let cur_time_str = move || format_time(current_time.get());
    let dur_time_str = move || format_time(duration.get());

    let download_url = if gilvave_core::files::is_safe_url(&canonical_url, true) {
        canonical_url.clone()
    } else {
        "#".to_string()
    };
    let download_name = title.to_owned();
    let fallback_for_error = fallback_file_url;
    let toggle_play_stage = toggle_play.clone();
    let toggle_play_center = toggle_play.clone();
    let toggle_play_btn = toggle_play;

    view! {
            div(
                class="video-stage",
                on:click=move |e: web_sys::MouseEvent| {
                    e.stop_propagation();
                    toggle_play_stage();
                },
            ) {
                video(
                    ref=video_ref,
                    class="chat-custom-video",
                    preload="metadata",
                    src=move || active_video_src.get_clone(),
                    playsinline=true,
                    on:play={
                        let alive = alive.clone();
                        let check_video_dims = check_video_dims.clone();
                        move |_| {
                            if !alive.get() {
                                return;
                            }
                            check_video_dims();
                            is_video_loading.set(false);
                            is_video_error.set(false);
                            is_playing.set(true);
                        }
                    },
                    on:pause={
                        let alive = alive.clone();
                        move |event: web_sys::Event| {
                            if alive.get() {
                                if let Some(video) = event.current_target()
                                    .and_then(|target| target.dyn_into::<web_sys::HtmlVideoElement>().ok())
                                    && video.ready_state() > 0
                                {
                                    current_time.set(video.current_time());
                                }
                                is_playing.set(false);
                            }
                        }
                    },
                    on:volumechange={
                        let alive = alive.clone();
                        move |event: web_sys::Event| {
                            if alive.get()
                                && let Some(video) = event.current_target()
                                    .and_then(|target| target.dyn_into::<web_sys::HtmlVideoElement>().ok())
                            {
                                is_muted.set(video.muted());
                            }
                        }
                    },
                    on:ended={
                        let alive = alive.clone();
                        move |_| {
                            if alive.get() {
                                is_playing.set(false);
                            }
                        }
                    },
                    on:timeupdate={
                        let alive = alive.clone();
                        move |_| {
                            if !alive.get() {
                                return;
                            }
                            if let Some(v) = video_ref
                                .try_get()
                                .and_then(|n| n.dyn_into::<web_sys::HtmlVideoElement>().ok())
                            {
                                let d = v.duration();
                                if duration.get_untracked() <= 0.0
                                    && d > 0.0
                                    && !d.is_nan()
                                    && !d.is_infinite()
                                {
                                    duration.set(d);
                                }
                                if is_video_loading.get_untracked() {
                                    is_video_loading.set(false);
                                    is_video_error.set(false);
                                }
                                if v.ready_state() > 0 && !is_scrubbing.get_untracked() && !v.seeking() {
                                    current_time.set(v.current_time());
                                }
                            }
                        }
                    },
                    on:loadedmetadata={
                        let loaded = loaded.clone();
                        let alive = alive.clone();
                        move |event: web_sys::Event| {
                            if alive.get()
                                && let Some(video) = event.current_target()
                                    .and_then(|target| target.dyn_into::<web_sys::HtmlVideoElement>().ok())
                            {
                                let position = current_time.get_untracked();
                                if position > 0.0 && position.is_finite() {
                                    video.set_current_time(position.min(video.duration()));
                                }
                            }
                            loaded(event);
                        }
                    },
                    on:loadeddata=loaded,
                    on:durationchange=move |_| check_video_dims(),
                    on:error={
                        let alive = alive.clone();
                        let fallback_for_error = fallback_for_error.clone();
                        move |_| {
                            if !alive.get() {
                                return;
                            }
                            is_playing.set(false);
                            if !alive.get() {
                                return;
                            }
                            if let Some(ref fb) = fallback_for_error
                                && active_video_src.get_clone_untracked() != *fb
                            {
                                active_video_src.set(fb.clone());
                                retry_count.set(0);
                                let alive_fb = alive.clone();
                                wasm_bindgen_futures::spawn_local(async move {
                                    gloo_timers::future::TimeoutFuture::new(50).await;
                                    if !alive_fb.get() {
                                        return;
                                    }
                                    if let Some(v) = video_ref
                                        .try_get()
                                        .and_then(|n| n.dyn_into::<web_sys::HtmlVideoElement>().ok())
                                    {
                                        v.load();
                                    }
                                });
                                return;
                            }
                            let count = retry_count.get_untracked();
                            if count < 2 {
                                retry_count.set(count + 1);
                                let alive_retry = alive.clone();
                                wasm_bindgen_futures::spawn_local(async move {
                                    gloo_timers::future::TimeoutFuture::new(500).await;
                                    if !alive_retry.get() {
                                        return;
                                    }
                                    if let Some(v) = video_ref
                                        .try_get()
                                        .and_then(|n| n.dyn_into::<web_sys::HtmlVideoElement>().ok())
                                    {
                                        v.load();
                                    }
                                });
                            } else {
                                is_video_loading.set(false);
                                is_video_error.set(true);
                            }
                        }
                    },
                )
                (move || if is_video_loading.get() {
                    view! {
                        div(class="chat-media-placeholder chat-media-loading-card video-overlay") {
                            div(class="chat-media-spinner")
                            span(class="chat-media-loading-text") { "Загрузка видео..." }
                        }
                    }
                } else if is_video_error.get() {
                    let vid_title = title_for_error.clone();
                    view! {
                        div(
                            class="chat-media-placeholder chat-media-error-card video-overlay",
                            on:click=move |e: web_sys::MouseEvent| {
                                e.stop_propagation();
                                is_video_error.set(false);
                                is_video_loading.set(true);
                                retry_count.set(0);
                                if let Some(v) = video_ref
                                    .try_get()
                                    .and_then(|n| n.dyn_into::<web_sys::HtmlVideoElement>().ok())
                                {
                                    v.load();
                                }
                            },
                        ) {
                            div(class="chat-media-error-icon") {
                                svg(
                                    viewBox="0 0 24 24",
                                    fill="none",
                                    stroke="currentColor",
                                    "stroke-width"="2",
                                    "stroke-linecap"="round",
                                    "stroke-linejoin"="round",
                                    class="chat-media-offline-svg",
                                ) {
                                    polygon(points="23 7 16 12 23 17 23 7")
                                    rect(x="1", y="5", width="15", height="14", rx="2", ry="2")
                                    line(x1="1", y1="1", x2="23", y2="23")
                                }
                            }
                            span(class="chat-media-error-title") { (vid_title) }
                            span(class="chat-media-error-badge") { "Ошибка загрузки (нажмите для повтора)" }
                        }
                    }
                } else {
                    view! {}
                })
                (move || if !is_video_loading.get() && !is_video_error.get() {
                    let toggle_play = toggle_play_center.clone();
                    view! {
                        button(
                            r#type="button",
                            class="video-center-play-btn",
                            aria-label="Воспроизвести видео",
                            on:click=move |e: web_sys::MouseEvent| {
                                e.stop_propagation();
                                toggle_play();
                            },
                        ) {
                            svg(class="play-icon", viewBox="0 0 24 24", fill="currentColor") {
                                polygon(points="5 3 19 12 5 21 5 3")
                            }
                        }
                    }
                } else {
                    view! {}
                })
            }
            div(class="video-custom-controls", on:click=move |e: web_sys::MouseEvent| e.stop_propagation()) {
                div(
                    ref=scrubber_ref,
                    class="video-scrubber-track",
                    on:pointerdown={
                        let on_scrubber_pointer = on_scrubber_pointer.clone();
                        move |e: web_sys::PointerEvent| {
                            if !e.is_primary() || e.button() != 0 {
                                return;
                            }
                            e.stop_propagation();
                            if let Some(track) = scrubber_ref.try_get()
                                && track.unchecked_ref::<web_sys::Element>()
                                    .set_pointer_capture(e.pointer_id()).is_ok()
                            {
                                is_scrubbing.set(true);
                            }
                            on_scrubber_pointer(f64::from(e.client_x()));
                        }
                    },
                    on:pointermove=move |e: web_sys::PointerEvent| {
                        if e.is_primary() && is_scrubbing.get_untracked() {
                            on_scrubber_pointer(f64::from(e.client_x()));
                        }
                    },
                    on:lostpointercapture=move |_| is_scrubbing.set(false),
                ) {
                    div(class="video-scrubber-fill", style=fill_style) {
                        div(class="video-scrubber-thumb")
                    }
                }
                div(class="video-controls-row") {
                    div(class="video-controls-left") {
                        button(
                            r#type="button",
                            class="video-btn video-play-toggle",
                            aria-label=move || if is_playing.get() { "Пауза" } else { "Воспроизвести" },
                            on:click=move |e: web_sys::MouseEvent| {
                                e.stop_propagation();
                                toggle_play_btn();
                            },
                        ) {
                            (move || if is_playing.get() {
                                view! {
                                    svg(class="icon-pause", viewBox="0 0 24 24", fill="currentColor") {
                                        rect(x="6", y="4", width="4", height="16")
                                        rect(x="14", y="4", width="4", height="16")
                                    }
                                }
                            } else {
                                view! {
                                    svg(class="icon-play", viewBox="0 0 24 24", fill="currentColor") {
                                        polygon(points="5 3 19 12 5 21 5 3")
                                    }
                                }
                            })
                        }
                        div(class="video-time-display") {
                            span(class="video-time-current") { (cur_time_str) }
                            span(class="video-time-divider") { "/" }
                            span(class="video-time-duration") { (dur_time_str) }
                        }
                    }
                    div(class="video-controls-right") {
                        button(
                            r#type="button",
                            class="video-btn video-volume-toggle",
                            aria-label=move || if is_muted.get() { "Включить звук" } else { "Выключить звук" },
                            on:click=move |e: web_sys::MouseEvent| {
                                e.stop_propagation();
                                toggle_mute();
                            },
                        ) {
                            (move || if is_muted.get() {
                                view! {
                                    svg(class="icon-volume-muted", viewBox="0 0 24 24", fill="none", stroke="currentColor", stroke-width="2", stroke-linecap="round", stroke-linejoin="round") {
                                        polygon(points="11 5 6 9 2 9 2 15 6 15 11 19 11 5")
                                        line(x1="23", y1="9", x2="17", y2="15")
                                        line(x1="17", y1="9", x2="23", y2="15")
                                    }
                                }
                            } else {
                                view! {
                                    svg(class="icon-volume-on", viewBox="0 0 24 24", fill="none", stroke="currentColor", stroke-width="2", stroke-linecap="round", stroke-linejoin="round") {
                                        polygon(points="11 5 6 9 2 9 2 15 6 15 11 19 11 5")
                                        path(d="M19.07 4.93a10 10 0 0 1 0 14.14M15.54 8.46a5 5 0 0 1 0 7.07")
                                    }
                                }
                            })
                        }
                        button(
                            r#type="button",
                            class="video-btn video-fullscreen-toggle",
                            aria-label="Полноэкранный режим",
                            on:click=open_fullscreen,
                        ) {
                            svg(viewBox="0 0 24 24", fill="none", stroke="currentColor", stroke-width="2", stroke-linecap="round", stroke-linejoin="round") {
                                polyline(points="15 3 21 3 21 9")
                                polyline(points="9 21 3 21 3 15")
                                line(x1="21", y1="3", x2="14", y2="10")
                                line(x1="3", y1="21", x2="10", y2="14")
                            }
                        }
                        a(
                            class="video-btn video-download-link",
                            href=download_url,
                            download=download_name,
                            target="_blank",
                            rel="noopener noreferrer",
                        ) {
                            svg(viewBox="0 0 24 24", width="14", height="14", fill="none", stroke="currentColor", stroke-width="2", stroke-linecap="round", stroke-linejoin="round") {
                                path(d="M21 15v4a2 2 0 0 1-2 2H5a2 2 0 0 1-2-2v-4")
                                polyline(points="7 10 12 15 17 10")
                                line(x1="12", y1="15", x2="12", y2="3")
                            }
                        }
                    }
                }
            }
    }
}

#[cfg(test)]
mod tests {
    use super::player_width;

    #[test]
    fn video_width_respects_the_card_and_the_control_bar() {
        assert_eq!(player_width(1920, 1080), 420);
        assert_eq!(player_width(640, 640), 330);
        assert_eq!(player_width(480, 640), 270);
        assert_eq!(player_width(1080, 1920), 220);
    }
}
