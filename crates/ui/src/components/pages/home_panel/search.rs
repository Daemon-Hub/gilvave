use gilvave_core::dto::{
    messages::{MessageSearch, SearchCursor, SearchHit},
    servers::{ChannelType, ChannelView},
};
use sycamore::{futures::spawn_local_scoped, prelude::*};
use wasm_bindgen::{JsCast, closure::Closure};
use web_sys::{HtmlInputElement, KeyboardEvent};

use crate::{
    components::{
        common::{ChannelContext, ScreenWrapper, ServerContext, UiModalContext},
        features::servers::server_actions::select_server,
        ui::icons::{CloseSmallIcon, SearchIcon},
    },
    http::api::Api,
    utils::to_local_datetime,
};

#[component]
pub(crate) fn MobileSearchButton() -> View {
    let open = use_context::<UiModalContext>().search_open;
    view! {
        button(class="mobile-search-button", r#type="button", aria-label="Искать сообщения", on:click=move |_| open.set(true)) {
            SearchIcon()
        }
    }
}

#[derive(Clone, Copy, PartialEq)]
enum SearchState {
    Empty,
    Loading,
    Ready(Option<SearchCursor>),
    Failed(Option<SearchCursor>),
}

#[component]
pub(super) fn MessageSearchBar() -> View {
    let servers = use_context::<ServerContext>();
    let screen = use_context::<ScreenWrapper>();
    let modal = use_context::<UiModalContext>();
    let open = modal.search_open;
    let input = create_node_ref();
    let query = create_signal(String::new());
    let hits = create_signal(Vec::<SearchHit>::new());
    let status = create_signal(SearchState::Empty);
    let cursor = create_signal(None);
    let scope = create_selector(move || servers.current.with(|s| s.as_ref().map(|s| s.id)));

    if let Some(window) = web_sys::window() {
        let shortcut = Closure::<dyn Fn(KeyboardEvent)>::new(move |e: KeyboardEvent| {
            if (e.ctrl_key() || e.meta_key())
                && e.key().eq_ignore_ascii_case("k")
                && screen.is_home()
                && !modal.is_profile_settings_open.get_untracked()
                && !modal.is_server_settings_open.get_untracked()
                && !modal.is_message_editor_open.get_untracked()
            {
                e.prevent_default();
                open.set(true);
            }
        });
        let _ =
            window.add_event_listener_with_callback("keydown", shortcut.as_ref().unchecked_ref());
        on_cleanup(move || {
            let _ = window
                .remove_event_listener_with_callback("keydown", shortcut.as_ref().unchecked_ref());
        });
    }
    create_effect(move || {
        if open.get() {
            sycamore::web::queue_microtask(move || {
                if open.is_alive()
                    && open.get_untracked()
                    && let Some(el) = input.try_get()
                {
                    let field = el.unchecked_into::<HtmlInputElement>();
                    let _ = field.focus();
                }
            });
        } else {
            if let Some(el) = input.try_get() {
                let _ = el.unchecked_into::<HtmlInputElement>().blur();
            }
            query.set(String::new());
        }
    });
    create_effect(move || {
        let server_id = scope.get();
        let term = query.with(|q| q.trim().to_owned());
        cursor.set_silent(None);
        hits.set(Vec::new());
        if !open.get() || term.is_empty() {
            status.set(SearchState::Empty);
            return;
        }
        // Replacing the query or closing search drops the old timer and response handler.
        create_effect(move || {
            let before = cursor.get();
            let search = MessageSearch {
                query: term.clone(),
                server_id,
                before,
            };
            status.set(SearchState::Loading);
            spawn_local_scoped(async move {
                if before.is_none() {
                    gloo_timers::future::TimeoutFuture::new(280).await;
                }
                match Api::search_messages(&search).await {
                    Ok(page) => {
                        hits.update(|rows| rows.extend(page.hits));
                        status.set(SearchState::Ready(page.next));
                    }
                    Err(_) => status.set(SearchState::Failed(before)),
                }
            });
        });
    });
    let close = move |_| open.set(false);
    let show = move || {
        if !open.get_untracked() {
            open.set(true);
        }
    };
    view! {
        (if open.get() {
            view! { div(class="search-backdrop", on:click=close, data-no-swipe="") }
        } else { view! {} })
        div(class=move || if open.get() { "search-bar is-open" } else { "search-bar" }, data-no-swipe="") {
            button(class="search-bar-icon", r#type="button", aria-label="Искать сообщения", on:click=move |_| show()) { SearchIcon() }
            input(
                r#ref=input, r#type="search", class="search-bar-input", autocomplete="off",
                placeholder="Поиск сообщений", aria-label="Поиск сообщений", maxlength="128",
                bind:value=query, on:focus=move |_| show(), on:click=move |_| show(),
                on:keydown=move |e: KeyboardEvent| {
                    if e.key() == "Enter" && !e.is_composing() && !matches!(status.get_untracked(),SearchState::Loading)
                        && let Some(first)=hits.with_untracked(|items| items.first().cloned()) {
                        e.prevent_default();
                        open_message(&first);
                    }
                },
            )
            (if open.get() {
                view! {
                    button(r#type="button", class="search-close", aria-label="Закрыть поиск", on:click=close) { CloseSmallIcon() }
                    section(class="search-results", aria-label="Результаты поиска") {
                        div(class="search-scope") {
                            (if let Some(name) = servers.current.with(|s| s.as_ref().map(|s| s.name.clone())) {
                                format!("Каналы сервера «{name}»")
                            } else { "Все сохранённые серверы".to_string() })
                        }
                        div(class="search-hits") {
                            Keyed(list=hits, key=|hit| hit.id, view=|hit| view! { ResultRow(hit=hit) })
                            div(class="search-feedback", role="status") {
                                (match status.get() {
                                    SearchState::Empty => view! { "Введите слово или фразу" },
                                    SearchState::Loading => view! { "Ищем сообщения…" },
                                    SearchState::Ready(Some(next)) => view! {
                                        button(r#type="button", on:click=move |_| cursor.set(Some(next))) { "Показать ещё" }
                                    },
                                    SearchState::Ready(None) if hits.with(Vec::is_empty) => view! { "Сообщений не найдено" },
                                    SearchState::Ready(None) => view! {},
                                    SearchState::Failed(previous) => view! {
                                        "Не удалось загрузить результаты"
                                        button(r#type="button", on:click=move |_| cursor.set(previous)) { "Повторить" }
                                    },
                                })
                            }
                        }
                    }
                }
            } else { view! { span(class="search-bar-shortcut") { "Ctrl K" } } })
        }
    }
}

#[component(inline_props)]
fn ResultRow(hit: SearchHit) -> View {
    let when = to_local_datetime(hit.created_at)
        .format(time::macros::format_description!(
            "[day].[month].[year] [hour]:[minute]"
        ))
        .unwrap_or_default();
    let location = format!("{} · #{}", hit.server_name, hit.channel_name);
    let author = hit.author_name.clone();
    let excerpt = hit.excerpt.clone();
    view! {
        button(r#type="button", class="search-hit", on:click=move |_| open_message(&hit)) {
            span(class="search-hit-meta") { strong { (author) } time { (when) } }
            span(class="search-hit-location") { (location) }
            span(class="search-hit-excerpt") { (excerpt) }
        }
    }
}

fn open_message(hit: &SearchHit) {
    let servers = use_context::<ServerContext>();
    let channels = use_context::<ChannelContext>();
    let modal = use_context::<UiModalContext>();
    if !servers
        .current
        .with_untracked(|s| s.as_ref().is_some_and(|s| s.id == hit.server_id))
    {
        if !servers
            .list
            .with_untracked(|list| list.iter().any(|s| s.id == hit.server_id))
        {
            crate::components::ui::context_menu::show_toast(
                &modal,
                true,
                "Сервер больше недоступен".into(),
            );
            return;
        }
        modal.selected_dm_name.set(None);
        select_server(hit.server_id);
    }
    let target = (hit.channel_id, hit.id);
    if channels
        .current
        .with_untracked(|c| c.as_ref().is_some_and(|ch| ch.id == hit.channel_id))
    {
        channels.jump_to.set(Some(target));
    } else {
        channels.jump_to.set_silent(Some(target));
        let channel = channels
            .text
            .with_untracked(|list| list.iter().find(|c| c.id == hit.channel_id).cloned())
            .unwrap_or_else(|| ChannelView {
                id: hit.channel_id,
                name: hit.channel_name.clone(),
                r#type: ChannelType::TEXT,
                position: 0,
            });
        channels.current.set(Some(channel));
    }
    modal.search_open.set(false);
}
