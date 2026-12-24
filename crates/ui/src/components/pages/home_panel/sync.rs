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
        let avatar = user.avatar().to_string();
        let bio = user.bio().to_string();
        user_profile.user_id.set(Some(user.id));
        user_profile.username.set(user.username.clone());
        user_profile.avatar.set(avatar.clone());
        user_profile.bio.set(bio.clone());

        if let Some(storage) = web_sys::window()
            .and_then(|w| w.local_storage().ok())
            .flatten()
        {
            let _ = storage.set_item("gilvave_cached_user_id", &user.id.to_string());
            let _ = storage.set_item("gilvave_cached_username", &user.username);
            let _ = storage.set_item("gilvave_cached_avatar", &avatar);
            let _ = storage.set_item("gilvave_cached_bio", &bio);
        }

        if let Ok(friends) = Api::get_friends().await {
            CacheService::sync_cached_friends(friends.clone()).await;
            user_profile.friends.set(friends);
        }
        true
    } else {
        false
    }
}
