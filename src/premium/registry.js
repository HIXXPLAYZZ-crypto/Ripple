/**
 * Centralized, strongly typed premium feature registry.
 * Single source of truth for all 53 Free and Premium feature definitions across
 * commands, components, API routes, WebSockets, scheduled tasks, and workers.
 */

export const AccessLevel = Object.freeze({
  FREE: 'free',
  PREMIUM: 'premium',
  BOT_OWNER: 'bot_owner',
});

export const EntitlementTier = Object.freeze({
  FREE: 'free',
  PREMIUM: 'premium',
});

export function tierLabel(tier) {
  return tier === EntitlementTier.PREMIUM ? 'Premium' : 'Free';
}

export const EntitlementStatus = Object.freeze({
  ACTIVE: 'active',
  EXPIRED: 'expired',
  SUSPENDED: 'suspended',
  REVOKED: 'revoked',
  LIFETIME: 'lifetime',
});

export const FeatureCategory = Object.freeze({
  CORE: 'core',
  CUSTOMIZATION: 'customization',
  ADVANCED_SECURITY: 'advanced_security',
  BACKUP_RECOVERY: 'backup_recovery',
  DIAGNOSTICS_ANALYTICS: 'diagnostics_analytics',
  AUTOMATION: 'automation',
});

export const FeatureAvailability = Object.freeze({
  AVAILABLE: 'available',
  PLANNED: 'planned',
});

export const ExecutionContext = Object.freeze({
  SLASH: 'slash',
  PREFIX: 'prefix',
  COMPONENT: 'component',
  MODAL: 'modal',
  API: 'api',
  WEBSOCKET: 'websocket',
  SCHEDULED_TASK: 'scheduled_task',
  AUTOMATION: 'automation',
  WORKER: 'worker',
  INTERNAL_SERVICE: 'internal_service',
});

export function isPersistentGuildAutomation(execCtx) {
  return (
    execCtx === ExecutionContext.SCHEDULED_TASK ||
    execCtx === ExecutionContext.AUTOMATION ||
    execCtx === ExecutionContext.WORKER
  );
}

export const DenialKind = Object.freeze({
  PREMIUM_REQUIRED: 'premium_required',
  QUOTA_EXCEEDED: 'quota_exceeded',
  FEATURE_UNAVAILABLE: 'feature_unavailable',
  SECURITY_DENIED: 'security_denied',
  GUILD_ENTITLEMENT_REQUIRED: 'guild_entitlement_required',
  ENTITLEMENT_UNAVAILABLE: 'entitlement_unavailable',
});

export const PREMIUM_EXPLORE_BTN_ID = 'ripple:v1:premium:explore';
export const PREMIUM_VIEW_FEATURES_BTN_ID = 'ripple:v1:premium:view_features';

export const FREE_LOG_RETENTION_DAYS = 7;
export const PREMIUM_LOG_RETENTION_DAYS = 90;

