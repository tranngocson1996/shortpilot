//! Cảnh dựng bằng HyperFrames (HeyGen, Apache-2.0): dùng nguyên block trong kho của HyperFrames
//! (khung chat AI, bảng trả lời của ChatGPT, thông báo dồn dập, ghi chú viết tay), chỉ thay chữ bằng biến.
//!
//! Lần đầu cần, app tự tải Node.js bản chạy liền + gói `hyperframes` vào thư mục dữ liệu (không cài vào máy),
//! rồi gọi `hyperframes render` với Chrome/Edge và ffmpeg app đang dùng. Tắt thống kê gửi về HeyGen.
//! Block gốc và GSAP nằm trong app (src/hf), không tải từ CDN lúc dựng.
use anyhow::{bail, Context, Result};
use serde_json::{json, Map, Value};
use std::path::{Path, PathBuf};
use std::process::Stdio;
use std::time::Duration;

const NODE_VERSION: &str = "24.24.0";
const HF_VERSION: &str = "0.10.85";

/// Một block dùng được: tên trong app, thư mục block, đoạn dùng được (bỏ đoạn quảng cáo cuối block)
pub struct Block {
    pub id: &'static str,
    pub label: &'static str,
    dir: &'static str,
    start: f64,
    end: f64,
}

pub const BLOCKS: [Block; 4] = [
    Block {
        id: "ai_chat",
        label: "Hỏi AI trên điện thoại (gõ câu hỏi, AI trả lời)",
        dir: "ai-chat-reveal",
        start: 0.0,
        end: 15.0,
    },
    Block {
        id: "ai_table",
        label: "ChatGPT trả lời bằng bảng so sánh",
        dir: "chatgpt-exchange",
        start: 0.0,
        end: 14.9,
    },
    Block {
        id: "notify",
        label: "Thông báo dồn dập trên điện thoại",
        dir: "notification-cascade",
        start: 0.0,
        end: 9.5,
    },
    Block {
        id: "notes",
        label: "Ghi chú viết tay (điều không ai nói)",
        dir: "notes-reveal",
        start: 0.0,
        end: 21.5,
    },
];

pub const BLOCK_IDS: [&str; 4] = ["ai_chat", "ai_table", "notify", "notes"];

pub fn block(id: &str) -> Option<&'static Block> {
    BLOCKS.iter().find(|b| b.id == id)
}

const GSAP: &[u8] = include_bytes!("hf/gsap.min.js");
/// (thư mục block, đường dẫn trong block, nội dung)
const FILES: &[(&str, &str, &[u8])] = &[
    (
        "ai-chat-reveal",
        "index.html",
        include_bytes!("hf/blocks/ai-chat-reveal/index.html"),
    ),
    (
        "ai-chat-reveal",
        "assets/hyperframes-logo-white.svg",
        include_bytes!("hf/blocks/ai-chat-reveal/assets/hyperframes-logo-white.svg"),
    ),
    (
        "chatgpt-exchange",
        "index.html",
        include_bytes!("hf/blocks/chatgpt-exchange/index.html"),
    ),
    (
        "chatgpt-exchange",
        "assets/fonts/inter-latin-400-normal.woff2",
        include_bytes!("hf/blocks/chatgpt-exchange/assets/fonts/inter-latin-400-normal.woff2"),
    ),
    (
        "chatgpt-exchange",
        "assets/fonts/inter-latin-500-normal.woff2",
        include_bytes!("hf/blocks/chatgpt-exchange/assets/fonts/inter-latin-500-normal.woff2"),
    ),
    (
        "chatgpt-exchange",
        "assets/fonts/inter-latin-600-normal.woff2",
        include_bytes!("hf/blocks/chatgpt-exchange/assets/fonts/inter-latin-600-normal.woff2"),
    ),
    (
        "notification-cascade",
        "index.html",
        include_bytes!("hf/blocks/notification-cascade/index.html"),
    ),
    (
        "notification-cascade",
        "assets/desk-backdrop.jpg",
        include_bytes!("hf/blocks/notification-cascade/assets/desk-backdrop.jpg"),
    ),
    (
        "notification-cascade",
        "assets/hyperframes-logo-white.svg",
        include_bytes!("hf/blocks/notification-cascade/assets/hyperframes-logo-white.svg"),
    ),
    (
        "notes-reveal",
        "index.html",
        include_bytes!("hf/blocks/notes-reveal/index.html"),
    ),
    (
        "notes-reveal",
        "assets/courier-prime-400.woff2",
        include_bytes!("hf/blocks/notes-reveal/assets/courier-prime-400.woff2"),
    ),
    (
        "notes-reveal",
        "assets/courier-prime-700.woff2",
        include_bytes!("hf/blocks/notes-reveal/assets/courier-prime-700.woff2"),
    ),
    (
        "notes-reveal",
        "assets/permanent-marker-400.woff2",
        include_bytes!("hf/blocks/notes-reveal/assets/permanent-marker-400.woff2"),
    ),
    (
        "notes-reveal",
        "assets/hyperframes-logo-black.svg",
        include_bytes!("hf/blocks/notes-reveal/assets/hyperframes-logo-black.svg"),
    ),
];

