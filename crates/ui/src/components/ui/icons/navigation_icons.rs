use sycamore::prelude::*;

#[component]
pub fn HomeIcon() -> View {
    view! {
        svg(
            class="ui-icon ui-icon-home",
            viewBox="0 0 24 24",
            fill="none",
            stroke="currentColor",
            stroke-width="2.2",
            stroke-linecap="round",
            stroke-linejoin="round",
        ) {
            path(d="M3 9l9-7 9 7v11a2 2 0 0 1-2 2H5a2 2 0 0 1-2-2z")
            polyline(points="9 22 9 12 15 12 15 22")
        }
    }
}

#[component]
pub fn GearIcon() -> View {
    view! {
        svg(
            class="ui-icon ui-icon-gear",
            viewBox="0 0 24 24",
            fill="none",
            stroke="currentColor",
            stroke-width="2.2",
            stroke-linecap="round",
            stroke-linejoin="round",
        ) {
            circle(cx="12", cy="12", r="3")
            path(d="M19.4 15a1.65 1.65 0 0 0 .33 1.82l.06.06a2 2 0 0 1 0 2.83 2 2 0 0 1-2.83 0l-.06-.06a1.65 1.65 0 0 0-1.82-.33 1.65 1.65 0 0 0-1 1.51V21a2 2 0 0 1-2 2 2 2 0 0 1-2-2v-.09A1.65 1.65 0 0 0 9 19.4a1.65 1.65 0 0 0-1.82.33l-.06.06a2 2 0 0 1-2.83 0 2 2 0 0 1 0-2.83l.06-.06a1.65 1.65 0 0 0 .33-1.82 1.65 1.65 0 0 0-1.51-1H3a2 2 0 0 1-2-2 2 2 0 0 1 2-2h.09A1.65 1.65 0 0 0 4.6 9a1.65 1.65 0 0 0-.33-1.82l-.06-.06a2 2 0 0 1 0-2.83 2 2 0 0 1 2.83 0l.06.06a1.65 1.65 0 0 0 1.82.33H9a1.65 1.65 0 0 0 1-1.51V3a2 2 0 0 1 2-2 2 2 0 0 1 2 2v.09a1.65 1.65 0 0 0 1 1.51 1.65 1.65 0 0 0 1.82-.33l.06-.06a2 2 0 0 1 2.83 0 2 2 0 0 1 0 2.83l-.06.06a1.65 1.65 0 0 0-.33 1.82V9a1.65 1.65 0 0 0 1.51 1H21a2 2 0 0 1 2 2 2 2 0 0 1-2 2h-.09a1.65 1.65 0 0 0-1.51 1z")
        }
    }
}

#[component]
pub fn GlobeIcon() -> View {
    view! {
        svg(
            class="ui-icon ui-icon-globe",
            viewBox="0 0 24 24",
            fill="none",
            stroke="currentColor",
            stroke-width="2.2",
            stroke-linecap="round",
            stroke-linejoin="round",
        ) {
            circle(cx="12", cy="12", r="10")
            line(x1="2", y1="12", x2="22", y2="12")
            path(d="M12 2a15.3 15.3 0 0 1 4 10 15.3 15.3 0 0 1-4 10 15.3 15.3 0 0 1-4-10 15.3 15.3 0 0 1 4-10z")
        }
    }
}

#[component]
pub fn LockIcon() -> View {
    view! {
        svg(
            class="ui-icon ui-icon-lock",
            viewBox="0 0 24 24",
            fill="none",
            stroke="currentColor",
            stroke-width="2.2",
            stroke-linecap="round",
            stroke-linejoin="round",
        ) {
            rect(x="3", y="11", width="18", height="11", rx="2", ry="2")
            path(d="M7 11V7a5 5 0 0 1 10 0v4")
        }
    }
}

