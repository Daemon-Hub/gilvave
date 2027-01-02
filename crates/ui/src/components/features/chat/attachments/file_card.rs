use sycamore::prelude::*;

use crate::components::{
    common::{
        UiModalContext,
        media::{DownloadHandle, DownloadOutcome, download_file_card_async, is_file_cached, open_file_card_async},
    },
    ui::context_menu::show_toast,
};

const RING_RADIUS: f64 = 14.0;
const RING_CIRCUMFERENCE: f64 = 2.0 * std::f64::consts::PI * RING_RADIUS;

fn clockwise_ring_dashoffset(progress: f64, circumference: f64) -> f64 {
    circumference * (1.0 - progress.clamp(0.0, 1.0))
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum CyberFileKind {
    Pdf,
    Code,
    Archive,
    Audio,
    Sheet,
    Doc,
    Exe,
    Image,
    Generic,
}

impl CyberFileKind {
    pub fn class_name(self) -> &'static str {
        match self {
            Self::Pdf => "kind-pdf",
            Self::Code => "kind-code",
            Self::Archive => "kind-archive",
            Self::Audio => "kind-audio",
            Self::Sheet => "kind-sheet",
            Self::Doc => "kind-doc",
            Self::Exe => "kind-exe",
            Self::Image => "kind-image",
            Self::Generic => "kind-generic",
        }
    }
}

fn classify_file_kind(ext: &str) -> (CyberFileKind, String) {
    let ext_lower = ext.trim().to_ascii_lowercase();
    let display_ext = if ext_lower.is_empty() {
        "FILE".to_string()
    } else if ext_lower.len() <= 4 {
        ext_lower.to_ascii_uppercase()
    } else {
        match ext_lower.as_str() {
            "archive" => "ZIP".to_string(),
            "document" => "DOC".to_string(),
            "picture" => "IMG".to_string(),
            _ => ext_lower
                .chars()
                .take(4)
                .collect::<String>()
                .to_ascii_uppercase(),
        }
    };

    let kind = match ext_lower.as_str() {
        "pdf" => CyberFileKind::Pdf,
        "rs" | "ts" | "js" | "py" | "c" | "cpp" | "cs" | "go" | "html" | "css" | "json"
        | "toml" | "yaml" | "yml" | "sql" | "sh" | "bash" | "zsh" | "lua" | "php" | "rb"
        | "java" | "kt" | "swift" | "vue" | "jsx" | "tsx" | "wasm" => CyberFileKind::Code,
        "zip" | "rar" | "7z" | "tar" | "gz" | "bz2" | "xz" | "iso" | "tgz" | "7zip" => {
            CyberFileKind::Archive
        }
        "mp3" | "wav" | "flac" | "ogg" | "m4a" | "aac" | "opus" | "mid" | "midi" | "wma" => {
            CyberFileKind::Audio
        }
        "xls" | "xlsx" | "csv" | "tsv" | "ods" => CyberFileKind::Sheet,
        "doc" | "docx" | "txt" | "rtf" | "odt" | "md" | "log" | "tex" => CyberFileKind::Doc,
        "exe" | "msi" | "apk" | "app" | "deb" | "rpm" | "bin" | "bat" | "cmd" | "ps1" => {
            CyberFileKind::Exe
        }
        "png" | "jpg" | "jpeg" | "webp" | "gif" | "svg" | "bmp" | "ico" | "psd" | "ai" | "tiff" => {
            CyberFileKind::Image
        }
        _ => CyberFileKind::Generic,
    };

    (kind, display_ext)
}

