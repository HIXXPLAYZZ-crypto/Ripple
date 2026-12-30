//! Centralized, strongly typed premium feature registry, access levels,
//! entitlement states, authorization decisions, and DTOs.
//!
//! Single source of truth for all Free and Premium feature definitions across
//! commands, components, API routes, WebSockets, scheduled tasks, and workers.

use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};
use utoipa::ToSchema;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "snake_case")]
pub enum AccessLevel {
    Free,
    Premium,
    BotOwner,
}

impl AccessLevel {
    pub const fn label(self) -> &'static str {
        match self {
            Self::Free => "Free",
            Self::Premium => "Premium",
            Self::BotOwner => "Bot Owner",
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "snake_case")]
pub enum EntitlementTier {
    Free,
    Premium,
}

impl EntitlementTier {
    pub const fn label(self) -> &'static str {
        match self {
            Self::Free => "Free",
            Self::Premium => "Premium",
        }
    }

    pub fn from_db(raw: &str) -> Self {
        match raw.trim().to_ascii_lowercase().as_str() {
            "premium" => Self::Premium,
            _ => Self::Free,
        }
    }

    pub const fn as_db(self) -> &'static str {
        match self {
            Self::Free => "free",
            Self::Premium => "premium",
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "snake_case")]
pub enum EntitlementStatus {
    Active,
    Expired,
    Suspended,
    Revoked,
    Lifetime,
}

impl EntitlementStatus {
    pub fn from_db(raw: &str) -> Self {
        match raw.trim().to_ascii_lowercase().as_str() {
            "active" => Self::Active,
            "expired" => Self::Expired,
            "suspended" => Self::Suspended,
            "revoked" => Self::Revoked,
            "lifetime" => Self::Lifetime,
            _ => Self::Expired,
        }
    }

    pub const fn as_db(self) -> &'static str {
        match self {
            Self::Active => "active",
            Self::Expired => "expired",
            Self::Suspended => "suspended",
            Self::Revoked => "revoked",
            Self::Lifetime => "lifetime",
        }
    }

    pub const fn grants_access(self) -> bool {
        matches!(self, Self::Active | Self::Lifetime)
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "snake_case")]
pub enum FeatureCategory {
    Core,
    Customization,
    AdvancedSecurity,
    BackupRecovery,
    DiagnosticsAnalytics,
    Automation,
}

impl FeatureCategory {
    pub const fn label(self) -> &'static str {
        match self {
            Self::Core => "Core",
            Self::Customization => "Customization",
            Self::AdvancedSecurity => "Advanced Security",
            Self::BackupRecovery => "Backup & Recovery",
            Self::DiagnosticsAnalytics => "Diagnostics & Analytics",
            Self::Automation => "Automation",
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "snake_case")]
pub enum FeatureAvailability {
    /// Fully implemented in this repository and actively enforced.
    Available,
    /// Registered for future implementation; must never be advertised as active.
    Planned,
}

/// Execution context for feature authorization checks.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "snake_case")]
pub enum ExecutionContext {
    Slash,
    Prefix,
    Component,
    Modal,
    Api,
    WebSocket,
    /// Persistent guild-wide background automation requires an active guild entitlement
    /// (or explicit complimentary entitlement) even when configured by a bot owner.
    ScheduledTask,
    Automation,
    Worker,
    InternalService,
}

impl ExecutionContext {
    pub const fn is_persistent_guild_automation(self) -> bool {
        matches!(self, Self::ScheduledTask | Self::Automation | Self::Worker)
    }

    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Slash => "slash",
            Self::Prefix => "prefix",
            Self::Component => "component",
            Self::Modal => "modal",
            Self::Api => "api",
            Self::WebSocket => "websocket",
            Self::ScheduledTask => "scheduled_task",
            Self::Automation => "automation",
            Self::Worker => "worker",
            Self::InternalService => "internal_service",
        }
    }
}

/// Exhaustive strongly typed feature identifiers for both Free and Premium tiers.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "snake_case")]
pub enum FeatureId {
    // ===== FREE (15 baseline + Ripple core) =====
    CoreAntiNuke,
    CoreAntiRaid,
    BasicAutomod,
    BasicModeration,
    WhitelistManagement,
    BasicVerification,
    BasicEmergencyLockdown,
    StandardSecurityAlerts,
    StandardLogging,
    BasicPingDiagnostics,
    StandardWelcomeFarewell,
    SingleServerBackup,
    BasicCustomCommands,
    SevenDayLogRetention,
    StandardDashboardAccess,
    CoreMusicPlayback,

