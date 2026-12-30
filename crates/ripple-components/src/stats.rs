//! Branded Ripple Bot Statistics embeds and interactive action buttons.
//! Inspired by compact dark-navy telemetry cards with inline-code values,
//! accessible colors, bot avatar thumbnail, and zero leaked host/IP/secret data.

use ripple_types::{
    colors, format_mib, format_uptime_human, format_with_commas, BotStatsReport,
    BOTSTATS_DETAILS_BTN_ID, BOTSTATS_LIVE_BTN_ID, BOTSTATS_REFRESH_BTN_ID, BOTSTATS_SHARDS_BTN_ID,
    BOTSTATS_STOP_BTN_ID,
};
use serenity::builder::{CreateActionRow, CreateButton, CreateEmbed, CreateEmbedFooter};
use serenity::model::application::ButtonStyle;

fn opt_ms(val: Option<u64>) -> String {
    match val {
        Some(ms) => format!("{ms} ms"),
        None => "N/A".to_owned(),
    }
}

fn opt_cpu(val: Option<f32>) -> String {
    match val {
        Some(pct) => format!("{pct:.1}%"),
        None => "N/A".to_owned(),
    }
}

fn format_ram_summary(report: &BotStatsReport) -> String {
    let rss = report.system.process_rss_bytes;
    let limit = report.system.effective_memory_limit_bytes();
    match (rss, limit) {
        (Some(used), Some(lim)) if lim > 0 => {
            let pct = (used as f64 / lim as f64) * 100.0;
            format!("{} / {} MiB ({pct:.1}%)", format_mib(used), format_mib(lim))
        }
        (Some(used), None) => format!("{} MiB", format_mib(used)),
        _ => "N/A".to_owned(),
    }
}

fn format_team_section(report: &BotStatsReport) -> String {
    let mut lines = Vec::new();
    if let Some(root) = report.team.root_owner_id {
        lines.push(format!("`Owner      ` <@{root}>"));
    }
    if !report.team.public_owner_ids.is_empty() {
        let mentions = report
            .team
            .public_owner_ids
            .iter()
            .map(|id| format!("<@{id}>"))
            .collect::<Vec<_>>()
            .join(", ");
        lines.push(format!("`Bot Owners ` {mentions}"));
    }
    if !report.team.developer_ids.is_empty() {
        let mentions = report
            .team
            .developer_ids
            .iter()
            .map(|id| format!("<@{id}>"))
            .collect::<Vec<_>>()
            .join(", ");
        lines.push(format!("`Developers ` {mentions}"));
    }
    if lines.is_empty() {
        "`Team       ` Not publicly designated".to_owned()
    } else {
        lines.join("\n")
    }
}

fn apply_header_and_footer(mut embed: CreateEmbed, report: &BotStatsReport) -> CreateEmbed {
    if let Some(avatar) = &report.bot_avatar_url {
        embed = embed.thumbnail(avatar);
    }
    let bot_id_text = report
        .bot_id
        .map(|id| id.to_string())
        .unwrap_or_else(|| "N/A".to_owned());
    embed
        .footer(CreateEmbedFooter::new(format!("Bot ID: {bot_id_text}")))
        .timestamp(report.sampled_at)
}

