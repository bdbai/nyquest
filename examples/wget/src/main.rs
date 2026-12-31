//! A minimal `wget` built on the blocking API with download progress.
//!
//! Usage: `wget [--no-caching] <url>`
//!
//! - The file name is guessed from the `Content-Disposition` response header,
//!   falling back to the last URL path component (`index.html` if none).
//! - If stdout is a terminal, the body is saved to a new file in CWD.
//! - Otherwise (piped), the body is streamed to stdout.
//! - A progress bar is drawn on stderr.
//! - `--no-caching` instructs the backend to bypass caches.

use std::{
    env,
    fs::File,
    io::{self, IsTerminal as _, Write as _},
    process,
};

use indicatif::{ProgressBar, ProgressDrawTarget, ProgressStyle};
use nyquest::blocking::Request;

fn main() {
    nyquest_preset::register();

    let mut no_caching = false;
    let mut url: Option<String> = None;
    for arg in env::args().skip(1) {
        if arg == "--no-caching" {
            no_caching = true;
        } else if url.is_none() {
            url = Some(arg);
        } else {
            eprintln!("Unexpected argument: {arg}");
            eprintln!("Usage: wget [--no-caching] <url>");
            process::exit(2);
        }
    }
    let Some(url) = url else {
        eprintln!("Usage: wget [--no-caching] <url>");
        process::exit(2);
    };

    let client = {
        let builder = nyquest::ClientBuilder::default();
        let builder = if no_caching {
            builder.no_caching()
        } else {
            builder
        };
        builder.build_blocking().expect("Failed to build client")
    };

    let pb = ProgressBar::with_draw_target(None, ProgressDrawTarget::stderr());
    // NOTE: the template stays ASCII-only on purpose, so that width
    // calculation via `chars().count()` (indicatif without `unicode-width`)
    // is exact. The file name is printed on its own line instead of `{msg}`.
    pb.set_style(
        ProgressStyle::with_template(
            "[{wide_bar:.cyan/blue}] {bytes}/{total_bytes} ({bytes_per_sec}, {eta})",
        )
        .unwrap()
        .progress_chars("#>-"),
    );

    let to_file = io::stdout().is_terminal();
    let result = download(&client, &url, &pb, to_file);
    pb.finish_and_clear();
    match result {
        Ok(msg) => {
            if to_file {
                println!("{msg}");
            } else {
                // Stdout carries the body; keep the summary on stderr.
                eprintln!("{msg}");
            }
        }
        Err(err) => {
            eprintln!("Failed to download {url}: {err}");
            process::exit(1);
        }
    }
}

fn download(
    client: &nyquest::BlockingClient,
    url: &str,
    pb: &ProgressBar,
    to_file: bool,
) -> nyquest::Result<String> {
    let on_progress = {
        let pb = pb.clone();
        move |p: nyquest::Progress| {
            if let Some(total) = p.download_total {
                pb.set_length(total);
            }
            pb.set_position(p.downloaded);
        }
    };
    let res = client
        .request_with_progress(Request::get(url.to_owned()), on_progress)?
        .with_successful_status()?;

    let content_disposition = res.get_header("content-disposition").unwrap_or_default();
    let file_name = guess_file_name(url, &content_disposition);
    if to_file {
        pb.println(format!("Saving to: {file_name}"));
    } else {
        pb.println(format!("Downloading from {url}"));
    }
    let content_length = res.content_length();
    if let Some(total) = content_length {
        pb.set_length(total);
    }

    let mut body = res.into_read();
    if to_file {
        let mut file = File::create_new(&file_name)?;
        let result = io::copy(&mut body, &mut file).and_then(|count| file.flush().map(|()| count));
        drop(file);
        let downloaded = result.inspect_err(|_| {
            let _ = std::fs::remove_file(&file_name);
        })?;
        Ok(format!("Saved to {file_name} ({downloaded} bytes)"))
    } else {
        let mut stdout = io::stdout().lock();
        let downloaded = io::copy(&mut body, &mut stdout)?;
        stdout.flush()?;
        Ok(format!("Downloaded {downloaded} bytes from {url}"))
    }
}

/// Guess the file name from the `Content-Disposition` header, falling back to
/// the last component of the URL path (`index.html` if none).
fn guess_file_name(url: &str, content_disposition: &[String]) -> String {
    if let Some(name) = content_disposition
        .iter()
        .filter_map(|h| file_name_from_content_disposition(h))
        .find(|name| safe_file_name(name))
    {
        return name.to_owned();
    }
    // Platform-backed parsing handles percent-decoding normalization,
    // trailing slashes, and query/fragment stripping.
    if let Ok(parsed) = nyquest::Url::parse(url) {
        if let Some(name) = parsed
            .path()
            .rsplit('/')
            .next()
            .filter(|s| safe_file_name(s))
        {
            return name.to_owned();
        }
    }
    "index.html".to_owned()
}

// Accept a single file name on both Windows and Unix, including for URL fallbacks.
fn safe_file_name(name: &str) -> bool {
    if name.is_empty()
        || name.ends_with(['.', ' '])
        || name.contains(['/', '\\', ':'])
        || name.chars().any(char::is_control)
    {
        return false;
    }
    // Windows reserves device names even with an extension.
    let stem = name
        .split('.')
        .next()
        .unwrap()
        .trim_end()
        .to_ascii_uppercase();
    !matches!(
        stem.as_str(),
        "CON" | "PRN" | "AUX" | "NUL" | "CONIN$" | "CONOUT$"
    ) && !matches!(
        stem.strip_prefix("COM")
            .or_else(|| stem.strip_prefix("LPT")),
        Some("1" | "2" | "3" | "4" | "5" | "6" | "7" | "8" | "9" | "¹" | "²" | "³")
    )
}

fn file_name_from_content_disposition(header: &str) -> Option<&str> {
    header.split(';').find_map(|param| {
        let (key, value) = param.split_once('=')?;
        if key.trim().eq_ignore_ascii_case("filename") {
            let name = value.trim().trim_matches('"').trim();
            (!name.is_empty()).then_some(name)
        } else {
            None
        }
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn guess_file_name_cases() {
        nyquest_preset::register();
        assert_eq!(
            guess_file_name("https://example.com/files/a.zip", &[]),
            "a.zip"
        );
        // Fragment is stripped.
        assert_eq!(
            guess_file_name("https://example.com/files/a.zip#sha256=abc", &[]),
            "a.zip"
        );
        // Header wins over the URL.
        assert_eq!(
            guess_file_name(
                "https://example.com/download?id=1",
                &["attachment; filename=\"b.tar.gz\"".into()],
            ),
            "b.tar.gz"
        );
        // Unsafe header names fall back to the URL, which must also be safe.
        for name in [
            "../parent.txt",
            r"..\parent.txt",
            "/absolute",
            r"C:\other.txt",
            ".",
            "..",
            "NUL.txt",
            "con",
            "lpt2.log",
            "name:stream",
        ] {
            let header = format!("attachment; filename=\"{name}\"");
            assert_eq!(
                guess_file_name("https://example.test/fallback", &[header]),
                "fallback"
            );
        }
        assert_eq!(
            guess_file_name("https://example.test/NUL.txt", &[]),
            "index.html"
        );
        // Nothing usable falls back to index.html.
        assert_eq!(guess_file_name("https://example.com/", &[]), "index.html");
    }
}
