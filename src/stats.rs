//! Số liệu video đã đăng (lượt xem, tỉ lệ xem hết, follow / sub có được) từ YouTube, Facebook, TikTok,
//! chấm điểm từng video so với mặt bằng của kênh, rồi dùng để tự học: thể loại nào hiệu quả thì lô sau
//! làm nhiều hơn, chủ đề kiểu nào ăn khách thì AI chọn ý tưởng giống vậy.
use crate::project::{Post, Project};
use crate::Engine;
use anyhow::{bail, Result};
use chrono::{DateTime, Local};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::collections::{BTreeMap, HashMap, HashSet};
use std::path::Path;

#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq)]
#[serde(default)]
pub struct Stats {
    pub views: u64,
    pub likes: u64,
    pub comments: u64,
    pub shares: u64,
    /// Tỉ lệ xem trung bình (% độ dài video)
    #[serde(skip_serializing_if = "Option::is_none")]
    pub view_pct: Option<f64>,
    /// Số follow / sub có được nhờ video
    #[serde(skip_serializing_if = "Option::is_none")]
    pub followers: Option<i64>,
    /// Mã video thật trên nền tảng (TikTok: khác publish_id lúc đăng)
    #[serde(skip_serializing_if = "String::is_empty")]
    pub ref_id: String,
    /// Lúc lấy số liệu (RFC3339)
    pub at: String,
}

/// Lần cập nhật số liệu gần nhất
#[derive(Debug, Default, Serialize, Deserialize)]
#[serde(default)]
struct State {
    last: String,
    notes: Vec<String>,
}

fn state_path(dir: &Path) -> std::path::PathBuf {
    dir.join("stats-state.json")
}

fn load_state(dir: &Path) -> State {
    std::fs::read_to_string(state_path(dir))
        .ok()
        .and_then(|s| serde_json::from_str(&s).ok())
        .unwrap_or_default()
}

fn hours_since(rfc: &str) -> f64 {
    DateTime::parse_from_rfc3339(rfc)
        .map(|t| (Local::now() - t.with_timezone(&Local)).num_minutes() as f64 / 60.0)
        .unwrap_or(f64::MAX)
}

/// Đến lúc cập nhật số liệu chưa (6 giờ một lần, chỉ khi có bài đăng)
pub fn due(dir: &Path) -> bool {
    hours_since(&load_state(dir).last) >= 6.0
        && Project::list(dir)
            .iter()
            .any(|p| p.posts.iter().any(|x| x.error.is_none()))
}

fn num(v: &Value) -> u64 {
    v.as_u64()
        .or_else(|| v.as_str().and_then(|s| s.parse().ok()))
        .or_else(|| v.as_f64().map(|f| f.max(0.0) as u64))
        .unwrap_or(0)
}

// ---------- chấm điểm & tự học ----------

fn median(mut v: Vec<f64>) -> f64 {
    if v.is_empty() {
        return 1.0;
    }
    v.sort_by(|a, b| a.partial_cmp(b).unwrap());
    v[v.len() / 2].max(1.0)
}

/// Lượt xem trung vị mỗi nền tảng (mặt bằng của kênh)
fn medians(projects: &[Project]) -> HashMap<String, f64> {
    let mut by: HashMap<String, Vec<f64>> = HashMap::new();
    for p in projects {
        for x in &p.posts {
            if let Some(s) = &x.stats {
                by.entry(x.platform.clone())
                    .or_default()
                    .push(s.views as f64);
            }
        }
    }
    by.into_iter().map(|(k, v)| (k, median(v))).collect()
}

fn post_score(x: &Post, med: &HashMap<String, f64>) -> Option<f64> {
    let s = x.stats.as_ref()?;
    let m = med.get(&x.platform).copied().unwrap_or(1.0);
    let mut sc = s.views as f64 / m;
    if let Some(pct) = s.view_pct {
        sc *= 0.5 + (pct / 100.0).clamp(0.0, 1.5);
    }
    // tương tác: bình luận, chia sẻ nặng ký hơn like
    let eng = (s.likes + s.comments * 3 + s.shares * 5) as f64 / (s.views.max(1) as f64);
    sc *= 1.0 + (eng * 10.0).min(1.0);
    if let Some(f) = s.followers.filter(|f| *f > 0) {
        let rate = f as f64 * 1000.0 / s.views.max(1) as f64;
        sc *= 1.0 + (rate / 5.0).min(1.0);
    }
    Some(sc)
}