fn put(m: &mut Map<String, Value>, k: &str, v: &str) {
    if !v.trim().is_empty() {
        m.insert(k.into(), json!(v.trim()));
    }
}

/// Đổi danh sách `items` (AI viết theo thứ tự mô tả trong KIND_DOC) thành biến của block.
/// Ô nào AI bỏ trống thì lấy lại nội dung đã có (không để lộ chữ mặc định tiếng Anh của block).
pub fn variables(id: &str, text: &str, items: &[String], lang: &str) -> Value {
    let en = lang == "en";
    let items: Vec<String> = items
        .iter()
        .map(|x| x.trim().to_string())
        .filter(|x| !x.is_empty())
        .collect();
    let it = |k: usize| items.get(k).cloned().unwrap_or_default();
    let title = text
        .replace(['|', '*'], " ")
        .split_whitespace()
        .collect::<Vec<_>>()
        .join(" ");
    // lấy n dòng từ `from`, thiếu thì quay vòng
    let cycle = |from: usize, n: usize| -> Vec<String> {
        let pool: Vec<String> = items.iter().skip(from).cloned().collect();
        if pool.is_empty() {
            return vec![String::new(); n];
        }
        (0..n).map(|k| pool[k % pool.len()].clone()).collect()
    };
    let mut m = Map::new();
    match id {
        "ai_chat" => {
            put(
                &mut m,
                "botName",
                if en { "AI Assistant" } else { "Trợ lý AI" },
            );
            put(
                &mut m,
                "userMessage",
                &Some(it(0))
                    .filter(|x| !x.is_empty())
                    .unwrap_or(title.clone()),
            );
            put(&mut m, "answer1", &it(1));
            put(
                &mut m,
                "answer2",
                &Some(it(2)).filter(|x| !x.is_empty()).unwrap_or(it(1)),
            );
            put(
                &mut m,
                "answer3",
                &Some(it(3)).filter(|x| !x.is_empty()).unwrap_or(if en {
                    "In short:".into()
                } else {
                    "Tóm lại:".into()
                }),
            );
            let b = cycle(4, 3);
            let b = if b[0].is_empty() { cycle(1, 3) } else { b };
            for (k, key) in ["bullet1", "bullet2", "bullet3"].iter().enumerate() {
                put(&mut m, key, &b[k]);
            }
        }
        "ai_table" => {
            put(
                &mut m,
                "prompt",
                &Some(it(0))
                    .filter(|x| !x.is_empty())
                    .unwrap_or(title.clone()),
            );
            put(&mut m, "intro1", &it(1));
            put(
                &mut m,
                "intro2",
                if en {
                    "By use case:"
                } else {
                    "Theo từng nhu cầu:"
                },
            );
            let (h1, h2, h3) = if en {
                ("Use case", "Best pick", "Why")
            } else {
                ("Nhu cầu", "Nên dùng", "Vì sao")
            };
            put(&mut m, "tableHeadUse", h1);
            put(&mut m, "tableHeadTool", h2);
            put(&mut m, "tableHeadWhy", h3);
            let rows: Vec<Vec<String>> = items
                .iter()
                .skip(2)
                .filter(|r| r.contains('|'))
                .map(|r| r.split('|').map(|x| x.trim().to_string()).collect())
                .collect();
            for r in 0..4 {
                let n = r + 1;
                let row = if rows.is_empty() {
                    vec![]
                } else {
                    rows[r % rows.len()].clone()
                };
                let g = |k: usize| row.get(k).cloned().unwrap_or_default();
                put(&mut m, &format!("row{n}Use"), &g(0));
                put(&mut m, &format!("row{n}Tool"), &g(1));
                put(&mut m, &format!("row{n}Why"), &g(2));
                let chip = Some(g(3)).filter(|c| !c.is_empty()).unwrap_or(if en {
                    "✓ pick".into()
                } else {
                    "✓ nên thử".into()
                });
                put(&mut m, &format!("row{n}Chip"), &chip);
            }
        }
        "notify" => {
            // AI hay quên tiêu đề: đủ 5 dòng thì dòng đầu là tiêu đề, không thì lấy chữ trên màn hình
            let (head, from) = if items.len() >= 5 {
                (it(0), 1)
            } else {
                (title.clone(), 0)
            };
            put(
                &mut m,
                "notifTitle",
                &Some(head).filter(|x| !x.is_empty()).unwrap_or(if en {
                    "Alert".into()
                } else {
                    "Thông báo".into()
                }),
            );
            for (k, v) in cycle(from, 4).iter().enumerate() {
                put(&mut m, &format!("message{}", k + 1), v);
            }
            put(&mut m, "appName", if en { "Alerts" } else { "Thông báo" });
        }
        "notes" => {
            // ô để trống thì block hiện chữ mẫu tiếng Anh: dòng thiếu điền ký tự vô hình (U+200B) cho trống hẳn
            const BLANK: &str = "\u{200B}";
            // ít ý (AI viết gọn): tiêu đề là chữ trên màn hình, mọi ý thành dòng ghi chú
            let (t1, t2, from) = if items.len() >= 4 {
                (it(0), it(1), 2)
            } else {
                (title.clone(), String::new(), 0)
            };
            put(
                &mut m,
                "titleL1",
                &Some(t1).filter(|x| !x.is_empty()).unwrap_or(title.clone()),
            );
            put(
                &mut m,
                "titleL2",
                &Some(t2).filter(|x| !x.is_empty()).unwrap_or(BLANK.into()),
            );
            let lines: Vec<String> = items.iter().skip(from).take(7).cloned().collect();
            for k in 0..7 {
                let v = lines
                    .get(k)
                    .cloned()
                    .filter(|x| !x.trim().is_empty())
                    .unwrap_or(BLANK.into());
                put(&mut m, &format!("noteLine{}", k + 1), &v);
            }
        }
        _ => {}
    }
    Value::Object(m)
}

