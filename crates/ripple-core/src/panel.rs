//! Authoritative per-guild Music Control Panel coordinator.
//!
//! Responsibilities:
//! - Serializes panel create/replace/reposition per guild (zero duplicate panels).
//! - Resolves target channel in strict fallback order:
//!   1. Configured music dashboard channel
//!   2. Active voice-channel text chat
//!   3. Authorized command invocation channel
//! - Tracks active authoritative message ID & revision (rejecting stale button clicks).
//! - Caches authorized related-track suggestions in a bounded Moka cache.
//! - Coalesces rapid consecutive reposition requests.

use dashmap::DashMap;
use moka::future::Cache;
pub use ripple_cache::PanelRef;
use ripple_types::TrackInfo;
use std::collections::HashSet;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;
use std::time::{Duration, Instant};
use tokio::sync::Mutex;

/// Exact fallback order for posting the interactive music dashboard.
pub fn resolve_panel_channel(
    configured_music_channel_id: Option<u64>,
    active_voice_channel_id: Option<u64>,
    command_channel_id: Option<u64>,
) -> Option<u64> {
    configured_music_channel_id
        .filter(|id| *id > 0)
        .or_else(|| active_voice_channel_id.filter(|id| *id > 0))
        .or_else(|| command_channel_id.filter(|id| *id > 0))
}

#[derive(Clone)]
pub struct PanelCoordinator {
    guild_locks: Arc<DashMap<u64, Arc<Mutex<()>>>>,
    last_reposition: Arc<DashMap<u64, Instant>>,
    progress_workers: Arc<DashMap<u64, Arc<AtomicBool>>>,
    suggestions: Cache<String, Vec<TrackInfo>>,
    reposition_cooldown: Duration,
}

impl std::fmt::Debug for PanelCoordinator {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("PanelCoordinator")
            .field("active_progress_workers", &self.progress_workers.len())
            .field("tracked_locks", &self.guild_locks.len())
            .finish()
    }
}

impl Default for PanelCoordinator {
    fn default() -> Self {
        Self::new()
    }
}

impl PanelCoordinator {
    pub fn new() -> Self {
        Self {
            guild_locks: Arc::new(DashMap::new()),
            last_reposition: Arc::new(DashMap::new()),
            progress_workers: Arc::new(DashMap::new()),
            suggestions: Cache::builder()
                .max_capacity(2_000)
                .time_to_live(Duration::from_secs(600))
                .build(),
            reposition_cooldown: Duration::from_millis(1200),
        }
    }

    /// Per-guild async mutex ensuring only one panel create/replace executes at a time.
    pub fn guild_lock(&self, guild_id: u64) -> Arc<Mutex<()>> {
        self.guild_locks
            .entry(guild_id)
            .or_insert_with(|| Arc::new(Mutex::new(())))
            .clone()
    }

    /// Coalesces rapid consecutive reposition requests (e.g., burst queue additions).
    /// Returns `true` if a new reposition should run now, `false` if recently repositioned.
    pub fn claim_reposition_slot(&self, guild_id: u64, force: bool) -> bool {
        let now = Instant::now();
        if !force {
            if let Some(prev) = self.last_reposition.get(&guild_id) {
                if prev.elapsed() < self.reposition_cooldown {
                    return false;
                }
            }
        }
        self.last_reposition.insert(guild_id, now);
        true
    }

    /// Returns `true` if `message_id` matches the authoritative active panel reference
    /// (or if no reference is currently recorded yet, allowing recovery).
    pub fn is_authoritative_message(active: Option<&PanelRef>, message_id: u64) -> bool {
        match active {
            Some(pref) if pref.message_id != 0 => pref.message_id == message_id,
            _ => true,
        }
    }

    /// Tracks at most one periodic progress-update worker per active guild.
    pub fn start_progress_worker(&self, guild_id: u64) -> Option<Arc<AtomicBool>> {
        if self.progress_workers.contains_key(&guild_id) {
            return None;
        }
        let stop = Arc::new(AtomicBool::new(false));
        self.progress_workers.insert(guild_id, stop.clone());
        Some(stop)
    }

    pub fn stop_progress_worker(&self, guild_id: u64) {
        if let Some((_, stop)) = self.progress_workers.remove(&guild_id) {
            stop.store(true, Ordering::Relaxed);
        }
    }

