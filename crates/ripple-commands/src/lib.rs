//! Unified Ripple command system shared by Slash, Prefix, Mention, and No-Prefix dispatch.
//! Contains exactly 48 top-level commands across Music (28), Configuration (9),
//! Playlists (1), User (4), and Administration (6).

pub mod executor;
pub mod middleware;
pub mod prefix;
pub mod registry;

pub use executor::*;
pub use middleware::*;
pub use prefix::*;
pub use registry::*;