/// Điểm thô của video (chưa chuẩn hoá). None nếu chưa có số liệu.
pub fn project_score(p: &Project, med: &HashMap<String, f64>) -> Option<f64> {
    let v: Vec<f64> = p.posts.iter().filter_map(|x| post_score(x, med)).collect();
    (!v.is_empty()).then(|| v.iter().sum::<f64>() / v.len() as f64)
}

/// Điểm từng video đã chuẩn hoá: video ở giữa (trung vị) của kênh = 1.0
pub fn scores(projects: &[Project]) -> Vec<(f64, &Project)> {
    let med = medians(projects);
    let raw: Vec<(f64, &Project)> = projects
        .iter()
        .filter_map(|p| project_score(p, &med).map(|s| (s, p)))
        .collect();
    let mut v: Vec<f64> = raw.iter().map(|x| x.0).collect();
    v.sort_by(|a, b| a.partial_cmp(b).unwrap());
    let m = v
        .get(v.len() / 2)
        .copied()
        .filter(|m| *m > 0.0)
        .unwrap_or(1.0);
    raw.into_iter().map(|(s, p)| (s / m, p)).collect()
}

/// Điểm trung bình từng thể loại: template → (số video có số liệu, điểm TB)
pub fn template_scores(projects: &[Project]) -> BTreeMap<String, (usize, f64)> {
    let mut acc: BTreeMap<String, (usize, f64)> = BTreeMap::new();
    for (sc, p) in scores(projects) {
        let e = acc.entry(p.template.clone()).or_default();
        e.0 += 1;
        e.1 += sc;
    }
    acc.into_iter()
        .map(|(k, (n, s))| (k, (n, s / n as f64)))
        .collect()
}

/// Chia lại số video mỗi thể loại theo hiệu quả, giữ nguyên tổng. Thể loại có ≥ 3 video có số liệu mới
/// được tính (hệ số 0.5–2); thể loại người dùng đã chọn vẫn giữ tối thiểu 1 video để còn thử.
pub fn adapt_mix(
    mix: &[(String, usize)],
    scores: &BTreeMap<String, (usize, f64)>,
) -> Vec<(String, usize)> {
    let total: usize = mix.iter().map(|(_, n)| n).sum();
    let active: Vec<&(String, usize)> = mix.iter().filter(|(_, n)| *n > 0).collect();
    if total == 0 || active.len() < 2 {
        return mix.to_vec();
    }
    let w = |t: &str| match scores.get(t) {
        Some((n, s)) if *n >= 3 => s.clamp(0.5, 2.0),
        _ => 1.0,
    };
    let raw: Vec<f64> = active.iter().map(|(t, n)| *n as f64 * w(t)).collect();
    let sum: f64 = raw.iter().sum();
    let free = total.saturating_sub(active.len());
    // mỗi thể loại 1 suất cố định, phần còn lại chia theo tỉ lệ (dư lớn nhất được làm tròn lên)
    let share: Vec<f64> = raw.iter().map(|r| r / sum * free as f64).collect();
    let mut got: Vec<usize> = share.iter().map(|s| 1 + s.floor() as usize).collect();
    let mut left = total - got.iter().sum::<usize>();
    let mut order: Vec<usize> = (0..active.len()).collect();
    order.sort_by(|a, b| {
        let fa = share[*a] - share[*a].floor();
        let fb = share[*b] - share[*b].floor();
        fb.partial_cmp(&fa).unwrap()
    });
    for i in order {
        if left == 0 {
            break;
        }
        got[i] += 1;
        left -= 1;
    }
    let mut out: Vec<(String, usize)> = mix.to_vec();
    for (k, (t, _)) in active.iter().enumerate() {
        if let Some(e) = out.iter_mut().find(|(x, _)| x == t) {
            e.1 = got[k];
        }
    }
    out
}

fn title_of(p: &Project) -> String {
    p.script
        .as_ref()
        .map(|s| s.title.clone())
        .filter(|t| !t.trim().is_empty())
        .unwrap_or_else(|| p.topic.chars().take(80).collect())
}

