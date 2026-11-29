pub mod v4;
pub mod v7;

pub use v4::*;
pub use v7::*;

#[doc(hidden)]
#[macro_export]
macro_rules! define_id_type {
    ($name:ident, $generator:expr) => {
        #[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, serde::Serialize, serde::Deserialize)]
        pub struct $name(pub uuid::Uuid);

        impl $name {
            /// Generates a new identifier.
            ///
            /// `Default` is intentionally omitted so `unwrap_or_default` cannot fabricate random IDs.
            #[must_use]
            #[allow(clippy::new_without_default)]
            pub fn new() -> Self {
                Self($generator)
            }

            /// Returns the all-zero nil identifier.
            #[must_use]
            pub const fn nil() -> Self {
                Self(uuid::Uuid::nil())
            }

            /// Returns `true` if this identifier is all zeros.
            #[must_use]
            pub const fn is_nil(self) -> bool {
                self.0.is_nil()
            }
        }

        impl std::fmt::Display for $name {
            fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
                write!(f, "{}", self.0)
            }
        }

        impl std::str::FromStr for $name {
            type Err = uuid::Error;

            fn from_str(s: &str) -> Result<Self, Self::Err> {
                uuid::Uuid::parse_str(s).map(Self)
            }
        }

        impl TryFrom<String> for $name {
            type Error = uuid::Error;

            fn try_from(value: String) -> Result<Self, Self::Error> {
                uuid::Uuid::parse_str(&value).map(Self)
            }
        }

        impl TryFrom<&str> for $name {
            type Error = uuid::Error;

            fn try_from(value: &str) -> Result<Self, Self::Error> {
                uuid::Uuid::parse_str(value).map(Self)
            }
        }

        impl AsRef<uuid::Uuid> for $name {
            fn as_ref(&self) -> &uuid::Uuid {
                &self.0
            }
        }

        impl From<uuid::Uuid> for $name {
            fn from(value: uuid::Uuid) -> Self {
                Self(value)
            }
        }
    };
}

/// Deterministically computes a DM channel ID for a pair of users using UUID v5.
#[inline]
pub fn compute_dm_channel_id(user_a: UserId, user_b: UserId) -> ChannelId {
    let (min_u, max_u) = if user_a.0 < user_b.0 {
        (user_a.0, user_b.0)
    } else {
        (user_b.0, user_a.0)
    };
    let combined = format!("gilvave:dm:{min_u}:{max_u}");
    let uuid = uuid::Uuid::new_v5(&uuid::Uuid::NAMESPACE_OID, combined.as_bytes());
    ChannelId(uuid)
}