/// Compact main overview embed (`RIPPLE | BOT STATISTICS`).
pub fn build_botstats_overview_embed(report: &BotStatsReport) -> CreateEmbed {
    let bot_info = [
        format!(
            "`Uptime     ` `{}`",
            format_uptime_human(report.system.uptime_secs)
        ),
        format!(
            "`CPU Usage  ` `{}`",
            opt_cpu(report.system.cpu_usage_percent)
        ),
        format!("`RAM Usage  ` `{}`", format_ram_summary(report)),
        format!("`Version    ` `{}`", report.version),
    ]
    .join("\n");

    let discord_stats = [
        format!(
            "`Total Guilds   ` `{}`",
            format_with_commas(report.total_guilds)
        ),
        format!(
            "`Memberships    ` `{}`",
            format_with_commas(report.memberships)
        ),
        format!(
            "`Total Channels ` `{}`",
            format_with_commas(report.total_channels)
        ),
        format!(
            "`Total Commands ` `{}`",
            format_with_commas(report.commands.total_invocable() as u64)
        ),
    ]
    .join("\n");

    let infra = [
        format!("`Cluster       ` `{}`", report.cluster_topology.label()),
        format!(
            "`Shard         ` `{}/{}`",
            report.active_shards, report.total_shards
        ),
        format!("`Gateway Ping  ` `{}`", opt_ms(report.gateway_ping_ms)),
        format!("`REST Latency  ` `{}`", opt_ms(report.rest_latency_ms)),
        format!("`Response Time ` `{}`", opt_ms(report.response_time_ms)),
        format!("`Database      ` `{}`", report.database_status),
        format!("`Cache         ` `{}`", report.cache_status),
    ]
    .join("\n");

    let embed = CreateEmbed::new()
        .title("RIPPLE | BOT STATISTICS")
        .color(colors::ELECTRIC_BLUE)
        .field("BOT INFORMATION", bot_info, false)
        .field("DISCORD STATISTICS", discord_stats, false)
        .field("INFRASTRUCTURE", infra, false)
        .field("DEVELOPMENT TEAM", format_team_section(report), false);

    apply_header_and_footer(embed, report)
}

/// Extended detailed statistics embed (command breakdown, peak RSS, cache hit rate, history trend).
pub fn build_botstats_detailed_embed(report: &BotStatsReport) -> CreateEmbed {
    let cmds = [
        format!("`Top-Level   ` `{}`", report.commands.top_level),
        format!("`Subcommands ` `{}`", report.commands.subcommands),
        format!("`Aliases     ` `{}`", report.commands.aliases),
        format!("`Invocable   ` `{}`", report.commands.total_invocable()),
    ]
    .join("\n");

    let peak_ram = report
        .system
        .peak_rss_bytes
        .map(|b| format!("{} MiB", format_mib(b)))
        .unwrap_or_else(|| "N/A".to_owned());
    let cache_rate = report
        .cache_hit_rate_percent
        .map(|p| format!("{p:.1}%"))
        .unwrap_or_else(|| "N/A".to_owned());
    let mem_scope = if report.system.container_memory_limit_bytes.is_some() {
        "Container (cgroup)"
    } else if report.system.in_container {
        "Container (no limit)"
    } else {
        "Host"
    };

    let perf = [
        format!("`Peak Process RSS  ` `{peak_ram}`"),
        format!("`Memory Limit Type ` `{mem_scope}`"),
        format!("`CPU Logical Cores ` `{}`", report.system.cpu_logical_cores),
        format!("`Active Players    ` `{}`", report.active_players),
        format!("`Active Workloads  ` `{}`", report.active_workloads),
        format!("`Cache Hit Rate    ` `{cache_rate}`"),
        format!(
            "`Audio Nodes       ` `{}/{}`",
            report.lavalink_healthy, report.lavalink_total
        ),
    ]
    .join("\n");

    let trend =
        render_sparkline_summary(&report.history_cpu_samples, &report.history_rss_mb_samples);

    let embed = CreateEmbed::new()
        .title("RIPPLE | DETAILED STATISTICS")
        .color(colors::CYAN_ACCENT)
        .field("COMMAND BREAKDOWN", cmds, false)
        .field("PERFORMANCE & WORKLOADS", perf, false)
        .field("RECENT RESOURCE TREND", trend, false);

    apply_header_and_footer(embed, report)
}

