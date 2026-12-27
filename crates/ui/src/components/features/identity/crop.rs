use crate::components::common::{ImageCrop, LocalPicture, Picture, PictureKind, UiModalContext};
use sycamore::prelude::*;
use wasm_bindgen::{JsCast, JsValue};
use wasm_bindgen_futures::{JsFuture, spawn_local};
use web_sys::{
    CanvasRenderingContext2d, File, HtmlCanvasElement, HtmlImageElement, HtmlInputElement,
    PointerEvent,
};

#[derive(Clone, Copy)]
struct Frame {
    zoom: f64,
    x: f64,
    y: f64,
}

impl Frame {
    const CENTER: Self = Self {
        zoom: 1.,
        x: 0.5,
        y: 0.5,
    };

    fn rect(self, image: (f64, f64), output: (f64, f64)) -> [f64; 4] {
        let (w, h) = image;
        let scale = (w / output.0).min(h / output.1) / self.zoom;
        let (sw, sh) = (output.0 * scale, output.1 * scale);
        [
            (self.x * w - sw / 2.).clamp(0., (w - sw).max(0.)),
            (self.y * h - sh / 2.).clamp(0., (h - sh).max(0.)),
            sw,
            sh,
        ]
    }

    fn pan(&mut self, image: (f64, f64), output: (f64, f64), dx: f64, dy: f64) {
        let [x, y, w, h] = self.rect(image, output);
        self.x = ((x + dx * w).clamp(0., (image.0 - w).max(0.)) + w / 2.) / image.0;
        self.y = ((y + dy * h).clamp(0., (image.1 - h).max(0.)) + h / 2.) / image.1;
    }
}

async fn encode(canvas: &HtmlCanvasElement) -> Result<File, JsValue> {
    let promise = js_sys::Promise::new(&mut |resolve, reject| {
        if let Err(err) =
            canvas.to_blob_with_type_and_encoder_options(&resolve, "image/webp", &0.9.into())
        {
            let _ = reject.call1(&JsValue::NULL, &err);
        }
    });
    let blob = JsFuture::from(promise).await?.dyn_into::<web_sys::Blob>()?;
    let name = if blob.type_() == "image/webp" {
        "picture.webp"
    } else {
        "picture.png"
    };
    File::new_with_blob_sequence(&js_sys::Array::of1(&blob), name)
}