    // ===== PREMIUM: Customization (7) =====
    CustomBotAvatar,
    CustomBotBanner,
    CustomBotBio,
    BotProfileCustomizationPanel,
    CustomEmbedBranding,
    CustomWelcomeFarewellCards,
    CustomDashboardThemes,

    // ===== PREMIUM: Advanced Security (10) =====
    ConfigurableAntiNukeThresholds,
    PerUserSecurityPolicies,
    PerRoleSecurityPolicies,
    AdvancedRaidDetectionRules,
    AutomatedSecurityEscalation,
    AdvancedLockdownAutomation,
    AdvancedVerificationWorkflows,
    DetailedIncidentTimelines,
    AdvancedNotificationRouting,
    ScheduledSecurityHealthChecks,

    // ===== PREMIUM: Backup & Recovery (5) =====
    AdditionalBackupSlots,
    AutomaticScheduledBackups,
    BackupVersionHistory,
    AdvancedSelectiveRestoration,
    RestorationPreviewsReports,

    // ===== PREMIUM: Diagnostics & Analytics (9) =====
    AdvancedLivePingMonitoring,
    PersistentPingMonitorPanels,
    HistoricalLatencyCharts,
    DetailedPerformanceStats,
    SecurityAnalytics,
    ResponseTimeAnalytics,
    ScheduledSecurityReports,
    CsvJsonExports,
    ExtendedLogRetention,

    // ===== PREMIUM: Automation (6) =====
    AdditionalCustomCommands,
    ConditionalAutomationRules,
    ScheduledAutomationTasks,
    CustomModerationWorkflows,
    CustomNotificationTemplates,
    AdvancedLoggingFilters,
}

impl FeatureId {
    pub const fn key(self) -> &'static str {
        match self {
            // Free
            Self::CoreAntiNuke => "core_anti_nuke",
            Self::CoreAntiRaid => "core_anti_raid",
            Self::BasicAutomod => "basic_automod",
            Self::BasicModeration => "basic_moderation",
            Self::WhitelistManagement => "whitelist_management",
            Self::BasicVerification => "basic_verification",
            Self::BasicEmergencyLockdown => "basic_emergency_lockdown",
            Self::StandardSecurityAlerts => "standard_security_alerts",
            Self::StandardLogging => "standard_logging",
            Self::BasicPingDiagnostics => "basic_ping_diagnostics",
            Self::StandardWelcomeFarewell => "standard_welcome_farewell",
            Self::SingleServerBackup => "single_server_backup",
            Self::BasicCustomCommands => "basic_custom_commands",
            Self::SevenDayLogRetention => "seven_day_log_retention",
            Self::StandardDashboardAccess => "standard_dashboard_access",
            Self::CoreMusicPlayback => "core_music_playback",
            // Customization
            Self::CustomBotAvatar => "custom_bot_avatar",
            Self::CustomBotBanner => "custom_bot_banner",
            Self::CustomBotBio => "custom_bot_bio",
            Self::BotProfileCustomizationPanel => "bot_profile_customization_panel",
            Self::CustomEmbedBranding => "custom_embed_branding",
            Self::CustomWelcomeFarewellCards => "custom_welcome_farewell_cards",
            Self::CustomDashboardThemes => "custom_dashboard_themes",
            // Advanced Security
            Self::ConfigurableAntiNukeThresholds => "configurable_anti_nuke_thresholds",
            Self::PerUserSecurityPolicies => "per_user_security_policies",
            Self::PerRoleSecurityPolicies => "per_role_security_policies",
            Self::AdvancedRaidDetectionRules => "advanced_raid_detection_rules",
            Self::AutomatedSecurityEscalation => "automated_security_escalation",
            Self::AdvancedLockdownAutomation => "advanced_lockdown_automation",
            Self::AdvancedVerificationWorkflows => "advanced_verification_workflows",
            Self::DetailedIncidentTimelines => "detailed_incident_timelines",
            Self::AdvancedNotificationRouting => "advanced_notification_routing",
            Self::ScheduledSecurityHealthChecks => "scheduled_security_health_checks",
            // Backup & Recovery
            Self::AdditionalBackupSlots => "additional_backup_slots",
            Self::AutomaticScheduledBackups => "automatic_scheduled_backups",
            Self::BackupVersionHistory => "backup_version_history",
            Self::AdvancedSelectiveRestoration => "advanced_selective_restoration",
            Self::RestorationPreviewsReports => "restoration_previews_reports",
            // Diagnostics & Analytics
            Self::AdvancedLivePingMonitoring => "advanced_live_ping_monitoring",
            Self::PersistentPingMonitorPanels => "persistent_ping_monitor_panels",
            Self::HistoricalLatencyCharts => "historical_latency_charts",
            Self::DetailedPerformanceStats => "detailed_performance_stats",
            Self::SecurityAnalytics => "security_analytics",
            Self::ResponseTimeAnalytics => "response_time_analytics",
            Self::ScheduledSecurityReports => "scheduled_security_reports",
            Self::CsvJsonExports => "csv_json_exports",
            Self::ExtendedLogRetention => "extended_log_retention",
            // Automation
            Self::AdditionalCustomCommands => "additional_custom_commands",
            Self::ConditionalAutomationRules => "conditional_automation_rules",
            Self::ScheduledAutomationTasks => "scheduled_automation_tasks",
            Self::CustomModerationWorkflows => "custom_moderation_workflows",
            Self::CustomNotificationTemplates => "custom_notification_templates",
            Self::AdvancedLoggingFilters => "advanced_logging_filters",
        }
    }

    pub fn from_key(key: &str) -> Option<Self> {
        let lower = key.trim().to_ascii_lowercase();
        FEATURE_REGISTRY
            .iter()
            .find(|def| def.id.key() == lower)
            .map(|def| def.id)
    }

    /// Constant-time slice lookup into the authoritative `FEATURE_REGISTRY`.
    pub fn definition(self) -> &'static FeatureDefinition {
        FEATURE_REGISTRY
            .iter()
            .find(|def| def.id == self)
            .unwrap_or(&FEATURE_REGISTRY[0])
    }
}

