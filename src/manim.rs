//! Cảnh kiểu 3Blue1Brown dựng bằng Manim Community (MIT) thật: đồ thị tự vẽ, hình biến hình.
//! Lần đầu cần, app tự tải `uv` (astral.sh) rồi cài Python + Manim vào thư mục dữ liệu (không đụng Python của máy).
//! Windows có sẵn gói dựng sẵn; macOS cần cairo (brew install cairo pkg-config), thiếu thì dùng bản mô phỏng.
use anyhow::{bail, Context, Result};
use serde_json::json;
use std::path::{Path, PathBuf};
use std::process::Stdio;
use std::time::Duration;

const MANIM_VERSION: &str = "0.22.1";
const SCENE: &str = include_str!("manim/scene.py");

fn uv_dir(data_dir: &Path) -> PathBuf {
    data_dir.join("tools").join("uv")
}

fn uv_target() -> Result<(&'static str, &'static str)> {
    Ok(match (std::env::consts::OS, std::env::consts::ARCH) {
        ("macos", "aarch64") => ("aarch64-apple-darwin", "tar.gz"),
        ("macos", "x86_64") => ("x86_64-apple-darwin", "tar.gz"),
        ("windows", "x86_64") => ("x86_64-pc-windows-msvc", "zip"),
        ("windows", "aarch64") => ("aarch64-pc-windows-msvc", "zip"),
        ("linux", "x86_64") => ("x86_64-unknown-linux-gnu", "tar.gz"),
        (os, arch) => bail!("Máy {os}/{arch} chưa hỗ trợ Manim"),
    })
}

fn cmd(bin: &Path, data_dir: &Path) -> tokio::process::Command {
    let d = uv_dir(data_dir);
    #[allow(unused_mut)]
    let mut c = tokio::process::Command::new(bin);
    #[cfg(windows)]
    c.creation_flags(0x0800_0000);
    c.env("UV_TOOL_DIR", d.join("tools"))
        .env("UV_TOOL_BIN_DIR", d.join("bin"))
        .env("UV_PYTHON_INSTALL_DIR", d.join("python"))
        .env("UV_CACHE_DIR", d.join("cache"))
        .env("UV_NO_PROGRESS", "1")
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .kill_on_drop(true);
    c
}

async fn run(mut c: tokio::process::Command, what: &str, wait: Duration) -> Result<()> {
    let out = tokio::time::timeout(wait, c.output())
        .await
        .map_err(|_| anyhow::anyhow!("{what} quá lâu"))?
        .with_context(|| format!("không chạy được {what}"))?;
    if !out.status.success() {
        let text = format!(
            "{}\n{}",
            String::from_utf8_lossy(&out.stdout),
            String::from_utf8_lossy(&out.stderr)
        );
        let lines: Vec<&str> = text.lines().filter(|l| !l.trim().is_empty()).collect();
        bail!(
            "{what} lỗi: {}",
            lines[lines.len().saturating_sub(10)..].join("\n")
        );
    }
    Ok(())
}

fn manim_bin(data_dir: &Path) -> PathBuf {
    uv_dir(data_dir)
        .join("bin")
        .join(if cfg!(windows) { "manim.exe" } else { "manim" })
}

