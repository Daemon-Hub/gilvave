#[cfg(target_arch = "wasm32")]
use wasm_bindgen::JsCast;

/// Отметка файла как локально сохранённого
#[allow(unused_variables, dead_code)]
pub fn mark_file_cached(file_id: &str) {
    #[cfg(target_arch = "wasm32")]
    if let Some(window) = web_sys::window()
        && let Ok(Some(storage)) = window.local_storage()
    {
        let mut set: std::collections::HashSet<String> = storage
            .get_item("gilvave_cached_files_v1")
            .ok()
            .flatten()
            .and_then(|json| serde_json::from_str(&json).ok())
            .unwrap_or_default();
        set.insert(file_id.to_string());
        if let Ok(serialized) = serde_json::to_string(&set) {
            let _ = storage.set_item("gilvave_cached_files_v1", &serialized);
        }
    }
}

/// Проверка, сохранён ли файл локально в кэше
#[allow(unused_variables)]
pub fn is_file_cached(file_id: &str) -> bool {
    #[cfg(target_arch = "wasm32")]
    if let Some(window) = web_sys::window()
        && let Ok(Some(storage)) = window.local_storage()
        && let Some(json) = storage.get_item("gilvave_cached_files_v1").ok().flatten()
        && let Ok(set) = serde_json::from_str::<std::collections::HashSet<String>>(&json)
    {
        return set.contains(file_id);
    }
    false
}

/// Кэширование загруженного пользователем файла в локальное хранилище
#[cfg(target_arch = "wasm32")]
pub async fn cache_uploaded_file_storage(file_id: &str, _file_name: &str, file: &web_sys::File) {
    mark_file_cached(file_id);

    // В desktop окружении файлы сохраняются нативно на диск, не нагружая память WebView2
    if crate::utils::is_tauri() {
        return;
    }

    // В Web / CacheStorage сохраняем блоб в фоновом кэше браузера без блокирующих сериализаций
    let Some(window) = web_sys::window() else {
        return;
    };
    let Ok(caches_val) = js_sys::Reflect::get(&window, &wasm_bindgen::JsValue::from_str("caches"))
    else {
        return;
    };
    if caches_val.is_undefined() || caches_val.is_null() {
        return;
    }

    let Ok(open_val) = js_sys::Reflect::get(&caches_val, &wasm_bindgen::JsValue::from_str("open"))
    else {
        return;
    };
    let Ok(open_fn) = open_val.dyn_into::<js_sys::Function>() else {
        return;
    };

    let Ok(promise) = js_sys::Reflect::apply(
        &open_fn,
        &caches_val,
        &js_sys::Array::of1(&wasm_bindgen::JsValue::from_str("gilvave-files-v1")),
    ) else {
        return;
    };

    let Ok(cache_js) = wasm_bindgen_futures::JsFuture::from(js_sys::Promise::from(promise)).await
    else {
        return;
    };
    let Ok(put_val) = js_sys::Reflect::get(&cache_js, &wasm_bindgen::JsValue::from_str("put"))
    else {
        return;
    };
    let Ok(put_fn) = put_val.dyn_into::<js_sys::Function>() else {
        return;
    };

    if let Ok(resp) = web_sys::Response::new_with_opt_blob(Some(file.as_ref())) {
        let rel_url = format!("/files/{}", file_id);
        let _ = js_sys::Reflect::apply(
            &put_fn,
            &cache_js,
            &js_sys::Array::of2(&wasm_bindgen::JsValue::from_str(&rel_url), &resp),
        );

        let full_url = format!(
            "{}/files/{}",
            gilvave_core::settings::BASE_HTTP_URL,
            file_id
        );
        if let Ok(resp_full) = web_sys::Response::new_with_opt_blob(Some(file.as_ref())) {
            let _ = js_sys::Reflect::apply(
                &put_fn,
                &cache_js,
                &js_sys::Array::of2(&wasm_bindgen::JsValue::from_str(&full_url), &resp_full),
            );
        }
    }
}