/// Complete declarative metadata for a single feature.
#[derive(Clone, Debug, Serialize)]
pub struct FeatureDefinition {
    pub id: FeatureId,
    pub display_name: &'static str,
    pub description: &'static str,
    pub category: FeatureCategory,
    pub required_tier: EntitlementTier,
    /// `None` means unlimited (or boolean flag feature).
    pub free_limit: Option<u64>,
    /// `None` means unlimited (or boolean flag feature).
    pub premium_limit: Option<u64>,
    pub owner_bypass_eligible: bool,
    pub availability: FeatureAvailability,
}

impl FeatureDefinition {
    pub fn to_dto(&self) -> FeatureDefinitionDto {
        FeatureDefinitionDto {
            id: self.id.key().to_owned(),
            display_name: self.display_name.to_owned(),
            description: self.description.to_owned(),
            category: self.category,
            required_tier: self.required_tier,
            free_limit: self.free_limit,
            premium_limit: self.premium_limit,
            owner_bypass_eligible: self.owner_bypass_eligible,
            availability: self.availability,
        }
    }
}

/// Serializable DTO for API responses & future external management bots.
#[derive(Clone, Debug, Serialize, Deserialize, ToSchema)]
pub struct FeatureDefinitionDto {
    pub id: String,
    pub display_name: String,
    pub description: String,
    pub category: FeatureCategory,
    pub required_tier: EntitlementTier,
    pub free_limit: Option<u64>,
    pub premium_limit: Option<u64>,
    pub owner_bypass_eligible: bool,
    pub availability: FeatureAvailability,
}

macro_rules! feat {
    (
        $id:expr, $name:expr, $desc:expr, $cat:expr, $tier:expr,
        $free:expr, $prem:expr, $bypass:expr, $avail:expr $(,)?
    ) => {
        FeatureDefinition {
            id: $id,
            display_name: $name,
            description: $desc,
            category: $cat,
            required_tier: $tier,
            free_limit: $free,
            premium_limit: $prem,
            owner_bypass_eligible: $bypass,
            availability: $avail,
        }
    };
}