/// Shard aggregation and per-shard health overview embed.
pub fn build_botstats_shards_embed(report: &BotStatsReport) -> CreateEmbed {
    let body = if report.shards.is_empty() {
        format!(
            "`Cluster ` `{}`\n`Active  ` `{}/{}`\n`Ping    ` `{}`\n*Shard metrics awaiting initial gateway heartbeat.*",
            report.cluster_topology.label(),
            report.active_shards,
            report.total_shards,
            opt_ms(report.gateway_ping_ms)
        )
    } else {
        report
            .shards
            .iter()
            .take(15)
            .map(|s| {
                let state = if s.healthy { "Healthy" } else { "Degraded" };
                format!(
                    "`#{:<2}` • `{}` • Guilds `{}` • Ch `{}` • Memberships `{}` • Ping `{}`",
                    s.shard_id,
                    state,
                    format_with_commas(s.guild_count),
                    format_with_commas(s.channel_count),
                    format_with_commas(s.memberships),
                    opt_ms(s.gateway_ping_ms)
                )
            })
            .collect::<Vec<_>>()
            .join("\n")
    };

    let embed = CreateEmbed::new()
        .title("RIPPLE | SHARD INFORMATION")
        .color(colors::ELECTRIC_BLUE)
        .description(body)
        .field(
            "AGGREGATE (DEDUPLICATED)",
            format!(
                "`Guilds {}` • `Memberships {}` • `Channels {}`",
                format_with_commas(report.total_guilds),
                format_with_commas(report.memberships),
                format_with_commas(report.total_channels)
            ),
            false,
        );

    apply_header_and_footer(embed, report)
}

/// System resource breakdown embed strictly separating process vs container vs host.
/// Never exposes IP addresses, internal hostnames, env vars, tokens, or filesystem paths.
pub fn build_botstats_system_embed(report: &BotStatsReport, is_bot_owner: bool) -> CreateEmbed {
    let proc_rss = report
        .system
        .process_rss_bytes
        .map(|b| format!("{} MiB", format_mib(b)))
        .unwrap_or_else(|| "N/A".to_owned());
    let peak_rss = report
        .system
        .peak_rss_bytes
        .map(|b| format!("{} MiB", format_mib(b)))
        .unwrap_or_else(|| "N/A".to_owned());
    let threads = report
        .system
        .process_thread_count
        .map(|t| t.to_string())
        .unwrap_or_else(|| "N/A".to_owned());

    let proc_block = [
        format!(
            "`Uptime   ` `{}`",
            format_uptime_human(report.system.uptime_secs)
        ),
        format!("`CPU      ` `{}`", opt_cpu(report.system.cpu_usage_percent)),
        format!("`RSS      ` `{proc_rss}`"),
        format!("`Peak RSS ` `{peak_rss}`"),
        format!("`Threads  ` `{threads}`"),
    ]
    .join("\n");

    let mut embed = CreateEmbed::new()
        .title("RIPPLE | SYSTEM DIAGNOSTICS")
        .color(colors::CYAN_ACCENT)
        .field("BOT PROCESS", proc_block, false);

    if is_bot_owner {
        let container_lim = report
            .system
            .container_memory_limit_bytes
            .map(|b| format!("{} MiB", format_mib(b)))
            .unwrap_or_else(|| "N/A".to_owned());
        let host_mem = match (
            report.system.host_memory_used_bytes,
            report.system.host_memory_total_bytes,
        ) {
            (Some(u), Some(t)) => format!("{} / {} MiB", format_mib(u), format_mib(t)),
            _ => "N/A".to_owned(),
        };
        let env_block = [
            format!("`Containerized   ` `{}`", report.system.in_container),
            format!("`Container Limit ` `{container_lim}`"),
            format!("`Host Memory     ` `{host_mem}`"),
            format!("`Logical Cores   ` `{}`", report.system.cpu_logical_cores),
            format!("`Active Players  ` `{}`", report.active_players),
            format!("`Live Monitors   ` `{}`", report.active_workloads),
        ]
        .join("\n");
        embed = embed.field("HOST / CONTAINER (BOT OWNER VIEW)", env_block, false);
    }

    apply_header_and_footer(embed, report)
}

