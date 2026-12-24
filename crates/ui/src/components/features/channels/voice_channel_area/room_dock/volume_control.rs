use sycamore::prelude::*;
use wasm_bindgen::JsCast;

use crate::components::common::{VoiceContext, classes};

#[component(inline_props)]
fn StreamVolumeIcon(is_muted: bool) -> View {
    if is_muted {
        view! {
            svg(viewBox="0 0 24 24", fill="none", stroke="currentColor", stroke-width="2", stroke-linecap="round", stroke-linejoin="round") {
                polygon(points="11 5 6 9 2 9 2 15 6 15 11 19 11 5")
                line(x1="23", y1="9", x2="17", y2="15")
                line(x1="17", y1="9", x2="23", y2="15")
            }
        }
    } else {
        view! {
            svg(viewBox="0 0 24 24", fill="none", stroke="currentColor", stroke-width="2", stroke-linecap="round", stroke-linejoin="round") {
                polygon(points="11 5 6 9 2 9 2 15 6 15 11 19 11 5")
                path(d="M15.54 8.46a5 5 0 0 1 0 7.07")
                path(d="M19.07 4.93a10 10 0 0 1 0 14.14")
            }
        }
    }
}

#[component]
pub(super) fn ScreenVolumeControl() -> View {
    let voice_ctx = use_context::<VoiceContext>();
    let effective_pct = create_memo(move || {
        if voice_ctx.is_screen_muted.get() {
            0
        } else {
            (voice_ctx.screen_volume.get().clamp(0.0, 1.0) * 100.0).round() as i32
        }
    });

    let on_toggle_mute = move |_| {
        voice_ctx.is_screen_muted.update(|m| *m = !*m);
    };

    let on_volume_input = move |e: web_sys::Event| {
        if let Some(input) = e
            .target()
            .and_then(|t| t.dyn_into::<web_sys::HtmlInputElement>().ok())
            && let Ok(pct) = input.value().parse::<f64>()
        {
            let vol = (pct / 100.0).clamp(0.0, 1.0);
            voice_ctx.screen_volume.set(vol);
            voice_ctx.is_screen_muted.set(vol == 0.0);
            if let Some(storage) = web_sys::window()
                .and_then(|w| w.local_storage().ok())
                .flatten()
            {
                let _ = storage.set_item("gilvave_screen_volume", &format!("{vol:.2}"));
            }
        }
    };

    view! {
        div(class="screen-volume-control") {
            button(
                r#type="button",
                class=classes(vec![
                    "theater-action-btn screen-volume-btn".into(),
                    ("muted", voice_ctx.is_screen_muted.into()).into(),
                ]),
                title=move || if voice_ctx.is_screen_muted.get() {
                    "Включить звук трансляции"
                } else {
                    "Выключить звук трансляции"
                },
                aria-label=move || if voice_ctx.is_screen_muted.get() {
                    "Включить звук трансляции"
                } else {
                    "Выключить звук трансляции"
                },
                on:click=on_toggle_mute,
            ) {
                (move || {
                    let muted = voice_ctx.is_screen_muted.get();
                    view! { StreamVolumeIcon(is_muted=muted) }
                })
            }
            input(
                r#type="range",
                min="0",
                max="100",
                class="screen-volume-slider",
                aria-label="Громкость трансляции",
                prop:value=move || effective_pct.get().to_string(),
                on:input=on_volume_input,
            )
            span(class="screen-volume-pct") {
                (move || format!("{}%", effective_pct.get()))
            }
        }
    }
}
