//! Thể loại "Top N repo GitHub" (học từ video viral "7 repo GitHub làm video"):
//! hook bằng con số + lưới logo, bộ đếm 01/N, mỗi repo 3–4 nhịp ngắn (giới thiệu → số sao → lệnh cài/code →
//! hợp với ai + giấy phép), cuối là bảng tổng hợp + "Lưu lại lúc cần mở ra". Dựng bằng trang list.html.
//!
//! Cảnh dùng lại các trường của `Scene`: kind = list_intro | list_item | list_outro, focus = "owner/repo",
//! setting = kiểu minh hoạ (card | stars | terminal | code | check), keywords = nhãn nghiêng, lang = ngôn ngữ code.
use crate::claude::Ask;
use crate::project::Project;
use crate::script::{Scene, Script};
use crate::Engine;
use anyhow::{bail, Context, Result};
use base64::Engine as _;
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::path::Path;
use std::time::Duration;

pub const TEMPLATE: &str = "repo_list";

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct ListRepo {
    pub full: String,
    /// Tên hiển thị (đúng hoa thường, vd "HyperFrames")
    pub name: String,
    pub url: String,
    pub description: String,
    pub stars: u64,
    /// Ngày tạo repo "YYYY-MM-DD"
    pub created: String,
    /// SPDX, vd "MIT"
    pub license: String,
    pub language: String,
    #[serde(default)]
    pub topics: Vec<String>,
    /// avatar chủ repo (data URI)
    #[serde(default)]
    pub avatar: String,
    /// ảnh thẻ repo (GitHub social preview) trong thư mục dự án, vd "og-0.png"
    #[serde(default)]
    pub og: String,
    /// lệnh cài / chạy lấy từ README
    #[serde(default)]
    pub cmds: Vec<String>,
    /// đoạn code ví dụ đầu tiên trong README
    #[serde(default)]
    pub snippet: String,
    #[serde(default)]
    pub snippet_lang: String,
    /// tóm tắt README cho AI
    #[serde(default)]
    pub digest: String,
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

/// Đoạn code ví dụ đầu tiên (bỏ khối lệnh shell, đã có `readme_commands`)
fn first_snippet(md: &str) -> (String, String) {
    let mut in_block = false;
    let (mut lang, mut buf) = (String::new(), vec![]);
    for line in md.lines() {
        let tr = line.trim_start();
        if let Some(rest) = tr.strip_prefix("```") {
            if in_block {
                let shell = matches!(
                    lang.as_str(),
                    "" | "sh"
                        | "bash"
                        | "shell"
                        | "console"
                        | "zsh"
                        | "powershell"
                        | "ps1"
                        | "cmd"
                        | "text"
                        | "txt"
                );
                if !shell && buf.len() >= 2 {
                    return (
                        buf.into_iter().take(12).collect::<Vec<_>>().join("\n"),
                        lang,
                    );
                }
                in_block = false;
                buf.clear();
            } else {
                in_block = true;
                lang = rest.trim().to_lowercase();
            }
        } else if in_block {
            buf.push(line.to_string());
        }
    }
    (String::new(), String::new())
}

/// Tên đẹp từ tên repo: "hyper-frames" → "Hyper Frames" (AI sẽ sửa lại cho đúng)
fn pretty(name: &str) -> String {
    name.split(['-', '_'])
        .filter(|w| !w.is_empty())
        .map(|w| {
            let mut c = w.chars();
            c.next()
                .map(|f| f.to_uppercase().collect::<String>() + c.as_str())
                .unwrap_or_default()
        })
        .collect::<Vec<_>>()
        .join(" ")
}

/// Lấy thông tin 1 repo: sao, ngày tạo, giấy phép, avatar, README (lệnh cài, code), ảnh thẻ repo
pub async fn fetch_repo(
    http: &reqwest::Client,
    full: &str,
    dir: &Path,
    k: usize,
) -> Result<ListRepo> {
    let api = format!("https://api.github.com/repos/{full}");
    let r = gh(http, &api, "application/vnd.github+json").send().await?;
    if !r.status().is_success() {
        bail!("Không lấy được repo {full}: HTTP {}", r.status());
    }
    let v: Value = r.json().await?;
    let full = v["full_name"].as_str().unwrap_or(full).to_string();
    let mut out = ListRepo {
        name: pretty(v["name"].as_str().unwrap_or("")),
        url: v["html_url"].as_str().unwrap_or("").into(),
        description: v["description"].as_str().unwrap_or("").into(),
        stars: v["stargazers_count"].as_u64().unwrap_or(0),
        created: v["created_at"]
            .as_str()
            .unwrap_or("")
            .chars()
            .take(10)
            .collect(),
        license: v["license"]["spdx_id"]
            .as_str()
            .unwrap_or("")
            .replace("NOASSERTION", ""),
        language: v["language"].as_str().unwrap_or("").into(),
        topics: v["topics"]
            .as_array()
            .into_iter()
            .flatten()
            .filter_map(|t| t.as_str().map(String::from))
            .collect(),
        full: full.clone(),
        ..Default::default()
    };
    if let Some(av) = v["owner"]["avatar_url"].as_str() {
        if let Ok(resp) = http
            .get(format!("{av}&s=200"))
            .timeout(Duration::from_secs(20))
            .send()
            .await
        {
            if let Ok(b) = resp.bytes().await {
                let mime = if b.starts_with(&[0x89, b'P']) {
                    "png"
                } else {
                    "jpeg"
                };
                out.avatar = format!(
                    "data:image/{mime};base64,{}",
                    base64::engine::general_purpose::STANDARD.encode(&b)
                );
            }
        }
    }
    if let Ok(resp) = gh(http, &format!("{api}/readme"), "application/vnd.github.raw")
        .send()
        .await
    {
        if resp.status().is_success() {
            let raw = resp.text().await.unwrap_or_default();
            // ưu tiên lệnh cài / chạy ngay (pip, npx, docker…), git clone và cd để sau
            let mut cmds: Vec<String> = crate::repo::readme_commands(&raw)
                .into_iter()
                .filter(|c| !c.trim_start().starts_with("cd "))
                .collect();
            let rank = |c: &str| {
                let c = c.trim_start();
                if [
                    "pip ",
                    "pipx ",
                    "uv ",
                    "npx ",
                    "npm i",
                    "npm install",
                    "pnpm ",
                    "yarn ",
                    "bun ",
                    "brew ",
                    "cargo install",
                    "docker run",
                    "go install",
                    "curl ",
                ]
                .iter()
                .any(|k| c.starts_with(k))
                {
                    0
                } else if c.starts_with("git clone") {
                    2
                } else {
                    1
                }
            };
            // bỏ lệnh viết tiếp dòng sau ("\\" cuối dòng), ưu tiên lệnh ngắn; tổng ≤ 150 ký tự cho kịp gõ
            cmds.retain(|c| !c.trim_end().ends_with('\\') && c.len() <= 110);
            cmds.sort_by_key(|c| (rank(c), c.len()));
            let mut total = 0;
            out.cmds = cmds
                .into_iter()
                .take_while(|c| {
                    total += c.len();
                    total <= 150
                })
                .take(3)
                .collect();
            let (snip, lang) = first_snippet(&raw);
            out.snippet = snip;
            out.snippet_lang = lang;
            out.digest = crate::sources::truncate(&crate::repo::readme_digest(&raw), 900);
        }
    }
    // ảnh thẻ repo của GitHub (1200×600): tên, mô tả, sao — nhìn là biết repo nào
    let og = dir.join(format!("og-{k}.png"));
    if let Ok(resp) = http
        .get(format!(
            "https://opengraph.githubassets.com/shortpilot/{full}"
        ))
        .timeout(Duration::from_secs(25))
        .send()
        .await
    {
        let is_img = resp
            .headers()
            .get("content-type")
            .and_then(|h| h.to_str().ok())
            .is_some_and(|c| c.starts_with("image/"));
        if resp.status().is_success() && is_img {
            if let Ok(b) = resp.bytes().await {
                if b.len() > 2000 && std::fs::write(&og, &b).is_ok() {
                    out.og = format!("og-{k}.png");
                }
            }
        }
    }
    Ok(out)
}

/// Số repo muốn làm: "7 repo …" → 7; không ghi thì theo độ dài video
pub fn count_for(topic: &str, seconds: u32) -> usize {
    let lower = topic.to_lowercase();
    let words: Vec<&str> = lower.split_whitespace().collect();
    for (i, w) in words.iter().enumerate() {
        if let Ok(n) = w
            .trim_matches(|c: char| !c.is_ascii_digit())
            .parse::<usize>()
        {
            let next = words.get(i + 1).copied().unwrap_or("");
            if (2..=10).contains(&n)
                && [
                    "repo", "công", "tool", "dự", "project", "thư", "app", "phần",
                ]
                .iter()
                .any(|k| next.starts_with(k))
            {
                return n;
            }
        }
    }
    match seconds {
        0..=45 => 4,
        46..=65 => 5,
        66..=80 => 6,
        _ => 7,
    }
}

fn ordinal(k: usize, lang: &str) -> &'static str {
    const VI: [&str; 10] = [
        "một", "hai", "ba", "bốn", "năm", "sáu", "bảy", "tám", "chín", "mười",
    ];
    const EN: [&str; 10] = [
        "one", "two", "three", "four", "five", "six", "seven", "eight", "nine", "ten",
    ];
    if lang == "en" {
        EN[k.min(9)]
    } else {
        VI[k.min(9)]
    }
}

