use gilvave_core::dto::servers::MemberView;

use crate::{
    cache::CacheService,
    components::common::{ServerContext, UserProfileContext},
    http::api::Api,
};

pub(super) fn cache_member_avatars(server_context: ServerContext, members: &[MemberView]) {
    server_context.known_avatars.update(|map| {
        for member in members {
            if member.avatar.is_empty() {
                map.remove(&member.user_id);
            } else {
                map.insert(member.user_id, member.avatar.clone());
            }
        }
    });
}

pub(super) async fn sync_servers_to_context(server_context: ServerContext) -> bool {
    match Api::get_user_servers().await {
        Ok(servers) => {
            server_context.list.set(servers.clone());
            CacheService::sync_cached_servers(servers).await;
            true
        }
        Err(err) => {
            web_sys::console::warn_1(
                &format!("[HOME_PANEL] get_user_servers failed: {err:?}").into(),
            );
            false
        }
    }
}

pub(super) async fn sync_profile_to_context(user_profile: UserProfileContext) -> bool {
    if let Ok(user) = Api::get_profile().await {
        user_profile.apply_profile(&user);

        if let Ok(friends) = Api::get_friends().await {
            CacheService::sync_cached_friends(friends.clone()).await;
            user_profile.friends.set(friends);
        }
        true
    } else {
        false
    }
}
