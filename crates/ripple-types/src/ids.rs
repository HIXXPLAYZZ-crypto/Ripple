use serde::{Deserialize, Serialize};
use std::fmt;
use utoipa::ToSchema;

macro_rules! define_snowflake_id {
    ($name:ident) => {
        #[derive(
            Clone,
            Copy,
            Debug,
            PartialEq,
            Eq,
            Hash,
            PartialOrd,
            Ord,
            Serialize,
            Deserialize,
            ToSchema,
        )]
        #[serde(transparent)]
        pub struct $name(pub u64);

        impl $name {
            pub const fn new(id: u64) -> Self {
                Self(id)
            }

            pub const fn get(self) -> u64 {
                self.0
            }

            pub fn as_i64(self) -> i64 {
                self.0 as i64
            }

            pub fn from_i64(v: i64) -> Self {
                Self(v as u64)
            }
        }

        impl fmt::Display for $name {
            fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
                write!(f, "{}", self.0)
            }
        }

        impl From<u64> for $name {
            fn from(v: u64) -> Self {
                Self(v)
            }
        }

        impl From<$name> for u64 {
            fn from(id: $name) -> Self {
                id.0
            }
        }

        impl std::str::FromStr for $name {
            type Err = std::num::ParseIntError;

            fn from_str(s: &str) -> Result<Self, Self::Err> {
                s.parse::<u64>().map(Self)
            }
        }
    };
}

define_snowflake_id!(GuildId);
define_snowflake_id!(UserId);
define_snowflake_id!(ChannelId);
define_snowflake_id!(MessageId);
define_snowflake_id!(RoleId);

/// Stringified snowflake ID safe for JavaScript/JSON clients (prevents IEEE 754 precision loss).
#[derive(Clone, Debug, PartialEq, Eq, Hash, Serialize, Deserialize, ToSchema)]
#[serde(transparent)]
pub struct SnowflakeString(pub String);

impl SnowflakeString {
    pub fn from_u64(v: u64) -> Self {
        Self(v.to_string())
    }

    pub fn parse_u64(&self) -> Result<u64, std::num::ParseIntError> {
        self.0.parse::<u64>()
    }
}

impl From<GuildId> for SnowflakeString {
    fn from(id: GuildId) -> Self {
        Self(id.0.to_string())
    }
}

impl From<UserId> for SnowflakeString {
    fn from(id: UserId) -> Self {
        Self(id.0.to_string())
    }
}

impl From<ChannelId> for SnowflakeString {
    fn from(id: ChannelId) -> Self {
        Self(id.0.to_string())
    }
}

impl From<MessageId> for SnowflakeString {
    fn from(id: MessageId) -> Self {
        Self(id.0.to_string())
    }
}

impl From<RoleId> for SnowflakeString {
    fn from(id: RoleId) -> Self {
        Self(id.0.to_string())
    }
}