/// Số tháng từ ngày tạo tới nay
fn months_since(created: &str) -> Option<i64> {
    let d = chrono::NaiveDate::parse_from_str(created, "%Y-%m-%d").ok()?;
    let now = chrono::Local::now().date_naive();
    Some(((now - d).num_days() / 30).max(0))
}

fn age_text(m: i64, lang: &str) -> String {
    match (lang == "en", m) {
        (false, 0) => "vài tuần".into(),
        (false, 1..=23) => format!("{m} tháng"),
        (false, _) => format!("{} năm", m / 12),
        (true, 0) => "a few weeks".into(),
        (true, 1) => "1 month".into(),
        (true, 2..=23) => format!("{m} months"),
        (true, _) => format!("{} years", m / 12),
    }
}

/// 82383 → "82 nghìn" / "82 thousand"; 8421 → "8,4 nghìn"
fn stars_words(n: u64, lang: &str) -> String {
    let en = lang == "en";
    if n >= 10_000 {
        format!("{} {}", n / 1000, if en { "thousand" } else { "nghìn" })
    } else if n >= 1000 {
        let x = format!("{:.1}", n as f64 / 1000.0);
        format!(
            "{} {}",
            if en { x } else { x.replace('.', ",") },
            if en { "thousand" } else { "nghìn" }
        )
    } else {
        n.to_string()
    }
}

