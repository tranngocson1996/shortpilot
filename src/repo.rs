//! Review repo GitHub: lấy thông tin + README, chụp README thật (giao diện như GitHub) và toạ độ các đoạn cần khoanh.
use crate::cdp::Browser;
use anyhow::{bail, Result};
use base64::Engine as _;
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::path::Path;
use std::time::Duration;

const MD_CSS: &str = include_str!("repo/github-markdown-light.css");
/// Bề rộng trang README khi chụp (px CSS); ảnh chụp gấp đôi cho nét
pub const README_W: u32 = 860;

#[derive(Debug, Clone, Serialize, Deserialize, Default)]
pub struct RepoInfo {
    pub full_name: String,
    pub url: String,
    pub description: String,
    pub stars: u64,
    pub language: String,
    pub topics: Vec<String>,
    /// avatar chủ repo (data URI, để dựng không cần mạng)
    pub avatar: String,
}

/// "https://github.com/a/b", "github.com/a/b/tree/x", "a/b" → "a/b"
pub fn parse_repo(s: &str) -> Option<String> {
    let s = s.trim();
    let tail = if let Some(i) = s.find("github.com/") {
        &s[i + 11..]
    } else {
        s
    };
    let mut it = tail
        .split(['/', ' ', '\n', '?', '#'])
        .filter(|x| !x.is_empty());
    let (o, r) = (it.next()?, it.next()?);
    let ok = |x: &str| {
        x.chars()
            .all(|c| c.is_ascii_alphanumeric() || "-_.".contains(c))
    };
    (ok(o) && ok(r) && !s.contains(' ') || s.contains("github.com/"))
        .then(|| format!("{o}/{}", r.trim_end_matches(".git")))
}

fn gh(http: &reqwest::Client, url: &str, accept: &str) -> reqwest::RequestBuilder {
    let mut rb = http
        .get(url)
        .header("Accept", accept)
        .header("User-Agent", "shortpilot")
        .timeout(Duration::from_secs(30));
    if let Ok(t) = std::env::var("GITHUB_TOKEN") {
        if !t.is_empty() {
            rb = rb.bearer_auth(t);
        }
    }
    rb
}

/// Thông tin repo + README (markdown thô cho AI, HTML để chụp)
pub async fn fetch(http: &reqwest::Client, repo: &str) -> Result<(RepoInfo, String, String)> {
    let api = format!("https://api.github.com/repos/{repo}");
    let resp = gh(http, &api, "application/vnd.github+json").send().await?;
    if !resp.status().is_success() {
        bail!("Không lấy được repo {repo}: HTTP {}", resp.status());
    }
    let v: Value = resp.json().await?;
    let avatar_url = v["owner"]["avatar_url"].as_str().unwrap_or("").to_string();
    let avatar = match http
        .get(format!("{avatar_url}&s=200"))
        .timeout(Duration::from_secs(20))
        .send()
        .await
    {
        Ok(r) => r
            .bytes()
            .await
            .map(|b| {
                format!(
                    "data:image/png;base64,{}",
                    base64::engine::general_purpose::STANDARD.encode(b)
                )
            })
            .unwrap_or_default(),
        Err(_) => String::new(),
    };
    let info = RepoInfo {
        full_name: v["full_name"].as_str().unwrap_or(repo).to_string(),
        url: v["html_url"].as_str().unwrap_or("").to_string(),
        description: v["description"].as_str().unwrap_or("").to_string(),
        stars: v["stargazers_count"].as_u64().unwrap_or(0),
        language: v["language"].as_str().unwrap_or("").to_string(),
        topics: v["topics"]
            .as_array()
            .into_iter()
            .flatten()
            .filter_map(|t| t.as_str().map(String::from))
            .collect(),
        avatar,
    };
    let raw = gh(http, &format!("{api}/readme"), "application/vnd.github.raw")
        .send()
        .await?
        .text()
        .await
        .unwrap_or_default();
    let html = gh(
        http,
        &format!("{api}/readme"),
        "application/vnd.github.html+json",
    )
    .send()
    .await?
    .text()
    .await
    .unwrap_or_default();
    Ok((info, raw, html))
}

