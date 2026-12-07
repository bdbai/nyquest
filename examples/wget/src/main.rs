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

    let file_name = guess_file_name(url, res.get_header("content-disposition").ok());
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
        // Truncate any existing file, like `curl -O` does.
        let mut file = File::create(&file_name)?;
        // Reserve disk space up front when the response size is known.
        if let Some(total) = content_length {
            file.set_len(total)?;
        }
        let downloaded = io::copy(&mut body, &mut file)?;
        // Drop the unwritten tail if the transfer ended early.
        file.set_len(downloaded)?;
        file.flush()?;
        Ok(format!("Saved to {file_name} ({downloaded} bytes)"))
    } else {
        let mut stdout = io::stdout().lock();
        let downloaded = io::copy(&mut body, &mut stdout)?;
        stdout.flush()?;
        Ok(format!("Downloaded {downloaded} bytes from {url}"))
    }
}

/// Guess the file name from the `Content-Disposition` header, falling back to
/// the last URL path component before any `#` fragment.
fn guess_file_name(url: &str, content_disposition: Option<Vec<String>>) -> String {
    if let Some(headers) = content_disposition {
        if let Some(name) = headers
            .iter()
            .filter_map(|h| file_name_from_content_disposition(h))
            .next()
        {
            return name;
        }
    }
    // TODO: use URL manipulation helpers from the backend when available
    // instead of hand-rolling parsing here.
    let before_fragment = url.split('#').next().unwrap_or(url);
    let before_query = before_fragment.split('?').next().unwrap_or(before_fragment);
    let name = before_query.rsplit('/').next().unwrap_or("");
    if name.is_empty() {
        "index.html".to_string()
    } else {
        name.to_string()
    }
}

fn file_name_from_content_disposition(header: &str) -> Option<String> {
    header.split(';').find_map(|param| {
        let (key, value) = param.split_once('=')?;
        if key.trim().eq_ignore_ascii_case("filename") {
            let name = value.trim().trim_matches('"').trim().to_string();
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
        assert_eq!(
            guess_file_name("https://example.com/files/a.zip", None),
            "a.zip"
        );
        // Fragment is stripped.
        assert_eq!(
            guess_file_name("https://example.com/files/a.zip#sha256=abc", None),
            "a.zip"
        );
        // Header wins over the URL.
        assert_eq!(
            guess_file_name(
                "https://example.com/download?id=1",
                Some(vec!["attachment; filename=\"b.tar.gz\"".into()]),
            ),
            "b.tar.gz"
        );
        // Nothing usable falls back to index.html.
        assert_eq!(guess_file_name("https://example.com/", None), "index.html");
    }
}