/// Single authoritative feature registry for the entire ecosystem.
/// Features not implemented in this Ripple music repository are marked `Planned`
/// so they are never advertised or presented as active functionality.
pub const FEATURE_REGISTRY: &[FeatureDefinition] = &[
    // ==================== FREE (16) ====================
    feat!(
        FeatureId::CoreAntiNuke,
        "Core Anti-Nuke Protection",
        "Baseline anti-nuke protection rules.",
        FeatureCategory::Core,
        EntitlementTier::Free,
        None,
        None,
        true,
        FeatureAvailability::Planned
    ),
    feat!(
        FeatureId::CoreAntiRaid,
        "Core Anti-Raid Protection",
        "Baseline anti-raid protection rules.",
        FeatureCategory::Core,
        EntitlementTier::Free,
        None,
        None,
        true,
        FeatureAvailability::Planned
    ),
    feat!(
        FeatureId::BasicAutomod,
        "Basic AutoMod",
        "Baseline automated moderation filters.",
        FeatureCategory::Core,
        EntitlementTier::Free,
        None,
        None,
        true,
        FeatureAvailability::Planned
    ),
    feat!(
        FeatureId::BasicModeration,
        "Basic Moderation",
        "Core moderation commands.",
        FeatureCategory::Core,
        EntitlementTier::Free,
        None,
        None,
        true,
        FeatureAvailability::Planned
    ),
    feat!(
        FeatureId::WhitelistManagement,
        "Whitelist Management",
        "Trusted user and role whitelist management.",
        FeatureCategory::Core,
        EntitlementTier::Free,
        None,
        None,
        true,
        FeatureAvailability::Planned
    ),
    feat!(
        FeatureId::BasicVerification,
        "Basic Verification",
        "Standard member verification flow.",
        FeatureCategory::Core,
        EntitlementTier::Free,
        None,
        None,
        true,
        FeatureAvailability::Planned
    ),
    feat!(
        FeatureId::BasicEmergencyLockdown,
        "Basic Emergency Lockdown",
        "Manual emergency channel/server lockdown.",
        FeatureCategory::Core,
        EntitlementTier::Free,
        None,
        None,
        true,
        FeatureAvailability::Planned
    ),
    feat!(
        FeatureId::StandardSecurityAlerts,
        "Standard Security Alerts",
        "Standard operational and alert notifications.",
        FeatureCategory::Core,
        EntitlementTier::Free,
        None,
        None,
        true,
        FeatureAvailability::Planned
    ),
    feat!(
        FeatureId::StandardLogging,
        "Standard Logging",
        "Standard audit logging of guild commands and API changes.",
        FeatureCategory::Core,
        EntitlementTier::Free,
        Some(7),
        Some(90),
        true,
        FeatureAvailability::Available
    ),
    feat!(
        FeatureId::BasicPingDiagnostics,
        "Basic Ping Diagnostics",
        "Baseline latency and health checks via /ping and /health.",
        FeatureCategory::Core,
        EntitlementTier::Free,
        None,
        None,
        true,
        FeatureAvailability::Available
    ),
    feat!(
        FeatureId::StandardWelcomeFarewell,
        "Standard Welcome & Farewell",
        "Standard welcome and farewell text messages.",
        FeatureCategory::Core,
        EntitlementTier::Free,
        None,
        None,
        true,
        FeatureAvailability::Planned
    ),
    feat!(
        FeatureId::SingleServerBackup,
        "Server Backup (1 Slot)",
        "Single manual server backup slot.",
        FeatureCategory::Core,
        EntitlementTier::Free,
        Some(1),
        Some(15),
        true,
        FeatureAvailability::Planned
    ),
    feat!(
        FeatureId::BasicCustomCommands,
        "Custom Commands (5 Slots)",
        "Up to 5 custom server commands on Free.",
        FeatureCategory::Core,
        EntitlementTier::Free,
        Some(5),
        Some(50),
        true,
        FeatureAvailability::Planned
    ),
    feat!(
        FeatureId::SevenDayLogRetention,
        "7-Day Log Retention",
        "Baseline 7-day retention window for guild audit logs.",
        FeatureCategory::Core,
        EntitlementTier::Free,
        Some(7),
        Some(90),
        true,
        FeatureAvailability::Available
    ),
    feat!(
        FeatureId::StandardDashboardAccess,
        "Standard Dashboard Access",
        "Standard web dashboard, settings, library, and player access.",
        FeatureCategory::Core,
        EntitlementTier::Free,
        None,
        None,
        true,
        FeatureAvailability::Available
    ),
    feat!(
        FeatureId::CoreMusicPlayback,
        "Core Music Playback",
        "Full baseline playback, queue, filters, playlists, and 3x5 control panel.",
        FeatureCategory::Core,
        EntitlementTier::Free,
        None,
        None,
        true,
        FeatureAvailability::Available
    ),
    // ==================== PREMIUM: CUSTOMIZATION (7) ====================
    feat!(
        FeatureId::CustomBotAvatar,
        "Custom Bot Avatar",
        "Per-server customized bot avatar.",
        FeatureCategory::Customization,
        EntitlementTier::Premium,
        Some(0),
        Some(1),
        true,
        FeatureAvailability::Planned
    ),
    feat!(
        FeatureId::CustomBotBanner,
        "Custom Bot Banner",
        "Per-server customized bot profile banner.",
        FeatureCategory::Customization,
        EntitlementTier::Premium,
        Some(0),
        Some(1),
        true,
        FeatureAvailability::Planned
    ),
    feat!(
        FeatureId::CustomBotBio,
        "Custom Bot Bio",
        "Per-server customized bot bio.",
        FeatureCategory::Customization,
        EntitlementTier::Premium,
        Some(0),
        Some(1),
        true,
        FeatureAvailability::Planned
    ),
    feat!(
        FeatureId::BotProfileCustomizationPanel,
        "Bot Profile Customization Panel",
        "Interactive panel for per-server bot branding.",
        FeatureCategory::Customization,
        EntitlementTier::Premium,
        Some(0),
        Some(1),
        true,
        FeatureAvailability::Planned
    ),
    feat!(
        FeatureId::CustomEmbedBranding,
        "Custom Embed Branding",
        "Custom brand colors, footers, and icons on embeds.",
        FeatureCategory::Customization,
        EntitlementTier::Premium,
        Some(0),
        Some(1),
        true,
        FeatureAvailability::Planned
    ),
    feat!(
        FeatureId::CustomWelcomeFarewellCards,
        "Custom Welcome & Farewell Cards",
        "Rendered welcome and farewell image cards.",
        FeatureCategory::Customization,
        EntitlementTier::Premium,
        Some(0),
        Some(1),
        true,
        FeatureAvailability::Planned
    ),
    feat!(
        FeatureId::CustomDashboardThemes,
        "Custom Dashboard Themes",
        "Server-specific custom dashboard visual themes.",
        FeatureCategory::Customization,
        EntitlementTier::Premium,
        Some(0),
        Some(1),
        true,
        FeatureAvailability::Planned
    ),
    // ==================== PREMIUM: ADVANCED SECURITY (10) ====================
    feat!(
        FeatureId::ConfigurableAntiNukeThresholds,
        "Configurable Anti-Nuke Thresholds",
        "Custom anti-nuke action thresholds and windows.",
        FeatureCategory::AdvancedSecurity,
        EntitlementTier::Premium,
        Some(0),
        None,
        true,
        FeatureAvailability::Planned
    ),
    feat!(
        FeatureId::PerUserSecurityPolicies,
        "Per-User Security Policies",
        "Fine-grained security overrides per user.",
        FeatureCategory::AdvancedSecurity,
        EntitlementTier::Premium,
        Some(0),
        None,
        true,
        FeatureAvailability::Planned
    ),
    feat!(
        FeatureId::PerRoleSecurityPolicies,
        "Per-Role Security Policies",
        "Fine-grained security overrides per role.",
        FeatureCategory::AdvancedSecurity,
        EntitlementTier::Premium,
        Some(0),
        None,
        true,
        FeatureAvailability::Planned
    ),
    feat!(
        FeatureId::AdvancedRaidDetectionRules,
        "Advanced Raid Detection Rules",
        "Behavioral and velocity raid detection rules.",
        FeatureCategory::AdvancedSecurity,
        EntitlementTier::Premium,
        Some(0),
        None,
        true,
        FeatureAvailability::Planned
    ),
    feat!(
        FeatureId::AutomatedSecurityEscalation,
        "Automated Security Escalation",
        "Automatic escalation ladders for repeat threats.",
        FeatureCategory::AdvancedSecurity,
        EntitlementTier::Premium,
        Some(0),
        None,
        true,
        FeatureAvailability::Planned
    ),
    feat!(
        FeatureId::AdvancedLockdownAutomation,
        "Advanced Lockdown Automation",
        "Automated lockdown triggers and recovery.",
        FeatureCategory::AdvancedSecurity,
        EntitlementTier::Premium,
        Some(0),
        None,
        true,
        FeatureAvailability::Planned
    ),
    feat!(
        FeatureId::AdvancedVerificationWorkflows,
        "Advanced Verification Workflows",
        "Multi-step verification gates and risk scoring.",
        FeatureCategory::AdvancedSecurity,
        EntitlementTier::Premium,
        Some(0),
        None,
        true,
        FeatureAvailability::Planned
    ),
    feat!(
        FeatureId::DetailedIncidentTimelines,
        "Detailed Incident Timelines",
        "Chronological cross-event incident timelines.",
        FeatureCategory::AdvancedSecurity,
        EntitlementTier::Premium,
        Some(0),
        None,
        true,
        FeatureAvailability::Planned
    ),
    feat!(
        FeatureId::AdvancedNotificationRouting,
        "Advanced Notification Routing",
        "Rule-based alert routing across channels and webhooks.",
        FeatureCategory::AdvancedSecurity,
        EntitlementTier::Premium,
        Some(0),
        None,
        true,
        FeatureAvailability::Planned
    ),
    feat!(
        FeatureId::ScheduledSecurityHealthChecks,
        "Scheduled Security Health Checks",
        "Periodic automated guild permission and posture checks.",
        FeatureCategory::AdvancedSecurity,
        EntitlementTier::Premium,
        Some(0),
        None,
        true,
        FeatureAvailability::Planned
    ),
    // ==================== PREMIUM: BACKUP & RECOVERY (5) ====================
    feat!(
        FeatureId::AdditionalBackupSlots,
        "Additional Backup Slots",
        "Expanded server backup storage (up to 15 slots).",
        FeatureCategory::BackupRecovery,
        EntitlementTier::Premium,
        Some(1),
        Some(15),
        true,
        FeatureAvailability::Planned
    ),
    feat!(
        FeatureId::AutomaticScheduledBackups,
        "Automatic Scheduled Backups",
        "Automated periodic server backup snapshots.",
        FeatureCategory::BackupRecovery,
        EntitlementTier::Premium,
        Some(0),
        None,
        true,
        FeatureAvailability::Planned
    ),
    feat!(
        FeatureId::BackupVersionHistory,
        "Backup Version History",
        "Historical revision browsing for backups.",
        FeatureCategory::BackupRecovery,
        EntitlementTier::Premium,
        Some(0),
        None,
        true,
        FeatureAvailability::Planned
    ),
    feat!(
        FeatureId::AdvancedSelectiveRestoration,
        "Advanced Selective Restoration",
        "Granular restore by roles, channels, or settings.",
        FeatureCategory::BackupRecovery,
        EntitlementTier::Premium,
        Some(0),
        None,
        true,
        FeatureAvailability::Planned
    ),
    feat!(
        FeatureId::RestorationPreviewsReports,
        "Restoration Previews & Reports",
        "Dry-run diff previews and post-restore audit reports.",
        FeatureCategory::BackupRecovery,
        EntitlementTier::Premium,
        Some(0),
        None,
        true,
        FeatureAvailability::Planned
    ),
    // ==================== PREMIUM: DIAGNOSTICS & ANALYTICS (9) ====================
    feat!(
        FeatureId::AdvancedLivePingMonitoring,
        "Advanced Live Ping Monitoring",
        "Extended live monitoring and real-time node/gateway latency telemetry.",
        FeatureCategory::DiagnosticsAnalytics,
        EntitlementTier::Premium,
        Some(0),
        None,
        true,
        FeatureAvailability::Available
    ),
    feat!(
        FeatureId::PersistentPingMonitorPanels,
        "Persistent Ping Monitor Panels",
        "Auto-updating persistent Discord latency panels.",
        FeatureCategory::DiagnosticsAnalytics,
        EntitlementTier::Premium,
        Some(0),
        None,
        true,
        FeatureAvailability::Planned
    ),
    feat!(
        FeatureId::HistoricalLatencyCharts,
        "Historical Latency Charts",
        "Time-series latency visualization and history.",
        FeatureCategory::DiagnosticsAnalytics,
        EntitlementTier::Premium,
        Some(0),
        None,
        true,
        FeatureAvailability::Planned
    ),
    feat!(
        FeatureId::DetailedPerformanceStats,
        "Detailed Performance Stats",
        "Extended system, cache, queue, and node diagnostics.",
        FeatureCategory::DiagnosticsAnalytics,
        EntitlementTier::Premium,
        Some(0),
        None,
        true,
        FeatureAvailability::Available
    ),
    feat!(
        FeatureId::SecurityAnalytics,
        "Security Analytics",
        "Aggregated security event trends and breakdowns.",
        FeatureCategory::DiagnosticsAnalytics,
        EntitlementTier::Premium,
        Some(0),
        None,
        true,
        FeatureAvailability::Planned
    ),
    feat!(
        FeatureId::ResponseTimeAnalytics,
        "Response-Time Analytics",
        "Command and protection response-time percentiles.",
        FeatureCategory::DiagnosticsAnalytics,
        EntitlementTier::Premium,
        Some(0),
        None,
        true,
        FeatureAvailability::Planned
    ),
    feat!(
        FeatureId::ScheduledSecurityReports,
        "Scheduled Security Reports",
        "Automated recurring security digest reports.",
        FeatureCategory::DiagnosticsAnalytics,
        EntitlementTier::Premium,
        Some(0),
        None,
        true,
        FeatureAvailability::Planned
    ),
    feat!(
        FeatureId::CsvJsonExports,
        "CSV & JSON Exports",
        "Exportable audit logs and analytics in CSV/JSON.",
        FeatureCategory::DiagnosticsAnalytics,
        EntitlementTier::Premium,
        Some(0),
        None,
        true,
        FeatureAvailability::Planned
    ),
    feat!(
        FeatureId::ExtendedLogRetention,
        "Extended Log Retention (90 Days)",
        "Retain and query guild audit logs for up to 90 days (vs 7 days on Free).",
        FeatureCategory::DiagnosticsAnalytics,
        EntitlementTier::Premium,
        Some(7),
        Some(90),
        true,
        FeatureAvailability::Available
    ),
    // ==================== PREMIUM: AUTOMATION (6) ====================
    feat!(
        FeatureId::AdditionalCustomCommands,
        "Additional Custom Commands",
        "Up to 50 custom commands per server (vs 5 on Free).",
        FeatureCategory::Automation,
        EntitlementTier::Premium,
        Some(5),
        Some(50),
        true,
        FeatureAvailability::Planned
    ),
    feat!(
        FeatureId::ConditionalAutomationRules,
        "Conditional Automation Rules",
        "Event-driven if/then automation pipelines.",
        FeatureCategory::Automation,
        EntitlementTier::Premium,
        Some(0),
        None,
        true,
        FeatureAvailability::Planned
    ),
    feat!(
        FeatureId::ScheduledAutomationTasks,
        "Scheduled Automation Tasks",
        "Recurring cron-style guild automation jobs.",
        FeatureCategory::Automation,
        EntitlementTier::Premium,
        Some(0),
        None,
        true,
        FeatureAvailability::Planned
    ),
    feat!(
        FeatureId::CustomModerationWorkflows,
        "Custom Moderation Workflows",
        "Multi-step customizable moderation playbooks.",
        FeatureCategory::Automation,
        EntitlementTier::Premium,
        Some(0),
        None,
        true,
        FeatureAvailability::Planned
    ),
    feat!(
        FeatureId::CustomNotificationTemplates,
        "Custom Notification Templates",
        "Templated alerts and announcement formatting.",
        FeatureCategory::Automation,
        EntitlementTier::Premium,
        Some(0),
        None,
        true,
        FeatureAvailability::Planned
    ),
    feat!(
        FeatureId::AdvancedLoggingFilters,
        "Advanced Logging Filters",
        "Granular include/exclude filters for audit streams.",
        FeatureCategory::Automation,
        EntitlementTier::Premium,
        Some(0),
        None,
        true,
        FeatureAvailability::Planned
    ),
];

