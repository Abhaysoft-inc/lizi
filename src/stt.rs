//! Speech-to-text through a local whisper.cpp server (127.0.0.1 only),
//! plus optional auto-start of that server.

use crate::config;
use anyhow::{Context, Result};
use std::sync::Mutex;
use std::time::Duration;

/// True if something is listening on the whisper port.
fn server_up() -> bool {
    let (host, port) = config::host_port(&config::whisper_url(), 8178);
    let host = if host == "localhost" { "127.0.0.1".to_string() } else { host };
    match format!("{host}:{port}").parse::<std::net::SocketAddr>() {
        Ok(addr) => std::net::TcpStream::connect_timeout(&addr, Duration::from_millis(300)).is_ok(),
        Err(_) => false,
    }
}

/// Sends 16 kHz mono WAV bytes to whisper-server and returns the text.
pub fn transcribe(wav: Vec<u8>) -> Result<String> {
    use reqwest::blocking::multipart::{Form, Part};
    // Check first: a refused connection otherwise surfaces as a confusing body error.
    if !server_up() {
        match config::whisper_dir() {
            None => anyhow::bail!(
                "Voice isn't set up yet. Run setup.bat once (it downloads whisper.cpp and the speech model), then restart Lizi."
            ),
            Some(d) => anyhow::bail!(
                "Whisper server isn't running. Check that {} has whisper-server.exe and a ggml-*.bin model, then restart Lizi.",
                d.display()
            ),
        }
    }
    let client = reqwest::blocking::Client::builder()
        .timeout(Duration::from_secs(60))
        .no_proxy()
        .build()?;
    let form = Form::new()
        .part("file", Part::bytes(wav).file_name("speech.wav").mime_str("audio/wav")?)
        .text("temperature", "0.0")
        .text("response_format", "json")
        .text("language", config::whisper_language());
    let v: serde_json::Value = client
        .post(format!("{}/inference", config::whisper_url()))
        .multipart(form)
        .send()
        .context("Whisper server dropped the request (it may still be loading the model). Try again in a few seconds.")?
        .error_for_status()?
        .json()?;
    Ok(clean(v["text"].as_str().unwrap_or("")))
}

/// Removes Whisper's silence markers like "[BLANK_AUDIO]" and "(music)".
pub fn clean(text: &str) -> String {
    let mut out = String::new();
    let mut depth = 0i32;
    for c in text.chars() {
        match c {
            '[' | '(' => depth += 1,
            ']' | ')' => depth = (depth - 1).max(0),
            _ if depth == 0 => out.push(c),
            _ => {}
        }
    }
    let t = out.split_whitespace().collect::<Vec<_>>().join(" ");
    let t = t.trim().to_string();
    // Whisper's usual hallucinations on near-silence.
    match t.to_lowercase().trim_end_matches(['.', '!']) {
        "" | "you" | "thank you" | "thanks for watching" => String::new(),
        _ => t,
    }
}

static SERVER: Mutex<Option<std::process::Child>> = Mutex::new(None);

fn find_file(dir: &std::path::Path, pred: impl Fn(&str) -> bool) -> Option<std::path::PathBuf> {
    for sub in ["", "Release", "bin", "models"] {
        let d = dir.join(sub);
        if let Ok(rd) = std::fs::read_dir(&d) {
            for e in rd.flatten() {
                let name = e.file_name().to_string_lossy().to_lowercase();
                if pred(&name) {
                    return Some(e.path());
                }
            }
        }
    }
    None
}

fn extract_zip_from_reader<R: std::io::Read + std::io::Seek>(reader: R, dest: &std::path::Path) -> Result<bool> {
    let Ok(mut archive) = zip::ZipArchive::new(reader) else {
        return Ok(false);
    };
    if archive.is_empty() {
        return Ok(false);
    }
    std::fs::create_dir_all(dest)?;
    for i in 0..archive.len() {
        let mut entry = archive.by_index(i)?;
        let Some(rel) = entry.enclosed_name() else { continue };
        let out_path = dest.join(rel);
        if entry.is_dir() {
            std::fs::create_dir_all(&out_path)?;
        } else {
            if let Some(parent) = out_path.parent() {
                std::fs::create_dir_all(parent)?;
            }
            let mut out = std::fs::File::create(&out_path)?;
            std::io::copy(&mut entry, &mut out)?;
        }
    }
    Ok(true)
}

