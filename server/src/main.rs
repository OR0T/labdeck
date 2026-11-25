use std::path::PathBuf;
use std::process::ExitCode;
use std::sync::Arc;

use clap::{Parser, Subcommand};
use labdeck::app::{self, AppState};
use labdeck::config::{self, Config};

#[derive(Parser)]
#[command(name = "labdeck", version, about = "Research server console for phone, tablet and desktop browsers")]
struct Cli {
    #[command(subcommand)]
    command: Command,
}

#[derive(clap::Args, Clone)]
struct ServeArgs {
    #[arg(long, default_value_t = 8770)]
    port: u16,
    /// tmux executable to use
    #[arg(long, env = "LABDECK_TMUX", default_value = "tmux")]
    tmux: PathBuf,
    #[arg(long, hide = true)]
    tmux_socket: Option<String>,
    #[arg(long)]
    state_dir: Option<PathBuf>,
    #[arg(long)]
    claude_dir: Option<PathBuf>,
}

#[derive(Subcommand)]
enum Command {
    /// Run the server in the foreground
    Serve(ServeArgs),
}

impl ServeArgs {
    fn config(&self) -> Config {
        Config {
            port: self.port,
            tmux: self.tmux.clone(),
            tmux_socket: self.tmux_socket.clone(),
            state_dir: self.state_dir.clone().unwrap_or_else(config::default_state_dir),
            claude_dir: self.claude_dir.clone().unwrap_or_else(config::default_claude_dir),
        }
    }
}

fn main() -> ExitCode {
    let cli = Cli::parse();
    let result = match cli.command {
        Command::Serve(args) => serve(args.config()),
    };
    match result {
        Ok(()) => ExitCode::SUCCESS,
        Err(message) => {
            eprintln!("labdeck: {message}");
            ExitCode::FAILURE
        }
    }
}

/// tmux older than 3.2 lacks the control-mode features labdeck relies on.
fn check_tmux(config: &Config) -> Result<(), String> {
    let output = std::process::Command::new(&config.tmux)
        .arg("-V")
        .output()
        .map_err(|e| format!("cannot run tmux at {}: {e}", config.tmux.display()))?;
    let text = String::from_utf8_lossy(&output.stdout);
    let version = text.trim().trim_start_matches("tmux ").trim_start_matches("next-");
    let mut parts = version.split('.');
    let major: u32 = parts.next().and_then(|p| p.parse().ok()).unwrap_or(0);
    let minor: u32 = parts
        .next()
        .map(|p| p.chars().take_while(|c| c.is_ascii_digit()).collect::<String>())
        .and_then(|p| p.parse().ok())
        .unwrap_or(0);
    if (major, minor) < (3, 2) {
        return Err(format!(
            "{} is version '{}'; labdeck needs tmux 3.2 or newer (set --tmux or LABDECK_TMUX)",
            config.tmux.display(),
            text.trim()
        ));
    }
    Ok(())
}

fn serve(config: Config) -> Result<(), String> {
    check_tmux(&config)?;
    let instance = config::prepare_state_dir(&config.state_dir)
        .map_err(|e| format!("cannot prepare {}: {e}", config.state_dir.display()))?;
    tracing_subscriber::fmt().with_writer(std::io::stderr).with_ansi(false).init();
    let runtime = tokio::runtime::Builder::new_multi_thread()
        .enable_all()
        .build()
        .map_err(|e| e.to_string())?;
    runtime.block_on(async move {
        let port = config.port;
        let listener = tokio::net::TcpListener::bind(("127.0.0.1", port)).await.map_err(|e| {
            if e.kind() == std::io::ErrorKind::AddrInUse {
                format!("port {port} is already in use; stop the program that holds it, or pass --port")
            } else {
                format!("cannot listen on 127.0.0.1:{port}: {e}")
            }
        })?;
        let state = AppState { config: Arc::new(config), instance };
        tracing::info!(port, "listening on 127.0.0.1");
        axum::serve(listener, app::build(state))
            .with_graceful_shutdown(shutdown())
            .await
            .map_err(|e| e.to_string())
    })
}

async fn shutdown() {
    use tokio::signal::unix::{signal, SignalKind};
    let mut term = signal(SignalKind::terminate()).expect("signal handler");
    let mut int = signal(SignalKind::interrupt()).expect("signal handler");
    tokio::select! { _ = term.recv() => {}, _ = int.recv() => {} }
}