fn tools_dir(data_dir: &Path) -> PathBuf {
    data_dir.join("tools")
}

fn node_platform() -> Result<(&'static str, &'static str)> {
    // (tên trong link, đuôi file)
    Ok(match (std::env::consts::OS, std::env::consts::ARCH) {
        ("macos", "aarch64") => ("darwin-arm64", "tar.gz"),
        ("macos", "x86_64") => ("darwin-x64", "tar.gz"),
        ("windows", "x86_64") => ("win-x64", "zip"),
        ("windows", "aarch64") => ("win-arm64", "zip"),
        ("linux", "x86_64") => ("linux-x64", "tar.gz"),
        ("linux", "aarch64") => ("linux-arm64", "tar.gz"),
        (os, arch) => bail!("Máy {os}/{arch} chưa hỗ trợ cảnh HyperFrames"),
    })
}

fn node_bin(node_dir: &Path) -> PathBuf {
    if cfg!(windows) {
        node_dir.join("node.exe")
    } else {
        node_dir.join("bin").join("node")
    }
}

fn npm_cli(node_dir: &Path) -> PathBuf {
    if cfg!(windows) {
        node_dir
            .join("node_modules")
            .join("npm")
            .join("bin")
            .join("npm-cli.js")
    } else {
        node_dir
            .join("lib")
            .join("node_modules")
            .join("npm")
            .join("bin")
            .join("npm-cli.js")
    }
}

fn command(bin: &Path) -> tokio::process::Command {
    #[allow(unused_mut)]
    let mut c = tokio::process::Command::new(bin);
    #[cfg(windows)]
    c.creation_flags(0x0800_0000);
    c.env("HYPERFRAMES_NO_TELEMETRY", "1")
        .env("DO_NOT_TRACK", "1")
        .env("NO_UPDATE_NOTIFIER", "1")
        .env("npm_config_update_notifier", "false");
    c
}