/// Tóm tắt cho AI chọn ý tưởng: video hiệu quả nhất / kém nhất của kênh. Rỗng nếu chưa đủ số liệu.
pub fn insights(projects: &[Project]) -> String {
    let mut v = scores(projects);
    if v.len() < 4 {
        return String::new();
    }
    v.sort_by(|a, b| b.0.partial_cmp(&a.0).unwrap());
    let views = |p: &Project| -> u64 {
        p.posts
            .iter()
            .filter_map(|x| x.stats.as_ref())
            .map(|s| s.views)
            .sum()
    };
    let line = |(s, p): &(f64, &Project)| {
        format!(
            "- \"{}\" ({}, {} lượt xem, điểm {:.1})",
            title_of(p),
            p.template,
            views(p),
            s
        )
    };
    let top: Vec<String> = v.iter().take(5).map(line).collect();
    let low: Vec<String> = v.iter().rev().take(3).map(line).collect();
    format!(
        "SỐ LIỆU THẬT CỦA KÊNH (điểm 1.0 = ngang mặt bằng; tính cả lượt xem, tỉ lệ xem hết, tương tác, follow):\nHiệu quả nhất:\n{}\nKém nhất:\n{}\nƯu tiên chủ đề và góc kể giống nhóm hiệu quả, tránh kiểu của nhóm kém (nhưng không chép lại chủ đề cũ).",
        top.join("\n"),
        low.join("\n")
    )
}

// ---------- lấy số liệu ----------

const YT: &str = "https://www.googleapis.com/youtube/v3";

async fn youtube_stats(
    http: &reqwest::Client,
    token: &str,
    posts: &[(usize, usize, String, String)],
    out: &mut HashMap<(usize, usize), Stats>,
    notes: &mut Vec<String>,
) -> Result<()> {
    let now = Local::now().to_rfc3339();
    for chunk in posts.chunks(50) {
        let ids: Vec<&str> = chunk.iter().map(|x| x.2.as_str()).collect();
        let v: Value = http
            .get(format!("{YT}/videos"))
            .query(&[("part", "statistics"), ("id", &ids.join(","))])
            .bearer_auth(token)
            .send()
            .await?
            .json()
            .await?;
        if let Some(e) = v["error"]["message"].as_str() {
            bail!("YouTube: {e}");
        }
        for it in v["items"].as_array().into_iter().flatten() {
            let id = it["id"].as_str().unwrap_or("");
            if let Some(k) = chunk.iter().find(|x| x.2 == id) {
                let st = &it["statistics"];
                out.insert(
                    (k.0, k.1),
                    Stats {
                        views: num(&st["viewCount"]),
                        likes: num(&st["likeCount"]),
                        comments: num(&st["commentCount"]),
                        at: now.clone(),
                        ..Default::default()
                    },
                );
            }
        }
        // YouTube Analytics: tỉ lệ xem, sub có được (cần quyền yt-analytics + bật API trong Google Cloud)
        let start = chunk
            .iter()
            .filter_map(|x| DateTime::parse_from_rfc3339(&x.3).ok())
            .min()
            .map(|t| t.format("%Y-%m-%d").to_string())
            .unwrap_or_else(|| Local::now().format("%Y-%m-%d").to_string());
        let r: Value = http
            .get("https://youtubeanalytics.googleapis.com/v2/reports")
            .query(&[
                ("ids", "channel==MINE"),
                ("startDate", start.as_str()),
                ("endDate", &Local::now().format("%Y-%m-%d").to_string()),
                (
                    "metrics",
                    "views,averageViewPercentage,subscribersGained,shares",
                ),
                ("dimensions", "video"),
                ("filters", &format!("video=={}", ids.join(","))),
                ("maxResults", "200"),
            ])
            .bearer_auth(token)
            .send()
            .await?
            .json()
            .await
            .unwrap_or(Value::Null);
        if let Some(e) = r["error"]["message"].as_str() {
            let n = if e.contains("insufficient") || e.contains("scope") || e.contains("permission")
            {
                "YouTube: chưa có quyền xem tỉ lệ xem hết / sub — kết nối lại YouTube trong Cài đặt → Kênh đăng".to_string()
            } else if e.contains("has not been used") || e.contains("disabled") {
                "YouTube: bật \"YouTube Analytics API\" trong Google Cloud (cùng project với Client ID) để xem tỉ lệ xem hết / sub".to_string()
            } else {
                format!("YouTube Analytics: {e}")
            };
            if !notes.contains(&n) {
                notes.push(n);
            }
            continue;
        }
        for row in r["rows"].as_array().into_iter().flatten() {
            let id = row[0].as_str().unwrap_or("");
            if let Some(k) = chunk.iter().find(|x| x.2 == id) {
                let e = out.entry((k.0, k.1)).or_default();
                e.view_pct = row[2].as_f64();
                e.followers = row[3].as_i64();
                e.shares = num(&row[4]);
            }
        }
    }
    Ok(())
}