#[allow(dead_code)]
#[component]
pub fn ArrowRightIcon() -> View {
    view! {
        svg(
            class="ui-icon ui-icon-arrow-right",
            viewBox="0 0 24 24",
            fill="none",
            stroke="currentColor",
            stroke-width="2.2",
            stroke-linecap="round",
            stroke-linejoin="round",
        ) {
            line(x1="5", y1="12", x2="19", y2="12")
            polyline(points="12 5 19 12 12 19")
        }
    }
}

#[component]
pub fn ArrowLeftIcon() -> View {
    view! {
        svg(
            class="ui-icon ui-icon-arrow-left",
            viewBox="0 0 24 24",
            fill="none",
            stroke="currentColor",
            stroke-width="2.2",
            stroke-linecap="round",
            stroke-linejoin="round",
        ) {
            line(x1="19", y1="12", x2="5", y2="12")
            polyline(points="12 19 5 12 12 5")
        }
    }
}

#[component]
pub fn UserIcon() -> View {
    view! {
        svg(
            class="ui-icon ui-icon-user",
            viewBox="0 0 24 24",
            fill="none",
            stroke="currentColor",
            stroke-width="2.2",
            stroke-linecap="round",
            stroke-linejoin="round",
        ) {
            path(d="M20 21v-2a4 4 0 0 0-4-4H8a4 4 0 0 0-4 4v2")
            circle(cx="12", cy="7", r="4")
        }
    }
}

#[component]
pub fn LogOutIcon() -> View {
    view! {
        svg(
            class="ui-icon ui-icon-logout",
            viewBox="0 0 24 24",
            fill="none",
            stroke="currentColor",
            stroke-width="2.2",
            stroke-linecap="round",
            stroke-linejoin="round",
        ) {
            path(d="M9 21H5a2 2 0 0 1-2-2V5a2 2 0 0 1 2-2h4")
            polyline(points="16 17 21 12 16 7")
            line(x1="21", y1="12", x2="9", y2="12")
        }
    }
}

#[component]
pub fn CatalogIcon() -> View {
    view! {
        svg(
            class="ui-icon ui-icon-catalog",
            viewBox="0 0 24 24",
            fill="none",
            stroke="currentColor",
            stroke-width="2.2",
            stroke-linecap="round",
            stroke-linejoin="round",
        ) {
            path(d="M6 2L3 6v14a2 2 0 0 0 2 2h14a2 2 0 0 0 2-2V6l-3-4z")
            line(x1="3", y1="6", x2="21", y2="6")
            path(d="M16 10a4 4 0 0 1-8 0")
        }
    }
}

#[component]
pub fn UsersIcon() -> View {
    view! {
        svg(
            class="ui-icon ui-icon-users",
            viewBox="0 0 24 24",
            fill="none",
            stroke="currentColor",
            stroke-width="2.2",
            stroke-linecap="round",
            stroke-linejoin="round",
        ) {
            path(d="M17 21v-2a4 4 0 0 0-4-4H5a4 4 0 0 0-4 4v2")
            circle(cx="9", cy="7", r="4")
            path(d="M23 21v-2a4 4 0 0 0-3-3.87")
            path(d="M16 3.13a4 4 0 0 1 0 7.75")
        }
    }
}

#[component]
pub fn HashIcon() -> View {
    view! {
        svg(
            class="ui-icon ui-icon-hash",
            viewBox="0 0 24 24",
            fill="none",
            stroke="currentColor",
            stroke-width="2.2",
            stroke-linecap="round",
            stroke-linejoin="round",
        ) {
            line(x1="4", y1="9", x2="20", y2="9")
            line(x1="4", y1="15", x2="20", y2="15")
            line(x1="10", y1="3", x2="8", y2="21")
            line(x1="16", y1="3", x2="14", y2="21")
        }
    }
}

#[component]
pub fn BookOpenIcon() -> View {
    view! {
        svg(
            class="ui-icon ui-icon-book-open",
            viewBox="0 0 24 24",
            fill="none",
            stroke="currentColor",
            stroke-width="2.2",
            stroke-linecap="round",
            stroke-linejoin="round",
        ) {
            path(d="M2 3h6a4 4 0 0 1 4 4v14a3 3 0 0 0-3-3H2z")
            path(d="M22 3h-6a4 4 0 0 1-4 4v14a3 3 0 0 0 3-3h7z")
        }
    }
}