export const FeatureId = Object.freeze({
  // Free (16)
  CORE_ANTI_NUKE: 'core_anti_nuke',
  CORE_ANTI_RAID: 'core_anti_raid',
  BASIC_AUTOMOD: 'basic_automod',
  BASIC_MODERATION: 'basic_moderation',
  WHITELIST_MANAGEMENT: 'whitelist_management',
  BASIC_VERIFICATION: 'basic_verification',
  BASIC_EMERGENCY_LOCKDOWN: 'basic_emergency_lockdown',
  STANDARD_SECURITY_ALERTS: 'standard_security_alerts',
  STANDARD_LOGGING: 'standard_logging',
  BASIC_PING_DIAGNOSTICS: 'basic_ping_diagnostics',
  STANDARD_WELCOME_FAREWELL: 'standard_welcome_farewell',
  SINGLE_SERVER_BACKUP: 'single_server_backup',
  BASIC_CUSTOM_COMMANDS: 'basic_custom_commands',
  SEVEN_DAY_LOG_RETENTION: 'seven_day_log_retention',
  STANDARD_DASHBOARD_ACCESS: 'standard_dashboard_access',
  CORE_MUSIC_PLAYBACK: 'core_music_playback',
  // Premium: Customization (7)
  CUSTOM_BOT_AVATAR: 'custom_bot_avatar',
  CUSTOM_BOT_BANNER: 'custom_bot_banner',
  CUSTOM_BOT_BIO: 'custom_bot_bio',
  BOT_PROFILE_CUSTOMIZATION_PANEL: 'bot_profile_customization_panel',
  CUSTOM_EMBED_BRANDING: 'custom_embed_branding',
  CUSTOM_WELCOME_FAREWELL_CARDS: 'custom_welcome_farewell_cards',
  CUSTOM_DASHBOARD_THEMES: 'custom_dashboard_themes',
  // Premium: Advanced Security (10)
  CONFIGURABLE_ANTI_NUKE_THRESHOLDS: 'configurable_anti_nuke_thresholds',
  PER_USER_SECURITY_POLICIES: 'per_user_security_policies',
  PER_ROLE_SECURITY_POLICIES: 'per_role_security_policies',
  ADVANCED_RAID_DETECTION_RULES: 'advanced_raid_detection_rules',
  AUTOMATED_SECURITY_ESCALATION: 'automated_security_escalation',
  ADVANCED_LOCKDOWN_AUTOMATION: 'advanced_lockdown_automation',
  ADVANCED_VERIFICATION_WORKFLOWS: 'advanced_verification_workflows',
  DETAILED_INCIDENT_TIMELINES: 'detailed_incident_timelines',
  ADVANCED_NOTIFICATION_ROUTING: 'advanced_notification_routing',
  SCHEDULED_SECURITY_HEALTH_CHECKS: 'scheduled_security_health_checks',
  // Premium: Backup & Recovery (5)
  ADDITIONAL_BACKUP_SLOTS: 'additional_backup_slots',
  AUTOMATIC_SCHEDULED_BACKUPS: 'automatic_scheduled_backups',
  BACKUP_VERSION_HISTORY: 'backup_version_history',
  ADVANCED_SELECTIVE_RESTORATION: 'advanced_selective_restoration',
  RESTORATION_PREVIEWS_REPORTS: 'restoration_previews_reports',
  // Premium: Diagnostics & Analytics (9)
  ADVANCED_LIVE_PING_MONITORING: 'advanced_live_ping_monitoring',
  PERSISTENT_PING_MONITOR_PANELS: 'persistent_ping_monitor_panels',
  HISTORICAL_LATENCY_CHARTS: 'historical_latency_charts',
  DETAILED_PERFORMANCE_STATS: 'detailed_performance_stats',
  SECURITY_ANALYTICS: 'security_analytics',
  RESPONSE_TIME_ANALYTICS: 'response_time_analytics',
  SCHEDULED_SECURITY_REPORTS: 'scheduled_security_reports',
  CSV_JSON_EXPORTS: 'csv_json_exports',
  EXTENDED_LOG_RETENTION: 'extended_log_retention',
  // Premium: Automation (6)
  ADDITIONAL_CUSTOM_COMMANDS: 'additional_custom_commands',
  CONDITIONAL_AUTOMATION_RULES: 'conditional_automation_rules',
  SCHEDULED_AUTOMATION_TASKS: 'scheduled_automation_tasks',
  CUSTOM_MODERATION_WORKFLOWS: 'custom_moderation_workflows',
  CUSTOM_NOTIFICATION_TEMPLATES: 'custom_notification_templates',
  ADVANCED_LOGGING_FILTERS: 'advanced_logging_filters',
});

function feat(
  id,
  display_name,
  description,
  category,
  required_tier,
  free_limit,
  premium_limit,
  owner_bypass_eligible,
  availability,
) {
  return Object.freeze({
    id,
    display_name,
    description,
    category,
    required_tier,
    free_limit,
    premium_limit,
    owner_bypass_eligible,
    availability,
  });
}

const F = FeatureId;
const C = FeatureCategory;
const T = EntitlementTier;
const A = FeatureAvailability;