async fn facebook_stats(
    http: &reqwest::Client,
    version: &str,
    token: &str,
    vid: &str,
    duration: f64,
) -> Result<Stats> {
    let base = format!("https://graph.facebook.com/{version}");
    let mut st = Stats {
        at: Local::now().to_rfc3339(),
        ..Default::default()
    };
    const METRICS: [&str; 4] = [
        "blue_reels_play_count",
        "post_video_avg_time_watched",
        "post_video_followers",
        "post_video_social_actions",
    ];
    let get = |metric: String| {
        let url = format!("{base}/{vid}/video_insights");
        async move {
            http.get(url)
                .query(&[("metric", metric.as_str()), ("access_token", token)])
                .send()
                .await?
                .json::<Value>()
                .await
                .map_err(anyhow::Error::from)
        }
    };
    let mut rows: Vec<Value> = vec![];
    let v = get(METRICS.join(",")).await?;
    if v["error"].is_object() {
        // có chỉ số không hỗ trợ: hỏi từng cái
        for m in METRICS {
            if let Ok(x) = get(m.to_string()).await {
                rows.extend(x["data"].as_array().cloned().unwrap_or_default());
            }
        }
        if rows.is_empty() {
            bail!(
                "Facebook: {}",
                v["error"]["message"]
                    .as_str()
                    .unwrap_or("không đọc được số liệu Reel")
            );
        }
    } else {
        rows = v["data"].as_array().cloned().unwrap_or_default();
    }
    for r in rows {
        let val = &r["values"][0]["value"];
        match r["name"].as_str().unwrap_or("") {
            "blue_reels_play_count" => st.views = num(val),
            "post_video_avg_time_watched" if duration > 0.0 => {
                st.view_pct = Some(num(val) as f64 / 1000.0 / duration * 100.0)
            }
            "post_video_followers" => st.followers = Some(num(val) as i64),
            "post_video_social_actions" => {
                for (k, x) in val.as_object().into_iter().flatten() {
                    match k.to_lowercase().as_str() {
                        "share" | "shares" => st.shares = num(x),
                        "comment" | "comments" => st.comments = num(x),
                        _ => {}
                    }
                }
            }
            _ => {}
        }
    }
    let l: Value = http
        .get(format!("{base}/{vid}"))
        .query(&[
            (
                "fields",
                "likes.summary(true).limit(0),comments.summary(true).limit(0)",
            ),
            ("access_token", token),
        ])
        .send()
        .await?
        .json()
        .await
        .unwrap_or(Value::Null);
    st.likes = num(&l["likes"]["summary"]["total_count"]);
    st.comments = st
        .comments
        .max(num(&l["comments"]["summary"]["total_count"]));
    Ok(st)
}

/// Chuỗi so khớp tiêu đề (chữ thường, bỏ dấu câu)
fn key_text(s: &str) -> String {
    s.to_lowercase()
        .chars()
        .filter(|c| c.is_alphanumeric() || c.is_whitespace())
        .collect::<String>()
        .split_whitespace()
        .collect::<Vec<_>>()
        .join(" ")
}

/// TikTok: lấy danh sách video gần đây (quyền video.list) rồi khớp với bài đã đăng theo tiêu đề / giờ đăng
async fn tiktok_list(http: &reqwest::Client, token: &str) -> Result<Vec<Value>> {
    let mut all = vec![];
    let mut cursor: Option<i64> = None;
    for _ in 0..3 {
        let mut body = json!({"max_count": 20});
        if let Some(c) = cursor {
            body["cursor"] = json!(c);
        }
        let v: Value = http
            .post("https://open.tiktokapis.com/v2/video/list/")
            .query(&[(
                "fields",
                "id,title,video_description,create_time,view_count,like_count,comment_count,share_count",
            )])
            .bearer_auth(token)
            .header("Content-Type", "application/json")
            .body(body.to_string())
            .send()
            .await?
            .json()
            .await?;
        let code = v["error"]["code"].as_str().unwrap_or("ok");
        if code != "ok" {
            if code.contains("scope") {
                bail!("TikTok: chưa có quyền xem danh sách video — kết nối lại TikTok trong Cài đặt → Kênh đăng");
            }
            bail!("TikTok: {}", v["error"]["message"].as_str().unwrap_or(code));
        }
        all.extend(v["data"]["videos"].as_array().cloned().unwrap_or_default());
        if !v["data"]["has_more"].as_bool().unwrap_or(false) {
            break;
        }
        cursor = v["data"]["cursor"].as_i64();
    }
    Ok(all)
}