/// Открытие файла (в Desktop нативно через ОС opener, в Web через браузер)
#[cfg(target_arch = "wasm32")]
pub async fn open_file_card_async(file_id: &str, filename: &str, url: &str) {
    let normalized_url = super::resolve_canonical_media_url(url);
    if crate::utils::is_tauri() {
        let download_url =
            if normalized_url.starts_with("http://") || normalized_url.starts_with("https://") {
                Some(normalized_url)
            } else if !file_id.is_empty() {
                Some(format!(
                    "{}/files/{}",
                    gilvave_core::settings::BASE_HTTP_URL,
                    file_id
                ))
            } else {
                None
            };

        let cmd = gilvave_core::dto::command::CommandArgs::OpenFile {
            file_id: file_id.to_string(),
            filename: filename.to_string(),
            download_url,
        };
        match crate::utils::invoke_command(cmd.to_json()).await {
            gilvave_core::dto::command::CommandResult::Ok(_) => {
                mark_file_cached(file_id);
            }
            gilvave_core::dto::command::CommandResult::Error(err) => {
                web_sys::console::error_1(
                    &format!("[FILE_CARD] Failed to open file: {}", err.message()).into(),
                );
            }
        }
        return;
    }

    // В обычном браузере (Web)
    let Some(window) = web_sys::window() else {
        return;
    };
    let target_url =
        if !normalized_url.is_empty() && gilvave_core::files::is_safe_url(&normalized_url, true) {
            normalized_url
        } else if !file_id.is_empty() {
            format!(
                "{}/files/{}",
                gilvave_core::settings::BASE_HTTP_URL,
                file_id
            )
        } else {
            return;
        };
    let _ = window.open_with_url_and_target(&target_url, "_blank");
}