/// Returns only features that are actually implemented in this repository.
pub fn available_features() -> Vec<&'static FeatureDefinition> {
    FEATURE_REGISTRY
        .iter()
        .filter(|f| f.availability == FeatureAvailability::Available)
        .collect()
}

/// Returns only implemented Premium features (safe to display in upgrade embeds).
pub fn available_premium_features() -> Vec<&'static FeatureDefinition> {
    FEATURE_REGISTRY
        .iter()
        .filter(|f| {
            f.availability == FeatureAvailability::Available
                && f.required_tier == EntitlementTier::Premium
        })
        .collect()
}

/// Typed authorization outcome returned by `authorize_feature(...)`.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
#[serde(tag = "status", rename_all = "snake_case")]
pub enum AccessDecision {
    Allowed {
        feature: FeatureId,
        access_level: AccessLevel,
        owner_bypass: bool,
        effective_limit: Option<u64>,
        reason: String,
    },
    Denied {
        feature: FeatureId,
        feature_name: String,
        required_plan: EntitlementTier,
        current_plan: EntitlementTier,
        denial_kind: DenialKind,
        reason: String,
    },
}

impl AccessDecision {
    pub const fn is_allowed(&self) -> bool {
        matches!(self, Self::Allowed { .. })
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "snake_case")]
pub enum DenialKind {
    PremiumRequired,
    QuotaExceeded,
    FeatureUnavailable,
    SecurityDenied,
    GuildEntitlementRequired,
    EntitlementUnavailable,
}