    pub fn remove_progress_worker(&self, guild_id: u64) {
        self.progress_workers.remove(&guild_id);
    }

    pub fn active_progress_workers(&self) -> usize {
        self.progress_workers.len()
    }

    /// Stores authorized recommendation results in the bounded cache.
    pub async fn cache_suggestions(&self, seed_key: String, tracks: Vec<TrackInfo>) {
        self.suggestions.insert(seed_key, tracks).await;
    }

    /// Reads cached suggestions while excluding any track already in `current` or `queue`.
    pub async fn get_filtered_suggestions(
        &self,
        seed_key: &str,
        current: Option<&TrackInfo>,
        queue: &[TrackInfo],
    ) -> Vec<TrackInfo> {
        let Some(cached) = self.suggestions.get(seed_key).await else {
            return Vec::new();
        };
        let mut exclude: HashSet<String> = queue.iter().map(TrackInfo::dedup_key).collect();
        if let Some(c) = current {
            exclude.insert(c.dedup_key());
        }
        cached
            .into_iter()
            .filter(|t| !exclude.contains(&t.dedup_key()))
            .take(10)
            .collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use chrono::Utc;
    use ripple_types::TrackSource;

    fn mk_track(id: &str, title: &str) -> TrackInfo {
        TrackInfo {
            entry_id: format!("e-{id}"),
            encoded: format!("enc-{id}"),
            identifier: id.to_owned(),
            title: title.to_owned(),
            author: "Artist".to_owned(),
            length_ms: 180_000,
            is_stream: false,
            is_seekable: true,
            uri: Some("https://example.com/t".to_owned()),
            artwork_url: None,
            source: TrackSource::Youtube,
            requester_id: "1".to_owned(),
            requester_name: "User".to_owned(),
            added_at: Utc::now(),
        }
    }

    #[test]
    fn channel_fallback_order_is_music_then_vc_then_command() {
        assert_eq!(
            resolve_panel_channel(Some(10), Some(20), Some(30)),
            Some(10)
        );
        assert_eq!(resolve_panel_channel(None, Some(20), Some(30)), Some(20));
        assert_eq!(resolve_panel_channel(None, None, Some(30)), Some(30));
        assert_eq!(resolve_panel_channel(Some(0), None, Some(30)), Some(30));
        assert_eq!(resolve_panel_channel(None, None, None), None);
    }

    #[test]
    fn stale_panel_message_is_rejected() {
        let active = PanelRef {
            channel_id: 100,
            message_id: 555,
            revision: 3,
            enabled: true,
            auto_reposition: true,
        };
        assert!(PanelCoordinator::is_authoritative_message(
            Some(&active),
            555
        ));
        assert!(!PanelCoordinator::is_authoritative_message(
            Some(&active),
            444
        ));
        assert!(PanelCoordinator::is_authoritative_message(None, 444));
    }

    #[test]
    fn reposition_coalescing_and_single_progress_worker() {
        let coord = PanelCoordinator::new();
        assert!(coord.claim_reposition_slot(1, false));
        // Immediate second reposition is coalesced
        assert!(!coord.claim_reposition_slot(1, false));
        // Explicit force bypasses cooldown
        assert!(coord.claim_reposition_slot(1, true));

        let stop = coord.start_progress_worker(1).expect("first worker");
        assert!(coord.start_progress_worker(1).is_none());
        coord.stop_progress_worker(1);
        assert!(stop.load(Ordering::Relaxed));
        assert!(coord.start_progress_worker(1).is_some());
    }

    #[tokio::test]
    async fn suggestions_exclude_duplicates_already_in_queue() {
        let coord = PanelCoordinator::new();
        let cur = mk_track("a", "Song A");
        let queued = vec![mk_track("b", "Song B")];
        coord
            .cache_suggestions(
                "seed:a".to_owned(),
                vec![
                    mk_track("a", "Song A"),
                    mk_track("b", "Song B"),
                    mk_track("c", "Song C"),
                ],
            )
            .await;

        let filtered = coord
            .get_filtered_suggestions("seed:a", Some(&cur), &queued)
            .await;
        assert_eq!(filtered.len(), 1);
        assert_eq!(filtered[0].identifier, "c");
    }
}