/// Сохранение файла в системную папку Загрузки
#[cfg(target_arch = "wasm32")]
pub async fn save_file_to_downloads_async(
    file_id: &str,
    filename: &str,
    url: &str,
) -> Result<String, String> {
    let normalized_url = super::resolve_canonical_media_url(url);
    if crate::utils::is_tauri() {
        let download_url = if (normalized_url.starts_with("http://")
            || normalized_url.starts_with("https://"))
            && gilvave_core::files::is_safe_url(&normalized_url, false)
        {
            Some(normalized_url)
        } else if !file_id.is_empty() {
            Some(format!(
                "{}/files/{}",
                gilvave_core::settings::BASE_HTTP_URL,
                file_id
            ))
        } else {
            None
        };

        let cmd = gilvave_core::dto::command::CommandArgs::SaveFileToDownloads {
            file_id: file_id.to_string(),
            filename: filename.to_string(),
            download_url,
        };
        let res = crate::utils::invoke_command(cmd.to_json()).await;
        match res {
            gilvave_core::dto::command::CommandResult::Ok(
                gilvave_core::dto::command::CommandResponse::SaveFileToDownloads(p),
            ) => {
                mark_file_cached(file_id);
                Ok(p)
            }
            gilvave_core::dto::command::CommandResult::Error(err) => Err(err.message().to_string()),
            _ => Ok(filename.to_string()),
        }
    } else {
        let window = web_sys::window().ok_or_else(|| "No window".to_string())?;
        let document = window.document().ok_or_else(|| "No document".to_string())?;
        let dl_url = if !normalized_url.is_empty()
            && gilvave_core::files::is_safe_url(&normalized_url, true)
        {
            normalized_url
        } else if !file_id.is_empty() {
            format!(
                "{}/files/{}",
                gilvave_core::settings::BASE_HTTP_URL,
                file_id
            )
        } else {
            return Err("Unsafe or empty URL".to_string());
        };

        let a = document.create_element("a").map_err(|e| format!("{e:?}"))?;
        let _ = a.set_attribute("href", &dl_url);
        let _ = a.set_attribute("download", filename);
        let _ = a.set_attribute("style", "display: none;");
        if let Some(body) = document.body() {
            let _ = body.append_child(&a);
            if let Ok(html_a) = a.clone().dyn_into::<web_sys::HtmlElement>() {
                html_a.click();
            }
            let _ = body.remove_child(&a);
        }
        Ok(filename.to_string())
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum DownloadOutcome {
    Completed,
    #[cfg_attr(not(target_arch = "wasm32"), allow(dead_code))]
    Cancelled,
}

#[derive(Clone)]
pub enum DownloadHandle {
    #[cfg(target_arch = "wasm32")]
    Tauri(String),
    #[cfg(target_arch = "wasm32")]
    Web(web_sys::AbortController),
}

impl DownloadHandle {
    pub fn cancel(&self) {
        #[cfg(target_arch = "wasm32")]
        match self {
            Self::Tauri(file_id) => {
                let cmd = gilvave_core::dto::command::CommandArgs::CancelFileDownload {
                    file_id: file_id.clone(),
                };
                wasm_bindgen_futures::spawn_local(async move {
                    let _ = crate::utils::invoke_command(cmd.to_json()).await;
                });
            }
            Self::Web(controller) => {
                controller.abort();
            }
        }
    }
}

/// Скачивание файла с прогрессом (0.0..=1.0) и поддержкой отмены
#[cfg(target_arch = "wasm32")]
pub async fn download_file_card_async(
    file_id: &str,
    filename: &str,
    url: &str,
    on_progress: impl Fn(Option<f64>) + 'static,
    cancel_slot: sycamore::prelude::Signal<Option<DownloadHandle>>,
) -> Result<DownloadOutcome, String> {
    use futures_util::StreamExt;
    use gilvave_core::dto::command::{CommandArgs, CommandResponse, CommandResult, FileDownloadProgress};

    let normalized_url = super::resolve_canonical_media_url(url);
    if crate::utils::is_tauri() {
        let download_url = if (normalized_url.starts_with("http://")
            || normalized_url.starts_with("https://"))
            && gilvave_core::files::is_safe_url(&normalized_url, false)
        {
            Some(normalized_url)
        } else if !file_id.is_empty() {
            Some(format!(
                "{}/files/{}",
                gilvave_core::settings::BASE_HTTP_URL,
                file_id
            ))
        } else {
            None
        };

        if cancel_slot.is_alive() {
            cancel_slot.set(Some(DownloadHandle::Tauri(file_id.to_owned())));
        }

        let target_id = file_id.to_owned();
        let done_flag = std::rc::Rc::new(std::cell::Cell::new(false));
        let done_for_task = std::rc::Rc::clone(&done_flag);
        wasm_bindgen_futures::spawn_local(async move {
            if let Ok(mut events) =
                tauri_sys::event::listen::<FileDownloadProgress>("file://download-progress").await
            {
                while let Some(event) = events.next().await {
                    if done_for_task.get() {
                        break;
                    }
                    if event.payload.file_id == target_id {
                        let ratio = event
                            .payload
                            .total
                            .filter(|&t| t > 0)
                            .map(|t| (event.payload.downloaded as f64 / t as f64).clamp(0.0, 1.0));
                        on_progress(ratio);
                    }
                }
            }
        });

        let cmd = CommandArgs::SaveFileToDownloads {
            file_id: file_id.to_string(),
            filename: filename.to_string(),
            download_url,
        };
        let res = crate::utils::invoke_command(cmd.to_json()).await;
        done_flag.set(true);
        if cancel_slot.is_alive() {
            cancel_slot.set(None);
        }

        return match res {
            CommandResult::Ok(CommandResponse::SaveFileToDownloads(_)) | CommandResult::Ok(_) => {
                mark_file_cached(file_id);
                Ok(DownloadOutcome::Completed)
            }
            CommandResult::Error(err) => {
                let msg = err.message();
                if msg.contains("cancelled") {
                    Ok(DownloadOutcome::Cancelled)
                } else {
                    Err(msg.to_string())
                }
            }
        };
    }

    let dl_url = if !normalized_url.is_empty()
        && gilvave_core::files::is_safe_url(&normalized_url, true)
    {
        normalized_url
    } else if !file_id.is_empty() {
        format!(
            "{}/files/{}",
            gilvave_core::settings::BASE_HTTP_URL,
            file_id
        )
    } else {
        return Err("Unsafe or empty URL".to_string());
    };

    let controller = web_sys::AbortController::new().map_err(|e| format!("{e:?}"))?;
    if cancel_slot.is_alive() {
        cancel_slot.set(Some(DownloadHandle::Web(controller.clone())));
    }

    let clear_handle = || {
        if cancel_slot.is_alive() {
            cancel_slot.set(None);
        }
    };

    let window = web_sys::window().ok_or_else(|| {
        clear_handle();
        "No window".to_string()
    })?;
    let document = window.document().ok_or_else(|| {
        clear_handle();
        "No document".to_string()
    })?;

    let opts = web_sys::RequestInit::new();
    opts.set_method("GET");
    opts.set_credentials(web_sys::RequestCredentials::Include);
    opts.set_signal(Some(&controller.signal()));
    let request = web_sys::Request::new_with_str_and_init(&dl_url, &opts).map_err(|e| {
        clear_handle();
        format!("{e:?}")
    })?;

    if gilvave_core::files::is_same_http_origin(&dl_url, gilvave_core::settings::BASE_HTTP_URL) {
        let token = crate::http::api::Api::fetch_access_token().await;
        if !token.is_empty() {
            let _ = request
                .headers()
                .set("Authorization", &format!("Bearer {token}"));
        }
    }

    let resp_val = match wasm_bindgen_futures::JsFuture::from(window.fetch_with_request(&request)).await
    {
        Ok(val) => val,
        Err(err) => {
            clear_handle();
            if controller.signal().aborted() {
                return Ok(DownloadOutcome::Cancelled);
            }
            return Err(format!("{err:?}"));
        }
    };

    let resp: web_sys::Response = resp_val.dyn_into().map_err(|e| {
        clear_handle();
        format!("{e:?}")
    })?;
    if !resp.ok() {
        clear_handle();
        return Err(format!("HTTP {}", resp.status()));
    }

    let total = resp
        .headers()
        .get("content-length")
        .ok()
        .flatten()
        .and_then(|v| v.parse::<u64>().ok())
        .filter(|&n| n > 0);
    on_progress(total.map(|_| 0.0));

    let Some(body) = resp.body() else {
        clear_handle();
        return Err("Empty response body".to_string());
    };
    let reader = body
        .get_reader()
        .dyn_into::<web_sys::ReadableStreamDefaultReader>()
        .map_err(|e| {
            clear_handle();
            format!("{e:?}")
        })?;

    let mut bytes = Vec::with_capacity(total.unwrap_or(0).min(16 * 1024 * 1024) as usize);
    loop {
        let chunk_obj = match wasm_bindgen_futures::JsFuture::from(reader.read()).await {
            Ok(val) => val,
            Err(err) => {
                clear_handle();
                if controller.signal().aborted() {
                    return Ok(DownloadOutcome::Cancelled);
                }
                return Err(format!("{err:?}"));
            }
        };
        let done = js_sys::Reflect::get(&chunk_obj, &wasm_bindgen::JsValue::from_str("done"))
            .ok()
            .and_then(|v| v.as_bool())
            .unwrap_or(true);
        if done {
            break;
        }
        if let Ok(value) =
            js_sys::Reflect::get(&chunk_obj, &wasm_bindgen::JsValue::from_str("value"))
            && let Ok(arr) = value.dyn_into::<js_sys::Uint8Array>()
        {
            let mut buf = vec![0u8; arr.length() as usize];
            arr.copy_to(&mut buf);
            bytes.extend_from_slice(&buf);
            on_progress(total.map(|t| (bytes.len() as f64 / t as f64).clamp(0.0, 1.0)));
        }
    }

    clear_handle();

    let u8_arr = js_sys::Uint8Array::from(bytes.as_slice());
    let parts = js_sys::Array::of1(&u8_arr);
    let bag = web_sys::BlobPropertyBag::new();
    if let Ok(Some(ct)) = resp.headers().get("content-type") {
        bag.set_type(&ct);
    }
    let blob = web_sys::Blob::new_with_u8_array_sequence_and_options(&parts, &bag)
        .map_err(|e| format!("{e:?}"))?;
    let object_url =
        web_sys::Url::create_object_url_with_blob(&blob).map_err(|e| format!("{e:?}"))?;

    let a = document.create_element("a").map_err(|e| format!("{e:?}"))?;
    let _ = a.set_attribute("href", &object_url);
    let _ = a.set_attribute("download", filename);
    let _ = a.set_attribute("style", "display: none;");
    if let Some(body_el) = document.body() {
        let _ = body_el.append_child(&a);
        if let Ok(html_a) = a.clone().dyn_into::<web_sys::HtmlElement>() {
            html_a.click();
        }
        let _ = body_el.remove_child(&a);
    }
    let _ = web_sys::Url::revoke_object_url(&object_url);

    mark_file_cached(file_id);
    Ok(DownloadOutcome::Completed)
}

#[cfg(not(target_arch = "wasm32"))]
#[allow(dead_code)]
pub async fn download_file_card_async(
    _file_id: &str,
    _filename: &str,
    _url: &str,
    _on_progress: impl Fn(Option<f64>) + 'static,
    _cancel_slot: sycamore::prelude::Signal<Option<DownloadHandle>>,
) -> Result<DownloadOutcome, String> {
    Ok(DownloadOutcome::Completed)
}

#[cfg(not(target_arch = "wasm32"))]
#[allow(dead_code)]
pub async fn save_file_to_downloads_async(
    _file_id: &str,
    _filename: &str,
    _url: &str,
) -> Result<String, String> {
    Ok(String::new())
}

#[cfg(not(target_arch = "wasm32"))]
#[allow(dead_code)]
pub async fn open_file_card_async(_file_id: &str, _filename: &str, _url: &str) {}

#[cfg(not(target_arch = "wasm32"))]
pub async fn cache_uploaded_file_storage(_file_id: &str, _file_name: &str, _file: &web_sys::File) {}