#[derive(Clone, Debug, Serialize, Deserialize, ToSchema)]
pub struct GuildPremiumEntitlementDto {
    pub guild_id: String,
    pub tier: EntitlementTier,
    pub status: EntitlementStatus,
    pub started_at: DateTime<Utc>,
    pub expires_at: Option<DateTime<Utc>>,
    pub source: String,
    pub granted_by: String,
    pub revision: i64,
    pub is_actively_entitled: bool,
    pub created_at: DateTime<Utc>,
    pub updated_at: DateTime<Utc>,
}

impl GuildPremiumEntitlementDto {
    pub fn free_default(guild_id: impl Into<String>) -> Self {
        let now = Utc::now();
        Self {
            guild_id: guild_id.into(),
            tier: EntitlementTier::Free,
            status: EntitlementStatus::Active,
            started_at: now,
            expires_at: None,
            source: "default".to_owned(),
            granted_by: "system".to_owned(),
            revision: 0,
            is_actively_entitled: false,
            created_at: now,
            updated_at: now,
        }
    }

    /// Checks whether this entitlement currently grants active Premium access at `now`.
    pub fn is_premium_active_at(&self, now: DateTime<Utc>) -> bool {
        if self.tier != EntitlementTier::Premium {
            return false;
        }
        match self.status {
            EntitlementStatus::Lifetime => true,
            EntitlementStatus::Active => match self.expires_at {
                Some(exp) => exp > now,
                None => true,
            },
            EntitlementStatus::Expired
            | EntitlementStatus::Suspended
            | EntitlementStatus::Revoked => false,
        }
    }
}