async fn run(mut c: tokio::process::Command, what: &str, wait: Duration) -> Result<String> {
    c.stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .stdin(Stdio::null())
        .kill_on_drop(true);
    let out = tokio::time::timeout(wait, c.output())
        .await
        .map_err(|_| anyhow::anyhow!("{what} quá lâu"))?
        .with_context(|| format!("không chạy được {what}"))?;
    let text = format!(
        "{}\n{}",
        String::from_utf8_lossy(&out.stdout),
        String::from_utf8_lossy(&out.stderr)
    );
    if !out.status.success() {
        let tail: Vec<&str> = text
            .lines()
            .filter(|l| !l.trim().is_empty() && !l.starts_with("@hf-"))
            .collect();
        bail!(
            "{what} lỗi: {}",
            tail[tail.len().saturating_sub(12)..].join("\n")
        );
    }
    Ok(text)
}

/// Node.js + HyperFrames trong thư mục dữ liệu (tải lần đầu). Trả về (node, hyperframes.mjs)
pub async fn ensure(http: &reqwest::Client, data_dir: &Path) -> Result<(PathBuf, PathBuf)> {
    let tools = tools_dir(data_dir);
    std::fs::create_dir_all(&tools)?;
    let (plat, ext) = node_platform()?;
    let node_dir = tools.join(format!("node-v{NODE_VERSION}-{plat}"));
    let node = node_bin(&node_dir);
    if !node.is_file() {
        tracing::info!("HyperFrames: tải Node.js {NODE_VERSION} (lần đầu, ~30 MB)…");
        let url =
            format!("https://nodejs.org/dist/v{NODE_VERSION}/node-v{NODE_VERSION}-{plat}.{ext}");
        let r = http
            .get(&url)
            .timeout(Duration::from_secs(900))
            .send()
            .await?;
        if !r.status().is_success() {
            bail!("không tải được Node.js (HTTP {})", r.status());
        }
        let bytes = r.bytes().await?;
        let arc = tools.join(format!("node.{ext}"));
        std::fs::write(&arc, &bytes)?;
        // macOS/Linux có tar; Windows 10+ có tar (bsdtar) đọc được zip
        let mut c = tokio::process::Command::new("tar");
        #[cfg(windows)]
        c.creation_flags(0x0800_0000);
        c.arg("-xf").arg(&arc).arg("-C").arg(&tools);
        run(c, "giải nén Node.js", Duration::from_secs(600)).await?;
        let _ = std::fs::remove_file(&arc);
        if !node.is_file() {
            bail!("giải nén Node.js không ra file {}", node.display());
        }
    }
    let hf_dir = tools.join(format!("hyperframes-{HF_VERSION}"));
    let cli = hf_dir
        .join("node_modules")
        .join("hyperframes")
        .join("bin")
        .join("hyperframes.mjs");
    if !cli.is_file() {
        tracing::info!("HyperFrames: cài hyperframes {HF_VERSION} (lần đầu, ~115 MB)…");
        std::fs::create_dir_all(&hf_dir)?;
        let mut c = command(&node);
        let path = std::env::join_paths(
            std::iter::once(node.parent().unwrap_or(&node_dir).to_path_buf()).chain(
                std::env::split_paths(&std::env::var_os("PATH").unwrap_or_default()),
            ),
        )?;
        c.arg(npm_cli(&node_dir))
            .args([
                "install",
                "--no-audit",
                "--no-fund",
                "--loglevel=error",
                "--prefix",
            ])
            .arg(&hf_dir)
            .arg(format!("hyperframes@{HF_VERSION}"))
            .env("PATH", path)
            .current_dir(&hf_dir);
        run(c, "cài HyperFrames", Duration::from_secs(1500)).await?;
        if !cli.is_file() {
            bail!("cài HyperFrames xong nhưng không thấy {}", cli.display());
        }
    }
    Ok((node, cli))
}

