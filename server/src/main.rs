use std::path::PathBuf;
use std::process::ExitCode;
use std::sync::Arc;

use clap::{Parser, Subcommand};
use labdeck::app::{self, AppState};
use labdeck::config::{self, Config};

#[cfg(target_env = "musl")]
#[global_allocator]
static ALLOCATOR: mimalloc::MiMalloc = mimalloc::MiMalloc;

#[derive(Parser)]
#[command(name = "labdeck", version, about = "Research server console for phone, tablet and desktop browsers")]
struct Cli {
    #[command(subcommand)]
    command: Command,
}

#[derive(clap::Args, Clone)]
struct ServeArgs {
    /// Port to listen on (8770 unless the settings file names another)
    #[arg(long)]
    port: Option<u16>,
    /// tmux executable to use
    #[arg(long, env = "LABDECK_TMUX")]
    tmux: Option<PathBuf>,
    #[arg(long, hide = true)]
    tmux_socket: Option<String>,
    #[arg(long)]
    state_dir: Option<PathBuf>,
    #[arg(long)]
    claude_dir: Option<PathBuf>,
    #[arg(long, hide = true)]
    proc_dir: Option<PathBuf>,
    #[arg(long, hide = true)]
    pods_dir: Option<PathBuf>,
    /// The name this server has outside, when a tunnel brings it here (labdeck.example.com)
    #[arg(long, env = "LABDECK_PUBLIC_HOST")]
    public_host: Option<String>,
    /// xpra executable to use for X11 programs
    #[arg(long)]
    xpra: Option<PathBuf>,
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
        #[arg(long)]
        port: Option<u16>,
        #[arg(long)]
        state_dir: Option<PathBuf>,
    },
    /// Print the settings the server would run with, and the file they are read from
    Config(ServeArgs),
    /// For Claude Code's `statusLine`: keeps the limits it is told, so the server screen can
    /// show them. With a command after `--`, that command gets the same input and its line is
    /// shown; without one a short line of its own is.
    ClaudeStatus {
        #[arg(long)]
        state_dir: Option<PathBuf>,
        #[arg(last = true)]
        then: Vec<std::ffi::OsString>,
    },
    /// For an agent in a workspace of the Programs app: see and use the windows and the prompt
    /// there
    Tool {
        #[command(subcommand)]
        command: labdeck::desk_tool::client::Command,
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
        let mut args: Vec<std::ffi::OsString> = Vec::new();
        if let Some(port) = self.port {
            args.extend(["--port".into(), port.to_string().into()]);
        }
        let paths = [("--tmux", &self.tmux), ("--state-dir", &self.state_dir), ("--claude-dir", &self.claude_dir), ("--proc-dir", &self.proc_dir), ("--pods-dir", &self.pods_dir)];
        for (name, path) in paths {
            if let Some(path) = path {
                args.extend([name.into(), path.into()]);
            }
        }
        if let Some(socket) = &self.tmux_socket {
            args.extend(["--tmux-socket".into(), socket.into()]);
        }
        if let Some(name) = &self.public_host {
            args.extend(["--public-host".into(), name.into()]);
        }
        if let Some(xpra) = &self.xpra {
            args.extend(["--xpra".into(), xpra.into()]);
        }
        args
    }

    /// The command line over the settings file over the defaults.
    fn config(&self) -> Result<Config, String> {
        let settings = config::Settings::load(&config::settings_file())?;
        let given = config::Given {
            port: self.port,
            tmux: self.tmux.clone(),
            tmux_socket: self.tmux_socket.clone(),
            state_dir: self.state_dir.clone(),
            claude_dir: self.claude_dir.clone(),
            proc_dir: self.proc_dir.clone(),
            pods_dir: self.pods_dir.clone(),
            public_host: self.public_host.clone(),
            xpra: self.xpra.clone(),
        };
        Ok(config::build(given, &settings, &config::home()))
    }
}

/// The settings as the server reads them, one a line, with nothing secret among them.
fn print_config(config: &Config) {
    let file = config::settings_file();
    println!("settings file  {}{}", file.display(), if file.is_file() { "" } else { " (none; defaults are used)" });
    let optional = |path: &Option<PathBuf>| path.as_ref().map_or("none".to_string(), |path| path.display().to_string());
    println!("port           {}", config.port);
    println!("tmux           {}", config.tmux.display());
    println!("home           {}", config.home.display());
    println!("papers         {}", config.papers_dir.display());
    println!("disks          {}", config.disks.iter().map(|disk| disk.display().to_string()).collect::<Vec<_>>().join(", "));
    println!("tools          {}", config.tools_dir.display());
    println!("state          {}", config.state_dir.display());
    println!("public host    {}", config.public_host.as_deref().unwrap_or("none"));
    println!("tool ports     {}", if config.tool_ports.is_empty() { "none".to_string() } else { config.tool_ports.iter().map(u16::to_string).collect::<Vec<_>>().join(", ") });
    println!("shared pages   {}", if config.shared_pages { "listed" } else { "off" });
    println!("nvidia-smi     {}", optional(&config.nvidia_smi));
    println!("getent         {}", optional(&config.getent));
    println!("agy            {}", optional(&config.agy));
    println!("cloudflared    {}", optional(&config.cloudflared));
    println!("xpra           {}", optional(&config.xpra));
    println!("update         {}", if config.update { "takes new releases" } else { "off" });
    match &config.pods_dir {
        Some(dir) => println!("pods           {} ({})", dir.display(), config.pods_name),
        None => println!("pods           none"),
    }
}

