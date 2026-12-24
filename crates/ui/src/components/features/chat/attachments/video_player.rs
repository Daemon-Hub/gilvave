use sycamore::prelude::*;
use wasm_bindgen::JsCast;

use crate::components::common::{
    UiModalContext,
    media::{ActiveFullscreenVideo, parse_file_id_from_url},
};

#[cfg(target_arch = "wasm32")]
use super::scroll_messages_list_if_near_bottom;
use super::{create_alive_flag, format_time, resolve_canonical_media_url};

/// Вычисляет адаптивные габариты мини-плеера под реальное соотношение сторон видео
fn compute_player_dimensions(vw: u32, vh: u32) -> (f64, f64) {
    if vw == 0 || vh == 0 {
        return (400.0, 225.0);
    }
    let ar = vw as f64 / vh as f64;
    let max_w = 420.0;
    let max_h = 330.0;
    let min_w = 220.0;
    let min_h = 160.0;

    let (mut target_w, mut target_h);

    if ar >= 1.0 {
        target_w = max_w;
        target_h = target_w / ar;
        if target_h > max_h {
            target_h = max_h;
            target_w = target_h * ar;
        }
    } else {
        target_h = (max_h + 30.0).min(380.0);
        target_w = target_h * ar;
        if target_w < min_w {
            target_w = min_w;
            target_h = target_w / ar;
            if target_h > 380.0 {
                target_h = 380.0;
            }
        }
    }

    target_w = target_w.clamp(min_w, max_w);
    target_h = target_h.clamp(min_h, 380.0);

    (target_w.round(), target_h.round())
}

