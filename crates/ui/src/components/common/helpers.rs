use super::contexts::{ServerContext, UserProfileContext};
use gilvave_core::ids::UserId;
use sycamore::prelude::*;

/// Resolves a user's avatar URL from already-loaded client state (`UserProfileContext` and `ServerContext`).
pub fn resolve_user_avatar(
    user_id: UserId,
    user_profile: UserProfileContext,
    server_context: ServerContext,
) -> String {
    if user_profile.user_id.get() == Some(user_id) {
        return user_profile.avatar.get_clone();
    }

    if let Some(avatar) = server_context.members.with(|members| {
        members
            .iter()
            .find(|m| m.user_id == user_id && !m.avatar.is_empty())
            .map(|m| m.avatar.clone())
    }) {
        return avatar;
    }

    if let Some(avatar) = user_profile.friends.with(|friends| {
        friends
            .iter()
            .find(|f| f.id == user_id && !f.avatar.is_empty())
            .map(|f| f.avatar.clone())
    }) {
        return avatar;
    }

    server_context
        .voice_avatars
        .with(|avatars| avatars.get(&user_id).cloned().unwrap_or_default())
}

/// Правило добавления класса
pub enum ClassRule {
    /// Всегда включать этот класс
    Always(&'static str),
    /// Включать класс только если условие истинно
    IfTrue(&'static str, MaybeDyn<bool>),
    /// Включать один из двух классов в зависимости от условия
    Ternary(MaybeDyn<bool>, &'static str, &'static str),
}

// Эргономичные конверсии
impl From<&'static str> for ClassRule {
    fn from(class: &'static str) -> Self {
        ClassRule::Always(class)
    }
}

impl From<(&'static str, MaybeDyn<bool>)> for ClassRule {
    fn from((class, cond): (&'static str, MaybeDyn<bool>)) -> Self {
        ClassRule::IfTrue(class, cond)
    }
}

impl From<(MaybeDyn<bool>, &'static str, &'static str)> for ClassRule {
    fn from(
        (condition, if_class, else_class): (MaybeDyn<bool>, &'static str, &'static str),
    ) -> Self {
        ClassRule::Ternary(condition, if_class, else_class)
    }
}

/// Создаёт реактивное замыкание для генерации классов.
///
/// Возвращает `impl Fn() -> String`, который Sycamore автоматически конвертирует в `StringAttribute`.
pub fn classes(rules: Vec<ClassRule>) -> impl Fn() -> String {
    move || {
        rules
            .iter()
            .filter_map(|rule| match rule {
                ClassRule::Always(class) => Some(*class),
                ClassRule::IfTrue(class, cond) => {
                    if cond.get() {
                        Some(*class)
                    } else {
                        None
                    }
                }
                ClassRule::Ternary(cond, true_class, false_class) => {
                    if cond.get() {
                        Some(*true_class)
                    } else {
                        Some(*false_class)
                    }
                }
            })
            .filter(|s| !s.is_empty())
            .fold(String::new(), |mut acc, s| {
                if !acc.is_empty() {
                    acc.push(' ');
                }
                acc.push_str(s);
                acc
            })
    }
}

/// Keep navigation and the settings back button in sync with respond-to(md).
pub fn uses_mobile_layout() -> bool {
    const QUERY: &str = "(max-width: 768px), (orientation: landscape) and (max-height: 560px) and (pointer: coarse)";
    web_sys::window()
        .and_then(|window| window.match_media(QUERY).ok().flatten())
        .is_some_and(|media| media.matches())
}

pub fn is_mobile_device() -> bool {
    if uses_mobile_layout() {
        return true;
    }
    let Some(window) = web_sys::window() else {
        return false;
    };
    if let Ok(ua) = window.navigator().user_agent() {
        let ua_lower = ua.to_lowercase();
        if ua_lower.contains("mobile")
            || ua_lower.contains("android")
            || ua_lower.contains("iphone")
            || ua_lower.contains("ipad")
        {
            return true;
        }
    }
    false
}

#[cfg(test)]
mod tests {
    use std::{collections::HashMap, rc::Rc};

    use gilvave_core::dto::servers::MemberView;

    use super::*;

    #[test]
    fn removing_own_avatar_does_not_restore_an_old_voice_fallback() {
        create_root(|| {
            let id = UserId::from(gilvave_core::uuid::Uuid::from_u128(1));
            let avatar = create_signal("current.png".to_owned());
            let profile = UserProfileContext {
                user_id: create_signal(Some(id)),
                username: create_signal(String::new()),
                display_name: create_signal(String::new()),
                avatar,
                banner: create_signal(String::new()),
                bio: create_signal(String::new()),
                is_muted: create_signal(false),
                is_deafened: create_signal(false),
                friends: create_signal(Vec::new()),
                friends_loading: create_signal(false),
            };
            let servers = ServerContext {
                current: create_signal(None),
                list: create_signal(Vec::new()),
                members: create_signal(vec![Rc::new(MemberView {
                    user_id: id,
                    username: String::new(),
                    display_name: String::new(),
                    avatar: "stale-member.png".to_owned(),
                })]),
                online_users: create_signal(Default::default()),
                voice_avatars: create_signal(HashMap::from([(id, "stale-voice.png".to_owned())])),
            };
            let resolved = create_memo(move || resolve_user_avatar(id, profile, servers));
            assert_eq!(resolved.get_clone(), "current.png");
            avatar.set(String::new());
            assert!(resolved.with(String::is_empty));
            servers.members.set(Vec::new());
            assert!(resolved.with(String::is_empty));
        })
        .dispose();
    }
}
