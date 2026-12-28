use std::{ops::Range, rc::Rc};

use gilvave_core::dto::servers::MemberView;
use sycamore::prelude::*;
use wasm_bindgen::JsCast;
use web_sys::HtmlElement;

use super::member_item::MemberItem;
use crate::components::common::ServerContext;

// Rows have a single truncated line and a 30px avatar with 6px padding on each side.
const ROW_HEIGHT: usize = 42;
const BLOCK: usize = 12;

// Keep an extra block on each side for the two section headers and fast scrolling.
fn visible_rows(top: usize, height: usize) -> Range<usize> {
    let block_height = BLOCK * ROW_HEIGHT;
    let first = (top / block_height).saturating_sub(1) * BLOCK;
    let end = ((top + height).div_ceil(block_height) + 1) * BLOCK;
    first..end
}

fn section_rows(window: &Range<usize>, offset: usize, len: usize) -> Range<usize> {
    let local = |row: usize| row.saturating_sub(offset).min(len);
    local(window.start)..local(window.end)
}

fn update_window(panel: &HtmlElement, window: Signal<Range<usize>>) {
    let height = panel.client_height();
    if height > 0 && window.is_alive() {
        let rows = visible_rows(panel.scroll_top().max(0) as usize, height as usize);
        if window.with_untracked(|old| *old != rows) {
            window.set(rows);
        }
    }
}

#[component(inline_props)]
pub fn MembersPanel(hidden: ReadSignal<bool>) -> View {
    let server = use_context::<ServerContext>();
    let panel = create_node_ref();
    let window = create_signal(0..BLOCK * 4);
    on_mount(move || {
        let Some(panel) = panel.try_get().map(|n| n.unchecked_into::<HtmlElement>()) else {
            return;
        };
        update_window(&panel, window);
        let element = panel.clone();
        let callback = wasm_bindgen::closure::Closure::<dyn Fn()>::new(move || {
            update_window(&element, window);
        });
        if let Ok(observer) = web_sys::ResizeObserver::new(callback.as_ref().unchecked_ref()) {
            observer.observe(&panel);
            on_cleanup(move || {
                observer.disconnect();
                drop(callback);
            });
        }
    });
    let scroll = move |event: web_sys::Event| {
        if let Some(el) = event.current_target() {
            update_window(el.unchecked_ref(), window);
        }
    };

    let groups = create_memo(move || {
        server.online_users.with(|online| {
            server.members.with(|members| {
                members
                    .iter()
                    .cloned()
                    .partition::<Vec<_>, _>(|m| online.contains(&m.user_id))
            })
        })
    });
    let section = move |online: bool| {
        let group = move |groups: &(Vec<Rc<MemberView>>, Vec<Rc<MemberView>>)| {
            if online {
                (0, groups.0.len())
            } else {
                (groups.0.len(), groups.1.len())
            }
        };
        let count = create_selector(move || groups.with(|g| group(g).1));
        let range = create_selector(move || {
            let (offset, len) = groups.with(group);
            window.with(|rows| section_rows(rows, offset, len))
        });
        let visible = create_selector(move || {
            let rows = range.get_clone();
            groups.with(|g| {
                let members = if online { &g.0 } else { &g.1 };
                members.get(rows).unwrap_or_default().to_vec()
            })
        });
        let padding = move || {
            let rows = range.get_clone();
            let before = rows.start * ROW_HEIGHT;
            let after = count.get().saturating_sub(rows.end) * ROW_HEIGHT;
            format!("padding-block: {before}px {after}px")
        };
        let label = if online {
            "В сети"
        } else {
            "Не в сети"
        };
        view! {
            div(class="panel-section", hidden=move || !online && count.get() == 0) {
                h3 { (format!("{label}: {}", count.get())) }
                div(class=move || if count.get() > BLOCK * 4 { "windowed-members" } else { "" }, style=padding) {
                    Keyed(
                        list=visible,
                        view=move |member| view! { MemberItem(member_view=member, is_online=online) },
                        key=Rc::clone,
                    )
                }
            }
        }
    };
    let row_height = format!("--member-height: {ROW_HEIGHT}px");
    view! {
        div(class="discord-members-panel", ref=panel, hidden=hidden, on:scroll=scroll, style=row_height) {
            (section(true))
            (section(false))
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn scrolling_bounds_the_number_of_rows_and_keeps_section_edges_visible() {
        let online = 31;
        let count = 2000;
        for top in (0..count * ROW_HEIGHT).step_by(113) {
            let viewport = visible_rows(top, 900);
            let upper = section_rows(&viewport, 0, online);
            let lower = section_rows(&viewport, online, count - online);
            assert!(upper.len() + lower.len() <= 900usize.div_ceil(ROW_HEIGHT) + 4 * BLOCK);
            for index in top.saturating_sub(128) / ROW_HEIGHT..((top + 900) / ROW_HEIGHT).min(count)
            {
                if index < online {
                    assert!(upper.contains(&index));
                } else {
                    assert!(lower.contains(&(index - online)));
                }
            }
        }
        assert_eq!(section_rows(&(100..140), 0, 3), 3..3);
        assert_eq!(section_rows(&(0..10), 100, 40), 0..0);
    }
}