/// Нативная карточка файла в чате
#[component(inline_props)]
pub fn FileAttachmentCard(
    name: String,
    file_id_str: String,
    url: String,
    #[prop(default = false)] is_pending: bool,
    #[prop(default = false)] is_failed: bool,
) -> View {
    let modal_context = use_context::<UiModalContext>();
    let fid_for_open = file_id_str.clone();
    let name_for_open = name.clone();
    let url_for_open = url.clone();

    let is_uploading = !is_failed && (is_pending || url.starts_with("blob:"));

    let fid_for_check = file_id_str.clone();
    let is_cached = create_signal(
        !is_uploading && !is_failed && !fid_for_check.is_empty() && is_file_cached(&fid_for_check),
    );
    let download_state: Signal<Option<Option<f64>>> = create_signal(None);
    let active_handle: Signal<Option<DownloadHandle>> = create_signal(None);

    {
        let fid_sync = file_id_str.clone();
        create_effect(move || {
            let _ = modal_context.file_cache_rev.get();
            if !is_uploading && !is_failed && !fid_sync.is_empty() && is_file_cached(&fid_sync) {
                is_cached.set(true);
            }
        });
    }

    let trigger_action = {
        let fid = fid_for_open.clone();
        let fname = name_for_open.clone();
        let furl = url_for_open.clone();
        move || {
            if is_uploading || is_failed {
                return;
            }
            if download_state.get_untracked().is_some() {
                if let Some(handle) = active_handle.get_clone_untracked() {
                    handle.cancel();
                }
                active_handle.set(None);
                download_state.set(None);
                return;
            }
            if is_cached.get_untracked() {
                let fid_c = fid.clone();
                let fname_c = fname.clone();
                let furl_c = furl.clone();
                wasm_bindgen_futures::spawn_local(async move {
                    open_file_card_async(&fid_c, &fname_c, &furl_c).await;
                });
                return;
            }
            download_state.set(Some(Some(0.0)));
            let fid_c = fid.clone();
            let fname_c = fname.clone();
            let furl_c = furl.clone();
            wasm_bindgen_futures::spawn_local(async move {
                let res = download_file_card_async(
                    &fid_c,
                    &fname_c,
                    &furl_c,
                    move |ratio| {
                        if download_state.is_alive() && download_state.get_untracked().is_some() {
                            download_state.set(Some(ratio));
                        }
                    },
                    active_handle,
                )
                .await;
                if !download_state.is_alive() {
                    return;
                }
                download_state.set(None);
                active_handle.set(None);
                match res {
                    Ok(DownloadOutcome::Completed) => {
                        is_cached.set(true);
                        if modal_context.file_cache_rev.is_alive() {
                            modal_context
                                .file_cache_rev
                                .update(|v| *v = v.wrapping_add(1));
                        }
                    }
                    Ok(DownloadOutcome::Cancelled) => {}
                    Err(err) => {
                        show_toast(
                            &modal_context,
                            true,
                            format!("Не удалось скачать «{fname_c}»: {err}"),
                        );
                    }
                }
            });
        }
    };

    let on_file_click = {
        let trigger = trigger_action.clone();
        move |e: web_sys::MouseEvent| {
            e.prevent_default();
            e.stop_propagation();
            trigger();
        }
    };

    let on_file_keydown = {
        let trigger = trigger_action.clone();
        move |e: web_sys::KeyboardEvent| {
            if e.key() == "Enter" || e.key() == " " {
                e.prevent_default();
                e.stop_propagation();
                trigger();
            }
        }
    };

    let card_class = move || {
        if is_failed {
            "chat-message-file is-failed"
        } else if is_uploading {
            "chat-message-file is-uploading"
        } else if download_state.get().is_some() {
            "chat-message-file is-downloading"
        } else if is_cached.get() {
            "chat-message-file is-cached"
        } else {
            "chat-message-file"
        }
    };

    let display_name = name.clone();
    let ext = gilvave_core::files::get_file_extension(&name, "");
    let (kind, display_ext) = classify_file_kind(&ext);
    let icon_class = format!(
        "chat-message-file-icon cyber-file-shard {}",
        kind.class_name()
    );

    let glyph_view = match kind {
        CyberFileKind::Pdf => view! {
            svg(viewBox="0 0 24 24", width="15", height="15", fill="none", stroke="currentColor", stroke-width="2.2", stroke-linecap="round", stroke-linejoin="round") {
                path(d="M14 2H6a2 2 0 0 0-2 2v16a2 2 0 0 0 2 2h12a2 2 0 0 0 2-2V8z")
                polyline(points="14 2 14 8 20 8")
                line(x1="9", y1="13", x2="15", y2="13")
                line(x1="9", y1="17", x2="13", y2="17")
            }
        },
        CyberFileKind::Code => view! {
            svg(viewBox="0 0 24 24", width="15", height="15", fill="none", stroke="currentColor", stroke-width="2.2", stroke-linecap="round", stroke-linejoin="round") {
                polyline(points="16 18 22 12 16 6")
                polyline(points="8 6 2 12 8 18")
            }
        },
        CyberFileKind::Archive => view! {
            svg(viewBox="0 0 24 24", width="15", height="15", fill="none", stroke="currentColor", stroke-width="2.2", stroke-linecap="round", stroke-linejoin="round") {
                polyline(points="21 8 21 21 3 21 3 8")
                rect(x="1", y="3", width="22", height="5", rx="1")
                line(x1="10", y1="12", x2="14", y2="12")
            }
        },
        CyberFileKind::Audio => view! {
            svg(viewBox="0 0 24 24", width="15", height="15", fill="none", stroke="currentColor", stroke-width="2.2", stroke-linecap="round", stroke-linejoin="round") {
                line(x1="4", y1="10", x2="4", y2="14")
                line(x1="8", y1="6", x2="8", y2="18")
                line(x1="12", y1="3", x2="12", y2="21")
                line(x1="16", y1="8", x2="16", y2="16")
                line(x1="20", y1="11", x2="20", y2="13")
            }
        },
        CyberFileKind::Sheet => view! {
            svg(viewBox="0 0 24 24", width="15", height="15", fill="none", stroke="currentColor", stroke-width="2.2", stroke-linecap="round", stroke-linejoin="round") {
                rect(x="3", y="3", width="18", height="18", rx="2")
                line(x1="3", y1="9", x2="21", y2="9")
                line(x1="3", y1="15", x2="21", y2="15")
                line(x1="9", y1="3", x2="9", y2="21")
                line(x1="15", y1="3", x2="15", y2="21")
            }
        },
        CyberFileKind::Doc => view! {
            svg(viewBox="0 0 24 24", width="15", height="15", fill="none", stroke="currentColor", stroke-width="2.2", stroke-linecap="round", stroke-linejoin="round") {
                path(d="M14 2H6a2 2 0 0 0-2 2v16a2 2 0 0 0 2 2h12a2 2 0 0 0 2-2V8z")
                polyline(points="14 2 14 8 20 8")
                line(x1="8", y1="13", x2="16", y2="13")
                line(x1="8", y1="17", x2="14", y2="17")
            }
        },
        CyberFileKind::Exe => view! {
            svg(viewBox="0 0 24 24", width="15", height="15", fill="none", stroke="currentColor", stroke-width="2.2", stroke-linecap="round", stroke-linejoin="round") {
                polygon(points="13 2 3 14 12 14 11 22 21 10 12 10 13 2")
            }
        },
        CyberFileKind::Image => view! {
            svg(viewBox="0 0 24 24", width="15", height="15", fill="none", stroke="currentColor", stroke-width="2.2", stroke-linecap="round", stroke-linejoin="round") {
                rect(x="3", y="3", width="18", height="18", rx="2")
                circle(cx="8.5", cy="8.5", r="1.5")
                polyline(points="21 15 16 10 5 21")
            }
        },
        CyberFileKind::Generic => view! {
            svg(viewBox="0 0 24 24", width="15", height="15", fill="none", stroke="currentColor", stroke-width="2.2", stroke-linecap="round", stroke-linejoin="round") {
                polygon(points="12 2 2 12 12 22 22 12")
                circle(cx="12", cy="12", r="3")
            }
        },
    };

    view! {
        div(
            class=card_class,
            role="button",
            tabindex="0",
            data-file-id=file_id_str,
            data-filename=name,
            data-file-url=url,
            on:click=on_file_click,
            on:keydown=on_file_keydown,
        ) {
            span(class=icon_class) {
                span(class="cyber-corner-notch")
                span(class="cyber-glyph") {
                    (glyph_view)
                }
                span(class="cyber-ext-label") {
                    (display_ext)
                }
            }
            span(class="chat-message-file-info") {
                span(class="chat-message-file-name") { (display_name) }
                (move || if is_failed {
                    view! {
                        span(class="chat-message-file-action is-failed") {
                            svg(class="failed-alert-icon", viewBox="0 0 24 24", width="12", height="12", fill="none", stroke="currentColor", stroke-width="2.5", stroke-linecap="round", stroke-linejoin="round") {
                                circle(cx="12", cy="12", r="10")
                                line(x1="12", y1="8", x2="12", y2="12")
                                line(x1="12", y1="16", x2="12.01", y2="16")
                            }
                            "Не удалось отправить"
                        }
                    }
                } else if is_uploading {
                    view! {
                        span(class="chat-message-file-action is-uploading") {
                            "Загрузка файла..."
                        }
                    }
                } else if let Some(progress) = download_state.get() {
                    let label = match progress {
                        Some(p) => format!("Скачивание… {:.0}%", (p.clamp(0.0, 1.0) * 100.0).round()),
                        None => "Скачивание…".to_string(),
                    };
                    view! {
                        span(class="chat-message-file-action is-downloading") {
                            (label)
                        }
                    }
                } else if is_cached.get() {
                    view! {
                        span(class="chat-message-file-action cached-action") {
                            svg(class="cached-check-icon", viewBox="0 0 24 24", width="12", height="12", fill="none", stroke="currentColor", stroke-width="2.5", stroke-linecap="round", stroke-linejoin="round") {
                                polyline(points="20 6 9 17 4 12")
                            }
                            "Файл сохранён · Нажмите для открытия"
                        }
                    }
                } else {
                    view! {
                        span(class="chat-message-file-action") {
                            "Нажмите для скачивания"
                        }
                    }
                })
            }
            button(
                r#type="button",
                class=move || {
                    if download_state.get().is_some() {
                        "chat-message-file-download is-downloading"
                    } else {
                        "chat-message-file-download"
                    }
                },
                aria-label=move || {
                    if download_state.get().is_some() {
                        "Отменить скачивание"
                    } else if is_cached.get() {
                        "Открыть файл"
                    } else {
                        "Скачать файл"
                    }
                },
                on:click={
                    let on_file_click = on_file_click.clone();
                    move |e: web_sys::MouseEvent| {
                        on_file_click(e);
                    }
                },
            ) {
                (move || if is_failed {
                    view! {
                        svg(viewBox="0 0 24 24", width="18", height="18", fill="none", stroke="currentColor", stroke-width="2.2", stroke-linecap="round", stroke-linejoin="round") {
                            circle(cx="12", cy="12", r="10")
                            line(x1="12", y1="8", x2="12", y2="12")
                            line(x1="12", y1="16", x2="12.01", y2="16")
                        }
                    }
                } else if is_uploading {
                    view! {
                        svg(class="spin-loader-icon", viewBox="0 0 24 24", width="18", height="18", fill="none", stroke="currentColor", stroke-width="2.5", stroke-linecap="round") {
                            circle(cx="12", cy="12", r="9", stroke-opacity="0.25")
                            path(d="M12 3a9 9 0 0 1 9 9")
                        }
                    }
                } else if let Some(progress) = download_state.get() {
                    let dasharray = format!("{RING_CIRCUMFERENCE:.3}");
                    let (ring_class, dashoffset) = match progress {
                        Some(p) => (
                            "download-ring-progress",
                            format!("{:.3}", clockwise_ring_dashoffset(p, RING_CIRCUMFERENCE)),
                        ),
                        None => (
                            "download-ring-progress is-indeterminate",
                            format!("{:.3}", RING_CIRCUMFERENCE * 0.72),
                        ),
                    };
                    view! {
                        svg(
                            class="download-ring-svg",
                            viewBox="0 0 34 34",
                            width="34",
                            height="34",
                            aria-hidden="true",
                        ) {
                            circle(
                                class="download-ring-track",
                                cx="17",
                                cy="17",
                                r="14",
                                fill="none",
                                stroke-width="2.5",
                            )
                            circle(
                                class=ring_class,
                                cx="17",
                                cy="17",
                                r="14",
                                fill="none",
                                stroke-width="2.5",
                                stroke-linecap="round",
                                stroke-dasharray=dasharray,
                                stroke-dashoffset=dashoffset,
                                transform="rotate(-90 17 17)",
                            )
                            g(class="download-ring-cancel", stroke-width="2.2", stroke-linecap="round") {
                                line(x1="12.5", y1="12.5", x2="21.5", y2="21.5")
                                line(x1="21.5", y1="12.5", x2="12.5", y2="21.5")
                            }
                        }
                    }
                } else if is_cached.get() {
                    view! {
                        svg(viewBox="0 0 24 24", width="18", height="18", fill="none", stroke="currentColor", stroke-width="2", stroke-linecap="round", stroke-linejoin="round") {
                            path(d="M18 13v6a2 2 0 0 1-2 2H5a2 2 0 0 1-2-2V8a2 2 0 0 1 2-2h6")
                            polyline(points="15 3 21 3 21 9")
                            line(x1="10", y1="14", x2="21", y2="3")
                        }
                    }
                } else {
                    view! {
                        svg(viewBox="0 0 24 24", width="18", height="18", fill="none", stroke="currentColor", stroke-width="2", stroke-linecap="round", stroke-linejoin="round") {
                            path(d="M21 15v4a2 2 0 0 1-2 2H5a2 2 0 0 1-2-2v-4")
                            polyline(points="7 10 12 15 17 10")
                            line(x1="12", y1="15", x2="12", y2="3")
                        }
                    }
                })
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::{RING_CIRCUMFERENCE, clockwise_ring_dashoffset};

    #[test]
    fn clockwise_ring_fills_from_empty_to_full() {
        assert!((clockwise_ring_dashoffset(0.0, RING_CIRCUMFERENCE) - RING_CIRCUMFERENCE).abs() < 1e-9);
        assert!(
            (clockwise_ring_dashoffset(0.25, RING_CIRCUMFERENCE) - RING_CIRCUMFERENCE * 0.75).abs()
                < 1e-9
        );
        assert!((clockwise_ring_dashoffset(0.5, RING_CIRCUMFERENCE) - RING_CIRCUMFERENCE * 0.5).abs() < 1e-9);
        assert!(clockwise_ring_dashoffset(1.0, RING_CIRCUMFERENCE).abs() < 1e-9);
        assert!(
            (clockwise_ring_dashoffset(-0.5, RING_CIRCUMFERENCE) - RING_CIRCUMFERENCE).abs() < 1e-9
        );
        assert!(clockwise_ring_dashoffset(1.5, RING_CIRCUMFERENCE).abs() < 1e-9);
    }
}
