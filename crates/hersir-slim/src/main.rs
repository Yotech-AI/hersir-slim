use std::time::Duration;

use clap::{Parser, Subcommand};
use hersir_slim::client::Client;
use hersir_slim::paths::Paths;
use serde_json::{json, Value};

/// One chat with a Chief that coordinates your coding CLIs across projects.
#[derive(Parser)]
#[command(name = "hersir-slim", version, about)]
struct Cli {
    #[command(subcommand)]
    command: Command,
}

#[derive(Subcommand)]
enum Command {
    /// Run the program in this terminal until Ctrl-C.
    Serve {
        /// The port to listen on; another free one is taken when it is in use.
        #[arg(long, default_value_t = 4517)]
        port: u16,
    },
    /// Open the chat in a window of its own (starts the program when it isn't running).
    Open {
        /// Only print the address.
        #[arg(long)]
        print: bool,
        /// Open it as a tab in your default browser instead of a window of its own.
        #[arg(long)]
        browser: bool,
    },
    /// Say whether the program runs, and where the projects stand.
    Status,
    /// Add a project: a folder that is a Git checkout, a repository to clone, or both.
    Add {
        folder: String,
        /// The Git repository's address.
        #[arg(long)]
        repo: Option<String>,
        /// Start the project from zero: a new repository with a first hersir.md.
        #[arg(long)]
        create: bool,
    },
    /// Say something to the Chief from the command line. The answer appears in the chat.
    Say { text: Vec<String> },
    /// Stop the running program.
    Stop,
    /// The Chief's tools as an MCP server on standard input and output, for a coding CLI or desktop app.
    Mcp,
}

fn main() {
    let cli = Cli::parse();
    let paths = Paths::from_env();
    let result = match cli.command {
        Command::Serve { port } => {
            tracing_subscriber::fmt().with_env_filter(tracing_subscriber::EnvFilter::try_from_default_env().unwrap_or_else(|_| "info".into())).with_ansi(std::io::IsTerminal::is_terminal(&std::io::stderr())).with_writer(std::io::stderr).init();
            tokio::runtime::Builder::new_multi_thread().enable_all().build().map_err(anyhow::Error::from).and_then(|rt| rt.block_on(hersir_slim::serve(paths, port)))
        }
        Command::Mcp => hersir_slim::mcp::run(&paths),
        other => {
            // A reader that has heard enough (`hersir-slim status | head -1`) ends the command quietly.
            #[cfg(unix)]
            // SAFETY: sets how this process answers one signal, before it does anything else.
            unsafe {
                libc::signal(libc::SIGPIPE, libc::SIG_DFL);
            }
            run(other, &paths)
        }
    };
    if let Err(e) = result {
        eprintln!("{e}");
        std::process::exit(1);
    }
}

fn run(command: Command, paths: &Paths) -> anyhow::Result<()> {
    match command {
        Command::Open { print, browser } => {
            let c = Client::find_or_start(paths)?;
            let url = c.url()?;
            if print {
                println!("{url}");
                eprintln!("(This address works once, within a minute. After that the browser remembers the way in.)");
                return Ok(());
            }
            let quiet = |cmd: &mut std::process::Command| cmd.stdin(std::process::Stdio::null()).stdout(std::process::Stdio::null()).stderr(std::process::Stdio::null()).spawn().is_ok();
            // A window of its own, without tabs or an address bar, when a Chromium-family browser is installed.
            let own_window = !browser && ["chromium", "chromium-browser", "google-chrome-stable", "google-chrome", "brave", "brave-browser", "microsoft-edge"]
                .iter().filter_map(|b| which::which(b).ok()).any(|b| quiet(std::process::Command::new(b).arg(format!("--app={url}"))));
            if !own_window && !quiet(std::process::Command::new(if cfg!(target_os = "macos") { "open" } else { "xdg-open" }).arg(&url)) {
                println!("Open this address in your browser within a minute: {url}");
            } else {
                println!("Hersir Slim is open. (Its address, should you need it: `hersir-slim open --print`.)");
            }
        }
        Command::Status => match Client::find(paths) {
            None => println!("Hersir Slim isn't running. Start it with `hersir-slim open`."),
            Some(c) => {
                let s = c.get("/api/state")?;
                println!("Hersir Slim runs at http://127.0.0.1:{}/ (open it with `hersir-slim open`).", c.port);
                println!("The Chief is {}.", if s["chief"]["busy"] == true { "busy" } else { "idle" });
                let projects = s["projects"].as_array().cloned().unwrap_or_default();
                if projects.is_empty() {
                    println!("No projects yet. Add one with `hersir-slim add <folder>`.");
                }
                for p in projects {
                    let job = p["job"]["title"].as_str().map(|t| format!(" — {t}")).unwrap_or_default();
                    println!("  {:<24} {}{}", p["name"].as_str().unwrap_or(""), p["status"].as_str().unwrap_or(""), job);
                }
            }
        },
        Command::Add { folder, repo, create } => {
            let folder = std::path::absolute(hersir_slim::paths::expand(&folder))?;
            let c = Client::find_or_start(paths)?;
            let r = c.post("/api/projects", &json!({ "folder": folder, "repo": repo, "create": create }))?;
            println!("{} {} ({}).", if r["existed"] == true { "Already added:" } else { "Added" }, r["project"]["name"].as_str().unwrap_or(""), r["project"]["folder"].as_str().unwrap_or(""));
            for n in r["notes"].as_array().into_iter().flatten().filter_map(Value::as_str) {
                println!("{n}");
            }
        }
        Command::Say { text } => {
            let c = Client::find_or_start(paths)?;
            c.post("/api/messages", &json!({ "text": text.join(" ") }))?;
            println!("Sent. The Chief answers in the chat (`hersir-slim open` shows it).");
        }
        Command::Stop => match Client::find(paths) {
            None => println!("Hersir Slim isn't running."),
            Some(c) => {
                let said = c.post("/api/quit", &json!({}))?;
                // Stopped is when the process is gone, not when it stops answering: it ends its sessions first.
                let process = said["pid"].as_u64().map(|pid| std::path::PathBuf::from(format!("/proc/{pid}")));
                let gone = || match &process {
                    Some(p) if std::path::Path::new("/proc/self").exists() => !p.exists(),
                    _ => Client::find(paths).is_none(),
                };
                let mut stopped = false;
                for _ in 0..200 {
                    std::thread::sleep(Duration::from_millis(100));
                    if gone() {
                        stopped = true;
                        break;
                    }
                }
                println!("{}", if stopped { "Stopped." } else { "Hersir Slim was asked to stop but is still there. Look at its log, or end it yourself." });
            }
        },
        Command::Serve { .. } | Command::Mcp => unreachable!(),
    }
    Ok(())
}
