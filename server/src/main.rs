use std::{
    io::{Read, Write},
    net::{Ipv4Addr, SocketAddr, TcpStream},
    time::Duration,
};

use anyhow::{Context, bail};
use fbooks::{accounts, app, database, deletion, extract, seed, session, settings::Settings};
use tokio::{net::TcpListener, signal::unix};

const PORT: u16 = 8000;
/// How often accounts whose download time is over, and sessions that ran out, are deleted.
const PURGE_EVERY: Duration = Duration::from_secs(60 * 60);

const USAGE: &str =
    "usage: fbooks [serve | healthcheck | seed [tags.json] | dump-openapi | reset-test-database]";

#[tokio::main]
async fn main() -> anyhow::Result<()> {
    let command = std::env::args().nth(1);
    match command.as_deref() {
        None | Some("serve") => serve().await,
        Some("healthcheck") => healthcheck(),
        Some("seed") => {
            let json = match std::env::args().nth(2) {
                Some(path) => {
                    std::fs::read_to_string(&path).with_context(|| format!("cannot read {path}"))?
                }
                None => seed::DEFAULT_TAGS.to_owned(),
            };
            let tags = seed::parse(&json).context("the tag file is not as expected")?;
            let settings = Settings::from_env()?;
            let db = database::connect(&settings.database_url).await?;
            let created = seed::tags(&db, &tags).await.context("nothing was loaded")?;
            println!("created {created} tags");
            Ok(())
        }
        Some("dump-openapi") => {
            println!("{}", app::openapi().to_pretty_json()?);
            Ok(())
        }
        Some("reset-test-database") => {
            let settings = Settings::from_env()?;
            if settings.is_production() {
                bail!("reset-test-database only works with FBOOKS_MODE=development");
            }
            let name = database::recreate_test_database(&settings.database_url).await?;
            println!("database {name} is empty and ready");
            Ok(())
        }
        Some(other) => bail!("unknown command {other:?}\n{USAGE}"),
    }
}

async fn serve() -> anyhow::Result<()> {
    tracing_subscriber::fmt()
        .with_env_filter(
            tracing_subscriber::EnvFilter::try_from_default_env().unwrap_or_else(|_| "info".into()),
        )
        .init();
    let settings = Settings::from_env()?;
    // In development only this computer can reach it. In production it runs in a container that
    // publishes no port: only Caddy can reach it.
    let ip = if settings.is_production() {
        Ipv4Addr::UNSPECIFIED
    } else {
        Ipv4Addr::LOCALHOST
    };
    extract::check_tools().map_err(anyhow::Error::msg)?;
    let db = database::connect(&settings.database_url).await?;
    accounts::apply_owner_list(&db, &settings)
        .await
        .context("cannot apply FBOOKS_OWNER_EMAILS")?;
    let listener = TcpListener::bind((ip, PORT))
        .await
        .with_context(|| format!("cannot listen on port {PORT}"))?;
    tracing::info!("listening on {}", listener.local_addr()?);
    let app = app::App::new(settings, db);
    app.storage
        .prepare()
        .context("cannot write to FBOOKS_FILE_STORAGE_DIR")?;
    tokio::spawn(purge_regularly(app.clone()));
    let router = app::router(app);
    axum::serve(
        listener,
        router.into_make_service_with_connect_info::<SocketAddr>(),
    )
    .with_graceful_shutdown(stop_requested()?)
    .await?;
    Ok(())
}

/// At start, then every hour.
async fn purge_regularly(app: app::App) {
    let mut every = tokio::time::interval(PURGE_EVERY);
    loop {
        every.tick().await;
        if let Err(error) = deletion::purge_due(&app).await {
            tracing::error!("could not delete the accounts that are due: {error:?}");
        }
        if let Err(error) = session::delete_expired(&app.db).await {
            tracing::error!("could not delete old sessions: {error}");
        }
    }
}

/// Resolves on Ctrl-C or on the SIGTERM that Docker sends to stop a container.
fn stop_requested() -> anyhow::Result<impl Future<Output = ()>> {
    let mut terminate = unix::signal(unix::SignalKind::terminate())?;
    let mut interrupt = unix::signal(unix::SignalKind::interrupt())?;
    Ok(async move {
        tokio::select! {
            _ = terminate.recv() => {}
            _ = interrupt.recv() => {}
        }
    })
}

/// For Docker: succeeds when the server in this container answers and can reach its database.
fn healthcheck() -> anyhow::Result<()> {
    let address = SocketAddr::from((Ipv4Addr::LOCALHOST, PORT));
    let timeout = Duration::from_secs(5);
    let mut stream = TcpStream::connect_timeout(&address, timeout)?;
    stream.set_read_timeout(Some(timeout))?;
    stream
        .write_all(b"GET /api/healthz HTTP/1.1\r\nHost: localhost\r\nConnection: close\r\n\r\n")?;
    let mut status_line = [0; 12];
    stream.read_exact(&mut status_line)?;
    if &status_line != b"HTTP/1.1 200" {
        bail!("unhealthy: {}", String::from_utf8_lossy(&status_line));
    }
    Ok(())
}
