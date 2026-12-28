use gilvave_core::dto::servers::MemberView;

use crate::{
    cache::CacheService,
    components::common::{ServerContext, UserProfileContext},
    http::api::Api,
};

pub(super) fn set_server_members(server_context: ServerContext, members: Vec<MemberView>) {
    server_context
        .members
        .set(members.into_iter().map(std::rc::Rc::new).collect());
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

pub(super) async fn sync_profile_to_context(
    user_profile: UserProfileContext,
    initial_profile: Option<gilvave_core::dto::users::profile::UserView>,
) -> bool {
    user_profile.friends_loading.set(true);
    let profile = match initial_profile {
        Some(profile) => Ok(profile),
        None => Api::get_profile().await,
    };
    let synced = if let Ok(user) = profile {
        user_profile.apply_profile(&user);

        if let Ok(friends) = Api::get_friends().await {
            CacheService::sync_cached_friends(friends.clone()).await;
            user_profile.friends.set(friends);
        }
        true
    } else {
        false
    };
    user_profile.friends_loading.set(false);
    synced
}