/// uv + Python + Manim trong thư mục dữ liệu (cài lần đầu). Trả về đường dẫn `manim`
pub async fn ensure(http: &reqwest::Client, data_dir: &Path) -> Result<PathBuf> {
    let manim = manim_bin(data_dir);
    let marker = uv_dir(data_dir).join(format!("manim-{MANIM_VERSION}.ok"));
    if manim.is_file() && marker.is_file() {
        return Ok(manim);
    }
    let d = uv_dir(data_dir);
    std::fs::create_dir_all(&d)?;
    let uv = d.join(if cfg!(windows) { "uv.exe" } else { "uv" });
    if !uv.is_file() {
        let (target, ext) = uv_target()?;
        tracing::info!("Manim: tải uv (lần đầu, ~20 MB)…");
        let url =
            format!("https://github.com/astral-sh/uv/releases/latest/download/uv-{target}.{ext}");
        let r = http
            .get(&url)
            .timeout(Duration::from_secs(600))
            .send()
            .await?;
        if !r.status().is_success() {
            bail!("không tải được uv (HTTP {})", r.status());
        }
        let arc = d.join(format!("uv.{ext}"));
        std::fs::write(&arc, r.bytes().await?)?;
        let mut c = tokio::process::Command::new("tar");
        #[cfg(windows)]
        c.creation_flags(0x0800_0000);
        c.arg("-xf")
            .arg(&arc)
            .arg("-C")
            .arg(&d)
            .stdout(Stdio::null())
            .stderr(Stdio::piped());
        run(c, "giải nén uv", Duration::from_secs(300)).await?;
        let _ = std::fs::remove_file(&arc);
        // bản mac/linux nằm trong thư mục con uv-<target>/
        let nested =
            d.join(format!("uv-{target}"))
                .join(if cfg!(windows) { "uv.exe" } else { "uv" });
        if !uv.is_file() && nested.is_file() {
            std::fs::rename(&nested, &uv)?;
        }
        if !uv.is_file() {
            bail!("giải nén uv không ra file {}", uv.display());
        }
    }
    tracing::info!("Manim: cài Python + Manim {MANIM_VERSION} (lần đầu, ~200 MB, vài phút)…");
    let mut c = cmd(&uv, data_dir);
    c.args(["tool", "install", "--force", "--python", "3.12"])
        .arg(format!("manim=={MANIM_VERSION}"));
    if let Err(e) = run(c, "cài Manim", Duration::from_secs(1800)).await {
        if cfg!(target_os = "macos") && format!("{e:#}").to_lowercase().contains("cairo") {
            bail!("Manim trên Mac cần thư viện cairo: mở Terminal chạy `brew install cairo pkg-config` rồi dựng lại. Tạm dùng bản mô phỏng");
        }
        return Err(e);
    }
    // dọn bộ nhớ đệm tải gói (~250 MB)
    let mut c = cmd(&uv, data_dir);
    c.args(["cache", "clean"]);
    let _ = run(c, "dọn cache uv", Duration::from_secs(300)).await;
    if !manim.is_file() {
        bail!("cài Manim xong nhưng không thấy {}", manim.display());
    }
    std::fs::write(&marker, MANIM_VERSION)?;
    Ok(manim)
}

/// Dựng cảnh graph / morph bằng Manim ra `out` (1080×1920, 30 fps), dài đúng `target` giây
pub async fn render_scene(
    http: &reqwest::Client,
    data_dir: &Path,
    ff: &crate::ffmpeg::Ff,
    kind: &str,
    text: &str,
    items: &[String],
    curve: &str,
    target: f64,
    out: &Path,
) -> Result<()> {
    let manim = ensure(http, data_dir).await?;
    let stem = out.file_stem().and_then(|s| s.to_str()).unwrap_or("mn");
    let dir = out.with_file_name(format!("mn-{stem}"));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir)?;
    std::fs::write(dir.join("scene.py"), SCENE)?;
    let font = if cfg!(target_os = "macos") {
        "Helvetica Neue"
    } else {
        "Arial"
    };
    let spec = json!({"kind": kind, "dur": target, "text": text, "items": items, "curve": curve, "font": font});
    std::fs::write(dir.join("spec.json"), serde_json::to_string(&spec)?)?;
    let mut c = cmd(&manim, data_dir);
    c.args([
        "render",
        "-qh",
        "--fps",
        "30",
        "-r",
        "1080,1920",
        "--format",
        "mp4",
        "--disable_caching",
        "--media_dir",
        "media",
        "-o",
        "scene",
        "scene.py",
        "Main",
    ])
    .current_dir(&dir);
    // Manim gọi ffmpeg qua thư viện av, không cần ffmpeg ngoài; thêm PATH cho chắc
    if let Some(p) = ff.bin.parent() {
        let path = std::env::join_paths(std::iter::once(p.to_path_buf()).chain(
            std::env::split_paths(&std::env::var_os("PATH").unwrap_or_default()),
        ))?;
        c.env("PATH", path);
    }
    tracing::info!("Manim: dựng cảnh {kind}");
    run(c, "Manim render", Duration::from_secs(900)).await?;
    let raw = walk_mp4(&dir.join("media")).context("Manim không xuất được video")?;
    let pad = 0.2;
    let args: Vec<String> = [
        "-i", &raw.to_string_lossy(), "-vf", &format!("fps=30,scale=1080:1920,setsar=1,tpad=stop_mode=clone:stop_duration={pad},format=yuv420p"),
        "-t", &format!("{target:.3}"), "-an", "-c:v", "libx264", "-preset", "veryfast", "-crf", "10", "-r", "30", &out.to_string_lossy(),
    ]
    .iter()
    .map(|s| s.to_string())
    .collect();
    ff.run(&args).await
}

/// Tìm video Manim xuất ra (bỏ các đoạn partial_movie_files)
fn walk_mp4(dir: &Path) -> Option<PathBuf> {
    let mut stack = vec![dir.to_path_buf()];
    while let Some(d) = stack.pop() {
        for e in std::fs::read_dir(&d).ok()?.flatten() {
            let p = e.path();
            if p.is_dir() {
                if !p.ends_with("partial_movie_files") {
                    stack.push(p);
                }
            } else if p.file_name().is_some_and(|n| n == "scene.mp4") {
                return Some(p);
            }
        }
    }
    None
}
