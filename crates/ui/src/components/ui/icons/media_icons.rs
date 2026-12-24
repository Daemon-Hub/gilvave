use sycamore::prelude::*;

#[component]
pub fn PaletteIcon() -> View {
    view! {
        svg(
            class="ui-icon ui-icon-palette",
            viewBox="0 0 24 24",
            fill="none",
            stroke="currentColor",
            stroke-width="2.2",
            stroke-linecap="round",
            stroke-linejoin="round",
        ) {
            path(d="M12 2C6.5 2 2 6.5 2 12s4.5 10 10 10c.9 0 1.6-.7 1.6-1.6 0-.4-.2-.8-.4-1.1-.3-.4-.4-.8-.4-1.3 0-.9.7-1.6 1.6-1.6h1.9c4.3 0 7.7-3.4 7.7-7.7C22 5.6 17.5 2 12 2z")
            circle(cx="7.5", cy="11.5", r="1.5", fill="currentColor")
            circle(cx="12", cy="7.5", r="1.5", fill="currentColor")
            circle(cx="16.5", cy="11.5", r="1.5", fill="currentColor")
        }
    }
}

#[component]
pub fn MicIcon() -> View {
    view! {
        svg(
            class="ui-icon ui-icon-mic",
            viewBox="0 0 24 24",
            fill="none",
            stroke="currentColor",
            stroke-width="2.2",
            stroke-linecap="round",
            stroke-linejoin="round",
        ) {
            path(d="M12 1a3 3 0 0 0-3 3v8a3 3 0 0 0 6 0V4a3 3 0 0 0-3-3z")
            path(d="M19 10v2a7 7 0 0 1-14 0v-2")
            line(x1="12", y1="19", x2="12", y2="23")
            line(x1="8", y1="23", x2="16", y2="23")
        }
    }
}

#[component]
pub fn MicOffIcon() -> View {
    view! {
        svg(
            class="ui-icon ui-icon-mic-off",
            viewBox="0 0 24 24",
            fill="none",
            stroke="currentColor",
            stroke-width="2.2",
            stroke-linecap="round",
            stroke-linejoin="round",
        ) {
            line(x1="1", y1="1", x2="23", y2="23")
            path(d="M9 9v3a3 3 0 0 0 5.12 2.12M15 9.34V4a3 3 0 0 0-5.94-.6")
            path(d="M17 16.95A7 7 0 0 1 5 12v-2m14 0v2a7 7 0 0 1-.11 1.23")
            line(x1="12", y1="19", x2="12", y2="23")
            line(x1="8", y1="23", x2="16", y2="23")
        }
    }
}

#[component]
pub fn HeadphonesIcon() -> View {
    view! {
        svg(
            class="ui-icon ui-icon-headphones",
            viewBox="0 0 24 24",
            fill="none",
            stroke="currentColor",
            stroke-width="2.2",
            stroke-linecap="round",
            stroke-linejoin="round",
        ) {
            path(d="M3 18v-6a9 9 0 0 1 18 0v6")
            path(d="M21 19a2 2 0 0 1-2 2h-1a2 2 0 0 1-2-2v-3a2 2 0 0 1 2-2h3zM3 19a2 2 0 0 0 2 2h1a2 2 0 0 0 2-2v-3a2 2 0 0 0-2-2H3z")
        }
    }
}

#[component]
pub fn HeadphonesOffIcon() -> View {
    view! {
        svg(
            class="ui-icon ui-icon-headphones-off",
            viewBox="0 0 24 24",
            fill="none",
            stroke="currentColor",
            stroke-width="2.2",
            stroke-linecap="round",
            stroke-linejoin="round",
        ) {
            path(d="M3 18v-6a9 9 0 0 1 18 0v6")
            path(d="M21 19a2 2 0 0 1-2 2h-1a2 2 0 0 1-2-2v-3a2 2 0 0 1 2-2h3zM3 19a2 2 0 0 0 2 2h1a2 2 0 0 0 2-2v-3a2 2 0 0 0-2-2H3z")
            line(x1="2", y1="2", x2="22", y2="22")
        }
    }
}

#[component]
pub fn Volume2Icon() -> View {
    view! {
        svg(
            class="ui-icon ui-icon-volume-2",
            viewBox="0 0 24 24",
            fill="none",
            stroke="currentColor",
            stroke-width="2.2",
            stroke-linecap="round",
            stroke-linejoin="round",
        ) {
            polygon(points="11 5 6 9 2 9 2 15 6 15 11 19 11 5")
            path(d="M19.07 4.93a10 10 0 0 1 0 14.14M15.54 8.46a5 5 0 0 1 0 7.07")
        }
    }
}

#[component]
pub fn PhoneIcon() -> View {
    view! {
        svg(
            class="ui-icon ui-icon-phone",
            viewBox="0 0 24 24",
            fill="none",
            stroke="currentColor",
            stroke-width="2.2",
            stroke-linecap="round",
            stroke-linejoin="round",
        ) {
            path(d="M22 16.92v3a2 2 0 0 1-2.18 2 19.79 19.79 0 0 1-8.63-3.07 19.5 19.5 0 0 1-6-6 19.79 19.79 0 0 1-3.07-8.67A2 2 0 0 1 4.11 2h3a2 2 0 0 1 2 1.72 12.84 12.84 0 0 0 .7 2.81 2 2 0 0 1-.45 2.11L8.09 9.91a16 16 0 0 0 6 6l1.27-1.27a2 2 0 0 1 2.11-.45 12.84 12.84 0 0 0 2.81.7A2 2 0 0 1 22 16.92z")
        }
    }
}

