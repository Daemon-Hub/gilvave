use sycamore::prelude::*;

use crate::components::common::ServerContext;

use super::member_item::MemberItem;

#[component(inline_props)]
pub fn MembersPanel(hidden: ReadSignal<bool>) -> View {
    let server_context = use_context::<ServerContext>();

    let online_members = create_memo(move || {
        let online_set = server_context.online_users.get_clone();
        server_context.members.with(|members| {
            members
                .iter()
                .filter(|m| online_set.contains(&m.user_id))
                .cloned()
                .collect::<Vec<_>>()
        })
    });

    let offline_members = create_memo(move || {
        let online_set = server_context.online_users.get_clone();
        server_context.members.with(|members| {
            members
                .iter()
                .filter(|m| !online_set.contains(&m.user_id))
                .cloned()
                .collect::<Vec<_>>()
        })
    });

    let online_count = create_memo(move || online_members.with(|m| m.len()));
    let offline_count = create_memo(move || offline_members.with(|m| m.len()));

    let has_offline = create_selector(move || offline_count.get() > 0);

    view! {
        div(class="discord-members-panel", hidden=hidden) {
            div(class="panel-section") {
                h3 { (format!("В сети: {}", online_count.get())) }
                Keyed(
                    list=online_members,
                    view=|member| { view! { MemberItem(member_view=member, is_online=true) } },
                    key=|member| (member.user_id, member.username.clone(), member.avatar.clone()),
                )
            }

            (if has_offline.get() {
                view! {
                    div(class="panel-section") {
                        h3 { (format!("Не в сети: {}", offline_count.get())) }
                        Keyed(
                            list=offline_members,
                            view=|member| { view! { MemberItem(member_view=member, is_online=false) } },
                            key=|member| (member.user_id, member.username.clone(), member.avatar.clone()),
                        )
                    }
                }
            } else {
                view! {}
            })
        }
    }
}