/// Trang README giống GitHub (ảnh tương đối trỏ về repo)
pub fn readme_page(repo: &str, html: &str) -> String {
    format!(
        r#"<!doctype html><html><head><meta charset="utf-8"><base href="https://github.com/{repo}/raw/HEAD/">
<style>{MD_CSS}
html,body{{margin:0;background:#fff}} .markdown-body{{box-sizing:border-box;width:{README_W}px;padding:28px 32px;font-size:17px}}
.markdown-body img{{max-width:100%}} .anchor,.octicon{{display:none}}</style></head>
<body><div class="markdown-body">{html}</div></body></html>"#
    )
}

/// Chiều cao mỗi mảnh ảnh README (px CSS). Chụp cả trang dài trong 1 ảnh thì vượt giới hạn 16384 px của GPU
/// (ảnh gấp đôi) → Edge/Chrome trả về ảnh trắng; mảnh nhỏ cũng tránh vượt cỡ gói DevTools (16 MB).
pub const README_TILE: u32 = 1000;

/// Chụp README (toàn trang, thành nhiều mảnh readme-00.png, readme-01.png…) và lấy khung bao của từng đoạn `focus` (toạ độ px CSS)
pub async fn shoot(
    browser_bin: &Path,
    work: &Path,
    repo: &str,
    html: &str,
    focus: &[String],
) -> Result<(Vec<std::path::PathBuf>, f64, Vec<Option<[f64; 4]>>)> {
    let page = work.join("readme.html");
    std::fs::write(&page, readme_page(repo, html))?;
    let mut b = Browser::launch(browser_bin, work).await?;
    let res: Result<_> = async {
        b.call("Emulation.setDeviceMetricsOverride", json!({"width": README_W, "height": 1400, "deviceScaleFactor": 2, "mobile": false})).await?;
        b.call("Page.enable", json!({})).await?;
        let path = page.to_string_lossy().replace('\\', "/");
        // Windows: C:/... cần dạng file:///C:/...
        let url = if path.starts_with('/') { format!("file://{path}") } else { format!("file:///{path}") };
        b.call("Page.navigate", json!({"url": url})).await?;
        // chờ trang + ảnh tải xong (tối đa ~12 giây)
        b.eval(
            "new Promise(r=>{const go=()=>Promise.race([Promise.all([...document.images].map(i=>i.complete?1:new Promise(z=>{i.onload=i.onerror=z}))),new Promise(z=>setTimeout(z,10000))]).then(()=>r(1));document.readyState==='complete'?go():addEventListener('load',go)})",
        )
        .await?;
        let height = b.eval("Math.min(document.documentElement.scrollHeight, 16000)").await?.as_f64().unwrap_or(3000.0);
        // tìm phần tử nhỏ nhất chứa đoạn chữ (không phân biệt hoa thường, bỏ khoảng trắng thừa)
        let js = format!(
            r#"(() => {{
  const norm = s => (s||'').replace(/\s+/g,' ').trim().toLowerCase();
  const els = [...document.querySelectorAll('li,p,td,th,tr,h1,h2,h3,h4,pre,blockquote,code,dt,dd')];
  return {}.map(q => {{
    const n = norm(q); if (!n) return null;
    let best = null;
    for (const e of els) {{ const t = norm(e.innerText); if (t.includes(n) && (!best || t.length < norm(best.innerText).length)) best = e; }}
    if (!best) {{ // thử nửa đầu câu
      const h = n.slice(0, Math.max(12, Math.floor(n.length/2)));
      for (const e of els) {{ const t = norm(e.innerText); if (t.includes(h) && (!best || t.length < norm(best.innerText).length)) best = e; }}
    }}
    if (!best) return null;
    const r = best.getBoundingClientRect();
    return [r.left + scrollX, r.top + scrollY, r.width, r.height];
  }});
}})()"#,
            serde_json::to_string(focus)?
        );
        let rects: Vec<Option<[f64; 4]>> = serde_json::from_value(b.eval(&js).await?).unwrap_or_default();
        let mut tiles = vec![];
        let mut y = 0.0_f64;
        while y < height {
            let h = (height - y).min(f64::from(README_TILE));
            let shot = b
                .call("Page.captureScreenshot", json!({"format": "png", "captureBeyondViewport": true, "clip": {"x": 0, "y": y, "width": README_W, "height": h, "scale": 1}}))
                .await?;
            let png = base64::engine::general_purpose::STANDARD.decode(shot["data"].as_str().unwrap_or(""))?;
            let out = work.join(format!("readme-{:02}.png", tiles.len()));
            std::fs::write(&out, png)?;
            tiles.push(out);
            y += h;
        }
        Ok((tiles, height, rects))
    }
    .await;
    b.close().await;
    res
}