#[component]
pub fn ChevronDownIcon() -> View {
    view! {
        svg(
            class="ui-icon ui-icon-chevron-down",
            viewBox="0 0 24 24",
            fill="none",
            stroke="currentColor",
            stroke-width="2.2",
            stroke-linecap="round",
            stroke-linejoin="round",
        ) {
            polyline(points="6 9 12 15 18 9")
        }
    }
}

#[component]
pub fn MonitorIcon() -> View {
    view! {
        svg(
            class="ui-icon ui-icon-monitor",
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
        }
    }
}

#[component]
pub fn SmartphoneIcon() -> View {
    view! {
        svg(
            class="ui-icon ui-icon-smartphone",
            viewBox="0 0 24 24",
            fill="none",
            stroke="currentColor",
            stroke-width="2.2",
            stroke-linecap="round",
            stroke-linejoin="round",
        ) {
            rect(x="5", y="2", width="14", height="20", rx="2", ry="2")
            line(x1="12", y1="18", x2="12.01", y2="18")
        }
    }
}

#[component]
pub fn ShieldCheckIcon() -> View {
    view! {
        svg(
            class="ui-icon ui-icon-shield-check",
            viewBox="0 0 24 24",
            fill="none",
            stroke="currentColor",
            stroke-width="2.2",
            stroke-linecap="round",
            stroke-linejoin="round",
        ) {
            path(d="M12 22s8-4 8-10V5l-8-3-8 3v7c0 6 8 10 8 10z")
            polyline(points="9 12 11 14 15 10")
        }
    }
}

#[component]
pub fn MailIcon() -> View {
    view! {
        svg(
            class="ui-icon ui-icon-mail",
            viewBox="0 0 24 24",
            fill="none",
            stroke="currentColor",
            stroke-width="2.2",
            stroke-linecap="round",
            stroke-linejoin="round",
        ) {
            rect(x="2", y="4", width="20", height="16", rx="2")
            path(d="m22 7-8.97 5.7a1.94 1.94 0 0 1-2.06 0L2 7")
        }
    }
}

#[component]
pub fn GridIcon() -> View {
    view! {
        svg(
            class="ui-icon ui-icon-grid",
            viewBox="0 0 24 24",
            fill="none",
            stroke="currentColor",
            stroke-width="2.2",
            stroke-linecap="round",
            stroke-linejoin="round",
        ) {
            rect(x="3", y="3", width="7", height="7", rx="1.5")
            rect(x="14", y="3", width="7", height="7", rx="1.5")
            rect(x="14", y="14", width="7", height="7", rx="1.5")
            rect(x="3", y="14", width="7", height="7", rx="1.5")
        }
    }
}

#[component]
pub fn SearchIcon() -> View {
    view! {
        svg(
            class="ui-icon ui-icon-search",
            viewBox="0 0 24 24",
            fill="none",
            stroke="currentColor",
            stroke-width="2.2",
            stroke-linecap="round",
            stroke-linejoin="round",
        ) {
            circle(cx="11", cy="11", r="7")
            line(x1="20", y1="20", x2="16.35", y2="16.35")
        }
    }
}

#[component]
pub fn UserPlusIcon() -> View {
    view! {
        svg(
            class="ui-icon ui-icon-user-plus",
            viewBox="0 0 24 24",
            fill="none",
            stroke="currentColor",
            stroke-width="2.2",
            stroke-linecap="round",
            stroke-linejoin="round",
        ) {
            path(d="M16 21v-2a4 4 0 0 0-4-4H5a4 4 0 0 0-4 4v2")
            circle(cx="8.5", cy="7", r="4")
            line(x1="20", y1="8", x2="20", y2="14")
            line(x1="23", y1="11", x2="17", y2="11")
        }
    }
}
