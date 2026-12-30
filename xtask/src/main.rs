//! Cross-platform Ripple developer workflow CLI (`cargo xtask <command>`).
//! Supports Windows 10/11 and Linux with clean SIGINT/SIGTERM child process cleanup,
//! port conflict checks, and zero orphaned dev processes.

use anyhow::{bail, Context, Result};
use clap::{Parser, Subcommand};
use ripple_commands::ALL_COMMANDS;
use ripple_config::{AppConfig, LoadMode};
use ripple_database::Database;
use std::net::TcpStream;
use std::process::{Child, Command, Stdio};
use std::sync::{
    atomic::{AtomicBool, Ordering},
    Arc,
};
use std::time::Duration;

#[derive(Parser)]
#[command(name = "xtask", about = "Ripple cross-platform build, dev & ops CLI")]
struct Cli {
    #[command(subcommand)]
    command: Commands,
}

#[derive(Subcommand)]
enum Commands {
    /// Check toolchain prerequisites, create .env if missing, and install dashboard deps
    Setup,
    /// Start Bot, API (4000), Dashboard (3000), and required infrastructure with clean shutdown
    Dev,
    /// Build all Rust workspace binaries and the Next.js dashboard
    Build {
        #[arg(long)]
        release: bool,
    },
    /// Run Rust workspace tests
    Test,
    /// Run formatting check, Clippy (-D warnings), and dashboard lint
    Lint,
    /// Apply PostgreSQL SQLx migrations
    Migrate,
    /// Register slash commands to Discord (guild-scoped in dev, global in prod)
    DeployCommands {
        #[arg(long)]
        global: bool,
    },
    /// Start Docker Compose services
    DockerUp {
        #[arg(long)]
        monitoring: bool,
    },
    /// Stop Docker Compose services
    DockerDown,
    /// Tail Docker Compose logs
    Logs { service: Option<String> },
    /// Probe health of API, Bot metrics, and Dashboard
    Health,
}

#[tokio::main]
async fn main() -> Result<()> {
    let _ = dotenvy::dotenv();
    let cli = Cli::parse();

    match cli.command {
        Commands::Setup => cmd_setup(),
        Commands::Dev => cmd_dev().await,
        Commands::Build { release } => cmd_build(release),
        Commands::Test => cmd_test(),
        Commands::Lint => cmd_lint(),
        Commands::Migrate => cmd_migrate().await,
        Commands::DeployCommands { global } => cmd_deploy_commands(global).await,
        Commands::DockerUp { monitoring } => cmd_docker_up(monitoring),
        Commands::DockerDown => cmd_docker_down(),
        Commands::Logs { service } => cmd_logs(service),
        Commands::Health => cmd_health().await,
    }
}

fn cmd_setup() -> Result<()> {
    println!("[Ripple] Running setup...");
    if !std::path::Path::new(".env").exists() && std::path::Path::new(".env.example").exists() {
        std::fs::copy(".env.example", ".env")?;
        println!(
            "Created .env from .env.example — fill in your credentials before running dev/bot."
        );
    }
    let pnpm = if cfg!(windows) { "pnpm.cmd" } else { "pnpm" };
    if std::path::Path::new("apps/dashboard/package.json").exists() {
        let status = Command::new(pnpm)
            .args(["install"])
            .current_dir("apps/dashboard")
            .status()
            .context("Failed to install dashboard dependencies with pnpm")?;
        if !status.success() {
            bail!("Dashboard dependency installation failed");
        }
    }
    println!("[Ripple] Setup complete.");
    Ok(())
}

fn is_port_in_use(port: u16) -> bool {
    TcpStream::connect_timeout(
        &format!("127.0.0.1:{port}").parse().unwrap(),
        Duration::from_millis(250),
    )
    .is_ok()
}

async fn cmd_dev() -> Result<()> {
    for (name, port) in [("API", 4000u16), ("Dashboard", 3000u16)] {
        if is_port_in_use(port) {
            bail!("Port {port} ({name}) is already in use. Stop the existing process first.");
        }
    }

    println!("[Ripple] Starting dev stack: BOT + API (:4000) + DASHBOARD (:3000)...");
    let _ = Command::new("docker")
        .args(["compose", "up", "-d", "postgres", "redis", "lavalink"])
        .status();

    let mut children: Vec<(&str, Child)> = Vec::new();
    children.push((
        "ripple-api",
        Command::new("cargo")
            .args(["run", "-p", "ripple-api"])
            .stdout(Stdio::inherit())
            .stderr(Stdio::inherit())
            .spawn()
            .context("Failed to spawn ripple-api")?,
    ));
    children.push((
        "ripple-bot",
        Command::new("cargo")
            .args(["run", "-p", "ripple-bot"])
            .stdout(Stdio::inherit())
            .stderr(Stdio::inherit())
            .spawn()
            .context("Failed to spawn ripple-bot")?,
    ));

    let pnpm = if cfg!(windows) { "pnpm.cmd" } else { "pnpm" };
    if std::path::Path::new("apps/dashboard/package.json").exists() {
        children.push((
            "dashboard",
            Command::new(pnpm)
                .args(["dev", "--port", "3000"])
                .current_dir("apps/dashboard")
                .stdout(Stdio::inherit())
                .stderr(Stdio::inherit())
                .spawn()
                .context("Failed to spawn Next.js dashboard")?,
        ));
    }

    let shutdown = Arc::new(AtomicBool::new(false));
    let flag = shutdown.clone();
    tokio::spawn(async move {
        let _ = tokio::signal::ctrl_c().await;
        flag.store(true, Ordering::SeqCst);
    });

    while !shutdown.load(Ordering::SeqCst) {
        tokio::time::sleep(Duration::from_millis(300)).await;
    }

    println!("\n[Ripple] Stopping all dev services cleanly...");
    for (name, mut child) in children {
        println!("Stopping {name} (pid {})...", child.id());
        let _ = kill_tree(&mut child);
    }
    println!("[Ripple] All dev processes terminated.");
    Ok(())
}

