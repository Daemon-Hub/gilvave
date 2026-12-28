//! Keep decoded images in the browser. Only retrieve cached bytes after a load failure.

use std::hash::{DefaultHasher, Hash, Hasher};

use gilvave_core::dto::command::{CommandArgs, CommandResponse, CommandResult};
use sycamore::prelude::*;
use wasm_bindgen::JsCast;
use wasm_bindgen_futures::spawn_local;

use super::parse_file_id_from_url;
use crate::utils::{invoke_command, is_tauri};

fn cache_key(url: &str) -> String {
    if let Some(id) = parse_file_id_from_url(url) {
        return id.to_string();
    }
    let mut hasher = DefaultHasher::new();
    url.hash(&mut hasher);
    format!("{:016x}", hasher.finish())
}

/// Save an opened attachment without sending the file back through IPC.
pub(crate) fn cache_viewed_media(url: &str, name: &str) -> impl FnMut() + use<> {
    let mut request = (is_tauri() && (url.starts_with("https://") || url.starts_with("http://")))
        .then(|| CommandArgs::SaveCachedFile {
            file_id: cache_key(url),
            filename: name.to_owned(),
            download_url: Some(url.to_owned()),
        });
    move || {
        if let Some(command) = request.take() {
            spawn_local(async move {
                let _ = invoke_command(command.to_json()).await;
            });
        }
    }
}

/// A failed cache decode must not trigger another cache request.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum ImageLoad {
    Original,
    Fallback,
    Ready,
    Failed,
}

struct CachedSource(String);

impl Drop for CachedSource {
    fn drop(&mut self) {
        if self.0.starts_with("blob:") {
            let _ = web_sys::Url::revoke_object_url(&self.0);
        }
    }
}

impl ImageLoad {
    pub(crate) fn error_handler(
        state: Signal<Self>,
        image: NodeRef,
    ) -> impl Fn(web_sys::ErrorEvent) {
        // The row owns only URLs created by the cache. Draft previews belong to the editor.
        let cached = create_signal(None);
        move |_| Self::retry(state, image, cached)
    }

    fn retry(state: Signal<Self>, image: NodeRef, cached: Signal<Option<CachedSource>>) {
        if !state.is_alive() {
            return;
        }
        let Some(img) = image
            .try_get()
            .and_then(|n| n.dyn_into::<web_sys::HtmlImageElement>().ok())
        else {
            state.set(Self::Failed);
            return;
        };
        if state.get_untracked() != Self::Original || !is_tauri() {
            cached.set_silent(None);
            state.set(Self::Failed);
            return;
        }
        let url = img.src();
        if !url.starts_with("https://") && !url.starts_with("http://") {
            state.set(Self::Failed);
            return;
        }
        let command = CommandArgs::GetCachedMedia {
            file_id: cache_key(&url),
            filename: img.alt(),
            download_url: Some(url),
        };
        state.set(Self::Fallback);
        spawn_local(async move {
            let source = match invoke_command(command.to_json()).await {
                CommandResult::Ok(CommandResponse::GetCachedMedia(Some(data))) => {
                    Some(CachedSource(data))
                }
                _ => None,
            };
            if !state.is_alive() || state.get_untracked() != Self::Fallback {
                return;
            }
            if let Some(source) = source
                && let Some(img) = image
                    .try_get()
                    .and_then(|n| n.dyn_into::<web_sys::HtmlImageElement>().ok())
            {
                img.set_src(&source.0);
                if source.0.starts_with("blob:") {
                    cached.set_silent(Some(source));
                }
            } else {
                state.set(Self::Failed);
            }
        });
    }
}