fn match_tiktok(videos: &[Value], title: &str, at: &str, used: &HashSet<String>) -> Option<Value> {
    let want: String = key_text(title).chars().take(28).collect();
    let free = |v: &&Value| !used.contains(v["id"].as_str().unwrap_or(""));
    if want.chars().count() >= 8 {
        if let Some(v) = videos.iter().filter(free).find(|v| {
            let d = key_text(&format!(
                "{} {}",
                v["title"].as_str().unwrap_or(""),
                v["video_description"].as_str().unwrap_or("")
            ));
            d.contains(&want)
        }) {
            return Some(v.clone());
        }
    }
    // không khớp tiêu đề (người dùng sửa caption khi đăng từ hộp nháp): video đăng sau gần nhất trong 48 giờ
    let t0 = DateTime::parse_from_rfc3339(at).ok()?.timestamp();
    videos
        .iter()
        .filter(free)
        .filter_map(|v| {
            let t = v["create_time"].as_i64()?;
            let d = t - t0;
            (-600..=48 * 3600).contains(&d).then_some((d, v))
        })
        .min_by_key(|(d, _)| *d)
        .map(|(_, v)| v.clone())
}

impl Engine {
    /// Cập nhật số liệu các video đã đăng (1 giờ – 45 ngày tuổi). `force` = lấy lại cả khi vừa lấy.
    /// Trả về (số bài cập nhật được, ghi chú lỗi / thiếu quyền).
    pub async fn refresh_stats(&self, force: bool) -> Result<(usize, Vec<String>)> {
        // ghi mốc ngay để vòng hẹn giờ không gọi chồng lần nữa khi lượt này chưa xong
        let mut st0 = load_state(&self.data_dir);
        st0.last = Local::now().to_rfc3339();
        let _ = std::fs::write(
            state_path(&self.data_dir),
            serde_json::to_string_pretty(&st0).unwrap_or_default(),
        );
        let mut projects = Project::list(&self.data_dir);
        let mut notes: Vec<String> = vec![];
        let want = |x: &Post| {
            x.error.is_none()
                && (!x.id.is_empty() || x.platform == "tiktok")
                && (0.5..=45.0 * 24.0).contains(&hours_since(&x.at))
                && (force
                    || x.stats
                        .as_ref()
                        .map(|s| hours_since(&s.at) >= 6.0)
                        .unwrap_or(true))
        };
        let mut got: HashMap<(usize, usize), Stats> = HashMap::new();
        let c = &self.cfg;
        let s = &c.secrets;
        // YouTube
        let yt: Vec<(usize, usize, String, String)> = projects
            .iter()
            .enumerate()
            .flat_map(|(i, p)| {
                p.posts
                    .iter()
                    .enumerate()
                    .filter(|(_, x)| x.platform == "youtube" && want(x))
                    .map(move |(j, x)| (i, j, x.id.clone(), x.at.clone()))
            })
            .collect();
        if !yt.is_empty() && self.connected("youtube") {
            let r = async {
                let tok = crate::youtube::access_token(
                    &self.http,
                    &c.youtube.client_id,
                    &s.youtube_client_secret,
                    &s.youtube_refresh_token,
                )
                .await?;
                youtube_stats(&self.http, &tok, &yt, &mut got, &mut notes).await
            }
            .await;
            if let Err(e) = r {
                notes.push(format!("{e:#}"));
            }
        }
        // Facebook
        if self.connected("facebook") {
            for (i, p) in projects.iter().enumerate() {
                for (j, x) in p.posts.iter().enumerate() {
                    if x.platform != "facebook" || !want(x) {
                        continue;
                    }
                    match facebook_stats(
                        &self.http,
                        &c.facebook.graph_version,
                        &s.facebook_page_token,
                        &x.id,
                        p.duration,
                    )
                    .await
                    {
                        Ok(st) => {
                            got.insert((i, j), st);
                        }
                        Err(e) => {
                            let n = format!("{e:#}");
                            if !notes.contains(&n) {
                                notes.push(n);
                            }
                        }
                    }
                }
            }
        }
        // TikTok
        let tk: Vec<(usize, usize)> = projects
            .iter()
            .enumerate()
            .flat_map(|(i, p)| {
                p.posts
                    .iter()
                    .enumerate()
                    .filter(|(_, x)| x.platform == "tiktok" && want(x))
                    .map(move |(j, _)| (i, j))
            })
            .collect();
        if !tk.is_empty() && self.connected("tiktok") {
            let r = async {
                let t = crate::tiktok::refresh(
                    &self.http,
                    &c.tiktok.client_key,
                    &s.tiktok_client_secret,
                    &s.tiktok_refresh_token,
                )
                .await?;
                if !t.refresh.is_empty() && t.refresh != s.tiktok_refresh_token {
                    let r = t.refresh.clone();
                    self.update_config(|cfg| cfg.secrets.tiktok_refresh_token = r)?;
                }
                tiktok_list(&self.http, &t.access).await
            }
            .await;
            match r {
                Ok(videos) => {
                    // video đã khớp với bài khác thì không khớp lại
                    let mut used: HashSet<String> = projects
                        .iter()
                        .flat_map(|p| p.posts.iter())
                        .filter_map(|x| x.stats.as_ref().map(|s| s.ref_id.clone()))
                        .filter(|r| !r.is_empty())
                        .collect();
                    for (i, j) in tk {
                        let p = &projects[i];
                        let x = &p.posts[j];
                        let known = x
                            .stats
                            .as_ref()
                            .map(|s| s.ref_id.clone())
                            .unwrap_or_default();
                        let v = if known.is_empty() {
                            match_tiktok(&videos, &title_of(p), &x.at, &used)
                        } else {
                            videos
                                .iter()
                                .find(|v| v["id"].as_str() == Some(known.as_str()))
                                .cloned()
                        };
                        if let Some(v) = v {
                            let id = v["id"].as_str().unwrap_or("").to_string();
                            used.insert(id.clone());
                            got.insert(
                                (i, j),
                                Stats {
                                    views: num(&v["view_count"]),
                                    likes: num(&v["like_count"]),
                                    comments: num(&v["comment_count"]),
                                    shares: num(&v["share_count"]),
                                    ref_id: id,
                                    at: Local::now().to_rfc3339(),
                                    ..Default::default()
                                },
                            );
                        }
                    }
                }
                Err(e) => notes.push(format!("{e:#}")),
            }
        }
        let n = got.len();
        let mut touched: HashSet<usize> = HashSet::new();
        for ((i, j), st) in got {
            projects[i].posts[j].stats = Some(st);
            touched.insert(i);
        }
        for i in touched {
            // đọc lại bản mới nhất rồi chỉ ghi phần số liệu (tránh đè thay đổi khác đang diễn ra)
            let p = &projects[i];
            if let Ok(mut cur) = Project::load(&self.data_dir, &p.id) {
                for (j, x) in p.posts.iter().enumerate() {
                    if let Some(y) = cur.posts.get_mut(j).filter(|y| y.platform == x.platform) {
                        y.stats = x.stats.clone();
                    }
                }
                cur.save(&self.data_dir)?;
            }
        }
        let st = State {
            last: Local::now().to_rfc3339(),
            notes: notes.clone(),
        };
        let _ = std::fs::write(
            state_path(&self.data_dir),
            serde_json::to_string_pretty(&st).unwrap_or_default(),
        );
        tracing::info!("Số liệu: cập nhật {n} bài đăng");
        Ok((n, notes))
    }

