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
        let my_avatar = user_profile.avatar.get_clone();
        if !my_avatar.is_empty() {
            return my_avatar;
        }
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
        .known_avatars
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