/// Нативный видеоплеер Sycamore для встроенного просмотра в чате
#[component(inline_props)]
pub fn InlineVideoPlayer(url: String, title: String, modal_ctx: UiModalContext) -> View {
    let video_ref = create_node_ref();
    let scrubber_ref = create_node_ref();

    let is_playing = create_signal(false);
    let is_muted = create_signal(false);
    let is_scrubbing = create_signal(false);
    let current_time = create_signal(0.0f64);
    let duration = create_signal(0.0f64);
    let video_dims = create_signal::<Option<(u32, u32)>>(None);

    let canonical_url = resolve_canonical_media_url(&url);
    let fallback_file_url = parse_file_id_from_url(&url)
        .map(|fid| format!("{}/files/{}", gilvave_core::settings::BASE_HTTP_URL, fid));

    let alive = create_alive_flag();
    let is_video_loading = create_signal(true);
    let is_video_error = create_signal(false);
    let retry_count = create_signal(0u32);
    let active_video_src = create_signal(canonical_url.clone());

    #[cfg(target_arch = "wasm32")]
    {
        let alive_init = alive.clone();
        let is_loading_v = is_video_loading;
        let is_error_v = is_video_error;
        let dur_v = duration;
        let dims_v = video_dims;
        let v_ref = video_ref;
        sycamore::futures::spawn_local_scoped(async move {
            gloo_timers::future::TimeoutFuture::new(50).await;
            if !alive_init.get() {
                return;
            }
            if let Some(v) = v_ref
                .try_get()
                .and_then(|n| n.dyn_into::<web_sys::HtmlVideoElement>().ok())
                && (v.ready_state() >= 1 || v.duration() > 0.0 || v.video_width() > 0)
            {
                let vw = v.video_width();
                let vh = v.video_height();
                if vw > 0 && vh > 0 {
                    dims_v.set(Some((vw, vh)));
                }
                let d = v.duration();
                if d > 0.0 && !d.is_nan() && !d.is_infinite() {
                    dur_v.set(d);
                }
                is_loading_v.set(false);
                is_error_v.set(false);
            }
        });
    }

    let url_for_fs = canonical_url.clone();
    let title_for_fs = title.clone();
    let title_for_error = title.clone();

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
            is_muted.set(next_muted);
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
            let vw = v.video_width();
            let vh = v.video_height();
            if vw > 0 && vh > 0 && video_dims.get_untracked() != Some((vw, vh)) {
                video_dims.set(Some((vw, vh)));
            }
            let d = v.duration();
            if d > 0.0 && !d.is_nan() && !d.is_infinite() && duration.get_untracked() <= 0.0 {
                duration.set(d);
            }
        }
    };

    create_effect({
        let check_video_dims = check_video_dims.clone();
        move || {
            active_video_src.track();
            check_video_dims();
        }
    });

    let card_class = move || {
        let mut cls = String::from("chat-message-video-card custom-player");
        if is_playing.get() {
            cls.push_str(" is-playing");
        } else {
            cls.push_str(" is-paused");
        }
        if is_muted.get() {
            cls.push_str(" is-muted");
        }
        cls
    };

    let card_style = move || {
        if let Some((vw, vh)) = video_dims.get() {
            let (w, _) = compute_player_dimensions(vw, vh);
            format!("width: {w}px; max-width: 100%;")
        } else {
            "width: 380px; max-width: 100%;".to_string()
        }
    };

    let stage_style = move || {
        if let Some((vw, vh)) = video_dims.get() {
            if vw > 0 && vh > 0 {
                format!("aspect-ratio: {vw} / {vh};")
            } else {
                "aspect-ratio: 16 / 9;".to_string()
            }
        } else {
            "aspect-ratio: 16 / 9;".to_string()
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

    let download_url = canonical_url.clone();
    let download_name = title.clone();
    let fallback_for_error = fallback_file_url;
    let toggle_play_stage = toggle_play.clone();
    let toggle_play_center = toggle_play.clone();
    let toggle_play_btn = toggle_play;

    view! {
        div(
            class=card_class,
            style=card_style,
            on:mouseup={
                let alive = alive.clone();
                move |_| {
                    if alive.get() {
                        is_scrubbing.set(false);
                    }
                }
            },
            on:touchend={
                let alive = alive.clone();
                move |_| {
                    if alive.get() {
                        is_scrubbing.set(false);
                    }
                }
            },
        ) {
            div(
                class="video-stage",
                style=stage_style,
                on:click=move |e: web_sys::MouseEvent| {
                    e.stop_propagation();
                    toggle_play_stage();
                },
            ) {
                video(
                    ref=video_ref,
                    class="chat-custom-video",
                    src=move || active_video_src.get_clone(),
                    preload="auto",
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
                    on:playing={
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
                        move |_| {
                            if alive.get() {
                                is_playing.set(false);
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
                                if !is_scrubbing.get_untracked() && !v.seeking() {
                                    current_time.set(v.current_time());
                                }
                            }
                        }
                    },
                    on:loadedmetadata={
                        let alive = alive.clone();
                        let check_video_dims = check_video_dims.clone();
                        move |_| {
                            if !alive.get() {
                                return;
                            }
                            check_video_dims();
                            retry_count.set(0);
                            is_video_loading.set(false);
                            is_video_error.set(false);
                            #[cfg(target_arch = "wasm32")]
                            if let Some(v) = video_ref
                                .try_get()
                                .and_then(|n| n.dyn_into::<web_sys::HtmlElement>().ok())
                            {
                                scroll_messages_list_if_near_bottom(&v);
                            }
                        }
                    },
                    on:loadeddata={
                        let alive = alive.clone();
                        let check_video_dims = check_video_dims.clone();
                        move |_| {
                            if !alive.get() {
                                return;
                            }
                            check_video_dims();
                            retry_count.set(0);
                            is_video_loading.set(false);
                            is_video_error.set(false);
                        }
                    },
                    on:durationchange={
                        let alive = alive.clone();
                        let check_video_dims = check_video_dims.clone();
                        move |_| {
                            if alive.get() {
                                check_video_dims();
                            }
                        }
                    },
                    on:canplay={
                        let alive = alive.clone();
                        let check_video_dims = check_video_dims.clone();
                        move |_| {
                            if !alive.get() {
                                return;
                            }
                            check_video_dims();
                            retry_count.set(0);
                            is_video_loading.set(false);
                            is_video_error.set(false);
                        }
                    },
                    on:canplaythrough={
                        let alive = alive.clone();
                        let check_video_dims = check_video_dims.clone();
                        move |_| {
                            if !alive.get() {
                                return;
                            }
                            check_video_dims();
                            retry_count.set(0);
                            is_video_loading.set(false);
                            is_video_error.set(false);
                        }
                    },
                    on:error={
                        let alive = alive.clone();
                        let fallback_for_error = fallback_for_error.clone();
                        move |_| {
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
                    on:mousedown={
                        let on_scrubber_pointer = on_scrubber_pointer.clone();
                        move |e: web_sys::MouseEvent| {
                            e.stop_propagation();
                            is_scrubbing.set(true);
                            on_scrubber_pointer(e.client_x() as f64);
                        }
                    },
                    on:click={
                        let on_scrubber_pointer = on_scrubber_pointer.clone();
                        move |e: web_sys::MouseEvent| {
                            e.stop_propagation();
                            on_scrubber_pointer(e.client_x() as f64);
                        }
                    },
                    on:mousemove={
                        let on_scrubber_pointer = on_scrubber_pointer.clone();
                        move |e: web_sys::MouseEvent| {
                            if is_scrubbing.get() {
                                on_scrubber_pointer(e.client_x() as f64);
                            }
                        }
                    },
                    on:mouseup=move |_| is_scrubbing.set(false),
                    on:touchstart={
                        let on_scrubber_pointer = on_scrubber_pointer.clone();
                        move |e: web_sys::TouchEvent| {
                            if let Some(touch) = e.touches().item(0) {
                                is_scrubbing.set(true);
                                on_scrubber_pointer(touch.client_x() as f64);
                            }
                        }
                    },
                    on:touchmove={
                        let on_scrubber_pointer = on_scrubber_pointer.clone();
                        move |e: web_sys::TouchEvent| {
                            if let Some(touch) = e.touches().item(0) {
                                on_scrubber_pointer(touch.client_x() as f64);
                            }
                        }
                    },
                    on:touchend=move |_| is_scrubbing.set(false),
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
}
