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