    /// Báo cáo hiệu quả: theo thể loại, theo nền tảng, video tốt nhất / kém nhất
    pub fn stats_report(&self) -> Value {
        let projects = Project::list(&self.data_dir);
        let st = load_state(&self.data_dir);
        let sum_views = |p: &Project| -> u64 {
            p.posts
                .iter()
                .filter_map(|x| x.stats.as_ref())
                .map(|s| s.views)
                .sum()
        };
        let follows = |p: &Project| -> i64 {
            p.posts
                .iter()
                .filter_map(|x| x.stats.as_ref().and_then(|s| s.followers))
                .sum()
        };
        let pct = |p: &Project| -> Option<f64> {
            let v: Vec<f64> = p
                .posts
                .iter()
                .filter_map(|x| x.stats.as_ref().and_then(|s| s.view_pct))
                .collect();
            (!v.is_empty()).then(|| v.iter().sum::<f64>() / v.len() as f64)
        };
        let mut rows = scores(&projects);
        rows.sort_by(|a, b| b.0.partial_cmp(&a.0).unwrap());
        let item = |(s, p): &(f64, &Project)| {
            json!({
                "id": p.id, "title": title_of(p), "template": p.template,
                "template_name": crate::script::template(&p.template).map(|t| t.name).unwrap_or_default(),
                "score": (s * 100.0).round() / 100.0, "views": sum_views(p), "followers": follows(p),
                "pct": pct(p).map(|x| x.round()),
                "posts": p.posts.iter().filter(|x| x.stats.is_some()).map(|x| json!({
                    "platform": x.platform, "url": x.url, "stats": x.stats})).collect::<Vec<_>>(),
                "series": p.series, "episode": p.episode,
            })
        };
        let mut by_t: BTreeMap<String, (usize, f64, u64, i64, Vec<f64>)> = BTreeMap::new();
        for (s, p) in &rows {
            let e = by_t.entry(p.template.clone()).or_default();
            e.0 += 1;
            e.1 += s;
            e.2 += sum_views(p);
            e.3 += follows(p);
            if let Some(x) = pct(p) {
                e.4.push(x);
            }
        }
        let mut templates: Vec<Value> = by_t
            .into_iter()
            .map(|(t, (n, s, v, f, pc))| {
                json!({
                    "template": t,
                    "name": crate::script::template(&t).map(|x| x.name).unwrap_or_default(),
                    "videos": n, "score": ((s / n as f64) * 100.0).round() / 100.0,
                    "views_avg": v / n as u64, "followers": f,
                    "pct": (!pc.is_empty()).then(|| (pc.iter().sum::<f64>() / pc.len() as f64).round()),
                })
            })
            .collect();
        templates.sort_by(|a, b| {
            b["score"]
                .as_f64()
                .partial_cmp(&a["score"].as_f64())
                .unwrap()
        });
        let mut plat: BTreeMap<String, (usize, u64, i64)> = BTreeMap::new();
        for p in &projects {
            for x in &p.posts {
                if let Some(s) = &x.stats {
                    let e = plat.entry(x.platform.clone()).or_default();
                    e.0 += 1;
                    e.1 += s.views;
                    e.2 += s.followers.unwrap_or(0);
                }
            }
        }
        let mix: Vec<(String, usize)> = self
            .cfg
            .autopilot
            .mix
            .iter()
            .map(|(k, v)| (k.clone(), *v))
            .collect();
        let adapted = adapt_mix(&mix, &template_scores(&projects));
        json!({
            "updated": st.last,
            "notes": st.notes,
            "measured": rows.len(),
            "templates": templates,
            "platforms": plat.into_iter().map(|(k, (n, v, f))| json!({"platform": k, "label": crate::publish::label(&k), "posts": n, "views": v, "followers": f})).collect::<Vec<_>>(),
            "top": rows.iter().take(5).map(item).collect::<Vec<_>>(),
            "low": rows.iter().rev().take(3).map(item).collect::<Vec<_>>(),
            "learn": self.cfg.autopilot.learn,
            "mix": mix.iter().map(|(t, n)| json!({"template": t, "set": n,
                "next": adapted.iter().find(|(x, _)| x == t).map(|x| x.1).unwrap_or(*n)})).collect::<Vec<_>>(),
        })
    }