/** Single authoritative registry of all 53 features. */
export const FEATURE_REGISTRY = Object.freeze([
  // FREE (16)
  feat(F.CORE_ANTI_NUKE, 'Core Anti-Nuke Protection', 'Baseline anti-nuke protection rules.', C.CORE, T.FREE, null, null, true, A.PLANNED),
  feat(F.CORE_ANTI_RAID, 'Core Anti-Raid Protection', 'Baseline anti-raid protection rules.', C.CORE, T.FREE, null, null, true, A.PLANNED),
  feat(F.BASIC_AUTOMOD, 'Basic AutoMod', 'Baseline automated moderation filters.', C.CORE, T.FREE, null, null, true, A.PLANNED),
  feat(F.BASIC_MODERATION, 'Basic Moderation', 'Core moderation commands.', C.CORE, T.FREE, null, null, true, A.PLANNED),
  feat(F.WHITELIST_MANAGEMENT, 'Whitelist Management', 'Trusted user and role whitelist management.', C.CORE, T.FREE, null, null, true, A.PLANNED),
  feat(F.BASIC_VERIFICATION, 'Basic Verification', 'Standard member verification flow.', C.CORE, T.FREE, null, null, true, A.PLANNED),
  feat(F.BASIC_EMERGENCY_LOCKDOWN, 'Basic Emergency Lockdown', 'Manual emergency channel/server lockdown.', C.CORE, T.FREE, null, null, true, A.PLANNED),
  feat(F.STANDARD_SECURITY_ALERTS, 'Standard Security Alerts', 'Standard operational and alert notifications.', C.CORE, T.FREE, null, null, true, A.PLANNED),
  feat(F.STANDARD_LOGGING, 'Standard Logging', 'Standard audit logging of guild commands and API changes.', C.CORE, T.FREE, 7, 90, true, A.AVAILABLE),
  feat(F.BASIC_PING_DIAGNOSTICS, 'Basic Ping Diagnostics', 'Baseline latency and health checks via /ping and /health.', C.CORE, T.FREE, null, null, true, A.AVAILABLE),
  feat(F.STANDARD_WELCOME_FAREWELL, 'Standard Welcome & Farewell', 'Standard welcome and farewell text messages.', C.CORE, T.FREE, null, null, true, A.PLANNED),
  feat(F.SINGLE_SERVER_BACKUP, 'Server Backup (1 Slot)', 'Single manual server backup slot.', C.CORE, T.FREE, 1, 15, true, A.PLANNED),
  feat(F.BASIC_CUSTOM_COMMANDS, 'Custom Commands (5 Slots)', 'Up to 5 custom server commands on Free.', C.CORE, T.FREE, 5, 50, true, A.PLANNED),
  feat(F.SEVEN_DAY_LOG_RETENTION, '7-Day Log Retention', 'Baseline 7-day retention window for guild audit logs.', C.CORE, T.FREE, 7, 90, true, A.AVAILABLE),
  feat(F.STANDARD_DASHBOARD_ACCESS, 'Standard Dashboard Access', 'Standard dashboard, settings, library, and player access.', C.CORE, T.FREE, null, null, true, A.AVAILABLE),
  feat(F.CORE_MUSIC_PLAYBACK, 'Core Music Playback', 'Full baseline playback, queue, filters, playlists, and 3x5 control panel.', C.CORE, T.FREE, null, null, true, A.AVAILABLE),
  // PREMIUM: CUSTOMIZATION (7)
  feat(F.CUSTOM_BOT_AVATAR, 'Custom Bot Avatar', 'Per-server customized bot avatar.', C.CUSTOMIZATION, T.PREMIUM, 0, 1, true, A.PLANNED),
  feat(F.CUSTOM_BOT_BANNER, 'Custom Bot Banner', 'Per-server customized bot profile banner.', C.CUSTOMIZATION, T.PREMIUM, 0, 1, true, A.PLANNED),
  feat(F.CUSTOM_BOT_BIO, 'Custom Bot Bio', 'Per-server customized bot bio.', C.CUSTOMIZATION, T.PREMIUM, 0, 1, true, A.PLANNED),
  feat(F.BOT_PROFILE_CUSTOMIZATION_PANEL, 'Bot Profile Customization Panel', 'Interactive panel for per-server bot branding.', C.CUSTOMIZATION, T.PREMIUM, 0, 1, true, A.PLANNED),
  feat(F.CUSTOM_EMBED_BRANDING, 'Custom Embed Branding', 'Custom brand colors, footers, and icons on embeds.', C.CUSTOMIZATION, T.PREMIUM, 0, 1, true, A.PLANNED),
  feat(F.CUSTOM_WELCOME_FAREWELL_CARDS, 'Custom Welcome & Farewell Cards', 'Rendered welcome and farewell image cards.', C.CUSTOMIZATION, T.PREMIUM, 0, 1, true, A.PLANNED),
  feat(F.CUSTOM_DASHBOARD_THEMES, 'Custom Dashboard Themes', 'Server-specific custom dashboard visual themes.', C.CUSTOMIZATION, T.PREMIUM, 0, 1, true, A.PLANNED),
  // PREMIUM: ADVANCED SECURITY (10)
  feat(F.CONFIGURABLE_ANTI_NUKE_THRESHOLDS, 'Configurable Anti-Nuke Thresholds', 'Custom anti-nuke action thresholds and windows.', C.ADVANCED_SECURITY, T.PREMIUM, 0, null, true, A.PLANNED),
  feat(F.PER_USER_SECURITY_POLICIES, 'Per-User Security Policies', 'Fine-grained security overrides per user.', C.ADVANCED_SECURITY, T.PREMIUM, 0, null, true, A.PLANNED),
  feat(F.PER_ROLE_SECURITY_POLICIES, 'Per-Role Security Policies', 'Fine-grained security overrides per role.', C.ADVANCED_SECURITY, T.PREMIUM, 0, null, true, A.PLANNED),
  feat(F.ADVANCED_RAID_DETECTION_RULES, 'Advanced Raid Detection Rules', 'Behavioral and velocity raid detection rules.', C.ADVANCED_SECURITY, T.PREMIUM, 0, null, true, A.PLANNED),
  feat(F.AUTOMATED_SECURITY_ESCALATION, 'Automated Security Escalation', 'Automatic escalation ladders for repeat threats.', C.ADVANCED_SECURITY, T.PREMIUM, 0, null, true, A.PLANNED),
  feat(F.ADVANCED_LOCKDOWN_AUTOMATION, 'Advanced Lockdown Automation', 'Automated lockdown triggers and recovery.', C.ADVANCED_SECURITY, T.PREMIUM, 0, null, true, A.PLANNED),
  feat(F.ADVANCED_VERIFICATION_WORKFLOWS, 'Advanced Verification Workflows', 'Multi-step verification gates and risk scoring.', C.ADVANCED_SECURITY, T.PREMIUM, 0, null, true, A.PLANNED),
  feat(F.DETAILED_INCIDENT_TIMELINES, 'Detailed Incident Timelines', 'Chronological cross-event incident timelines.', C.ADVANCED_SECURITY, T.PREMIUM, 0, null, true, A.PLANNED),
  feat(F.ADVANCED_NOTIFICATION_ROUTING, 'Advanced Notification Routing', 'Rule-based alert routing across channels and webhooks.', C.ADVANCED_SECURITY, T.PREMIUM, 0, null, true, A.PLANNED),
  feat(F.SCHEDULED_SECURITY_HEALTH_CHECKS, 'Scheduled Security Health Checks', 'Periodic automated guild permission and posture checks.', C.ADVANCED_SECURITY, T.PREMIUM, 0, null, true, A.PLANNED),
  // PREMIUM: BACKUP & RECOVERY (5)
  feat(F.ADDITIONAL_BACKUP_SLOTS, 'Additional Backup Slots', 'Expanded server backup storage (up to 15 slots).', C.BACKUP_RECOVERY, T.PREMIUM, 1, 15, true, A.PLANNED),
  feat(F.AUTOMATIC_SCHEDULED_BACKUPS, 'Automatic Scheduled Backups', 'Automated periodic server backup snapshots.', C.BACKUP_RECOVERY, T.PREMIUM, 0, null, true, A.PLANNED),
  feat(F.BACKUP_VERSION_HISTORY, 'Backup Version History', 'Historical revision browsing for backups.', C.BACKUP_RECOVERY, T.PREMIUM, 0, null, true, A.PLANNED),
  feat(F.ADVANCED_SELECTIVE_RESTORATION, 'Advanced Selective Restoration', 'Granular restore by roles, channels, or settings.', C.BACKUP_RECOVERY, T.PREMIUM, 0, null, true, A.PLANNED),
  feat(F.RESTORATION_PREVIEWS_REPORTS, 'Restoration Previews & Reports', 'Dry-run diff previews and post-restore audit reports.', C.BACKUP_RECOVERY, T.PREMIUM, 0, null, true, A.PLANNED),
  // PREMIUM: DIAGNOSTICS & ANALYTICS (9)
  feat(F.ADVANCED_LIVE_PING_MONITORING, 'Advanced Live Ping Monitoring', 'Extended live monitoring and real-time node/gateway latency telemetry.', C.DIAGNOSTICS_ANALYTICS, T.PREMIUM, 0, null, true, A.AVAILABLE),
  feat(F.PERSISTENT_PING_MONITOR_PANELS, 'Persistent Ping Monitor Panels', 'Auto-updating persistent Discord latency panels.', C.DIAGNOSTICS_ANALYTICS, T.PREMIUM, 0, null, true, A.PLANNED),
  feat(F.HISTORICAL_LATENCY_CHARTS, 'Historical Latency Charts', 'Time-series latency visualization and history.', C.DIAGNOSTICS_ANALYTICS, T.PREMIUM, 0, null, true, A.PLANNED),
  feat(F.DETAILED_PERFORMANCE_STATS, 'Detailed Performance Stats', 'Extended system, cache, queue, and node diagnostics.', C.DIAGNOSTICS_ANALYTICS, T.PREMIUM, 0, null, true, A.AVAILABLE),
  feat(F.SECURITY_ANALYTICS, 'Security Analytics', 'Aggregated security event trends and breakdowns.', C.DIAGNOSTICS_ANALYTICS, T.PREMIUM, 0, null, true, A.PLANNED),
  feat(F.RESPONSE_TIME_ANALYTICS, 'Response-Time Analytics', 'Command and protection response-time percentiles.', C.DIAGNOSTICS_ANALYTICS, T.PREMIUM, 0, null, true, A.PLANNED),
  feat(F.SCHEDULED_SECURITY_REPORTS, 'Scheduled Security Reports', 'Automated recurring security digest reports.', C.DIAGNOSTICS_ANALYTICS, T.PREMIUM, 0, null, true, A.PLANNED),
  feat(F.CSV_JSON_EXPORTS, 'CSV & JSON Exports', 'Exportable audit logs and analytics in CSV/JSON.', C.DIAGNOSTICS_ANALYTICS, T.PREMIUM, 0, null, true, A.PLANNED),
  feat(F.EXTENDED_LOG_RETENTION, 'Extended Log Retention (90 Days)', 'Retain and query guild audit logs for up to 90 days (vs 7 days on Free).', C.DIAGNOSTICS_ANALYTICS, T.PREMIUM, 7, 90, true, A.AVAILABLE),
  // PREMIUM: AUTOMATION (6)
  feat(F.ADDITIONAL_CUSTOM_COMMANDS, 'Additional Custom Commands', 'Up to 50 custom commands per server (vs 5 on Free).', C.AUTOMATION, T.PREMIUM, 5, 50, true, A.PLANNED),
  feat(F.CONDITIONAL_AUTOMATION_RULES, 'Conditional Automation Rules', 'Event-driven if/then automation pipelines.', C.AUTOMATION, T.PREMIUM, 0, null, true, A.PLANNED),
  feat(F.SCHEDULED_AUTOMATION_TASKS, 'Scheduled Automation Tasks', 'Recurring cron-style guild automation jobs.', C.AUTOMATION, T.PREMIUM, 0, null, true, A.PLANNED),
  feat(F.CUSTOM_MODERATION_WORKFLOWS, 'Custom Moderation Workflows', 'Multi-step customizable moderation playbooks.', C.AUTOMATION, T.PREMIUM, 0, null, true, A.PLANNED),
  feat(F.CUSTOM_NOTIFICATION_TEMPLATES, 'Custom Notification Templates', 'Templated alerts and announcement formatting.', C.AUTOMATION, T.PREMIUM, 0, null, true, A.PLANNED),
  feat(F.ADVANCED_LOGGING_FILTERS, 'Advanced Logging Filters', 'Granular include/exclude filters for audit streams.', C.AUTOMATION, T.PREMIUM, 0, null, true, A.PLANNED),
]);

