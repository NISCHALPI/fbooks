//! PDFs are opened only by poppler, each run a process of its own under `prlimit`.

use std::{path::Path, process::Stdio, time::Duration};

use tokio::{io::AsyncReadExt, process::Command};

use super::{Extracted, MAX_AUTHOR, MAX_DESCRIPTION, MAX_TITLE, Refused, blocking, clean, cover};

const TIME_LIMIT: Duration = Duration::from_secs(20);
const MEMORY_LIMIT: u64 = 1024 * 1024 * 1024;
/// The largest file a tool may write, which is the picture of the first page.
const WRITE_LIMIT: u64 = 100 * 1024 * 1024;
/// How much of what a tool prints is read. Plenty to tell a title, or a text page from a scan.
const OUTPUT_LIMIT: u64 = 256 * 1024;
/// Fewer letters than this on the first pages means it is a scan.
const MIN_TEXT_CHARS: usize = 40;

/// The programs uploads need. The server does not start without them: skipping the memory limit
/// quietly would be worse.
pub fn check_tools() -> Result<(), String> {
    let folders = std::env::var_os("PATH").unwrap_or_default();
    for tool in ["prlimit", "pdfinfo", "pdftotext", "pdftoppm"] {
        if !std::env::split_paths(&folders).any(|folder| folder.join(tool).is_file()) {
            return Err(format!(
                "{tool} is not installed: fbooks needs poppler and prlimit"
            ));
        }
    }
    Ok(())
}

/// What the tool printed, if it finished well. `None` for anything else, including a timeout.
async fn run(tool: &str, args: &[&std::ffi::OsStr]) -> Option<Vec<u8>> {
    let mut child = Command::new("prlimit")
        .arg(format!("--as={MEMORY_LIMIT}"))
        .arg(format!("--cpu={}", TIME_LIMIT.as_secs()))
        .arg(format!("--fsize={WRITE_LIMIT}"))
        .arg("--")
        .arg(tool)
        .args(args)
        // The tools parse hostile input: they get none of our secrets.
        .env_clear()
        .env("PATH", std::env::var_os("PATH").unwrap_or_default())
        .env("HOME", "/tmp")
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        // Also when the upload is abandoned.
        .kill_on_drop(true)
        .spawn()
        .inspect_err(|error| tracing::error!("cannot run {tool}: {error}"))
        .ok()?;
    let stdout = child.stdout.take()?;
    let finished = async {
        let mut printed = Vec::new();
        stdout
            .take(OUTPUT_LIMIT)
            .read_to_end(&mut printed)
            .await
            .ok()?;
        // More than we read: enough is as good as all, and the process is killed on return.
        if printed.len() as u64 == OUTPUT_LIMIT {
            return Some(printed);
        }
        child.wait().await.ok()?.success().then_some(printed)
    };
    tokio::time::timeout(TIME_LIMIT, finished).await.ok()?
}

pub async fn read(path: &Path, work: &Path) -> Result<Extracted, Refused> {
    let utf8 = ["-enc", "UTF-8"].map(std::ffi::OsStr::new);
    let info_args = [utf8[0], utf8[1], path.as_os_str()];
    let text_args = [
        "-f".as_ref(),
        "1".as_ref(),
        "-l".as_ref(),
        "5".as_ref(),
        utf8[0],
        utf8[1],
        path.as_os_str(),
        "-".as_ref(),
    ];
    let (info, text) = tokio::join!(run("pdfinfo", &info_args), run("pdftotext", &text_args));
    if info.is_none() && text.is_none() {
        // Broken, or protected by a password.
        return Err(Refused::Damaged);
    }

    let info = info.unwrap_or_default();
    let info = String::from_utf8_lossy(&info);
    let field = |name: &str| {
        info.lines()
            .filter_map(|line| line.split_once(':'))
            .find(|(key, _)| key.trim() == name)
            .map(|(_, value)| value)
    };
    let has_text_layer = text.map(|text| {
        String::from_utf8_lossy(&text)
            .chars()
            .filter(|c| !c.is_whitespace() && !c.is_control())
            .nth(MIN_TEXT_CHARS - 1)
            .is_some()
    });

    let prefix = work.join("cover");
    let args = [
        "-f".as_ref(),
        "1".as_ref(),
        "-l".as_ref(),
        "1".as_ref(),
        "-png".as_ref(),
        "-singlefile".as_ref(),
        "-scale-to".as_ref(),
        "900".as_ref(),
        path.as_os_str(),
        prefix.as_os_str(),
    ];
    let cover_webp = match run("pdftoppm", &args).await {
        Some(_) => {
            let picture = prefix.with_extension("png");
            blocking(move || {
                std::fs::read(picture)
                    .ok()
                    .and_then(|png| cover::to_webp(&png))
            })
            .await?
        }
        None => None,
    };

    Ok(Extracted {
        title: field("Title").and_then(|v| clean(v, MAX_TITLE, false)),
        author: field("Author").and_then(|v| clean(v, MAX_AUTHOR, false)),
        description: field("Subject").and_then(|v| clean(v, MAX_DESCRIPTION, false)),
        language: None,
        has_text_layer,
        cover_webp,
    })
}
