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
    #[arg(long, hide = true, default_value = "/proc")]
    proc_dir: PathBuf,
    #[arg(long, hide = true, default_value = "/var/cache/pods")]
    pods_dir: PathBuf,
    /// The name this server has outside, when a tunnel brings it here (labdeck.example.com)
    #[arg(long, env = "LABDECK_PUBLIC_HOST")]
    public_host: Option<String>,
}

#[derive(Subcommand)]
enum Command {
    /// Run the server in the foreground
    Serve(ServeArgs),
    /// Run the server and start it again whenever it stops
    Supervise {
        #[command(flatten)]
        serve: ServeArgs,
        #[arg(long)]
        log_file: Option<PathBuf>,
    },
    /// Stop the supervisor and the server
    Stop {
        #[arg(long)]
        state_dir: Option<PathBuf>,
    },
    /// Say whether this installation's server answers on the port
    Status {
        #[arg(long, default_value_t = 8770)]
        port: u16,
        #[arg(long)]
        state_dir: Option<PathBuf>,
    },
    /// Print a one-time code for setting or resetting the password
    SetupCode {
        #[arg(long)]
        state_dir: Option<PathBuf>,
    },
}

impl ServeArgs {
    /// The same options as command-line arguments, for the supervisor to pass on.
    fn to_args(&self) -> Vec<std::ffi::OsString> {
        let mut args: Vec<std::ffi::OsString> = vec!["--port".into(), self.port.to_string().into(), "--tmux".into(), self.tmux.clone().into()];
        if let Some(socket) = &self.tmux_socket {
            args.extend(["--tmux-socket".into(), socket.into()]);
        }
        if let Some(dir) = &self.state_dir {
            args.extend(["--state-dir".into(), dir.into()]);
        }
        if let Some(dir) = &self.claude_dir {
            args.extend(["--claude-dir".into(), dir.into()]);
        }
        args.extend(["--proc-dir".into(), self.proc_dir.clone().into()]);
        args.extend(["--pods-dir".into(), self.pods_dir.clone().into()]);
        if let Some(name) = &self.public_host {
            args.extend(["--public-host".into(), name.into()]);
        }
        args
    }

    fn config(&self) -> Config {
        Config {
            port: self.port,
            tmux: self.tmux.clone(),
            tmux_socket: self.tmux_socket.clone(),
            state_dir: self.state_dir.clone().unwrap_or_else(config::default_state_dir),
            claude_dir: self.claude_dir.clone().unwrap_or_else(config::default_claude_dir),
            proc_dir: self.proc_dir.clone(),
            pods_dir: self.pods_dir.clone(),
            home: config::home(),
            upload_limit: config::UPLOAD_LIMIT,
            nvidia_smi: config::find_nvidia_smi(),
            agy: config::find_agy(),
            cloudflared: config::find_cloudflared(),
            public_host: self.public_host.as_deref().map(str::trim).filter(|name| !name.is_empty()).map(str::to_ascii_lowercase),
            gpu_wait: config::GPU_WAIT,
            disks: config::default_disks(),
            sample_gap: config::SAMPLE_GAP,
            tools_dir: config::default_tools_dir(),
            papers_dir: config::default_papers_dir(),
            ping: config::PING,
        }
    }
}

fn main() -> ExitCode {
    let cli = Cli::parse();
    let result = match cli.command {
        Command::Serve(args) => serve(args.config()),
        Command::Supervise { serve, log_file } => {
            let config = serve.config();
            check_tmux(&config).and_then(|()| {
                labdeck::supervise::run(serve.to_args(), &config.state_dir, &log_file.unwrap_or_else(config::default_log_file))
            })
        }
        Command::Stop { state_dir } => {
            let stopped = labdeck::supervise::stop(&state_dir.unwrap_or_else(config::default_state_dir));
            println!("{}", if stopped { "stopped" } else { "not running" });
            Ok(())
        }
        Command::Status { port, state_dir } => {
            let state_dir = state_dir.unwrap_or_else(config::default_state_dir);
            match labdeck::supervise::status(&state_dir, port) {
                Some(Some(pid)) => println!("running on port {port} (pid {pid})"),
                Some(None) => println!("running on port {port}"),
                None => {
                    println!("not running on port {port}");
                    return ExitCode::FAILURE;
                }
            }
            // The door outside, while it is open: its address is new every time.
            if let Ok(address) = std::fs::read_to_string(labdeck::outside::note(&state_dir)) {
                println!("outside  {}", address.trim());
            }
            Ok(())
        }
        Command::SetupCode { state_dir } => setup_code(state_dir.unwrap_or_else(config::default_state_dir)),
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

fn setup_code(state_dir: PathBuf) -> Result<(), String> {
    use labdeck::auth::Clock;
    config::prepare_state_dir(&state_dir).map_err(|e| format!("cannot prepare {}: {e}", state_dir.display()))?;
    let store = labdeck::store::Store::open(&state_dir).map_err(|e| format!("cannot open the database: {e}"))?;
    let code = labdeck::auth::create_setup_code(&store, labdeck::auth::SystemClock.now()).map_err(|e| e.to_string())?;
    println!("Setup code: {}-{}-{}", &code[0..4], &code[4..8], &code[8..12]);
    println!("Valid for 10 minutes, for one use. Enter it on the labdeck sign-in page.");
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
        let state = AppState::new(config, instance, Arc::new(labdeck::auth::SystemClock))?;
        app::start_background(&state);
        tracing::info!(port, "listening on 127.0.0.1");
        let terminals = state.terminals.clone();
        let served = tokio::select! {
            result = axum::serve(listener, app::build(state)) => result.map_err(|e| e.to_string()),
            _ = shutdown() => Ok(()),
        };
        // Open terminals may have zoomed a pane; give the windows back as they were.
        terminals.shutdown().await;
        served
    })
}

async fn shutdown() {
    use tokio::signal::unix::{signal, SignalKind};
    let mut term = signal(SignalKind::terminate()).expect("signal handler");
    let mut int = signal(SignalKind::interrupt()).expect("signal handler");
    tokio::select! { _ = term.recv() => {}, _ = int.recv() => {} }
}