/// Dựng 1 cảnh block ra `out` (1080×1920, 30 fps, không tiếng), dài đúng `target` giây
pub async fn render_block(
    http: &reqwest::Client,
    data_dir: &Path,
    ff: &crate::ffmpeg::Ff,
    browser: &Path,
    id: &str,
    text: &str,
    items: &[String],
    lang: &str,
    target: f64,
    out: &Path,
) -> Result<()> {
    let b = block(id).with_context(|| format!("không có block {id}"))?;
    let (node, cli) = ensure(http, data_dir).await?;
    let stem = out.file_stem().and_then(|s| s.to_str()).unwrap_or("hf");
    let proj = out.with_file_name(format!("hf-{stem}"));
    let _ = std::fs::remove_dir_all(&proj);
    std::fs::create_dir_all(proj.join("assets"))?;
    std::fs::write(proj.join("assets").join("gsap.min.js"), GSAP)?;
    for (dir, rel, bytes) in FILES.iter().filter(|(d, _, _)| *d == b.dir) {
        let _ = dir;
        let p = proj.join(rel);
        if let Some(parent) = p.parent() {
            std::fs::create_dir_all(parent)?;
        }
        std::fs::write(p, bytes)?;
    }
    std::fs::write(
        proj.join("vars.json"),
        serde_json::to_string(&variables(id, text, items, lang))?,
    )?;
    let raw = proj.join("raw.mp4");
    let ffprobe = ff.bin.with_file_name(if cfg!(windows) {
        "ffprobe.exe"
    } else {
        "ffprobe"
    });
    let mut c = command(&node);
    c.arg(&cli)
        .args(["render", "--output"])
        .arg(&raw)
        .args([
            "--variables-file",
            "vars.json",
            "--quality",
            "looks",
            "--fps",
            "30",
            "--end",
        ])
        .arg(format!("{:.2}", b.end))
        .env("HYPERFRAMES_BROWSER_PATH", browser)
        .env("HYPERFRAMES_FFMPEG_PATH", &ff.bin)
        .env("HYPERFRAMES_RENDER_LOCK", "off")
        .env(
            "HYPERFRAMES_CONFIG_DIR",
            tools_dir(data_dir).join("hf-config"),
        )
        .env(
            "HYPERFRAMES_CACHE_DIR",
            tools_dir(data_dir).join("hf-cache"),
        )
        .current_dir(&proj);
    if ffprobe.is_file() {
        c.env("HYPERFRAMES_FFPROBE_PATH", &ffprobe);
    }
    tracing::info!("HyperFrames: dựng block {} ({})", b.id, b.label);
    run(c, "HyperFrames render", Duration::from_secs(900)).await?;
    if !raw.is_file() {
        bail!("HyperFrames không xuất được video");
    }
    // bỏ đoạn quảng cáo cuối block, tăng tốc vừa phải cho khớp lời đọc (tối đa 2,4×), thiếu thì giữ khung cuối
    let span = (b.end - b.start).max(0.5);
    let rate = (span / target.max(0.5)).clamp(1.0, 2.4);
    let shown = span / rate;
    let pad = (target - shown).max(0.0) + 0.1;
    let vf = format!(
        "trim=start={:.3}:end={:.3},setpts=(PTS-STARTPTS)/{rate:.4},fps=30,scale=1080:1920:force_original_aspect_ratio=decrease,pad=1080:1920:(ow-iw)/2:(oh-ih)/2,setsar=1,tpad=stop_mode=clone:stop_duration={pad:.3},format=yuv420p",
        b.start, b.end
    );
    let args: Vec<String> = [
        "-i",
        &raw.to_string_lossy(),
        "-vf",
        &vf,
        "-t",
        &format!("{target:.3}"),
        "-an",
        "-c:v",
        "libx264",
        "-preset",
        "veryfast",
        "-crf",
        "10",
        "-r",
        "30",
        &out.to_string_lossy(),
    ]
    .iter()
    .map(|s| s.to_string())
    .collect();
    ff.run(&args).await?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn maps_items_to_block_variables() {
        let v = variables(
            "ai_table",
            "",
            &[
                "Học gì?".into(),
                "Tuỳ bạn.".into(),
                "Mới học | Python | Dễ đọc".into(),
                "Web | TypeScript | Chạy mọi nơi | hot".into(),
            ],
            "vi",
        );
        assert_eq!(v["prompt"], "Học gì?");
        assert_eq!(v["row1Tool"], "Python");
        assert_eq!(v["row2Chip"], "hot");
        assert_eq!(v["row3Tool"], "Python"); // thiếu dòng thì quay vòng, không để chữ mặc định
        let items: Vec<String> = ["Làm web app", "Làm AI", "Làm game", "Làm app di động"]
            .iter()
            .map(|x| x.to_string())
            .collect();
        let n = variables("notify", "Chọn ngôn ngữ|theo mục tiêu", &items, "vi");
        assert_eq!(n["notifTitle"], "Chọn ngôn ngữ theo mục tiêu");
        assert_eq!(n["message1"], "Làm web app");
        assert_eq!(n["message4"], "Làm app di động");
        assert_eq!(BLOCKS.len(), BLOCK_IDS.len());
        assert!(FILES
            .iter()
            .all(|(d, _, _)| BLOCKS.iter().any(|b| b.dir == *d)));
    }
}