fn stars_k(n: u64, lang: &str) -> String {
    if n >= 10_000 {
        format!("{}k", n / 1000)
    } else if n >= 1000 {
        let x = format!("{:.1}k", n as f64 / 1000.0);
        if lang == "en" {
            x
        } else {
            x.replace('.', ",")
        }
    } else {
        n.to_string()
    }
}

/// Dòng giấy phép cho danh sách tích ("!" = dòng cảnh báo tô màu nhấn)
fn license_line(lic: &str, lang: &str) -> String {
    let l = lic.to_uppercase();
    let en = lang == "en";
    if l.is_empty() {
        return if en {
            "! Check the license before commercial use".into()
        } else {
            "! Đọc giấy phép trước khi dùng thương mại".into()
        };
    }
    if [
        "MIT",
        "APACHE",
        "BSD",
        "ISC",
        "UNLICENSE",
        "MPL",
        "ZLIB",
        "0BSD",
        "CC0",
    ]
    .iter()
    .any(|k| l.starts_with(k))
    {
        return if en {
            format!("{lic} · free, commercial use OK")
        } else {
            format!("{lic} · miễn phí, dùng thương mại thoải mái")
        };
    }
    if l.contains("GPL") {
        return if en {
            format!("{lic} · free, share your changes")
        } else {
            format!("{lic} · miễn phí, sửa thì phải mở mã")
        };
    }
    if en {
        format!("! {lic} · read the terms first")
    } else {
        format!("! {lic} · đọc kỹ điều khoản")
    }
}

fn s(v: &Value, k: &str) -> String {
    clean(v[k].as_str().unwrap_or(""))
}

/// Model nhỏ hay trả chữ có thẻ HTML (<b>…</b>, &lt;b&gt;) hoặc mã ký tự lạ: đổi thẻ đậm thành *…* (tô màu),
/// bỏ thẻ và mã còn lại
fn clean(x: &str) -> String {
    let mut t = x.to_string();
    for _ in 0..2 {
        t = t
            .replace("&lt;", "<")
            .replace("&gt;", ">")
            .replace("&quot;", "\"")
            .replace("&#39;", "'")
            .replace("&apos;", "'")
            .replace("&nbsp;", " ")
            .replace("&amp;", "&");
    }
    for tag in ["b", "strong", "em", "i", "mark"] {
        t = t
            .replace(&format!("<{tag}>"), "*")
            .replace(&format!("</{tag}>"), "*");
    }
    // thẻ khác, kể cả thẻ hỏng kiểu "<b<": chỉ bỏ đúng phần "<tên>" / "<tên", giữ chữ
    let cs: Vec<char> = t.chars().collect();
    let mut out = String::new();
    let mut i = 0;
    while i < cs.len() {
        if cs[i] == '<' {
            let mut j = i + 1;
            if j < cs.len() && cs[j] == '/' {
                j += 1;
            }
            let name_start = j;
            while j < cs.len() && cs[j].is_ascii_alphanumeric() && j - name_start < 10 {
                j += 1;
            }
            if j > name_start {
                // "<tên …>": bỏ cả thẻ; "<b<" (thẻ hỏng): bỏ "<b"
                let mut k = j;
                while k < cs.len()
                    && k - j < 40
                    && cs[k] != '>'
                    && cs[k] != '<'
                    && (k == j
                        || cs[k] != ' '
                        || cs.get(k + 1).is_some_and(|c| c.is_ascii_alphabetic()))
                {
                    k += 1;
                }
                if k < cs.len() && cs[k] == '>' {
                    i = k + 1;
                    continue;
                }
                if j < cs.len() && cs[j] == '<' {
                    i = j;
                    continue;
                }
            }
            // dấu "<" lẻ: bỏ
            i += 1;
            continue;
        }
        out.push(cs[i]);
        i += 1;
    }
    // mã ký tự còn sót (&gear_heart;)
    let mut res = String::new();
    let mut rest = out.as_str();
    while let Some(i) = rest.find('&') {
        res.push_str(&rest[..i]);
        let tail = &rest[i..];
        match tail.find(';') {
            Some(j)
                if j <= 16
                    && tail[1..j]
                        .chars()
                        .all(|c| c.is_ascii_alphanumeric() || c == '_' || c == '#') =>
            {
                rest = &tail[j + 1..]
            }
            _ => {
                res.push('&');
                rest = &tail[1..];
            }
        }
    }
    res.push_str(rest);
    let mut res = res.replace("**", "*");
    // dấu * lẻ (thẻ đóng mồ côi) thì bỏ cái cuối
    if res.matches('*').count() % 2 == 1 {
        if let Some(i) = res.rfind('*') {
            res.remove(i);
        }
    }
    res.split_whitespace().collect::<Vec<_>>().join(" ")
}