#[derive(Clone, Debug, Serialize, Deserialize, ToSchema)]
pub struct AuthorizedBotOwnerDto {
    pub user_id: String,
    pub role: String,
    pub granted_by: String,
    pub reason: Option<String>,
    pub active: bool,
    pub revoked_at: Option<DateTime<Utc>>,
    pub created_at: DateTime<Utc>,
    pub updated_at: DateTime<Utc>,
}

#[derive(Clone, Debug, Serialize, Deserialize, ToSchema)]
pub struct PremiumFeatureOverrideDto {
    pub guild_id: String,
    pub feature_id: String,
    pub enabled: bool,
    pub custom_limit: Option<i64>,
    pub reason: Option<String>,
    pub granted_by: String,
    pub expires_at: Option<DateTime<Utc>>,
    pub updated_at: DateTime<Utc>,
}

#[derive(Clone, Debug, Serialize, Deserialize, ToSchema)]
pub struct PremiumAuditLogDto {
    pub id: String,
    pub guild_id: Option<String>,
    pub actor_id: String,
    pub action: String,
    pub feature_id: Option<String>,
    pub target_user_id: Option<String>,
    pub source: String,
    pub reason: Option<String>,
    pub metadata: serde_json::Value,
    pub created_at: DateTime<Utc>,
}