fn ensure_bundled_whisper() -> Option<std::path::PathBuf> {
    let dest = config::bundled_whisper_dir();
    if find_file(&dest, |n| n == "whisper-server.exe" || n == "whisper-server").is_some()
        && find_file(&dest, |n| n.starts_with("ggml-") && n.ends_with(".bin")).is_some()
    {
        return Some(dest);
    }
    let exe = std::env::current_exe().ok()?;
    let file = std::fs::File::open(exe).ok()?;
    match extract_zip_from_reader(file, &dest) {
        Ok(true) => Some(dest),
        _ => None,
    }
}

/// Starts whisper-server (hidden, localhost only) if a `whisper` folder with
/// whisper-server.exe and a ggml-*.bin model is found (or bundled in the exe).
pub fn start_server_if_available() -> Option<String> {
    // Only start our own server when the address points at this computer.
    if !config::is_local(&config::whisper_url()) {
        return None;
    }
    let dir = config::whisper_dir()
        .filter(|d| {
            find_file(d, |n| n == "whisper-server.exe" || n == "whisper-server").is_some()
                && find_file(d, |n| n.starts_with("ggml-") && n.ends_with(".bin")).is_some()
        })
        .or_else(ensure_bundled_whisper)?;
    let exe = find_file(&dir, |n| n == "whisper-server.exe" || n == "whisper-server")?;
    let model = find_file(&dir, |n| n.starts_with("ggml-") && n.ends_with(".bin"))?;
    let model = std::path::absolute(&model).unwrap_or(model);
    // whisper.cpp uses 4 threads by default; most laptops have more cores to give it.
    let threads = std::thread::available_parallelism().map_or(4, |n| n.get()).clamp(4, 8);
    let mut cmd = std::process::Command::new(&exe);
    cmd.current_dir(exe.parent().unwrap_or(&dir)).args([
        "-m",
        &model.to_string_lossy(),
        "--host",
        "127.0.0.1",
        "--port",
        &config::whisper_port().to_string(),
        "-l",
        &config::whisper_language(),
        "-t",
        &threads.to_string(),
    ]);
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        const CREATE_NO_WINDOW: u32 = 0x0800_0000;
        cmd.creation_flags(CREATE_NO_WINDOW);
    }
    match cmd.spawn() {
        Ok(child) => {
            *SERVER.lock().unwrap() = Some(child);
            Some(format!("whisper-server started with {}", model.display()))
        }
        Err(e) => Some(format!("could not start whisper-server: {e}")),
    }
}

/// Stops the server we started (called on Quit).
pub fn stop_server() {
    if let Some(mut c) = SERVER.lock().unwrap().take() {
        let _ = c.kill();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn cleans_markers() {
        assert_eq!(clean(" [BLANK_AUDIO]"), "");
        assert_eq!(clean(" Thank you."), "");
        assert_eq!(clean(" (music) reply saying I'll be late "), "reply saying I'll be late");
        assert_eq!(clean("is table ko excel mein daal do"), "is table ko excel mein daal do");
    }

    #[test]
    fn extracts_zip_with_exe_prefix() {
        let mut buf = b"MZ_FAKE_EXE_HEADER_BYTES".to_vec();
        {
            let mut cur = std::io::Cursor::new(&mut buf);
            cur.set_position(24);
            let mut zw = zip::ZipWriter::new(cur);
            zw.start_file("whisper-server.exe", zip::write::SimpleFileOptions::default()).unwrap();
            std::io::Write::write_all(&mut zw, b"fake-exe").unwrap();
            zw.finish().unwrap();
        }
        let dir = std::env::temp_dir().join(format!("lizi-sfx-test-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let ok = extract_zip_from_reader(std::io::Cursor::new(buf), &dir).unwrap();
        assert!(ok);
        assert_eq!(std::fs::read(dir.join("whisper-server.exe")).unwrap(), b"fake-exe");
        let _ = std::fs::remove_dir_all(&dir);
    }
}
