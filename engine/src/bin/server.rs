//! musisearch HTTP server.
//!
//! Usage: musisearch-server [--corpus DIR] [--index-file FILE] [--rebuild-index] [--port 8080] [--host 127.0.0.1]
//! The corpus defaults to $MUSISEARCH_CORPUS, then `../corpus` relative to the cwd.

use musisearch_engine::{Catalog, CatalogLoadOptions, api};
use std::path::PathBuf;
use std::sync::Arc;

#[tokio::main]
async fn main() -> anyhow::Result<()> {
    tracing_subscriber::fmt()
        .with_env_filter(
            tracing_subscriber::EnvFilter::try_from_default_env().unwrap_or_else(|_| "info".into()),
        )
        .init();

    let mut corpus: Option<PathBuf> = None;
    let mut index_file: Option<PathBuf> = None;
    let mut rebuild_index = false;
    let mut port: u16 = 8080;
    let mut host = String::from("127.0.0.1");
    let mut args = std::env::args().skip(1);
    while let Some(a) = args.next() {
        match a.as_str() {
            "--corpus" => corpus = args.next().map(PathBuf::from),
            "--index-file" => index_file = args.next().map(PathBuf::from),
            "--rebuild-index" => rebuild_index = true,
            "--port" => {
                port = args
                    .next()
                    .and_then(|p| p.parse().ok())
                    .ok_or_else(|| anyhow::anyhow!("--port needs a number"))?
            }
            "--host" => {
                host = args
                    .next()
                    .ok_or_else(|| anyhow::anyhow!("--host needs a value"))?
            }
            "-h" | "--help" => {
                println!(
                    "musisearch-server [--corpus DIR] [--index-file FILE] [--rebuild-index] [--port 8080] [--host 127.0.0.1]\n  env MUSISEARCH_CORPUS overrides the default corpus dir (../corpus)"
                );
                return Ok(());
            }
            other => anyhow::bail!("unknown argument: {other}"),
        }
    }
    let corpus = corpus
        .or_else(|| std::env::var_os("MUSISEARCH_CORPUS").map(PathBuf::from))
        .unwrap_or_else(|| PathBuf::from("../corpus"));

    tracing::info!("loading catalog from {}", corpus.display());
    let dir = corpus.clone();
    let idx = index_file.clone();
    let cat = tokio::task::spawn_blocking(move || {
        Catalog::load_or_build(
            &dir,
            &CatalogLoadOptions {
                index_file: idx,
                rebuild: rebuild_index,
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
    let app = api::router(Arc::new(cat));
    let listener = tokio::net::TcpListener::bind((host.as_str(), port)).await?;
    tracing::info!("listening on http://{}", listener.local_addr()?);
    axum::serve(listener, app)
        .with_graceful_shutdown(async {
            let _ = tokio::signal::ctrl_c().await;
        })
        .await?;
    Ok(())
}
