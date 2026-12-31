//! Dựng cảnh hoạt hình 3D (Three.js) bằng trình duyệt Edge/Chrome có sẵn trên máy, chạy ẩn.
//! App mở 1 server nội bộ: trang toon.html đọc kịch bản (spec.json), vẽ từng khung hình,
//! gửi ảnh JPEG về server; xong thì ffmpeg ghép thành đoạn video cho từng cảnh.
use crate::ffmpeg::Ff;
use anyhow::{anyhow, bail, Result};
use serde_json::Value;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use std::time::Duration;
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::TcpListener;

const PAGE: &str = include_str!("toon/toon.html");
const REPO_PAGE: &str = include_str!("repo/repo.html");
const DEMO_PAGE: &str = include_str!("demo/demo.html");
const LIST_PAGE: &str = include_str!("list/list.html");
const THREE_MODULE: &str = include_str!("toon/three.module.min.js");
const THREE_CORE: &str = include_str!("toon/three.core.min.js");

/// Tìm trình duyệt nhân Chromium (Edge có sẵn trên Windows; Mac thường có Chrome/Edge)
pub fn find_browser(configured: &str) -> Option<PathBuf> {
    if !configured.trim().is_empty() {
        let p = PathBuf::from(configured.trim());
        return p.exists().then_some(p);
    }
    let mut c: Vec<PathBuf> = vec![];
    if cfg!(target_os = "macos") {
        for app in [
            "Google Chrome",
            "Microsoft Edge",
            "Chromium",
            "Brave Browser",
        ] {
            c.push(format!("/Applications/{app}.app/Contents/MacOS/{app}").into());
            if let Some(h) = dirs::home_dir() {
                c.push(h.join(format!("Applications/{app}.app/Contents/MacOS/{app}")));
            }
        }
    } else if cfg!(windows) {
        for base in [
            std::env::var("ProgramFiles(x86)").ok(),
            std::env::var("ProgramFiles").ok(),
            std::env::var("LOCALAPPDATA").ok(),
        ]
        .into_iter()
        .flatten()
        {
            c.push(PathBuf::from(&base).join("Microsoft/Edge/Application/msedge.exe"));
            c.push(PathBuf::from(&base).join("Google/Chrome/Application/chrome.exe"));
        }
    } else {
        for b in [
            "google-chrome",
            "chromium",
            "chromium-browser",
            "microsoft-edge",
        ] {
            c.push(PathBuf::from("/usr/bin").join(b));
        }
    }
    c.into_iter().find(|p| p.exists())
}

struct State {
    spec: String,
    dir: PathBuf,
    done: bool,
    error: Option<String>,
    frames: usize,
    total: usize,
}

async fn handle(mut sock: tokio::net::TcpStream, st: Arc<Mutex<State>>) -> Result<()> {
    // đọc header
    let mut buf: Vec<u8> = Vec::with_capacity(64 * 1024);
    let mut tmp = [0u8; 16 * 1024];
    let header_end = loop {
        let n = sock.read(&mut tmp).await?;
        if n == 0 {
            return Ok(());
        }
        buf.extend_from_slice(&tmp[..n]);
        if let Some(i) = buf.windows(4).position(|w| w == b"\r\n\r\n") {
            break i + 4;
        }
        if buf.len() > 1 << 20 {
            bail!("header quá dài");
        }
    };
    let head = String::from_utf8_lossy(&buf[..header_end]).to_string();
    let mut lines = head.lines();
    let first = lines.next().unwrap_or("");
    let mut parts = first.split_whitespace();
    let method = parts.next().unwrap_or("").to_string();
    let path = parts.next().unwrap_or("/").to_string();
    let len: usize = lines
        .filter_map(|l| l.split_once(':'))
        .find(|(k, _)| k.trim().eq_ignore_ascii_case("content-length"))
        .and_then(|(_, v)| v.trim().parse().ok())
        .unwrap_or(0);
    let mut body = buf[header_end..].to_vec();
    while body.len() < len {
        let n = sock.read(&mut tmp).await?;
        if n == 0 {
            break;
        }
        body.extend_from_slice(&tmp[..n]);
    }
    let (status, ctype, out): (&str, &str, Vec<u8>) = match (method.as_str(), path.as_str()) {
        ("GET", "/" | "/toon.html") => (
            "200 OK",
            "text/html; charset=utf-8",
            PAGE.as_bytes().to_vec(),
        ),
        ("GET", "/repo.html") => (
            "200 OK",
            "text/html; charset=utf-8",
            REPO_PAGE.as_bytes().to_vec(),
        ),
        ("GET", "/demo.html") => (
            "200 OK",
            "text/html; charset=utf-8",
            DEMO_PAGE.as_bytes().to_vec(),
        ),
        ("GET", "/list.html") => (
            "200 OK",
            "text/html; charset=utf-8",
            LIST_PAGE.as_bytes().to_vec(),
        ),
        // chỉ nhận readme-<số>.png / og-<số>.png (không cho đọc file khác)
        ("GET", p)
            if ["/file/readme-", "/file/og-"].iter().any(|pre| {
                p.strip_prefix(pre)
                    .and_then(|x| x.strip_suffix(".png"))
                    .is_some_and(|n| !n.is_empty() && n.bytes().all(|c| c.is_ascii_digit()))
            }) =>
        {
            let p = st.lock().unwrap().dir.join(p.trim_start_matches("/file/"));
            ("200 OK", "image/png", std::fs::read(p).unwrap_or_default())
        }
        ("GET", "/three.module.min.js") => (
            "200 OK",
            "text/javascript",
            THREE_MODULE.as_bytes().to_vec(),
        ),
        ("GET", "/three.core.min.js") => {
            ("200 OK", "text/javascript", THREE_CORE.as_bytes().to_vec())
        }
        ("GET", "/spec.json") => (
            "200 OK",
            "application/json",
            st.lock().unwrap().spec.as_bytes().to_vec(),
        ),
        ("POST", p) if p.starts_with("/frame/") => {
            // /frame/<cảnh>/<khung>
            let mut it = p.trim_start_matches("/frame/").split('/');
            let scene: usize = it.next().and_then(|x| x.parse().ok()).unwrap_or(0);
            let frame: usize = it.next().and_then(|x| x.parse().ok()).unwrap_or(0);
            let dir = st.lock().unwrap().dir.join(format!("toon-{scene:02}"));
            std::fs::create_dir_all(&dir)?;
            std::fs::write(dir.join(format!("f-{frame:05}.jpg")), &body)?;
            let mut s = st.lock().unwrap();
            s.frames += 1;
            if s.frames % 150 == 0 {
                tracing::info!("Dựng 3D: {}/{} khung hình", s.frames, s.total);
            }
            ("200 OK", "text/plain", b"ok".to_vec())
        }
        ("POST", "/done") => {
            st.lock().unwrap().done = true;
            ("200 OK", "text/plain", b"ok".to_vec())
        }
        ("POST", "/error") => {
            let msg = String::from_utf8_lossy(&body).to_string();
            tracing::warn!("Trang 3D lỗi: {msg}");
            st.lock().unwrap().error = Some(msg);
            ("200 OK", "text/plain", b"ok".to_vec())
        }
        ("POST", "/log") => {
            tracing::info!("3D: {}", String::from_utf8_lossy(&body));
            ("200 OK", "text/plain", b"ok".to_vec())
        }
        _ => ("404 Not Found", "text/plain", b"not found".to_vec()),
    };
    let resp = format!("HTTP/1.1 {status}\r\nContent-Type: {ctype}\r\nContent-Length: {}\r\nConnection: close\r\nCache-Control: no-store\r\n\r\n", out.len());
    sock.write_all(resp.as_bytes()).await?;
    sock.write_all(&out).await?;
    let _ = sock.shutdown().await;
    Ok(())
}

