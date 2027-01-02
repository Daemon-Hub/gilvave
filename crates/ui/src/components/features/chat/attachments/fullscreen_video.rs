use sycamore::prelude::*;
use wasm_bindgen::JsCast;

use crate::components::common::{
    UiModalContext,
    media::{ActiveFullscreenVideo, parse_file_id_from_url},
};

use super::{create_alive_flag, format_time, resolve_canonical_media_url};

/// Корневой модальный полноэкранный видеоплеер (Театр)
#[component(inline_props)]
pub fn FullscreenVideoModal(active: ActiveFullscreenVideo) -> View {
    let modal_ctx = use_context::<UiModalContext>();

    let video_ref = create_node_ref();
    let scrubber_ref = create_node_ref();

    let alive = create_alive_flag();
    let is_playing = create_signal(true);
    let is_muted = create_signal(false);
    let current_time = create_signal(active.initial_time);
    let duration = create_signal(0.0f64);
    let is_scrubbing = create_signal(false);
    let is_closing = create_signal(false);
    let is_controls_visible = create_signal(true);

    let timer_cell: std::rc::Rc<std::cell::RefCell<Option<gloo_timers::callback::Timeout>>> =
        std::rc::Rc::new(std::cell::RefCell::new(None));

    let reset_activity = {
        let timer_cell = timer_cell.clone();
        let alive = alive.clone();
        move || {
            if !alive.get() || is_closing.get_untracked() {
                return;
            }
            is_controls_visible.set(true);
            if let Ok(mut cell) = timer_cell.try_borrow_mut() {
                *cell = None;
                if is_playing.get_untracked() && !is_scrubbing.get_untracked() {
                    let cell_inner = timer_cell.clone();
                    let alive_timer = alive.clone();
                    *cell = Some(gloo_timers::callback::Timeout::new(2500, move || {
                        if !alive_timer.get() {
                            return;
                        }
                        if !is_closing.get_untracked()
                            && is_playing.get_untracked()
                            && !is_scrubbing.get_untracked()
                        {
                            is_controls_visible.set(false);
                        }
                        if let Ok(mut c) = cell_inner.try_borrow_mut() {
                            *c = None;
                        }
                    }));
                }
            }
        }
    };

    {
        let timer_cell = timer_cell.clone();
        on_cleanup(move || {
            if let Ok(mut cell) = timer_cell.try_borrow_mut() {
                *cell = None;
            }
        });
    }

    let close_modal = {
        let timer_cell = timer_cell.clone();
        let alive = alive.clone();
        move || {
            if !alive.get() || is_closing.get_untracked() {
                return;
            }
            is_closing.set(true);

            if let Ok(mut cell) = timer_cell.try_borrow_mut() {
                *cell = None;
            }

            if let Some(video) = video_ref
                .try_get()
                .and_then(|n| n.dyn_into::<web_sys::HtmlVideoElement>().ok())
            {
                let _ = video.pause();
            }

            modal_ctx.active_fullscreen_video.set(None);
        }
    };

    let end_scrub = {
        let reset_activity = reset_activity.clone();
        move || {
            if is_scrubbing.get() {
                is_scrubbing.set(false);
                reset_activity();
            }
        }
    };

    let toggle_play = {
        let reset_activity = reset_activity.clone();
        move || {
            reset_activity();
            if let Some(video) = video_ref
                .try_get()
                .and_then(|n| n.dyn_into::<web_sys::HtmlVideoElement>().ok())
            {
                if is_playing.get() {
                    let _ = video.pause();
                } else {
                    let _ = video.play();
                }
            }
        }
    };

    let toggle_mute = {
        let reset_activity = reset_activity.clone();
        move || {
            reset_activity();
            if let Some(video) = video_ref
                .try_get()
                .and_then(|n| n.dyn_into::<web_sys::HtmlVideoElement>().ok())
            {
                let next_muted = !video.muted();
                video.set_muted(next_muted);
                is_muted.set(next_muted);
            }
        }
    };

    let seek_to_ratio = move |ratio: f64| {
        let video_elem = video_ref
            .try_get()
            .and_then(|n| n.dyn_into::<web_sys::HtmlVideoElement>().ok());
        let mut dur = duration.get();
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

    let on_scrubber_pointer = {
        let reset_activity = reset_activity.clone();
        move |client_x: f64| {
            reset_activity();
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
        }
    };

    // Слушатель Escape для закрытия полноэкранного режима
    #[cfg(target_arch = "wasm32")]
    {
        if let Some(window) = web_sys::window() {
            let close_esc = close_modal.clone();
            let alive_esc = alive.clone();
            let on_keydown = wasm_bindgen::closure::Closure::<dyn Fn(web_sys::KeyboardEvent)>::wrap(
                Box::new(move |e: web_sys::KeyboardEvent| {
                    if alive_esc.get() && e.key() == "Escape" {
                        close_esc();
                    }
                }) as Box<dyn Fn(web_sys::KeyboardEvent)>,
            );
            let _ = window
                .add_event_listener_with_callback("keydown", on_keydown.as_ref().unchecked_ref());
            let win = window.clone();
            on_cleanup(move || {
                let _ = win.remove_event_listener_with_callback(
                    "keydown",
                    on_keydown.as_ref().unchecked_ref(),
                );
            });
        }
    }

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

    let canonical_url = resolve_canonical_media_url(&active.url);
    let fallback_file_url = parse_file_id_from_url(&active.url)
        .map(|fid| format!("{}/files/{}", gilvave_core::settings::BASE_HTTP_URL, fid));
    let active_video_src = create_signal(canonical_url.clone());

    let download_url = if gilvave_core::files::is_safe_url(&canonical_url, true) {
        canonical_url.clone()
    } else {
        "#".to_string()
    };
    let _ = canonical_url;
    let download_name = active.title.clone();

    let overlay_class = move || {
        let mut cls = String::from("fullscreen-video-theater-overlay");
        if is_closing.get() {
            cls.push_str(" is-closing");
        } else if !is_controls_visible.get() {
            cls.push_str(" is-controls-hidden");
        }
        cls
    };

    let toggle_play_video = toggle_play.clone();
    let toggle_play_center = toggle_play.clone();
    let toggle_play_btn = toggle_play.clone();

    view! {
        div(
            class=overlay_class,
            on:click={
                let close_modal = close_modal.clone();
                move |e: web_sys::MouseEvent| {
                    if is_scrubbing.get() {
                        return;
                    }
                    if let Some(target) = e.target()
                        && let Ok(el) = target.dyn_into::<web_sys::Element>()
                    {
                        let cls = el.class_name();
                        if cls.contains("fullscreen-video-theater-overlay")
                            || cls.contains("fullscreen-video-stage")
                        {
                            close_modal();
                        }
                    }
                }
            },
            on:mousemove={
                let reset_activity = reset_activity.clone();
                let on_scrubber_pointer = on_scrubber_pointer.clone();
                move |e: web_sys::MouseEvent| {
                    reset_activity();
                    if is_scrubbing.get() {
                        on_scrubber_pointer(e.client_x() as f64);
                    }
                }
            },
            on:mouseup={
                let end_scrub = end_scrub.clone();
                move |_| end_scrub()
            },
            on:touchstart={
                let reset_activity = reset_activity.clone();
                let on_scrubber_pointer = on_scrubber_pointer.clone();
                move |e: web_sys::TouchEvent| {
                    reset_activity();
                    if let Some(touch) = e.touches().item(0)
                        && is_scrubbing.get()
                    {
                        on_scrubber_pointer(touch.client_x() as f64);
                    }
                }
            },
            on:touchmove={
                let reset_activity = reset_activity.clone();
                let on_scrubber_pointer = on_scrubber_pointer.clone();
                move |e: web_sys::TouchEvent| {
                    reset_activity();
                    if let Some(touch) = e.touches().item(0)
                        && is_scrubbing.get()
                    {
                        on_scrubber_pointer(touch.client_x() as f64);
                    }
                }
            },
            on:touchend={
                let end_scrub = end_scrub.clone();
                move |_| end_scrub()
            },
        ) {
            // Верхняя плашка с названием и кнопкой закрытия
            div(
                class="video-fullscreen-topbar",
                on:click={
                    let reset_activity = reset_activity.clone();
                    move |e: web_sys::MouseEvent| {
                        e.stop_propagation();
                        reset_activity();
                    }
                },
                on:mousemove={
                    let reset_activity = reset_activity.clone();
                    move |_| reset_activity()
                },
            ) {
                div(class="video-topbar-info") {
                    svg(class="video-topbar-icon", viewBox="0 0 24 24", width="20", height="20", fill="none", stroke="currentColor", stroke-width="2", stroke-linecap="round", stroke-linejoin="round") {
                        rect(x="2", y="2", width="20", height="20", rx="2.18", ry="2.18")
                        line(x1="7", y1="2", x2="7", y2="22")
                        line(x1="17", y1="2", x2="17", y2="22")
                        line(x1="2", y1="12", x2="22", y2="12")
                        line(x1="2", y1="7", x2="7", y2="7")
                        line(x1="2", y1="17", x2="7", y2="17")
                        line(x1="17", y1="17", x2="22", y2="17")
                        line(x1="17", y1="7", x2="22", y2="7")
                    }
                    span(class="video-topbar-title") { (active.title) }
                }
                button(
                    r#type="button",
                    class="video-fullscreen-close-btn",
                    aria-label="Закрыть плеер",
                    title="Закрыть плеер (Esc)",
                    on:click={
                        let close_modal = close_modal.clone();
                        move |e: web_sys::MouseEvent| {
                            e.stop_propagation();
                            close_modal();
                        }
                    },
                ) {
                    svg(viewBox="0 0 24 24", fill="none", stroke="currentColor", stroke-width="2", stroke-linecap="round", stroke-linejoin="round") {
                        line(x1="18", y1="6", x2="6", y2="18")
                        line(x1="6", y1="6", x2="18", y2="18")
                    }
                }
            }

            // Центральная сцена с видео
            div(class="fullscreen-video-stage") {
                video(
                    ref=video_ref,
                    class="fullscreen-theater-video",
                    src=move || active_video_src.get_clone(),
                    autoplay=true,
                    playsinline=true,
                    preload="auto",
                    on:error={
                        let alive = alive.clone();
                        let fallback_file_url = fallback_file_url.clone();
                        move |_| {
                            if !alive.get() || is_closing.get_untracked() {
                                return;
                            }
                            if let Some(ref fb) = fallback_file_url
                                && active_video_src.get_clone_untracked() != *fb
                            {
                                active_video_src.set(fb.clone());
                                let alive_fb = alive.clone();
                                wasm_bindgen_futures::spawn_local(async move {
                                    gloo_timers::future::TimeoutFuture::new(50).await;
                                    if !alive_fb.get() || is_closing.get_untracked() {
                                        return;
                                    }
                                    if let Some(v) = video_ref
                                        .try_get()
                                        .and_then(|n| n.dyn_into::<web_sys::HtmlVideoElement>().ok())
                                    {
                                        v.load();
                                    }
                                });
                            }
                        }
                    },
                    on:play={
                        let reset_activity = reset_activity.clone();
                        move |_| {
                            if !is_closing.get() {
                                is_playing.set(true);
                                reset_activity();
                            }
                        }
                    },
                    on:pause=move |_| {
                        if !is_closing.get() {
                            is_playing.set(false);
                            is_controls_visible.set(true);
                        }
                    },
                    on:ended=move |_| {
                        if !is_closing.get() {
                            is_playing.set(false);
                            is_controls_visible.set(true);
                        }
                    },
                    on:timeupdate=move |_| {
                        if !is_closing.get()
                            && let Some(v) = video_ref
                                .try_get()
                                .and_then(|n| n.dyn_into::<web_sys::HtmlVideoElement>().ok())
                        {
                            let d = v.duration();
                            if duration.get() <= 0.0 && d > 0.0 && !d.is_nan() && !d.is_infinite() {
                                duration.set(d);
                            }
                            if !is_scrubbing.get() && !v.seeking() {
                                current_time.set(v.current_time());
                            }
                        }
                    },
                    on:loadedmetadata=move |_| {
                        if !is_closing.get()
                            && let Some(v) = video_ref
                                .try_get()
                                .and_then(|n| n.dyn_into::<web_sys::HtmlVideoElement>().ok())
                        {
                            let d = v.duration();
                            if d > 0.0 && !d.is_nan() && !d.is_infinite() {
                                duration.set(d);
                            }
                            if active.initial_time > 0.0 {
                                v.set_current_time(active.initial_time);
                            }
                            let _ = v.play();
                        }
                    },
                    on:durationchange=move |_| {
                        if !is_closing.get()
                            && let Some(v) = video_ref
                                .try_get()
                                .and_then(|n| n.dyn_into::<web_sys::HtmlVideoElement>().ok())
                        {
                            let d = v.duration();
                            if d > 0.0 && !d.is_nan() && !d.is_infinite() {
                                duration.set(d);
                            }
                        }
                    },
                    on:canplay=move |_| {
                        if !is_closing.get()
                            && let Some(v) = video_ref
                                .try_get()
                                .and_then(|n| n.dyn_into::<web_sys::HtmlVideoElement>().ok())
                        {
                            let d = v.duration();
                            if duration.get() <= 0.0 && d > 0.0 && !d.is_nan() && !d.is_infinite() {
                                duration.set(d);
                            }
                        }
                    },
                    on:click=move |e: web_sys::MouseEvent| {
                        e.stop_propagation();
                        toggle_play_video();
                    },
                )
                (move || if !is_playing.get() {
                    let toggle_play = toggle_play_center.clone();
                    view! {
                        button(
                            r#type="button",
                            class="video-center-play-btn fullscreen-center-btn",
                            aria-label="Воспроизвести",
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

            // Плавающая панель управления снизу
            div(
                class="video-custom-controls fullscreen-controls-bar",
                on:click={
                    let reset_activity = reset_activity.clone();
                    move |e: web_sys::MouseEvent| {
                        e.stop_propagation();
                        reset_activity();
                    }
                },
                on:mousemove={
                    let reset_activity = reset_activity.clone();
                    let on_scrubber_pointer = on_scrubber_pointer.clone();
                    move |e: web_sys::MouseEvent| {
                        reset_activity();
                        if is_scrubbing.get() {
                            on_scrubber_pointer(e.client_x() as f64);
                        }
                    }
                },
                on:mouseup={
                    let end_scrub = end_scrub.clone();
                    move |_| end_scrub()
                },
                on:touchend={
                    let end_scrub = end_scrub.clone();
                    move |_| end_scrub()
                },
            ) {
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
                    on:mouseup={
                        let end_scrub = end_scrub.clone();
                        move |_| end_scrub()
                    },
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
                    on:touchend={
                        let end_scrub = end_scrub.clone();
                        move |_| end_scrub()
                    },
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
                            on:click={
                                let toggle_mute = toggle_mute.clone();
                                move |e: web_sys::MouseEvent| {
                                    e.stop_propagation();
                                    toggle_mute();
                                }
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
                            aria-label="Свернуть полноэкранный режим",
                            on:click={
                                let close_modal = close_modal.clone();
                                move |e: web_sys::MouseEvent| {
                                    e.stop_propagation();
                                    close_modal();
                                }
                            },
                        ) {
                            svg(viewBox="0 0 24 24", fill="none", stroke="currentColor", stroke-width="2", stroke-linecap="round", stroke-linejoin="round") {
                                polyline(points="4 14 10 14 10 20")
                                polyline(points="20 10 14 10 14 4")
                                line(x1="14", y1="10", x2="21", y2="3")
                                line(x1="3", y1="21", x2="10", y2="14")
                            }
                        }
                        a(
                            class="video-btn video-download-link",
                            href=download_url,
                            download=download_name,
                            target="_blank",
                            rel="noopener noreferrer",
                            aria-label="Скачать видео",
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