/// Lời đọc: bỏ dấu * tô màu (máy đọc không cần)
fn speech(x: &str) -> String {
    x.replace('*', "")
        .replace('|', " ")
        .split_whitespace()
        .collect::<Vec<_>>()
        .join(" ")
}

impl Engine {
    async fn list_search(&self, q: &str) -> Vec<Value> {
        let url = reqwest::Url::parse_with_params(
            "https://api.github.com/search/repositories",
            &[
                ("q", format!("{q} stars:>300 archived:false")),
                ("sort", "stars".into()),
                ("order", "desc".into()),
                ("per_page", "15".into()),
            ],
        );
        let Ok(url) = url else { return vec![] };
        let Ok(r) = gh(&self.http, url.as_str(), "application/vnd.github+json")
            .send()
            .await
        else {
            return vec![];
        };
        let v: Value = r.json().await.unwrap_or(Value::Null);
        v["items"].as_array().cloned().unwrap_or_default()
    }

    /// Chọn repo cho video: link trong chủ đề, không thì tìm GitHub + Trending rồi nhờ AI chọn đúng chủ đề
    async fn list_pick(&self, topic: &str, n: usize, lang: &str) -> Result<Vec<String>> {
        let explicit: Vec<String> = topic
            .split(|c: char| c.is_whitespace() || c == ',')
            .filter(|w| w.contains("github.com/"))
            .filter_map(crate::repo::parse_repo)
            .collect();
        if explicit.len() >= 2 {
            return Ok(explicit.into_iter().take(10).collect());
        }
        // 1) từ khoá tìm kiếm tiếng Anh
        let (qv, _) = self
            .llm
            .ask_json(Ask {
                model: &self.cfg.models.writer,
                system: "Bạn giúp tìm repo GitHub. Từ chủ đề video, trả về 2-3 câu tìm kiếm tiếng Anh ngắn (2-4 từ) để tìm repo trên GitHub Search, ví dụ \"video generation\", \"ai agent framework\".",
                user: format!("Chủ đề: {}", topic.trim()),
                effort: "low",
                schema: Some(json!({"type": "object", "additionalProperties": false, "required": ["queries"], "properties": {"queries": {"type": "array", "items": {"type": "string"}}}})),
                tools: None,
            })
            .await?;
        let mut cands: Vec<Value> = vec![];
        let mut seen = std::collections::HashSet::new();
        for q in qv["queries"]
            .as_array()
            .into_iter()
            .flatten()
            .filter_map(|x| x.as_str())
            .take(3)
        {
            for it in self.list_search(q).await {
                let f = s(&it, "full_name");
                if !f.is_empty() && seen.insert(f.clone()) {
                    cands.push(json!({"full": f, "stars": it["stargazers_count"], "desc": crate::sources::truncate(it["description"].as_str().unwrap_or(""), 140), "created": it["created_at"].as_str().unwrap_or("").chars().take(4).collect::<String>()}));
                }
            }
        }
        // repo đang hot trong tuần (nếu hợp chủ đề AI sẽ chọn)
        if let Ok(r) = self
            .http
            .get("https://github.com/trending?since=weekly")
            .header("User-Agent", "Mozilla/5.0")
            .timeout(Duration::from_secs(20))
            .send()
            .await
        {
            if let Ok(html) = r.text().await {
                for c in crate::sources::parse_trending(&html).into_iter().take(15) {
                    if let Some(f) = crate::repo::parse_repo(&c.url) {
                        if seen.insert(f.clone()) {
                            cands.push(json!({"full": f, "stars": null, "desc": crate::sources::truncate(&c.summary, 140), "created": "", "trending": true}));
                        }
                    }
                }
            }
        }
        for f in explicit {
            if seen.insert(f.clone()) {
                cands.insert(
                    0,
                    json!({"full": f, "desc": "người dùng chỉ định", "must": true}),
                );
            }
        }
        if cands.len() < n {
            bail!(
                "Chỉ tìm được {} repo cho chủ đề này, thử chủ đề rộng hơn hoặc dán link repo",
                cands.len()
            );
        }
        // 2) AI chọn đúng N repo hợp chủ đề, đa dạng, nổi tiếng/đang hot
        let list = cands
            .iter()
            .map(|c| c.to_string())
            .collect::<Vec<_>>()
            .join("\n");
        let (pv, _) = self
            .llm
            .ask_json(Ask {
                model: &self.cfg.models.writer,
                system: &format!(
                    "Bạn chọn repo GitHub cho video ngắn \"Top {n}\". Chọn ĐÚNG {n} repo khác nhau, hợp nhất với chủ đề, đa dạng công dụng (không chọn 2 repo làm cùng một việc), ưu tiên repo nhiều sao hoặc đang hot (trending), repo có \"must\" bắt buộc chọn. Xếp thứ tự hấp dẫn: repo gây tò mò nhất ở đầu, repo quen thuộc ở cuối. Chỉ dùng full name có trong danh sách. Ngôn ngữ video: {}.",
                    if lang == "en" { "English" } else { "Tiếng Việt" }
                ),
                user: format!("Chủ đề: {}\n\nỨng viên (JSON mỗi dòng):\n{list}", topic.trim()),
                effort: "low",
                schema: Some(json!({"type": "object", "additionalProperties": false, "required": ["repos"], "properties": {"repos": {"type": "array", "items": {"type": "string"}}}})),
                tools: None,
            })
            .await?;
        let mut out: Vec<String> = vec![];
        for f in pv["repos"]
            .as_array()
            .into_iter()
            .flatten()
            .filter_map(|x| x.as_str())
        {
            let f = crate::repo::parse_repo(f).unwrap_or_else(|| f.to_string());
            if seen.contains(&f) && !out.contains(&f) {
                out.push(f);
            }
        }
        // AI chọn thiếu: bù bằng ứng viên nhiều sao
        for c in &cands {
            if out.len() >= n {
                break;
            }
            let f = s(c, "full");
            if !out.contains(&f) {
                out.push(f);
            }
        }
        out.truncate(n);
        Ok(out)
    }