/// Interactive button bar for bot statistics panels.
pub fn build_botstats_buttons(live_active: bool) -> Vec<CreateActionRow> {
    let live_btn = if live_active {
        CreateButton::new(BOTSTATS_STOP_BTN_ID)
            .label("Stop")
            .style(ButtonStyle::Danger)
    } else {
        CreateButton::new(BOTSTATS_LIVE_BTN_ID)
            .label("Live Monitor")
            .style(ButtonStyle::Success)
    };

    vec![CreateActionRow::Buttons(vec![
        CreateButton::new(BOTSTATS_REFRESH_BTN_ID)
            .label("Refresh")
            .style(ButtonStyle::Secondary),
        CreateButton::new(BOTSTATS_DETAILS_BTN_ID)
            .label("Detailed Statistics")
            .style(ButtonStyle::Primary),
        CreateButton::new(BOTSTATS_SHARDS_BTN_ID)
            .label("Shard Information")
            .style(ButtonStyle::Secondary),
        live_btn,
    ])]
}

fn render_sparkline_summary(cpu: &[f32], rss_mb: &[f64]) -> String {
    if cpu.is_empty() && rss_mb.is_empty() {
        return "*Collecting initial telemetry samples…*".to_owned();
    }
    let cpu_line = if cpu.is_empty() {
        "`CPU Samples ` `N/A`".to_owned()
    } else {
        let min = cpu.iter().copied().fold(f32::INFINITY, f32::min);
        let max = cpu.iter().copied().fold(f32::NEG_INFINITY, f32::max);
        let avg = cpu.iter().sum::<f32>() / cpu.len() as f32;
        format!(
            "`CPU ({:>2} pts)` min `{min:.1}%` • avg `{avg:.1}%` • max `{max:.1}%`",
            cpu.len()
        )
    };
    let rss_line = if rss_mb.is_empty() {
        "`RAM Samples ` `N/A`".to_owned()
    } else {
        let min = rss_mb.iter().copied().fold(f64::INFINITY, f64::min);
        let max = rss_mb.iter().copied().fold(f64::NEG_INFINITY, f64::max);
        let avg = rss_mb.iter().sum::<f64>() / rss_mb.len() as f64;
        format!(
            "`RAM ({:>2} pts)` min `{min:.1}` • avg `{avg:.1}` • max `{max:.1} MiB`",
            rss_mb.len()
        )
    };
    format!("{cpu_line}\n{rss_line}")
}

#[cfg(test)]
mod tests {
    use super::*;
    use chrono::Utc;
    use ripple_types::{
        BotSystemSnapshot, ClusterTopology, CommandBreakdown, ShardMetric, TeamPublicInfo,
    };