/// README rút gọn cho AI: bỏ ảnh, badge, HTML, khối code dài
pub fn readme_digest(md: &str) -> String {
    let mut out = String::new();
    let mut in_code = false;
    let mut code_lines = 0;
    for line in md.lines() {
        let t = line.trim();
        if t.starts_with("```") {
            in_code = !in_code;
            code_lines = 0;
            out += line;
            out += "\n";
            continue;
        }
        if in_code {
            code_lines += 1;
            if code_lines <= 6 {
                out += line;
                out += "\n";
            }
            continue;
        }
        if t.is_empty()
            || t.starts_with("<")
            || t.starts_with("![")
            || t.starts_with("[![")
            || t.contains("shields.io")
        {
            continue;
        }
        out += line;
        out += "\n";
    }
    out
}

/// Các câu "trích được" trong README (bỏ markdown), dùng để tự chọn đoạn khoanh
fn readme_sentences(md: &str) -> Vec<String> {
    readme_digest(md)
        .lines()
        .map(|l| {
            l.trim_start_matches([
                '#', '-', '*', '>', ' ', '|', '0', '1', '2', '3', '4', '5', '6', '7', '8', '9', '.',
            ])
            .replace("**", "")
            .replace('`', "")
            .split("](")
            .next()
            .unwrap_or("")
            .replace('[', "")
            .trim()
            .to_string()
        })
        .filter(|l| l.chars().count() >= 12)
        .collect()
}

fn words(s: &str) -> std::collections::HashSet<String> {
    s.to_lowercase()
        .split(|c: char| !c.is_alphanumeric())
        .filter(|w| w.len() > 2)
        .map(String::from)
        .collect()
}

/// Cảnh "readme" thiếu focus hoặc focus không có trong README → chọn câu README trùng ý nhất với cảnh
pub fn fill_focus(sc: &mut crate::script::Script, md: &str) {
    let sents = readme_sentences(md);
    if sents.is_empty() {
        return;
    }
    let lower_md = md.to_lowercase();
    let mut used: Vec<usize> = vec![];
    for scn in sc.scenes.iter_mut().filter(|x| x.kind == "readme") {
        if !scn.focus.is_empty() && lower_md.contains(&scn.focus.to_lowercase()) {
            continue;
        }
        let ctx = words(&format!(
            "{} {} {} {}",
            scn.focus,
            scn.text,
            scn.narration,
            scn.items.join(" ")
        ));
        let best = sents
            .iter()
            .enumerate()
            .filter(|(i, _)| !used.contains(i))
            .map(|(i, l)| (i, words(l).intersection(&ctx).count()))
            .max_by_key(|(i, n)| (*n, std::cmp::Reverse(*i)));
        if let Some((i, _)) = best {
            used.push(i);
            scn.focus = sents[i]
                .split_whitespace()
                .take(10)
                .collect::<Vec<_>>()
                .join(" ");
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_repo_refs() {
        assert_eq!(
            parse_repo("https://github.com/opendatalab/MinerU").as_deref(),
            Some("opendatalab/MinerU")
        );
        assert_eq!(
            parse_repo("github.com/a-b/c.d/tree/main").as_deref(),
            Some("a-b/c.d")
        );
        assert_eq!(
            parse_repo("vercel/next.js").as_deref(),
            Some("vercel/next.js")
        );
        assert_eq!(parse_repo("Review repo vercel/next.js hay"), None);
    }

    #[test]
    fn fills_missing_focus_from_readme() {
        let md = "# Tool\n![badge](x.svg)\n## Install\nRun `pip install tool` to get started quickly.\n## Security\nRead-only: it never posts or comments anywhere.\n";
        let mut sc = crate::script::Script {
            title: "t".into(),
            scenes: vec![crate::script::Scene {
                kind: "readme".into(),
                narration: "Công cụ chỉ đọc, never posts".into(),
                text: "Security".into(),
                ..Default::default()
            }],
            ..Default::default()
        };
        fill_focus(&mut sc, md);
        assert_eq!(
            sc.scenes[0].focus,
            "Read-only: it never posts or comments anywhere."
        );
    }
}