    /// Báo cáo ngắn gửi Telegram
    pub fn stats_text(&self) -> String {
        let r = self.stats_report();
        if r["measured"].as_u64().unwrap_or(0) == 0 {
            return "📊 Chưa có số liệu. Đăng vài video rồi gõ /thongke sau ít giờ.".into();
        }
        let mut out = format!(
            "📊 Hiệu quả ({} video có số liệu)\n\nTheo thể loại (điểm 1.0 = ngang mặt bằng kênh):",
            r["measured"]
        );
        for t in r["templates"].as_array().into_iter().flatten() {
            out += &format!(
                "\n• {}: điểm {} · {} video · TB {} lượt xem{}{}",
                t["name"].as_str().unwrap_or(""),
                t["score"],
                t["videos"],
                t["views_avg"],
                t["pct"]
                    .as_f64()
                    .map(|p| format!(" · xem {p:.0}%"))
                    .unwrap_or_default(),
                t["followers"]
                    .as_i64()
                    .filter(|f| *f > 0)
                    .map(|f| format!(" · +{f} follow"))
                    .unwrap_or_default(),
            );
        }
        out += "\n\n🏆 Tốt nhất:";
        for x in r["top"].as_array().into_iter().flatten().take(3) {
            out += &format!(
                "\n• {} — {} lượt xem (điểm {})",
                x["title"].as_str().unwrap_or(""),
                x["views"],
                x["score"]
            );
        }
        if r["learn"].as_bool().unwrap_or(false) {
            let changed: Vec<String> = r["mix"]
                .as_array()
                .into_iter()
                .flatten()
                .filter(|m| m["set"] != m["next"])
                .map(|m| {
                    format!(
                        "{} {}→{}",
                        crate::script::template(m["template"].as_str().unwrap_or(""))
                            .map(|t| t.name)
                            .unwrap_or_default(),
                        m["set"],
                        m["next"]
                    )
                })
                .collect();
            if !changed.is_empty() {
                out += &format!("\n\n🧠 Lô tự động sau: {}", changed.join(", "));
            }
        }
        for n in r["notes"].as_array().into_iter().flatten() {
            out += &format!("\n⚠️ {}", n.as_str().unwrap_or(""));
        }
        out
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn proj(template: &str, views: u64, pct: Option<f64>) -> Project {
        let mut p = Project::new("x", template, 45);
        p.posts.push(Post {
            platform: "youtube".into(),
            id: "v".into(),
            stats: Some(Stats {
                views,
                view_pct: pct,
                ..Default::default()
            }),
            ..Default::default()
        });
        p
    }

    #[test]
    fn scores_relative_to_channel() {
        let ps = vec![
            proj("it_news", 100, None),
            proj("it_news", 200, None),
            proj("toon3d", 2000, None),
            proj("toon3d", 3000, None),
            proj("toon3d", 2500, None),
            proj("it_news", 150, None),
        ];
        let sc = template_scores(&ps);
        assert!(sc["toon3d"].1 > sc["it_news"].1);
        // toon3d hiệu quả hơn → lô sau nhiều toon3d hơn, tổng giữ nguyên, thể loại kém vẫn còn 1
        let mix = vec![("it_news".to_string(), 3), ("toon3d".to_string(), 3)];
        let m = adapt_mix(&mix, &sc);
        assert_eq!(m.iter().map(|x| x.1).sum::<usize>(), 6);
        assert!(m[1].1 > m[0].1 && m[0].1 >= 1);
        // chưa đủ 3 video có số liệu thì giữ nguyên
        let few = template_scores(&ps[..2]);
        assert_eq!(adapt_mix(&mix, &few), mix);
        assert!(insights(&ps).contains("Hiệu quả nhất"));
    }

    #[test]
    fn watch_ratio_raises_score() {
        let med: HashMap<String, f64> = [("youtube".to_string(), 100.0)].into();
        let a = project_score(&proj("x", 100, Some(90.0)), &med).unwrap();
        let b = project_score(&proj("x", 100, Some(20.0)), &med).unwrap();
        assert!(a > b);
    }

    #[test]
    fn matches_tiktok_by_title_then_time() {
        let vids = vec![
            json!({"id": "1", "title": "", "video_description": "Docker là gì? Giải thích 60s #docker", "create_time": 1000}),
            json!({"id": "2", "title": "", "video_description": "khác", "create_time": 1_767_225_700}),
        ];
        let used = HashSet::new();
        assert_eq!(
            match_tiktok(
                &vids,
                "Docker là gì? Giải thích 60s",
                "2026-01-01T00:00:00+00:00",
                &used
            )
            .unwrap()["id"],
            "1"
        );
        // 2026-01-01T00:00:00Z = 1767225600 → video 2 đăng sau 100 giây
        assert_eq!(
            match_tiktok(&vids, "Chủ đề khác hẳn", "2026-01-01T00:00:00+00:00", &used).unwrap()
                ["id"],
            "2"
        );
    }
}
