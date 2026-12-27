use crate::http::api::Api;
use gilvave_core::{error::ErrorInfo, ids::FileId};
use std::{cell::Cell, rc::Rc};
use sycamore::prelude::*;
use web_sys::{File, Url};

#[derive(Clone, Copy, PartialEq)]
pub enum PictureKind {
    Avatar,
    Icon,
    Banner,
    Cover,
}

impl PictureKind {
    pub const fn label(self) -> &'static str {
        match self {
            Self::Avatar => "Аватар",
            Self::Icon => "Иконка",
            Self::Banner => "Баннер",
            Self::Cover => "Обложка",
        }
    }

    pub const fn dimensions(self) -> (u32, u32) {
        match self {
            Self::Avatar | Self::Icon => (512, 512),
            Self::Banner | Self::Cover => (1440, 480),
        }
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Upload {
    Local,
    Staged(FileId),
    Retained(FileId),
}

impl Upload {
    fn after_patch(self, status: Option<u16>) -> Self {
        // A timeout can occur after persistence. Only a definite rejection allows cleanup.
        match (self, status) {
            (Self::Staged(id), Some(400 | 401 | 403 | 404 | 409 | 413 | 422 | 429)) => {
                Self::Staged(id)
            }
            (Self::Staged(id), _) => Self::Retained(id),
            _ => self,
        }
    }
}

pub struct LocalPicture {
    file: File,
    pub src: String,
    uploaded: Cell<Upload>,
}

impl LocalPicture {
    pub fn new(file: File) -> Result<Rc<Self>, &'static str> {
        let src = Url::create_object_url_with_blob(&file)
            .map_err(|_| "Не удалось открыть изображение")?;
        Ok(Rc::new(Self {
            file,
            src,
            uploaded: Cell::new(Upload::Local),
        }))
    }
}

impl Drop for LocalPicture {
    fn drop(&mut self) {
        let _ = Url::revoke_object_url(&self.src);
        if let Upload::Staged(id) = self.uploaded.get() {
            wasm_bindgen_futures::spawn_local(async move {
                if Api::delete_file(id).await.is_err() {
                    web_sys::console::warn_1(&"Не удалось удалить временное изображение".into());
                }
            });
        }
    }
}

#[derive(Clone)]
pub enum Picture {
    Saved(String),
    Remove,
    Selected(Rc<LocalPicture>),
}

impl Picture {
    pub fn src(&self) -> &str {
        match self {
            Self::Saved(src) => src,
            Self::Remove => "",
            Self::Selected(image) => &image.src,
        }
    }

    pub fn changed(&self) -> bool {
        !matches!(self, Self::Saved(_))
    }

    async fn upload(&self) -> Result<Option<String>, ErrorInfo> {
        match self {
            Self::Saved(_) => Ok(None),
            Self::Remove => Ok(Some(String::new())),
            Self::Selected(image) => {
                // A rejected form can be corrected without uploading the same file twice.
                let id = match image.uploaded.get() {
                    Upload::Staged(id) | Upload::Retained(id) => id,
                    Upload::Local => {
                        let id = Api::upload_file(&image.file).await?.id;
                        image.uploaded.set(Upload::Staged(id));
                        id
                    }
                };
                Ok(Some(format!("/files/{id}")))
            }
        }
    }
}

#[derive(Clone)]
pub struct ImageCrop {
    pub kind: PictureKind,
    pub source: Rc<LocalPicture>,
    pub target: Signal<Picture>,
}

#[derive(Clone, Copy)]
pub struct Pictures {
    pub avatar: Signal<Picture>,
    pub banner: Signal<Picture>,
}

impl Pictures {
    pub fn new(avatar: String, banner: String) -> Self {
        Self {
            avatar: create_signal(Picture::Saved(avatar)),
            banner: create_signal(Picture::Saved(banner)),
        }
    }

    pub fn changed(self) -> bool {
        self.avatar.with(Picture::changed) || self.banner.with(Picture::changed)
    }

    pub async fn save<T>(
        self,
        patch: impl AsyncFnOnce(Option<String>, Option<String>) -> Result<Option<T>, ErrorInfo>,
    ) -> Result<Option<T>, ErrorInfo> {
        let avatar = self.avatar.get_clone_untracked();
        let banner = self.banner.get_clone_untracked();
        let result = patch(avatar.upload().await?, banner.upload().await?).await;
        if !matches!(result, Ok(None)) {
            let status = result.as_ref().err().map(|err| err.0);
            for picture in [avatar, banner] {
                if let Picture::Selected(image) = picture {
                    image.uploaded.set(image.uploaded.get().after_patch(status));
                }
            }
        }
        result
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_discard_unreferenced_uploads() {
        let id = FileId::new();
        let pending = Upload::Staged(id);
        let committed = Upload::Retained(id);
        assert!(pending.after_patch(Some(409)) == pending);
        assert!(pending.after_patch(None) == committed);
        assert!(pending.after_patch(Some(503)) == committed);
        assert!(pending.after_patch(Some(2002)).after_patch(Some(422)) == committed);
    }
}