#[component(inline_props)]
pub fn CropDialog(crop: ImageCrop) -> View {
    let modal = use_context::<UiModalContext>();
    let frame = create_signal(Frame::CENTER);
    let drag = create_signal(None::<(i32, i32, i32)>);
    let image = create_node_ref();
    let canvas = create_node_ref();
    let (w, h) = crop.kind.dimensions();
    let output = (f64::from(w), f64::from(h));
    let size = create_signal(None::<(f64, f64)>);
    let error = create_signal("");
    let busy = create_signal(false);
    let close = move |_| modal.image_crop.set(None);
    let draw = move || -> Result<(), JsValue> {
        let Some(dimensions) = size.get() else {
            return Ok(());
        };
        let Some(dest) = canvas.try_get() else {
            return Ok(());
        };
        let dest = dest.unchecked_into::<HtmlCanvasElement>();
        let ctx = dest
            .get_context("2d")?
            .ok_or(JsValue::NULL)?
            .dyn_into::<CanvasRenderingContext2d>()?;
        let src = image
            .try_get()
            .ok_or(JsValue::NULL)?
            .unchecked_into::<HtmlImageElement>();
        let [x, y, sw, sh] = frame.get().rect(dimensions, output);
        ctx.clear_rect(0., 0., output.0, output.1);
        ctx.draw_image_with_html_image_element_and_sw_and_sh_and_dx_and_dy_and_dw_and_dh(
            &src, x, y, sw, sh, 0., 0., output.0, output.1,
        )
    };
    create_effect(move || {
        if draw().is_err() {
            error.set("Не удалось отобразить изображение");
        }
    });
    let loaded = move |_| {
        if let Some(node) = image.try_get() {
            let img = node.unchecked_into::<HtmlImageElement>();
            let (width, height) = (img.natural_width(), img.natural_height());
            if width > 0 && height > 0 {
                size.set(Some((width.into(), height.into())));
            } else {
                error.set("У выбранного изображения нет размеров");
            }
        }
    };
    let start = move |event: PointerEvent| {
        if !event.is_primary() {
            return;
        }
        if let Some(node) = canvas.try_get() {
            let _ = node
                .unchecked_ref::<HtmlCanvasElement>()
                .set_pointer_capture(event.pointer_id());
            drag.set_silent(Some((
                event.pointer_id(),
                event.client_x(),
                event.client_y(),
            )));
        }
    };
    let pan = move |dx, dy| {
        if let Some(dimensions) = size.get_untracked() {
            frame.update(|f| f.pan(dimensions, output, dx, dy));
        }
    };
    let moved = move |e: PointerEvent| {
        if let Some((pointer, x, y)) = drag.get_untracked()
            && pointer == e.pointer_id()
            && let Some(node) = canvas.try_get()
        {
            let bounds = node
                .unchecked_ref::<HtmlCanvasElement>()
                .get_bounding_client_rect();
            if bounds.width() > 0. && bounds.height() > 0. {
                pan(
                    f64::from(x - e.client_x()) / bounds.width(),
                    f64::from(y - e.client_y()) / bounds.height(),
                );
                drag.set_silent(Some((pointer, e.client_x(), e.client_y())));
            }
        }
    };
    let key = move |e: web_sys::KeyboardEvent| {
        match e.key().as_str() {
            "ArrowLeft" => pan(-0.04, 0.),
            "ArrowRight" => pan(0.04, 0.),
            "ArrowUp" => pan(0., -0.04),
            "ArrowDown" => pan(0., 0.04),
            _ => return,
        }
        e.prevent_default();
    };
    let apply = move |_| {
        let Some(node) = canvas.try_get() else {
            return;
        };
        if busy.get_untracked() || size.get_untracked().is_none() {
            return;
        }
        busy.set(true);
        spawn_local(async move {
            let result = encode(&node.unchecked_into())
                .await
                .map_err(|_| "Не удалось сохранить кадр")
                .and_then(LocalPicture::new);
            if !busy.is_alive() || !crop.target.is_alive() {
                return;
            }
            match result {
                Ok(local) => {
                    crop.target.set(Picture::Selected(local));
                    modal.image_crop.set(None);
                }
                Err(message) => {
                    busy.set(false);
                    error.set(message);
                }
            }
        });
    };
    let shape = match crop.kind {
        PictureKind::Avatar => "avatar",
        PictureKind::Icon => "icon",
        _ => "banner",
    };
    on_mount(move || {
        if let Some(node) = canvas.try_get() {
            let _ = node.unchecked_into::<HtmlCanvasElement>().focus();
        }
    });
    view! {
        div(class="server-modal-overlay crop-overlay", data-no-swipe="") {
            section(class="crop-dialog",role="dialog",aria-modal="true",aria-labelledby="crop-title") {
                h3(id="crop-title") { (crop.kind.label()) }
                img(r#ref=image, hidden=true, alt="", on:load=loaded, on:error=move |_| error.set("Не удалось прочитать изображение. Выберите другой файл."),src=crop.source.src.clone())
                canvas(r#ref=canvas, width=w.to_string(), height=h.to_string(), data-shape=shape,tabindex="0",
                    aria-label="Перемещайте изображение пальцем, мышью или клавишами со стрелками",
                    on:pointerdown=start,on:pointermove=moved,on:lostpointercapture=move |_| drag.set_silent(None),on:keydown=key)
                p { "Перетащите изображение, чтобы выбрать область" }
                label(class="crop-zoom") {
                    "Масштаб"
                    input(r#type="range", min="100", max="400", step="1", value="100",
                        on:input=move |event:web_sys::Event| {
                            if let Some(input)=event.target().and_then(|e|e.dyn_into::<HtmlInputElement>().ok()) {
                                frame.update(|f| f.zoom=input.value_as_number()/100.);
                            }
                        })
                    output { (format!("{:.0}%",frame.get().zoom*100.)) }
                }
                (if !error.get().is_empty() { view! { p(class="edit-error",role="alert") { (error.get()) } } } else { view!{} })
                div(class="edit-actions") {
                    button(r#type="button",on:click=close) { "Отмена" }
                    button(r#type="button", class="edit-primary",disabled=move || busy.get() || size.get().is_none() || !error.get().is_empty(),on:click=apply) { "Применить" }
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::Frame;
    #[test]
    fn crop_stays_in_source_after_zoom_and_pan() {
        let mut frame = Frame::CENTER;
        let image = (800., 1200.);
        let output = (1440., 480.);
        let [x, y, w, h] = frame.rect(image, output);
        assert_eq!((x, w), (0., 800.));
        assert!((y + h / 2. - 600.).abs() < 1e-6);
        frame.zoom = 2.;
        frame.pan(image, output, -9., 9.);
        let [x, y, w, h] = frame.rect(image, output);
        assert_eq!((x, w), (0., 400.));
        assert!((y + h - 1200.).abs() < 1e-6);
        frame.pan(image, output, 9., -9.);
        let [x, y, w, h] = frame.rect(image, output);
        assert_eq!((x + w, y), (800., 0.));
        assert!((w / h - 3.).abs() < 1e-6);
    }
}
