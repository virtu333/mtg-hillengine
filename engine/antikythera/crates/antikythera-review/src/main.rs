//! `aky-review`: import game records into a store and serve the playback
//! UI (design §9.4).

use std::path::PathBuf;
use std::sync::Arc;

use antikythera_review::Store;
use anyhow::{Context, Result, bail};
use clap::{Parser, Subcommand};

#[derive(Parser)]
#[command(name = "aky-review", about = "Game record store and playback server")]
struct Cli {
    /// The store directory (records and index.sqlite).
    #[arg(long, default_value = "data/games")]
    store: PathBuf,
    #[command(subcommand)]
    command: Command,
}

#[derive(Subcommand)]
enum Command {
    /// Index the record files (`*.json`) in a directory.
    Import { dir: PathBuf },
    /// Serve the playback page and open it in a browser.
    ///
    /// With no target, lists the games in the store. A target is a record
    /// file (opened directly; its directory's other records are listed
    /// beside it), a directory of records, or the id of a game in the
    /// store.
    Show {
        target: Option<String>,
        #[arg(long, default_value = "127.0.0.1")]
        host: String,
        /// Another free port is used if this one is taken.
        #[arg(long, default_value_t = 8780)]
        port: u16,
        /// Print the address without opening a browser.
        #[arg(long)]
        no_open: bool,
    },
    /// Serve the JSON API and the playback page at a fixed address.
    Serve {
        #[arg(long, default_value = "127.0.0.1:8780")]
        addr: String,
    },
}

/// The store a `show` target names, and the game to open in it.
fn resolve(
    default_store: &std::path::Path,
    target: Option<&str>,
) -> Result<(Store, Option<String>)> {
    let Some(target) = target else {
        return Ok((Store::open(default_store)?, None));
    };
    let path = std::path::Path::new(target);
    if path.is_dir() {
        return Ok((Store::open_in_memory(path)?, None));
    }
    if path.is_file() {
        let dir = match path.parent() {
            Some(p) if !p.as_os_str().is_empty() => p,
            _ => std::path::Path::new("."),
        };
        let id = path
            .file_stem()
            .and_then(|s| s.to_str())
            .context("the record file has no name")?;
        return Ok((Store::open_in_memory(dir)?, Some(id.to_string())));
    }
    let store = Store::open(default_store)?;
    store.import(default_store)?;
    if store.get(target)?.is_none() {
        bail!(
            "{target} is not a record file, a directory, or a game in {}",
            default_store.display()
        );
    }
    Ok((store, Some(target.to_string())))
}

/// Open `url` in the user's browser, if this machine has one to open.
fn open_browser(url: &str) {
    let program = if cfg!(target_os = "macos") {
        "open"
    } else if std::env::var_os("DISPLAY").is_some() || std::env::var_os("WAYLAND_DISPLAY").is_some()
    {
        "xdg-open"
    } else {
        // No display (an ssh session, say): the printed address is the way in.
        return;
    };
    let _ = std::process::Command::new(program)
        .arg(url)
        .stdin(std::process::Stdio::null())
        .stdout(std::process::Stdio::null())
        .stderr(std::process::Stdio::null())
        .spawn();
}

async fn serve(store: Store, listener: tokio::net::TcpListener) -> Result<()> {
    let router =
        antikythera_review::server::router(store, Arc::new(antikythera_dsl::builtin_pool()));
    axum::serve(listener, router)
        .with_graceful_shutdown(async {
            let _ = tokio::signal::ctrl_c().await;
        })
        .await?;
    Ok(())
}

#[tokio::main]
async fn main() -> Result<()> {
    tracing_subscriber::fmt()
        .with_env_filter(
            tracing_subscriber::EnvFilter::try_from_default_env().unwrap_or_else(|_| "info".into()),
        )
        .init();
    let cli = Cli::parse();
    match cli.command {
        Command::Import { dir } => {
            let n = Store::open(&cli.store)?.import(&dir)?;
            println!("indexed {n} records into {}", cli.store.display());
        }
        Command::Show {
            target,
            host,
            port,
            no_open,
        } => {
            let (store, game) = resolve(&cli.store, target.as_deref())?;
            let n = store.import(store.dir())?;
            let listener = match tokio::net::TcpListener::bind((host.as_str(), port)).await {
                Ok(l) => l,
                Err(e) if e.kind() == std::io::ErrorKind::AddrInUse => {
                    tokio::net::TcpListener::bind((host.as_str(), 0)).await?
                }
                Err(e) => return Err(e).with_context(|| format!("binding {host}:{port}")),
            };
            let mut url = format!("http://{}/", listener.local_addr()?);
            if let Some(id) = game {
                url.push_str("#g=");
                url.push_str(&id);
            }
            println!("{n} games in {}", store.dir().display());
            println!("Serving the viewer at {url}");
            println!("Press Ctrl+C to quit.");
            if !no_open {
                open_browser(&url);
            }
            serve(store, listener).await?;
        }
        Command::Serve { addr } => {
            let store = Store::open(&cli.store)?;
            // Records dropped into the store directory are indexed on start.
            let n = store.import(store.dir())?;
            tracing::info!("{n} records in {}", cli.store.display());
            let listener = tokio::net::TcpListener::bind(&addr).await?;
            tracing::info!("review UI at http://{addr}/");
            serve(store, listener).await?;
        }
    }
    Ok(())
}
