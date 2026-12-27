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

#[component(inline_props)]
fn ChoosePicture(kind: PictureKind, picture: Signal<Picture>) -> View {
    let modal = use_context::<UiModalContext>();
    let error = create_signal("");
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
        if !matches!(
            file.type_().as_str(),
            "image/jpeg" | "image/png" | "image/webp"
        ) {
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
    let exists = create_selector(move || picture.with(|p| !p.src().is_empty()));
    let (w, h) = kind.dimensions();
    view! {
        div(class="picture-field") {
            div(class="picture-label") { strong { (kind.label()) } small { (format!("{w} × {h}")) } }
            label(class="picture-upload") {
                input(r#type="file",aria-label=format!("Выбрать изображение: {}",kind.label()),accept="image/jpeg,image/png,image/webp", on:change=chosen)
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
                (if let Some(src)=pictures.banner.with(|p| (!p.src().is_empty()).then(||p.src().to_owned())) {
                    view! { img(src=src,alt=banner.label()) }
                } else {view!{}})
            }
            div(class="identity-heading") {
                div(class="identity-photo") {
                    (if let Some(src)=pictures.avatar.with(|p| (!p.src().is_empty()).then(||p.src().to_owned())) {
                        view! { img(src=src,alt=avatar.label()) }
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
                (if pictures.banner.with(|p| !p.src().is_empty()) {
                    view! { img(src=pictures.banner.with(|p| p.src().to_owned()), alt="") }
                } else { view! {} })
            }
            div(class="settings-identity-name") {
                div(class="settings-avatar") {
                    (if pictures.avatar.with(|p| !p.src().is_empty()) {
                        view! { img(src=pictures.avatar.with(|p| p.src().to_owned()), alt="") }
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
