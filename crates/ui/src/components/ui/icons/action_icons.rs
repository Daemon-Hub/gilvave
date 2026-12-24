use sycamore::prelude::*;

#[component]
pub fn PlusIcon() -> View {
    view! {
        svg(
            class="ui-icon ui-icon-plus",
            viewBox="0 0 24 24",
            fill="none",
            stroke="currentColor",
            stroke-width="2.2",
            stroke-linecap="round",
            stroke-linejoin="round",
        ) {
            line(x1="12", y1="5", x2="12", y2="19")
            line(x1="5", y1="12", x2="19", y2="12")
        }
    }
}

#[component]
pub fn ChatBubbleIcon() -> View {
    view! {
        svg(
            class="ui-icon ui-icon-chat",
            viewBox="0 0 24 24",
            fill="none",
            stroke="currentColor",
            stroke-width="2.2",
            stroke-linecap="round",
            stroke-linejoin="round",
        ) {
            path(d="M21 11.5a8.38 8.38 0 0 1-.9 3.8 8.5 8.5 0 0 1-7.6 4.7 8.38 8.38 0 0 1-3.8-.9L3 21l1.9-5.7a8.38 8.38 0 0 1-.9-3.8 8.5 8.5 0 0 1 4.7-7.6 8.38 8.38 0 0 1 3.8-.9h.5a8.48 8.48 0 0 1 8 8v.5z")
        }
    }
}

#[component]
pub fn CloseSmallIcon() -> View {
    view! {
        svg(
            class="ui-icon ui-icon-close",
            viewBox="0 0 24 24",
            fill="none",
            stroke="currentColor",
            stroke-width="2.2",
            stroke-linecap="round",
            stroke-linejoin="round",
        ) {
            line(x1="18", y1="6", x2="6", y2="18")
            line(x1="6", y1="6", x2="18", y2="18")
        }
    }
}

#[component]
pub fn DownloadIcon() -> View {
    view! {
        svg(
            class="ui-icon ui-icon-download",
            viewBox="0 0 24 24",
            fill="none",
            stroke="currentColor",
            stroke-width="2.2",
            stroke-linecap="round",
            stroke-linejoin="round",
        ) {
            path(d="M21 15v4a2 2 0 0 1-2 2H5a2 2 0 0 1-2-2v-4")
            polyline(points="7 10 12 15 17 10")
            line(x1="12", y1="15", x2="12", y2="3")
        }
    }
}

#[component]
pub fn UploadIcon() -> View {
    view! {
        svg(
            class="ui-icon ui-icon-upload",
            viewBox="0 0 24 24",
            fill="none",
            stroke="currentColor",
            stroke-width="2.2",
            stroke-linecap="round",
            stroke-linejoin="round",
        ) {
            path(d="M21 15v4a2 2 0 0 1-2 2H5a2 2 0 0 1-2-2v-4")
            polyline(points="17 8 12 3 7 8")
            line(x1="12", y1="3", x2="12", y2="15")
        }
    }
}

#[component]
pub fn CodeIcon() -> View {
    view! {
        svg(
            class="ui-icon ui-icon-code",
            viewBox="0 0 24 24",
            fill="none",
            stroke="currentColor",
            stroke-width="2.2",
            stroke-linecap="round",
            stroke-linejoin="round",
        ) {
            polyline(points="16 18 22 12 16 6")
            polyline(points="8 6 2 12 8 18")
        }
    }
}

#[component]
pub fn FileTextIcon() -> View {
    view! {
        svg(
            class="ui-icon ui-icon-file-text",
            viewBox="0 0 24 24",
            fill="none",
            stroke="currentColor",
            stroke-width="2.2",
            stroke-linecap="round",
            stroke-linejoin="round",
        ) {
            path(d="M14 2H6a2 2 0 0 0-2 2v16a2 2 0 0 0 2 2h12a2 2 0 0 0 2-2V8z")
            polyline(points="14 2 14 8 20 8")
            line(x1="16", y1="13", x2="8", y2="13")
            line(x1="16", y1="17", x2="8", y2="17")
        }
    }
}

#[component]
pub fn CheckIcon() -> View {
    view! {
        svg(
            class="ui-icon ui-icon-check",
            viewBox="0 0 24 24",
            fill="none",
            stroke="currentColor",
            stroke-width="2.5",
            stroke-linecap="round",
            stroke-linejoin="round",
        ) {
            polyline(points="20 6 9 17 4 12")
        }
    }
}

#[component]
pub fn EditIcon() -> View {
    view! {
        svg(
            class="ui-icon ui-icon-edit",
            viewBox="0 0 24 24",
            fill="none",
            stroke="currentColor",
            stroke-width="2.2",
            stroke-linecap="round",
            stroke-linejoin="round",
        ) {
            path(d="M11 4H4a2 2 0 0 0-2 2v14a2 2 0 0 0 2 2h14a2 2 0 0 0 2-2v-7")
            path(d="M18.5 2.5a2.121 2.121 0 0 1 3 3L12 15l-4 1 1-4 9.5-9.5z")
        }
    }
}

#[component]
pub fn TrashIcon() -> View {
    view! {
        svg(
            class="ui-icon ui-icon-trash",
            viewBox="0 0 24 24",
            fill="none",
            stroke="currentColor",
            stroke-width="2.2",
            stroke-linecap="round",
            stroke-linejoin="round",
        ) {
            polyline(points="3 6 5 6 21 6")
            path(d="M19 6v14a2 2 0 0 1-2 2H7a2 2 0 0 1-2-2V6m3 0V4a2 2 0 0 1 2-2h4a2 2 0 0 1 2 2v2")
            line(x1="10", y1="11", x2="10", y2="17")
            line(x1="14", y1="11", x2="14", y2="17")
        }
    }
}

#[component]
pub fn RefreshCwIcon() -> View {
    view! {
        svg(
            class="ui-icon ui-icon-refresh",
            viewBox="0 0 24 24",
            fill="none",
            stroke="currentColor",
            stroke-width="2.2",
            stroke-linecap="round",
            stroke-linejoin="round",
        ) {
            polyline(points="23 4 23 10 17 10")
            polyline(points="1 20 1 14 7 14")
            path(d="M3.51 9a9 9 0 0 1 14.85-3.36L23 10M1 14l4.64 4.36A9 9 0 0 0 20.49 15")
        }
    }
}

#[component]
pub fn BanIcon() -> View {
    view! {
        svg(
            class="ui-icon ui-icon-ban",
            viewBox="0 0 24 24",
            fill="none",
            stroke="currentColor",
            stroke-width="2.2",
            stroke-linecap="round",
            stroke-linejoin="round",
        ) {
            circle(cx="12", cy="12", r="10")
            line(x1="4.93", y1="4.93", x2="19.07", y2="19.07")
        }
    }
}

#[component]
pub fn PinIcon() -> View {
    view! {
        svg(
            class="ui-icon ui-icon-pin",
            viewBox="0 0 24 24",
            fill="none",
            stroke="currentColor",
            stroke-width="2.2",
            stroke-linecap="round",
            stroke-linejoin="round",
        ) {
            line(x1="12", y1="17", x2="12", y2="22")
            path(d="M5 17h14v-2l-2-3V5a1 1 0 0 0-1-1h-8a1 1 0 0 0-1 1v7l-2 3v2z")
        }
    }
}