#[component]
pub fn PhoneOffIcon() -> View {
    view! {
        svg(
            class="ui-icon ui-icon-phone-off",
            viewBox="0 0 24 24",
            fill="none",
            stroke="currentColor",
            stroke-width="2.2",
            stroke-linecap="round",
            stroke-linejoin="round",
        ) {
            path(d="M10.68 13.31a16 16 0 0 0 3.41 2.6l1.27-1.27a2 2 0 0 1 2.11-.45 12.84 12.84 0 0 0 2.81.7 2 2 0 0 1 1.72 2v3a2 2 0 0 1-2.18 2 19.79 19.79 0 0 1-8.63-3.07 19.42 19.42 0 0 1-3.33-2.67m-2.67-3.34a19.79 19.79 0 0 1-3.07-8.63A2 2 0 0 1 4.11 2h3a2 2 0 0 1 2 1.72 12.84 12.84 0 0 0 .7 2.81 2 2 0 0 1-.45 2.11L8.09 9.91")
            line(x1="1", y1="1", x2="23", y2="23")
        }
    }
}

#[component]
pub fn ImageIcon() -> View {
    view! {
        svg(
            class="ui-icon ui-icon-image",
            viewBox="0 0 24 24",
            fill="none",
            stroke="currentColor",
            stroke-width="2.2",
            stroke-linecap="round",
            stroke-linejoin="round",
        ) {
            rect(x="3", y="3", width="18", height="18", rx="2", ry="2")
            circle(cx="8.5", cy="8.5", r="1.5")
            polyline(points="21 15 16 10 5 21")
        }
    }
}

#[component]
pub fn VideoIcon() -> View {
    view! {
        svg(
            class="ui-icon ui-icon-video",
            viewBox="0 0 24 24",
            fill="none",
            stroke="currentColor",
            stroke-width="2.2",
            stroke-linecap="round",
            stroke-linejoin="round",
        ) {
            polygon(points="23 7 16 12 23 17 23 7")
            rect(x="1", y="5", width="15", height="14", rx="2", ry="2")
        }
    }
}

#[component]
pub fn VideoOffIcon() -> View {
    view! {
        svg(
            class="ui-icon ui-icon-video-off",
            viewBox="0 0 24 24",
            fill="none",
            stroke="currentColor",
            stroke-width="2.2",
            stroke-linecap="round",
            stroke-linejoin="round",
        ) {
            path(d="M16 16v1a2 2 0 0 1-2 2H3a2 2 0 0 1-2-2V7a2 2 0 0 1 2-2h2m5.66 0H14a2 2 0 0 1 2 2v3.34l1 1L23 7v10")
            line(x1="1", y1="1", x2="23", y2="23")
        }
    }
}

#[component]
pub fn ScreenShareIcon() -> View {
    view! {
        svg(
            class="ui-icon ui-icon-screen-share",
            viewBox="0 0 24 24",
            fill="none",
            stroke="currentColor",
            stroke-width="2.2",
            stroke-linecap="round",
            stroke-linejoin="round",
        ) {
            rect(x="2", y="3", width="20", height="14", rx="2", ry="2")
            line(x1="8", y1="21", x2="16", y2="21")
            line(x1="12", y1="17", x2="12", y2="21")
            path(d="M17 8l-5-5-5 5")
            line(x1="12", y1="3", x2="12", y2="13")
        }
    }
}

#[component]
pub fn ScreenShareOffIcon() -> View {
    view! {
        svg(
            class="ui-icon ui-icon-screen-share-off",
            viewBox="0 0 24 24",
            fill="none",
            stroke="currentColor",
            stroke-width="2.2",
            stroke-linecap="round",
            stroke-linejoin="round",
        ) {
            line(x1="1", y1="1", x2="23", y2="23")
            path(d="M21 17a2 2 0 0 0 1-1.73V5a2 2 0 0 0-2-2H7")
            path(d="M2 5v10a2 2 0 0 0 2 2h10")
            line(x1="8", y1="21", x2="16", y2="21")
            line(x1="12", y1="17", x2="12", y2="21")
        }
    }
}

#[component]
pub fn FullscreenIcon() -> View {
    view! {
        svg(
            class="ui-icon ui-icon-fullscreen",
            viewBox="0 0 24 24",
            fill="none",
            stroke="currentColor",
            stroke-width="2.2",
            stroke-linecap="round",
            stroke-linejoin="round",
        ) {
            path(d="M8 3H5a2 2 0 0 0-2 2v3m18 0V5a2 2 0 0 0-2-2h-3m0 18h3a2 2 0 0 0 2-2v-3M3 16v3a2 2 0 0 0 2 2h3")
        }
    }
}

#[allow(dead_code)]
#[component]
pub fn ExitFullscreenIcon() -> View {
    view! {
        svg(
            class="ui-icon ui-icon-exit-fullscreen",
            viewBox="0 0 24 24",
            fill="none",
            stroke="currentColor",
            stroke-width="2.2",
            stroke-linecap="round",
            stroke-linejoin="round",
        ) {
            path(d="M8 3v3a2 2 0 0 1-2 2H3m18 0h-3a2 2 0 0 1-2-2V3m0 18v-3a2 2 0 0 1 2-2h3M3 16h3a2 2 0 0 1 2 2v3")
        }
    }
}