const FEATURE_BY_ID = new Map(FEATURE_REGISTRY.map((d) => [d.id, d]));

export function getFeatureDefinition(featureId) {
  if (!featureId) return null;
  return FEATURE_BY_ID.get(String(featureId).trim().toLowerCase()) ?? null;
}

export function availableFeatures() {
  return FEATURE_REGISTRY.filter((f) => f.availability === FeatureAvailability.AVAILABLE);
}

export function availablePremiumFeatures() {
  return FEATURE_REGISTRY.filter(
    (f) =>
      f.availability === FeatureAvailability.AVAILABLE &&
      f.required_tier === EntitlementTier.PREMIUM,
  );
}

export function isPremiumEntitlementActiveAt(entitlement, nowMs = Date.now()) {
  if (!entitlement || entitlement.tier !== EntitlementTier.PREMIUM) return false;
  if (entitlement.status === EntitlementStatus.LIFETIME) return true;
  if (entitlement.status === EntitlementStatus.ACTIVE) {
    if (!entitlement.expires_at) return true;
    return new Date(entitlement.expires_at).getTime() > nowMs;
  }
  return false;
}

export function freeDefaultEntitlement(guildId) {
  const now = new Date().toISOString();
  return {
    guild_id: String(guildId),
    tier: EntitlementTier.FREE,
    status: EntitlementStatus.ACTIVE,
    started_at: now,
    expires_at: null,
    source: 'default',
    granted_by: 'system',
    revision: 0,
    is_actively_entitled: false,
    created_at: now,
    updated_at: now,
  };
}
