use serde::{Deserialize, Serialize};
use serde_json::Value;
use time::OffsetDateTime;

use crate::ids::UserId;

#[derive(Serialize, Deserialize, Debug, Clone, PartialEq, Default)]
pub struct ProfileView {
    #[serde(default)]
    pub name: String,
    #[serde(default)]
    pub bio: String,
    #[serde(default)]
    #[serde(deserialize_with = "crate::files::deserialize_image")]
    pub avatar: String,
    #[serde(default)]
    pub settings: serde_json::Value,
}

#[derive(Serialize, Deserialize, Debug, Clone, PartialEq)]
pub struct UserView {
    pub id: UserId,
    pub username: String,
    pub email: String,
    pub is_active: bool,
    #[serde(default, with = "time::serde::rfc3339::option")]
    pub joined_at: Option<OffsetDateTime>,
    #[serde(default)]
    pub profile: ProfileView,
    #[serde(default)]
    pub avatar: Option<String>,
    #[serde(default)]
    pub bio: Option<String>,
}

impl UserView {
    pub fn avatar(&self) -> &str {
        if !self.profile.avatar.is_empty() {
            &self.profile.avatar
        } else if let Some(ref av) = self.avatar {
            av.as_str()
        } else {
            ""
        }
    }

    #[must_use]
    pub fn banner(&self) -> &str {
        self.profile
            .settings
            .get("banner")
            .and_then(Value::as_str)
            .unwrap_or_default()
    }

    pub fn bio(&self) -> &str {
        if !self.profile.bio.is_empty() {
            &self.profile.bio
        } else if let Some(ref b) = self.bio {
            b.as_str()
        } else {
            ""
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct CreateThemeInfo {
    pub name: String,
    pub description: String,
    pub config: Value,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct Theme {
    pub name: String,
    pub author: String,
    pub description: String,
    pub config: Value,
    #[serde(with = "time::serde::rfc3339")]
    pub created_at: OffsetDateTime,
    #[serde(with = "time::serde::rfc3339")]
    pub updated_at: OffsetDateTime,
}

#[derive(Debug, Clone, Serialize, Deserialize, Default, PartialEq)]
pub struct UpdateProfileInfo {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub username: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub name: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub bio: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub avatar: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub banner: Option<String>,
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn profile_banner_is_optional_and_independent_from_other_settings()
    -> Result<(), serde_json::Error> {
        let mut user: UserView = serde_json::from_value(serde_json::json!({
            "id": UserId::new(), "username": "test", "email": "test@example.invalid", "is_active": true,
        }))?;
        assert_eq!(user.banner(), "");
        user.profile.settings =
            serde_json::json!({"theme":"light", "banner":"https://example.org/banner.webp"});
        assert_eq!(user.banner(), "https://example.org/banner.webp");
        user.profile.settings["banner"] = Value::Null;
        assert_eq!(user.banner(), "");
        Ok(())
    }
}
