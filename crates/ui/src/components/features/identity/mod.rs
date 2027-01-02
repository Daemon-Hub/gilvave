mod crop;
pub use crate::components::common::SaveState;
pub use crop::CropDialog;

use crate::components::{
    common::{ImageCrop, LocalPicture, Picture, PictureKind, Pictures, UiModalContext},
    ui::icons::{ImageIcon, TrashIcon},
};
use sycamore::prelude::*;
use wasm_bindgen::JsCast;

#[derive(Clone, Copy, PartialEq)]
pub enum Identity {
    User,
    Server,
}

impl SaveState {
    pub fn saving(self) -> bool {
        self == Self::Saving
    }
    pub fn failed(status: u16) -> Self {
        Self::Failed(match status {
            403 => "Нет прав на изменение настроек",
            409 => "Это имя пользователя уже занято",
            413 => "Изображение слишком большое",
            400 | 422 => "Проверьте заполненные поля и повторите попытку",
            _ => "Не удалось сохранить изменения. Проверьте подключение и попробуйте снова.",
        })
    }
}

fn is_supported_image_file(mime: &str, filename: &str) -> bool {
    let mime_lower = mime.trim().to_ascii_lowercase();
    if matches!(
        mime_lower.as_str(),
        "image/jpeg" | "image/pjpeg" | "image/png" | "image/x-png" | "image/webp"
    ) {
        return true;
    }
    if mime_lower.is_empty() || mime_lower == "application/octet-stream" {
        let ext = gilvave_core::files::get_file_extension(filename, "").to_ascii_lowercase();
        return matches!(ext.as_str(), "jpg" | "jpeg" | "png" | "webp");
    }
    false
}