// ===== Internal Service Management Requests (for future management bot) =====

#[derive(Clone, Debug, Serialize, Deserialize, ToSchema)]
pub struct GrantEntitlementRequest {
    pub guild_id: String,
    pub tier: EntitlementTier,
    pub lifetime: Option<bool>,
    pub duration_secs: Option<i64>,
    pub source: String,
    pub granted_by: String,
    pub reason: Option<String>,
}

#[derive(Clone, Debug, Serialize, Deserialize, ToSchema)]
pub struct ExtendEntitlementRequest {
    pub guild_id: String,
    pub additional_secs: i64,
    pub actor_id: String,
    pub reason: Option<String>,
}

#[derive(Clone, Debug, Serialize, Deserialize, ToSchema)]
pub struct EntitlementMutationRequest {
    pub guild_id: String,
    pub actor_id: String,
    pub reason: Option<String>,
}

#[derive(Clone, Debug, Serialize, Deserialize, ToSchema)]
pub struct ManageBotOwnerRequest {
    pub user_id: String,
    pub role: Option<String>,
    pub actor_id: String,
    pub reason: Option<String>,
}

#[derive(Clone, Debug, Serialize, Deserialize, ToSchema)]
pub struct SyncFeatureOverrideRequest {
    pub guild_id: String,
    pub feature_id: String,
    pub enabled: bool,
    pub custom_limit: Option<i64>,
    pub expires_at: Option<DateTime<Utc>>,
    pub actor_id: String,
    pub reason: Option<String>,
}

/// Constants for branded locked-feature panel buttons.
pub const PREMIUM_EXPLORE_BTN_ID: &str = "ripple:v1:premium:explore";
pub const PREMIUM_VIEW_FEATURES_BTN_ID: &str = "ripple:v1:premium:view_features";

/// Free vs Premium audit log retention windows in days.
pub const FREE_LOG_RETENTION_DAYS: i64 = 7;
pub const PREMIUM_LOG_RETENTION_DAYS: i64 = 90;
