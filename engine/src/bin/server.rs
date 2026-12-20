//! musisearch HTTP server. Run with `--help` for flags and environment variables.
//! Every flag that takes a value has an env equivalent; flags win over env.

use musisearch_engine::api::{self, AllowedOrigins, ServerConfig, routes};
use musisearch_engine::{Catalog, CatalogLoadOptions};
use std::net::SocketAddr;
use std::path::PathBuf;
use std::sync::Arc;

const USAGE: &str = "\
musisearch-server: melody search HTTP API

USAGE:
  musisearch-server [OPTIONS]

OPTIONS (flags win over the matching environment variable):
  --corpus DIR           corpus directory            env MUSISEARCH_CORPUS      default ../corpus
  --index-file FILE      load/save a .msidx snapshot env MUSISEARCH_INDEX_FILE  default none
  --rebuild-index        ignore and rewrite the snapshot at --index-file
  --host ADDR            bind address                env MUSISEARCH_HOST        default 127.0.0.1
  --port N               bind port                   env MUSISEARCH_PORT        default 8080
  --allow-origin ORIGIN  CORS origin, exact string (e.g. https://musisearch.pages.dev);
                         repeatable. '*' allows any origin (dev only).
                         env MUSISEARCH_ALLOWED_ORIGINS (comma-separated)
                         default http://localhost:5173,http://127.0.0.1:5173
  --rate-limit N         POST /api/search requests per minute per client IP; GET routes
                         get 10x. 0 disables.  env MUSISEARCH_RATE_LIMIT  default 60
  --trust-proxy          take the client IP from the left-most X-Forwarded-For entry
                         (only behind a proxy that sets it, e.g. Caddy).
                         env MUSISEARCH_TRUST_PROXY=1   default off (socket peer address)
  -h, --help             print this help

Fixed limits: search body <= 64 KB (413), <= 256 notes+rests per query (400),
10 s request timeout (503). Responses are gzip/br compressed when accepted.
Shuts down gracefully on Ctrl+C or SIGTERM.";

#[derive(Default)]
struct Args {
    corpus: Option<PathBuf>,
    index_file: Option<PathBuf>,
    rebuild_index: bool,
    host: Option<String>,
    port: Option<u16>,
    origins: Vec<String>,
    rate_limit: Option<u32>,
    trust_proxy: bool,
}

fn env_str(key: &str) -> Option<String> {
    std::env::var(key).ok().filter(|v| !v.trim().is_empty())
}

fn env_flag(key: &str) -> bool {
    env_str(key).is_some_and(|v| {
        matches!(
            v.trim().to_ascii_lowercase().as_str(),
            "1" | "true" | "yes" | "on"
        )
    })
}

fn parse_num<T: std::str::FromStr>(v: Option<String>, what: &str) -> anyhow::Result<T> {
    v.as_deref()
        .and_then(|p| p.trim().parse().ok())
        .ok_or_else(|| anyhow::anyhow!("{what} needs a non-negative integer"))
}

/// `Ok(None)` means `--help` was printed.
fn parse_args() -> anyhow::Result<Option<Args>> {
    let mut a = Args::default();
    let mut it = std::env::args().skip(1);
    while let Some(arg) = it.next() {
        match arg.as_str() {
            "--corpus" => a.corpus = it.next().map(PathBuf::from),
            "--index-file" => a.index_file = it.next().map(PathBuf::from),
            "--rebuild-index" => a.rebuild_index = true,
            "--port" => a.port = Some(parse_num(it.next(), "--port")?),
            "--host" => {
                a.host = Some(
                    it.next()
                        .ok_or_else(|| anyhow::anyhow!("--host needs a value"))?,
                )
            }
            "--allow-origin" => a.origins.push(
                it.next()
                    .ok_or_else(|| anyhow::anyhow!("--allow-origin needs a value"))?,
            ),
            "--rate-limit" => a.rate_limit = Some(parse_num(it.next(), "--rate-limit")?),
            "--trust-proxy" => a.trust_proxy = true,
            "-h" | "--help" => {
                println!("{USAGE}");
                return Ok(None);
            }
            other => anyhow::bail!("unknown argument: {other} (see --help)"),
        }
    }
    // Env fallbacks.
    a.corpus = a
        .corpus
        .or_else(|| env_str("MUSISEARCH_CORPUS").map(PathBuf::from));
    a.index_file = a
        .index_file
        .or_else(|| env_str("MUSISEARCH_INDEX_FILE").map(PathBuf::from));
    a.host = a.host.or_else(|| env_str("MUSISEARCH_HOST"));
    if a.port.is_none() && env_str("MUSISEARCH_PORT").is_some() {
        a.port = Some(parse_num(env_str("MUSISEARCH_PORT"), "MUSISEARCH_PORT")?);
    }
    if a.origins.is_empty()
        && let Some(v) = env_str("MUSISEARCH_ALLOWED_ORIGINS")
    {
        a.origins = v.split(',').map(str::to_string).collect();
    }
    if a.rate_limit.is_none() && env_str("MUSISEARCH_RATE_LIMIT").is_some() {
        a.rate_limit = Some(parse_num(
            env_str("MUSISEARCH_RATE_LIMIT"),
            "MUSISEARCH_RATE_LIMIT",
        )?);
    }
    a.trust_proxy = a.trust_proxy || env_flag("MUSISEARCH_TRUST_PROXY");
    Ok(Some(a))
}

async fn shutdown_signal() {
    let ctrl_c = async {
        let _ = tokio::signal::ctrl_c().await;
    };
    #[cfg(unix)]
    let terminate = async {
        match tokio::signal::unix::signal(tokio::signal::unix::SignalKind::terminate()) {
            Ok(mut s) => {
                s.recv().await;
            }
            Err(e) => {
                tracing::warn!("cannot install SIGTERM handler: {e}");
                std::future::pending::<()>().await;
            }
        }
    };
    #[cfg(not(unix))]
    let terminate = std::future::pending::<()>();
    tokio::select! {
        _ = ctrl_c => {},
        _ = terminate => {},
    }
    tracing::info!("shutdown signal received; draining connections");
}

#[tokio::main]
async fn main() -> anyhow::Result<()> {
    tracing_subscriber::fmt()
        .with_env_filter(
            tracing_subscriber::EnvFilter::try_from_default_env().unwrap_or_else(|_| "info".into()),
        )
        .init();

    let Some(args) = parse_args()? else {
        return Ok(());
    };
    let corpus = args.corpus.unwrap_or_else(|| PathBuf::from("../corpus"));
    let host = args.host.unwrap_or_else(|| "127.0.0.1".into());
    let port = args.port.unwrap_or(8080);
    let cfg = ServerConfig {
        allowed_origins: AllowedOrigins::from_list(&args.origins),
        rate_limit: args.rate_limit.unwrap_or(routes::DEFAULT_RATE_LIMIT),
        trust_proxy: args.trust_proxy,
        ..ServerConfig::default()
    };

    tracing::info!("loading catalog from {}", corpus.display());
    let dir = corpus.clone();
    let idx = args.index_file.clone();
    let rebuild = args.rebuild_index;
    let cat = tokio::task::spawn_blocking(move || {
        Catalog::load_or_build(
            &dir,
            &CatalogLoadOptions {
                index_file: idx,
                rebuild,
            },
        )
    })
    .await??
    .0;
    tracing::info!(
        "indexed {} songs, {} lines, {} notes in {} ms",
        cat.songs.len(),
        cat.lines.len(),
        cat.note_count,
        cat.build_ms
    );
    match &cfg.allowed_origins {
        AllowedOrigins::Any => tracing::warn!("CORS allows any origin (dev only)"),
        AllowedOrigins::List(l) => tracing::info!("CORS origins: {}", l.join(", ")),
    }
    if cfg.rate_limit == 0 {
        tracing::info!("rate limiting disabled");
    } else {
        tracing::info!(
            "rate limit: {}/min per IP on search (trust proxy: {})",
            cfg.rate_limit,
            cfg.trust_proxy
        );
    }
    let app = api::router_with_config(Arc::new(cat), &cfg).map_err(anyhow::Error::msg)?;
    let listener = tokio::net::TcpListener::bind((host.as_str(), port)).await?;
    tracing::info!("listening on http://{}", listener.local_addr()?);
    axum::serve(
        listener,
        app.into_make_service_with_connect_info::<SocketAddr>(),
    )
    .with_graceful_shutdown(shutdown_signal())
    .await?;
    tracing::info!("server stopped");
    Ok(())
}