fn main() -> ExitCode {
    let cli = Cli::parse();
    let result = match cli.command {
        Command::Serve(args) => args.config().and_then(serve),
        Command::Config(args) => args.config().map(|config| print_config(&config)),
        Command::Supervise { serve, log_file } => serve.config().and_then(|config| {
            check_tmux(&config)?;
            labdeck::supervise::run(serve.to_args(), &config.state_dir, config.port, &log_file.unwrap_or_else(config::default_log_file), config.update)
        }),
        Command::Stop { state_dir } => {
            let stopped = labdeck::supervise::stop(&state_dir.unwrap_or_else(config::default_state_dir));
            println!("{}", if stopped { "stopped" } else { "not running" });
            Ok(())
        }
        Command::Status { port, state_dir } => {
            let state_dir = state_dir.unwrap_or_else(config::default_state_dir);
            // Asked without a port, the one the server would take is meant.
            let port = port.or_else(|| config::Settings::load(&config::settings_file()).ok()?.port).unwrap_or(config::PORT);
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
        Command::ClaudeStatus { state_dir, then } => {
            claude_status(&state_dir.unwrap_or_else(config::default_state_dir), &then);
            Ok(())
        }
        Command::Tool { command } => labdeck::desk_tool::client::run(command),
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

/// A status line must never fail or stay silent because of labdeck, so nothing here is an error.
fn claude_status(state_dir: &std::path::Path, then: &[std::ffi::OsString]) {
    use std::io::{Read, Write};
    let mut input = Vec::new();
    let _ = std::io::stdin().take(1 << 20).read_to_end(&mut input);
    let told: serde_json::Value = serde_json::from_slice(&input).unwrap_or_default();
    let now = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |since| since.as_secs() as i64);
    if state_dir.is_dir() {
        labdeck::usage::record_claude(state_dir, &told, now);
    }
    let Some((program, args)) = then.split_first() else {
        println!("{}", labdeck::usage::claude_line(&told));
        return;
    };
    let child = std::process::Command::new(program).args(args).stdin(std::process::Stdio::piped()).spawn();
    if let Ok(mut child) = child {
        if let Some(mut stdin) = child.stdin.take() {
            let _ = stdin.write_all(&input);
        }
        let _ = child.wait();
    }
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
    for written in config.pods_hide_after.values().filter_map(|day| day.as_ref().err()) {
        tracing::warn!("{written}");
    }
    // A single-user console does not benefit from spawning 64–128 worker threads on big servers;
    // capping workers keeps thread stacks and allocator arenas small without hurting latency.
    let workers = std::thread::available_parallelism().map_or(2, |n| n.get().clamp(2, 4));
    let runtime = tokio::runtime::Builder::new_multi_thread()
        .worker_threads(workers)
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
        // Another program on ::1 must not keep labdeck down: it starts anyway, and the owner is
        // told, here and in the page, to use 127.0.0.1 from a browser on this server.
        let (v6, held) = match app::listen_v6(std::net::Ipv6Addr::LOCALHOST, port).await {
            app::V6::Bound(listener) => (Some(listener), false),
            app::V6::Held => (None, true),
            app::V6::Missing => (None, false),
        };
        let state = AppState::new(config, instance, Arc::new(labdeck::auth::SystemClock))?;
        app::start_background(&state);
        // Only the server run from the command line keeps the tools up: the tests' servers start
        // their tools when asked.
        tokio::spawn(labdeck::keep::tools(state.clone()));
        // Every tmux session is read from now on, so a picture drawn while no page looks is kept.
        tokio::spawn(state.terminals.clone().keep_reading());
        tracing::info!(port, ipv6 = v6.is_some(), "listening on 127.0.0.1");
        if held {
            let _ = state.ipv6_held.set(port);
            tracing::warn!("[::1]:{port} is held by another program, which a browser on this server may reach as localhost:{port}; use http://127.0.0.1:{port} there");
        }
        let router = app::build(state.clone());
        let on_v6 = async {
            match v6 {
                Some(listener) => axum::serve(listener, router.clone()).await,
                None => std::future::pending().await,
            }
        };
        let served = tokio::select! {
            result = axum::serve(listener, router.clone()) => result.map_err(|e| e.to_string()),
            result = on_v6 => result.map_err(|e| e.to_string()),
            _ = shutdown() => Ok(()),
        };
        labdeck::workspaces::leave(&state).await;
        // Open terminals may have zoomed a pane; give the windows back as they were.
        state.terminals.shutdown().await;
        served
    })
}

async fn shutdown() {
    use tokio::signal::unix::{signal, SignalKind};
    let mut term = signal(SignalKind::terminate()).expect("signal handler");
    let mut int = signal(SignalKind::interrupt()).expect("signal handler");
    tokio::select! { _ = term.recv() => {}, _ = int.recv() => {} }
}