/// Dựng các cảnh 3D. `spec` là JSON {fps, scenes:[{idx, frames, ...}]}. Trả về đường dẫn thư mục khung hình theo cảnh.
pub async fn render_frames(browser: &Path, spec: &Value, work: &Path) -> Result<()> {
    let total: usize = spec["scenes"]
        .as_array()
        .into_iter()
        .flatten()
        .map(|s| s["frames"].as_u64().unwrap_or(0) as usize)
        .sum();
    let st = Arc::new(Mutex::new(State {
        spec: spec.to_string(),
        dir: work.to_path_buf(),
        done: false,
        error: None,
        frames: 0,
        total,
    }));
    let listener = TcpListener::bind("127.0.0.1:0").await?;
    let port = listener.local_addr()?.port();
    let st2 = st.clone();
    let server = tokio::spawn(async move {
        loop {
            let Ok((sock, _)) = listener.accept().await else {
                break;
            };
            let st3 = st2.clone();
            tokio::spawn(async move {
                if let Err(e) = handle(sock, st3).await {
                    tracing::warn!("Máy chủ dựng hình: {e:#}");
                }
            });
        }
    });
    // Điều khiển trình duyệt qua DevTools (không canh tiến trình): trên Windows, msedge.exe vừa mở thường
    // chuyển việc cho tiến trình Edge khác rồi tự thoát với mã 0 — canh tiến trình sẽ tưởng Edge đã tắt.
    let mut b = crate::cdp::Browser::launch(browser, work).await?;
    tracing::info!(
        "Dựng hình bằng trình duyệt ({total} khung hình) — {}",
        browser.file_name().unwrap_or_default().to_string_lossy()
    );
    let page = spec["page"].as_str().unwrap_or("toon.html");
    if let Err(e) = b
        .call(
            "Page.navigate",
            serde_json::json!({"url": format!("http://127.0.0.1:{port}/{page}")}),
        )
        .await
    {
        b.close().await;
        server.abort();
        return Err(e.context("không mở được trang dựng hình"));
    }
    // chờ xong; không có khung hình mới trong 90 giây thì coi như treo
    let mut last = 0;
    let mut idle = 0;
    let res = loop {
        tokio::time::sleep(Duration::from_millis(500)).await;
        let (done, err, frames) = {
            let s = st.lock().unwrap();
            (s.done, s.error.clone(), s.frames)
        };
        if let Some(e) = err {
            break Err(anyhow!("trang dựng hình lỗi: {e}"));
        }
        if done {
            break Ok(());
        }
        if frames == last {
            idle += 1;
            if idle > 180 {
                break Err(anyhow!(
                    "trình duyệt không trả khung hình (treo hoặc không hỗ trợ WebGL)"
                ));
            }
        } else {
            idle = 0;
            last = frames;
        }
    };
    b.close().await;
    server.abort();
    res
}

/// Ghép khung hình của 1 cảnh thành đoạn video
pub async fn encode_scene(ff: &Ff, work: &Path, idx: usize, out: &Path) -> Result<()> {
    let dir = work.join(format!("toon-{idx:02}"));
    let pattern = dir.join("f-%05d.jpg");
    ff.run(&[
        "-framerate".into(),
        "30".into(),
        "-start_number".into(),
        "0".into(),
        "-i".into(),
        pattern.to_string_lossy().to_string(),
        "-c:v".into(),
        "libx264".into(),
        "-preset".into(),
        "veryfast".into(),
        "-crf".into(),
        "10".into(),
        "-pix_fmt".into(),
        "yuv420p".into(),
        out.to_string_lossy().to_string(),
    ])
    .await?;
    let _ = std::fs::remove_dir_all(&dir);
    Ok(())
}