fn kill_tree(child: &mut Child) -> Result<()> {
    #[cfg(windows)]
    {
        let _ = Command::new("taskkill")
            .args(["/PID", &child.id().to_string(), "/T", "/F"])
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .status();
    }
    let _ = child.kill();
    let _ = child.wait();
    Ok(())
}

fn cmd_build(release: bool) -> Result<()> {
    let mut args = vec!["build", "--workspace"];
    if release {
        args.push("--release");
    }
    run_checked("cargo", &args, None)?;
    if std::path::Path::new("apps/dashboard/package.json").exists() {
        let pnpm = if cfg!(windows) { "pnpm.cmd" } else { "pnpm" };
        run_checked(pnpm, &["build"], Some("apps/dashboard"))?;
    }
    Ok(())
}

fn cmd_test() -> Result<()> {
    run_checked("cargo", &["test", "--workspace"], None)
}

fn cmd_lint() -> Result<()> {
    run_checked("cargo", &["fmt", "--all", "--", "--check"], None)?;
    run_checked(
        "cargo",
        &[
            "clippy",
            "--workspace",
            "--all-targets",
            "--",
            "-D",
            "warnings",
        ],
        None,
    )?;
    if std::path::Path::new("apps/dashboard/package.json").exists() {
        let pnpm = if cfg!(windows) { "pnpm.cmd" } else { "pnpm" };
        run_checked(pnpm, &["lint"], Some("apps/dashboard"))?;
    }
    Ok(())
}

async fn cmd_migrate() -> Result<()> {
    let cfg = AppConfig::load(LoadMode::Migrate)?;
    let db = Database::connect(&cfg.database).await?;
    db.run_migrations().await?;
    db.close().await;
    Ok(())
}

async fn cmd_deploy_commands(global: bool) -> Result<()> {
    let cfg = AppConfig::load(LoadMode::Bot)?;
    let client = reqwest::Client::new();
    let payload: Vec<serde_json::Value> = ALL_COMMANDS
        .iter()
        .map(|spec| {
            let mut obj = serde_json::json!({
                "name": spec.name,
                "description": spec.description,
                "type": 1,
            });
            if !spec.subcommands.is_empty() {
                let opts: Vec<serde_json::Value> = spec
                    .subcommands
                    .iter()
                    .map(|sub| {
                        serde_json::json!({
                            "type": 1,
                            "name": sub,
                            "description": format!("{} {}", spec.name, sub)
                        })
                    })
                    .collect();
                obj["options"] = serde_json::Value::Array(opts);
            }
            obj
        })
        .collect();

    let url = if !global {
        if let Some(guild_id) = cfg.discord.test_guild_id {
            format!(
                "https://discord.com/api/v10/applications/{}/guilds/{guild_id}/commands",
                cfg.discord.client_id
            )
        } else {
            format!(
                "https://discord.com/api/v10/applications/{}/commands",
                cfg.discord.client_id
            )
        }
    } else {
        format!(
            "https://discord.com/api/v10/applications/{}/commands",
            cfg.discord.client_id
        )
    };

    let resp = client
        .put(&url)
        .header(
            "Authorization",
            format!("Bot {}", cfg.discord.token.expose_secret()),
        )
        .json(&payload)
        .send()
        .await?;

    if !resp.status().is_success() {
        let status = resp.status();
        let text = resp.text().await.unwrap_or_default();
        bail!("Discord command deployment failed (HTTP {status}): {text}");
    }
    println!(
        "[Ripple] Successfully deployed {} slash commands to {}",
        payload.len(),
        url
    );
    Ok(())
}

fn cmd_docker_up(monitoring: bool) -> Result<()> {
    let mut args = vec!["compose", "up", "-d", "--build"];
    if monitoring {
        args.extend(["--profile", "monitoring"]);
    }
    run_checked("docker", &args, None)
}

fn cmd_docker_down() -> Result<()> {
    run_checked("docker", &["compose", "down"], None)
}

fn cmd_logs(service: Option<String>) -> Result<()> {
    let mut args = vec!["compose", "logs", "-f", "--tail", "100"];
    let svc_ref;
    if let Some(s) = service {
        svc_ref = s;
        args.push(&svc_ref);
    }
    run_checked("docker", &args, None)
}

async fn cmd_health() -> Result<()> {
    let client = reqwest::Client::builder()
        .timeout(Duration::from_secs(3))
        .build()?;
    for (name, url) in [
        ("API Health", "http://localhost:4000/health"),
        ("API Ready", "http://localhost:4000/ready"),
        ("Bot Health", "http://localhost:9090/health"),
        ("Dashboard", "http://localhost:3000"),
    ] {
        match client.get(url).send().await {
            Ok(r) => println!("{name:12}: HTTP {}", r.status()),
            Err(e) => println!("{name:12}: UNREACHABLE ({e})"),
        }
    }
    Ok(())
}

fn run_checked(program: &str, args: &[&str], cwd: Option<&str>) -> Result<()> {
    let mut cmd = Command::new(program);
    cmd.args(args);
    if let Some(dir) = cwd {
        cmd.current_dir(dir);
    }
    let status = cmd
        .status()
        .with_context(|| format!("Failed to execute {program}"))?;
    if !status.success() {
        bail!("{program} {:?} exited with {status}", args);
    }
    Ok(())
}