    fn sample_report(missing_metrics: bool) -> BotStatsReport {
        BotStatsReport {
            bot_id: Some(123456789012345678),
            bot_name: "Ripple".to_owned(),
            bot_avatar_url: Some("https://cdn.discordapp.com/avatars/1/abc.png".to_owned()),
            version: "v1.0.0".to_owned(),
            cluster_topology: ClusterTopology::Standalone,
            current_shard_id: 1,
            active_shards: 1,
            total_shards: 1,
            total_guilds: 29,
            memberships: 25_891,
            total_channels: 1_609,
            active_players: 3,
            active_workloads: 4,
            commands: CommandBreakdown {
                top_level: 48,
                subcommands: 14,
                aliases: 21,
            },
            gateway_ping_ms: (!missing_metrics).then_some(16),
            rest_latency_ms: (!missing_metrics).then_some(24),
            response_time_ms: (!missing_metrics).then_some(42),
            database_status: "Operational".to_owned(),
            cache_status: "Operational".to_owned(),
            cache_hit_rate_percent: (!missing_metrics).then_some(94.2),
            lavalink_healthy: 1,
            lavalink_total: 1,
            system: BotSystemSnapshot {
                uptime_secs: 2 * 86_400 + 14 * 3_600 + 32 * 60 + 16,
                cpu_usage_percent: (!missing_metrics).then_some(0.4),
                process_rss_bytes: (!missing_metrics).then_some(38_600_000),
                peak_rss_bytes: (!missing_metrics).then_some(42_000_000),
                container_memory_limit_bytes: (!missing_metrics).then_some(512 * 1024 * 1024),
                host_memory_total_bytes: (!missing_metrics).then_some(4096 * 1024 * 1024),
                host_memory_used_bytes: (!missing_metrics).then_some(1024 * 1024 * 1024),
                cpu_logical_cores: 4,
                process_thread_count: (!missing_metrics).then_some(12),
                in_container: true,
                sampled_at: Utc::now(),
            },
            history_cpu_samples: vec![0.3, 0.4, 0.5],
            history_rss_mb_samples: vec![36.0, 38.6],
            shards: vec![ShardMetric {
                shard_id: 0,
                total_shards: 1,
                healthy: true,
                gateway_ping_ms: (!missing_metrics).then_some(16),
                guild_count: 29,
                channel_count: 1_609,
                memberships: 25_891,
                updated_at: Utc::now(),
            }],
            team: TeamPublicInfo {
                root_owner_id: Some(111),
                public_owner_ids: vec![222],
                developer_ids: vec![333],
            },
            sampled_at: Utc::now(),
        }
    }

    #[test]
    fn overview_embed_shows_real_sections_and_missing_metrics_as_na() {
        let ok =
            serde_json::to_string(&build_botstats_overview_embed(&sample_report(false))).unwrap();
        assert!(ok.contains("RIPPLE | BOT STATISTICS"));
        assert!(ok.contains("2d 14h 32m 16s"));
        assert!(ok.contains("25,891"));
        assert!(ok.contains("Memberships"));
        assert!(ok.contains("16 ms"));
        assert!(ok.contains("24 ms"));
        assert!(ok.contains("42 ms"));
        assert!(ok.contains("123456789012345678"));

        let missing =
            serde_json::to_string(&build_botstats_overview_embed(&sample_report(true))).unwrap();
        assert!(missing.contains("N/A"));
    }

    #[test]
    fn system_embed_restricts_host_info_to_bot_owners_and_leaks_no_secrets() {
        let rep = sample_report(false);
        let public_view = serde_json::to_string(&build_botstats_system_embed(&rep, false)).unwrap();
        let owner_view = serde_json::to_string(&build_botstats_system_embed(&rep, true)).unwrap();

        assert!(!public_view.contains("HOST / CONTAINER"));
        assert!(owner_view.contains("HOST / CONTAINER (BOT OWNER VIEW)"));
        // Verify no forbidden secret keys or internal paths ever appear
        for forbidden in [
            "DATABASE_URL",
            "DISCORD_TOKEN",
            "/sys/fs/cgroup",
            "127.0.0.1",
        ] {
            assert!(!public_view.contains(forbidden));
            assert!(!owner_view.contains(forbidden));
        }
    }

    #[test]
    fn botstats_buttons_toggle_live_and_stop() {
        let idle = serde_json::to_string(&build_botstats_buttons(false)).unwrap();
        assert!(idle.contains(BOTSTATS_REFRESH_BTN_ID));
        assert!(idle.contains(BOTSTATS_DETAILS_BTN_ID));
        assert!(idle.contains(BOTSTATS_SHARDS_BTN_ID));
        assert!(idle.contains(BOTSTATS_LIVE_BTN_ID));

        let active = serde_json::to_string(&build_botstats_buttons(true)).unwrap();
        assert!(active.contains(BOTSTATS_STOP_BTN_ID));
    }
}