    /// Tạo dự án "Top N repo": chọn repo, lấy dữ liệu, AI viết lời từng nhịp
    pub async fn new_repo_list(
        &self,
        topic: &str,
        seconds: u32,
        voice: Option<String>,
        lang: &str,
    ) -> Result<Project> {
        let lang = if lang == "en" { "en" } else { "vi" };
        let mut p = Project::new(topic, TEMPLATE, seconds);
        p.language = lang.into();
        p.voice = Some(
            voice
                .filter(|v| !v.trim().is_empty())
                .unwrap_or_else(|| self.best_voice(lang)),
        );
        let dir = p.dir(&self.data_dir);
        std::fs::create_dir_all(&dir)?;
        let n = count_for(topic, seconds);
        tracing::info!("Top {n} repo: tìm repo hợp chủ đề \"{}\"", topic.trim());
        let picks = self.list_pick(topic, n, lang).await?;
        let mut repos = vec![];
        for (k, f) in picks.iter().enumerate() {
            tracing::info!("Lấy thông tin repo {}/{}: {f}", k + 1, picks.len());
            match fetch_repo(&self.http, f, &dir, repos.len()).await {
                Ok(r) => repos.push(r),
                Err(e) => tracing::warn!("Bỏ qua {f}: {e:#}"),
            }
        }
        if repos.len() < 2 {
            bail!("Không lấy được đủ thông tin repo (GitHub giới hạn 60 lượt/giờ khi không đăng nhập, thử lại sau ít phút)");
        }
        let (sc, provider) = self.list_write(topic, &mut repos, lang, None).await?;
        std::fs::write(dir.join("list.json"), serde_json::to_string_pretty(&repos)?)?;
        p.script = Some(sc);
        p.provider = provider;
        p.status = "ready".into();
        p.save(&self.data_dir)?;
        Ok(p)
    }