#[component(inline_props)]
fn ChoosePicture(kind: PictureKind, picture: Signal<Picture>) -> View {
    let modal = use_context::<UiModalContext>();
    let error = create_signal("");
    #[cfg_attr(not(target_arch = "wasm32"), allow(unused_variables))]
    let picking = create_signal(false);
    let input_ref = create_node_ref();
    #[cfg_attr(not(target_arch = "wasm32"), allow(unused_variables))]
    let apply_file = move |file: web_sys::File| {
        if !is_supported_image_file(&file.type_(), &file.name()) {
            error.set("Выберите PNG, JPEG или WebP");
            return;
        }
        if file.size() > 10. * 1024. * 1024. {
            error.set("Максимальный размер файла 10 МБ");
            return;
        }
        match LocalPicture::new(file) {
            Ok(source) => {
                error.set("");
                modal.image_crop.set(Some(ImageCrop {
                    kind,
                    source,
                    target: picture,
                }));
            }
            Err(message) => error.set(message),
        }
    };
    let open_picker = move |_| {
        if crate::utils::is_webview2() {
            #[cfg(target_arch = "wasm32")]
            {
                if picking.get_untracked() {
                    return;
                }
                picking.set(true);
                wasm_bindgen_futures::spawn_local(async move {
                    let result = crate::utils::pick_native_files(
                        gilvave_core::dto::command::FilePickerKind::Images,
                        false,
                        10 * 1024 * 1024,
                    )
                    .await;
                    picking.set(false);
                    match result {
                        Ok(items) => match items.into_iter().next() {
                            Some(crate::utils::NativePickedItem::File(file)) => apply_file(file),
                            Some(crate::utils::NativePickedItem::TooLarge { .. }) => {
                                error.set("Максимальный размер файла 10 МБ");
                            }
                            None => {}
                        },
                        Err(_) => error.set("Не удалось открыть файл"),
                    }
                });
            }
            return;
        }
        if let Some(input) = input_ref
            .try_get()
            .and_then(|n| n.dyn_into::<web_sys::HtmlInputElement>().ok())
        {
            input.click();
        }
    };
    let chosen = move |event: web_sys::Event| {
        let Some(input) = event
            .target()
            .and_then(|t| t.dyn_into::<web_sys::HtmlInputElement>().ok())
        else {
            return;
        };
        let Some(file) = input.files().and_then(|files| files.item(0)) else {
            return;
        };
        input.set_value("");
        apply_file(file);
    };
    let exists = create_selector(move || picture.with(|p| !p.src().is_empty()));
    let (w, h) = kind.dimensions();
    view! {
        div(class="picture-field") {
            div(class="picture-label") { strong { (kind.label()) } small { (format!("{w} × {h}")) } }
            input(
                r#ref=input_ref,
                r#type="file",
                class="picture-file-input",
                aria-hidden="true",
                accept="image/jpeg,image/png,image/webp,.jpg,.jpeg,.png,.webp",
                on:change=chosen,
            )
            button(
                r#type="button",
                class="picture-upload",
                aria-label=format!("Выбрать изображение: {}", kind.label()),
                on:click=open_picker,
            ) {
                ImageIcon()
                (if exists.get() { "Заменить" } else { "Выбрать" })
            }
            (if exists.get() {
                view! { button(r#type="button",class="picture-remove",aria-label=format!("Удалить изображение: {}",kind.label()),title="Удалить",on:click=move |_| {error.set("");picture.set(Picture::Remove);}) { TrashIcon() } }
            } else { view!{} })
        }
        (if !error.get().is_empty() {view! { p(role="alert",class="edit-error") { (error.get()) } }} else {view!{}})
    }
}

#[component(inline_props)]
pub fn IdentityCard(
    identity: Identity,
    pictures: Pictures,
    name: Signal<String>,
    subtitle: ReadSignal<String>,
    editable: bool,
) -> View {
    let server = identity == Identity::Server;
    let (avatar, banner) = if server {
        (PictureKind::Icon, PictureKind::Cover)
    } else {
        (PictureKind::Avatar, PictureKind::Banner)
    };
    view! {
        div(class="identity-card",data-kind=if server { "server" } else { "user" }) {
            div(class="identity-banner") {
                (move || if let Some(src)=pictures.banner.with(|p| (!p.src().is_empty()).then(||p.src().to_owned())) {
                    let img_ref = create_node_ref();
                    let load = create_signal(crate::components::common::media::ImageLoad::Original);
                    view! { img(r#ref=img_ref, src=src, alt=banner.label(), on:error=crate::components::common::media::ImageLoad::error_handler(load, img_ref)) }
                } else {view!{}})
            }
            div(class="identity-heading") {
                div(class="identity-photo") {
                    (move || if let Some(src)=pictures.avatar.with(|p| (!p.src().is_empty()).then(||p.src().to_owned())) {
                        let img_ref = create_node_ref();
                        let load = create_signal(crate::components::common::media::ImageLoad::Original);
                        view! { img(r#ref=img_ref, src=src, alt=avatar.label(), on:error=crate::components::common::media::ImageLoad::error_handler(load, img_ref)) }
                    } else {
                        let initial=name.with(|n| n.trim().chars().next().unwrap_or('?').to_uppercase().to_string());
                        view! { span(aria-hidden="true") { (initial) } }
                    })
                }
                div(class="identity-titles") {
                    strong { (name.get_clone()) }
                    span { (subtitle.get_clone()) }
                }
            }
            (if editable {
                view! {
                    div(class="picture-controls") {
                        ChoosePicture(kind=avatar,picture=pictures.avatar)
                        ChoosePicture(kind=banner,picture=pictures.banner)
                        small { "PNG, JPEG или WebP до 10 МБ" }
                    }
                }
            } else { view!{} })
        }
    }
}

#[component(inline_props)]
pub fn SaveActions<F: Fn() + 'static>(
    state: Signal<SaveState>,
    dirty: ReadSignal<bool>,
    cancel: F,
) -> View {
    view! {
        div(class="edit-footer") {
            (if let SaveState::Failed(message)=state.get() {
                view! { p(role="alert", class="edit-error") { (message) } }
            } else { view!{} })
            div(class="edit-actions") {
                button(r#type="button",disabled=move || state.get().saving(),on:click=move |_|cancel()) { "Отмена" }
                button(r#type="submit",class="edit-primary",disabled=move || state.get().saving() || !dirty.get()) {
                    (if state.get().saving() { "Сохраняем…" } else { "Сохранить изменения" })
                }
            }
        }
    }
}

#[component(inline_props)]
pub fn SettingsIdentity(name: Signal<String>, pictures: Pictures) -> View {
    view! {
        div(class="settings-identity") {
            div(class="settings-banner") {
                (move || if let Some(src) = pictures.banner.with(|p| (!p.src().is_empty()).then(|| p.src().to_owned())) {
                    let img_ref = create_node_ref();
                    let load = create_signal(crate::components::common::media::ImageLoad::Original);
                    view! { img(r#ref=img_ref, src=src, alt="", on:error=crate::components::common::media::ImageLoad::error_handler(load, img_ref)) }
                } else { view! {} })
            }
            div(class="settings-identity-name") {
                div(class="settings-avatar") {
                    (move || if let Some(src) = pictures.avatar.with(|p| (!p.src().is_empty()).then(|| p.src().to_owned())) {
                        let img_ref = create_node_ref();
                        let load = create_signal(crate::components::common::media::ImageLoad::Original);
                        view! { img(r#ref=img_ref, src=src, alt="", on:error=crate::components::common::media::ImageLoad::error_handler(load, img_ref)) }
                    } else {
                        let initial = name.with(|n| n.chars().next().unwrap_or('?').to_uppercase().to_string());
                        view! { span(aria-hidden="true") { (initial) } }
                    })
                }
                strong { (name.get_clone()) }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::is_supported_image_file;

    #[test]
    fn supported_image_check_accepts_windows_empty_mime_by_extension() {
        assert!(is_supported_image_file("image/png", "pic"));
        assert!(is_supported_image_file("image/jpeg", "pic"));
        assert!(is_supported_image_file("image/webp", "pic"));
        assert!(is_supported_image_file("image/x-png", "pic.png"));
        assert!(is_supported_image_file("", "avatar.PNG"));
        assert!(is_supported_image_file(
            "application/octet-stream",
            "banner.webp"
        ));
        assert!(!is_supported_image_file("image/svg+xml", "icon.svg"));
        assert!(!is_supported_image_file("", "doc.pdf"));
        assert!(!is_supported_image_file("image/gif", "anim.gif"));
    }
}
