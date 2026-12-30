//! RippleAudio — Lavalink v4 multi-node audio engine and bounded Tokio PlayerActor runtime.
//!
//! Architecture strictly separates:
//! 1. `nodes`: Lavalink v4 node pool, health checks, load/latency scoring, circuit breakers, failover
//! 2. `filters`: Lavalink v4 DSP filter presets & voice effect payload builders
//! 3. `providers`: Spotify metadata-only matching & authorized lyrics provider interface
//! 4. `actor`: Bounded Tokio actor per guild with serialized state transitions, atomic queue ops,
//!    revisioned state, fencing tokens, duplicate rejection, autoplay, 24/7, and idle cleanup.

pub mod actor;
pub mod filters;
pub mod nodes;
pub mod providers;

pub use actor::*;
pub use filters::*;
pub use nodes::*;
pub use providers::*;