    /// Viết lại lời theo góp ý (giữ nguyên danh sách repo)
    pub async fn rewrite_repo_list(&self, id: &str, note: &str) -> Result<Project> {
        let mut p = Project::load(&self.data_dir, id)?;
        let dir = p.dir(&self.data_dir);
        let mut repos: Vec<ListRepo> = serde_json::from_str(
            &std::fs::read_to_string(dir.join("list.json")).context("Dự án thiếu list.json")?,
        )?;
        let lang = p.language.clone();
        let (sc, provider) = self
            .list_write(&p.topic, &mut repos, &lang, Some(note))
            .await?;
        std::fs::write(dir.join("list.json"), serde_json::to_string_pretty(&repos)?)?;
        p.script = Some(sc);
        p.provider = provider;
        p.status = "ready".into();
        p.save(&self.data_dir)?;
        Ok(p)
    }

    async fn list_write(
        &self,
        topic: &str,
        repos: &mut [ListRepo],
        lang: &str,
        note: Option<&str>,
    ) -> Result<(Script, String)> {
        let n = repos.len();
        let en = lang == "en";
        let facts: Vec<Value> = repos
            .iter()
            .map(|r| {
                let m = months_since(&r.created).unwrap_or(0);
                json!({"repo": r.full, "name_guess": r.name, "stars": r.stars, "age": age_text(m, lang), "license": r.license, "language": r.language,
                       "description": r.description, "topics": r.topics, "install": r.cmds, "readme": r.digest})
            })
            .collect();
        let language = if en {
            "English (US), casual TikTok creator voice"
        } else {
            "Tiếng Việt, giọng nói chuyện tự nhiên (\"nha\", \"nhé\" vừa phải)"
        };
        let system = format!(
            "Bạn viết lời cho video ngắn dạng \"Top {n} repo GitHub\" của kênh \"{}\" (người xem: {}). Ngôn ngữ: {language}.\n\
             Học theo video viral cùng dạng: câu ngắn, dữ kiện cụ thể lấy từ dữ liệu đã cho, KHÔNG bịa số liệu hay tính năng không có trong README.\n\
             Quy tắc:\n\
             - hook_text: ≤ 7 từ, có con số {n}, dạng \"{n} repo GitHub|<lợi ích>\" (phần sau dấu | được tô màu).\n\
             - hook_narration: 16–26 từ. Hứa hẹn rõ lợi ích + 1 câu gây tò mò. Không kể tên repo.\n\
             - Mỗi item (đúng thứ tự repo đã cho, đủ {n} item):\n\
               name = tên hiển thị đúng hoa thường (vd \"HyperFrames\", \"three.js\");\n\
               what_text ≤ 6 từ nói nó làm gì, bọc 1 từ khoá trong *dấu sao* để tô màu;\n\
               what_narration ≤ 16 từ, nói nó làm gì cho người xem, KHÔNG mở đầu bằng số thứ tự hay tên repo;\n\
               demo_text ≤ 6 từ cho cảnh đang hiện lệnh cài / đoạn code (vd \"Cài bằng *một dòng*\");\n\
               demo_narration ≤ 14 từ nói về cảnh đó;\n\
               who_text ≤ 6 từ (vd \"Hợp với *ai*?\"); who_items = 2 dòng ≤ 7 từ (hợp với ai, điểm mạnh nhất);\n\
               who_narration ≤ 14 từ.\n\
             - outro_text dạng \"Lưu lại|lúc cần mở ra\"; outro_narration ≤ 20 từ: nhắc giá trị cả danh sách + kêu gọi lưu video lại.\n\
             - title ≤ 70 ký tự, caption 1–2 câu, hashtags 4–6 cái.\n\
             - KHÔNG dùng HTML hay markdown (không <b>, không **). Chỉ dùng *một cặp dấu sao* quanh từ cần tô màu trong các trường *_text.",
            self.cfg.channel.name, self.cfg.channel.audience
        );
        let mut user = format!(
            "Chủ đề: {}\n\nDữ liệu {n} repo (theo thứ tự):\n{}",
            topic.trim(),
            serde_json::to_string_pretty(&facts)?
        );
        if let Some(nt) = note.filter(|x| !x.trim().is_empty()) {
            user += &format!("\n\nGóp ý của người dùng cho bản này: {}", nt.trim());
        }
        let item = json!({"type": "object", "additionalProperties": false,
            "required": ["repo", "name", "what_text", "what_narration", "demo_text", "demo_narration", "who_text", "who_items", "who_narration"],
            "properties": {"repo": {"type": "string"}, "name": {"type": "string"}, "what_text": {"type": "string"}, "what_narration": {"type": "string"},
                "demo_text": {"type": "string"}, "demo_narration": {"type": "string"}, "who_text": {"type": "string"},
                "who_items": {"type": "array", "items": {"type": "string"}}, "who_narration": {"type": "string"}}});
        let schema = json!({"type": "object", "additionalProperties": false,
            "required": ["title", "caption", "hashtags", "hook_text", "hook_narration", "items", "outro_text", "outro_narration"],
            "properties": {"title": {"type": "string"}, "caption": {"type": "string"}, "hashtags": {"type": "array", "items": {"type": "string"}},
                "hook_text": {"type": "string"}, "hook_narration": {"type": "string"}, "items": {"type": "array", "items": item},
                "outro_text": {"type": "string"}, "outro_narration": {"type": "string"}}});
        let (v, provider) = self
            .llm
            .ask_json(Ask {
                model: &self.cfg.models.writer,
                system: &system,
                user,
                effort: &self.cfg.models.effort,
                schema: Some(schema),
                tools: None,
            })
            .await?;
        let items: Vec<Value> = v["items"].as_array().cloned().unwrap_or_default();
        let find = |r: &ListRepo, k: usize| -> Value {
            items
                .iter()
                .find(|it| {
                    crate::repo::parse_repo(it["repo"].as_str().unwrap_or("")).as_deref()
                        == Some(r.full.as_str())
                        || it["repo"].as_str() == Some(r.full.as_str())
                })
                .cloned()
                .or_else(|| items.get(k).cloned())
                .unwrap_or(Value::Null)
        };
        let mut scenes = vec![Scene {
            kind: "list_intro".into(),
            text: Some(s(&v, "hook_text"))
                .filter(|x| !x.is_empty())
                .unwrap_or_else(|| {
                    if en {
                        format!("{n} GitHub repos|worth saving")
                    } else {
                        format!("{n} repo GitHub|nên lưu lại")
                    }
                }),
            narration: speech(&s(&v, "hook_narration")),
            items: repos.iter().map(|r| r.full.clone()).collect(),
            ..Default::default()
        }];
        for (k, r) in repos.iter_mut().enumerate() {
            let it = find(r, k);
            let nm = s(&it, "name");
            if !nm.is_empty() && nm.chars().count() <= 30 {
                r.name = nm;
            }
            let m = months_since(&r.created).unwrap_or(0);
            let num = ordinal(k, lang);
            let lead = if en {
                format!("Number {num}: {}.", r.name)
            } else {
                format!("Số {num}: {}.", r.name)
            };
            let tag = [r.language.as_str(), r.license.as_str()]
                .iter()
                .filter(|x| !x.is_empty())
                .cloned()
                .collect::<Vec<_>>()
                .join(" · ");
            scenes.push(Scene {
                kind: "list_item".into(),
                focus: r.full.clone(),
                setting: "card".into(),
                text: s(&it, "what_text"),
                narration: speech(&format!("{lead} {}", s(&it, "what_narration"))),
                keywords: tag,
                ..Default::default()
            });
            // nhịp số sao: chữ và lời do app viết từ số liệu thật (không để AI bịa)
            let (text, say) = if m < 24 {
                if en {
                    (
                        format!(
                            "{}|already {} stars",
                            age_text(m, lang),
                            stars_k(r.stars, lang)
                        ),
                        format!(
                            "Only {} old and already over {} stars.",
                            age_text(m, lang),
                            stars_words(r.stars, lang)
                        ),
                    )
                } else {
                    (
                        format!(
                            "{}|đã hơn {} sao",
                            age_text(m, lang),
                            stars_k(r.stars, lang)
                        ),
                        format!(
                            "Mới ra {} mà đã hơn {} sao.",
                            age_text(m, lang),
                            stars_words(r.stars, lang)
                        ),
                    )
                }
            } else if en {
                (
                    format!("Over *{}* stars", stars_k(r.stars, lang)),
                    format!(
                        "Over {} stars on GitHub, and still growing.",
                        stars_words(r.stars, lang)
                    ),
                )
            } else {
                (
                    format!("Hơn *{}* sao", stars_k(r.stars, lang)),
                    format!(
                        "Hơn {} sao trên GitHub, vẫn đang tăng đều.",
                        stars_words(r.stars, lang)
                    ),
                )
            };
            scenes.push(Scene {
                kind: "list_item".into(),
                focus: r.full.clone(),
                setting: "stars".into(),
                text,
                narration: say,
                ..Default::default()
            });
            if !r.cmds.is_empty() || !r.snippet.is_empty() {
                let term = !r.cmds.is_empty();
                scenes.push(Scene {
                    kind: "list_item".into(),
                    focus: r.full.clone(),
                    setting: if term { "terminal" } else { "code" }.into(),
                    text: s(&it, "demo_text"),
                    narration: speech(&s(&it, "demo_narration")),
                    code: if term {
                        r.cmds.join("\n")
                    } else {
                        r.snippet.clone()
                    },
                    lang: if term {
                        "bash".into()
                    } else {
                        r.snippet_lang.clone()
                    },
                    ..Default::default()
                });
            }
            let mut rows: Vec<String> = it["who_items"]
                .as_array()
                .into_iter()
                .flatten()
                .filter_map(|x| x.as_str().map(|s| clean(s).replace('*', "")))
                .filter(|x| !x.is_empty())
                .take(2)
                .collect();
            rows.push(license_line(&r.license, lang));
            scenes.push(Scene {
                kind: "list_item".into(),
                focus: r.full.clone(),
                setting: "check".into(),
                text: s(&it, "who_text"),
                narration: speech(&s(&it, "who_narration")),
                items: rows,
                ..Default::default()
            });
        }
        scenes.push(Scene {
            kind: "list_outro".into(),
            text: Some(s(&v, "outro_text"))
                .filter(|x| !x.is_empty())
                .unwrap_or_else(|| {
                    if en {
                        "Save this|for later".into()
                    } else {
                        "Lưu lại|lúc cần mở ra".into()
                    }
                }),
            narration: speech(&s(&v, "outro_narration")),
            items: repos.iter().map(|r| r.full.clone()).collect(),
            ..Default::default()
        });
        // cảnh không có lời (AI bỏ trống) thì bỏ, trừ nhịp số sao (lời do app viết)
        scenes.retain(|sc| !sc.narration.trim().is_empty());
        let hashtags: Vec<String> = v["hashtags"]
            .as_array()
            .into_iter()
            .flatten()
            .filter_map(|x| x.as_str().map(clean))
            .collect();
        let script = Script {
            title: Some(s(&v, "title"))
                .filter(|x| !x.is_empty())
                .unwrap_or_else(|| topic.trim().to_string()),
            caption: s(&v, "caption"),
            hashtags,
            scenes,
            hooks: vec![],
        };
        tracing::info!(
            "Kịch bản Top {n} repo xong ({provider}): {} cảnh",
            script.scenes.len()
        );
        Ok((script, provider))
    }
}

/// Dữ liệu repo cho trang list.html (thêm "since" = tháng/năm tạo)
pub fn spec_repos(repos: &[ListRepo]) -> Vec<Value> {
    repos
        .iter()
        .map(|r| {
            let since = chrono::NaiveDate::parse_from_str(&r.created, "%Y-%m-%d").map(|d| d.format("%m/%Y").to_string()).unwrap_or_default();
            json!({"full": r.full, "name": r.name, "stars": r.stars, "since": since, "license": r.license, "language": r.language,
                   "description": r.description, "avatar": r.avatar, "og": r.og})
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn counts_from_topic_or_length() {
        assert_eq!(count_for("7 repo GitHub làm video", 60), 7);
        assert_eq!(count_for("5 công cụ AI miễn phí", 60), 5);
        assert_eq!(count_for("repo làm video", 45), 4);
        assert_eq!(count_for("repo làm video", 90), 7);
        assert_eq!(count_for("top 2026 repo", 60), 5);
    }

    #[test]
    fn numbers_read_naturally() {
        assert_eq!(stars_words(82383, "vi"), "82 nghìn");
        assert_eq!(stars_words(8421, "vi"), "8,4 nghìn");
        assert_eq!(stars_k(8421, "vi"), "8,4k");
        assert_eq!(stars_k(118_000, "en"), "118k");
        assert_eq!(age_text(8, "vi"), "8 tháng");
        assert_eq!(age_text(30, "vi"), "2 năm");
    }

    #[test]
    fn license_lines() {
        assert!(license_line("MIT", "vi").contains("thương mại"));
        assert!(license_line("AGPL-3.0", "vi").contains("mở mã"));
        assert!(license_line("", "vi").starts_with('!'));
    }

    #[test]
    fn cleans_html_from_small_models() {
        assert_eq!(
            clean("Tạo &lt;b&gt;video &amp; ảnh&lt;/b&gt; AI"),
            "Tạo *video & ảnh* AI"
        );
        assert_eq!(clean("Hợp với &lt;b&lt;ai?&lt;/b&gt;"), "Hợp với ai?");
        assert_eq!(clean("Học máy &gear_heart;"), "Học máy");
        assert_eq!(speech("Viết *HTML* là ra video"), "Viết HTML là ra video");
    }

    #[test]
    fn snippet_skips_shell() {
        let md = "# X\n```bash\nnpm i x\n```\n\n```js\nimport x from 'x'\nx.run()\n```\n";
        let (s, l) = first_snippet(md);
        assert_eq!(l, "js");
        assert!(s.starts_with("import x"));
    }
}
