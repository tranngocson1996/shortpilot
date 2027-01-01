//! Đăng video lên Facebook Reels, YouTube Shorts, TikTok; xếp lịch đăng.
use crate::config::Config;
use crate::project::{Post, Project};
use crate::{facebook, tiktok, youtube, Engine};
use anyhow::{bail, Context, Result};
use std::path::Path;

pub const PLATFORMS: [(&str, &str); 3] = [
    ("facebook", "Facebook Reels"),
    ("youtube", "YouTube Shorts"),
    ("tiktok", "TikTok"),
];

pub fn label(platform: &str) -> &'static str {
    PLATFORMS
        .iter()
        .find(|(k, _)| *k == platform)
        .map(|(_, l)| *l)
        .unwrap_or("?")
}

/// Nội dung đăng: (tiêu đề, mô tả có hashtag, danh sách hashtag)
fn meta(p: &Project) -> (String, String, Vec<String>) {
    let s = p.script.clone().unwrap_or_default();
    let tags: Vec<String> = s
        .hashtags
        .iter()
        .map(|h| {
            let h = h.trim().replace(' ', "");
            if h.starts_with('#') {
                h
            } else {
                format!("#{h}")
            }
        })
        .filter(|h| h.len() > 1)
        .collect();
    let mut desc = s.caption.trim().to_string();
    if let Some(r) = &p.repo {
        desc.push_str(&format!("\n\n🔗 {}", r.url));
    }
    if !p.credits.is_empty() {
        desc.push_str("\n\n");
        let list: Vec<String> = p.credits.iter().take(8).cloned().collect();
        desc.push_str(&list.join("\n"));
    }
    if !tags.is_empty() {
        desc.push_str("\n\n");
        desc.push_str(&tags.join(" "));
    }
    let title = if s.title.trim().is_empty() {
        p.topic.clone()
    } else {
        s.title.trim().to_string()
    };
    (title, desc.trim().to_string(), tags)
}

fn post_state_path(dir: &Path) -> std::path::PathBuf {
    dir.join("publish.json")
}

/// Độ lệch (phút) của 1 giờ đăng trong 1 ngày (chế độ giờ cố định): cố định trong ngày, khác nhau mỗi ngày
pub fn jitter_offset(date: &str, slot: &str, jitter: u32) -> i64 {
    if jitter == 0 {
        return 0;
    }
    // FNV-1a: không cần lưu trạng thái ngẫu nhiên
    let mut h: u64 = 0xcbf29ce484222325;
    for b in format!("{date} {slot}").bytes() {
        h ^= b as u64;
        h = h.wrapping_mul(0x100000001b3);
    }
    let span = 2 * jitter as u64 + 1;
    let off = (h % span) as i64 - jitter as i64;
    // tránh rơi đúng phút tròn (:00, :30) cho tự nhiên
    if off.rem_euclid(30) == 0 {
        off + 7
    } else {
        off
    }
}

fn parse_hm(s: &str) -> Option<u32> {
    use chrono::Timelike;
    let t = chrono::NaiveTime::parse_from_str(s.trim(), "%H:%M").ok()?;
    Some(t.hour() * 60 + t.minute())
}

pub fn fmt_hm(m: u32) -> String {
    format!("{:02}:{:02}", m / 60, m % 60)
}

/// Bốc `n` mốc phút trong [start, end) (giống PagePilot): chia khung thành n đoạn, mỗi đoạn lấy 1 điểm ngẫu nhiên
/// cách mép ≥ gap/2 → 2 video liền nhau luôn cách ≥ gap mà vẫn rải tự nhiên; tránh phút tròn.
pub fn random_slots(start: u32, end: u32, n: u32, gap: u32, rng: &mut impl rand::Rng) -> Vec<u32> {
    if n == 0 || end <= start {
        return vec![];
    }
    let span = end - start;
    let n = n.min((span / (gap.max(1) + 1)).max(1));
    let seg = span / n;
    let margin = (gap / 2).min(seg.saturating_sub(1) / 2);
    let mut out: Vec<u32> = (0..n)
        .map(|i| {
            let lo = start + i * seg + margin;
            let hi = (start + (i + 1) * seg).saturating_sub(margin).max(lo + 1);
            let mut m = rng.gen_range(lo..hi);
            if m % 30 == 0 && m + 1 < hi {
                m += 1 + rng.gen_range(0..(hi - m - 1).clamp(1, 13));
            }
            m
        })
        .collect();
    out.sort_unstable();
    out
}

#[derive(Default, serde::Serialize, serde::Deserialize)]
struct PostState {
    /// "YYYY-MM-DD HH:MM" các lượt đã đăng (hoặc đã qua)
    #[serde(default)]
    done: Vec<String>,
    /// lịch từng ngày đã bốc (để mở lại app không bốc lại)
    #[serde(default)]
    plans: std::collections::BTreeMap<String, DayPlan>,
}

#[derive(Clone, serde::Serialize, serde::Deserialize)]
struct DayPlan {
    sig: String,
    times: Vec<String>,
}

fn load_post_state(dir: &Path) -> PostState {
    std::fs::read_to_string(post_state_path(dir))
        .ok()
        .and_then(|s| serde_json::from_str(&s).ok())
        .unwrap_or_default()
}

fn save_post_state(dir: &Path, st: &PostState) {
    let _ = std::fs::write(
        post_state_path(dir),
        serde_json::to_string_pretty(st).unwrap_or_default(),
    );
}

fn signature(c: &crate::config::PublishCfg) -> String {
    if c.schedule_mode == "fixed" {
        format!("fixed:{}:{}", c.times.join(","), c.jitter_minutes)
    } else {
        format!(
            "random:{}:{}-{}:{}",
            c.per_day, c.window_start, c.window_end, c.min_gap_minutes
        )
    }
}

/// Lịch đăng (HH:MM, tăng dần) của 1 ngày. Bốc mới nếu chưa có hoặc cài đặt đã đổi; bốc giữa ngày hôm nay thì
/// chỉ lấy phần khung giờ còn lại.
pub fn plan_for(c: &crate::config::PublishCfg, dir: &Path, day: chrono::NaiveDate) -> Vec<String> {
    use chrono::Timelike;
    let key = day.format("%Y-%m-%d").to_string();
    let sig = signature(c);
    let mut st = load_post_state(dir);
    if let Some(p) = st.plans.get(&key).filter(|p| p.sig == sig) {
        return p.times.clone();
    }
    let mins: Vec<u32> = if c.schedule_mode == "fixed" {
        let mut v: Vec<u32> = c
            .times
            .iter()
            .filter_map(|t| {
                let m = parse_hm(t)? as i64 + jitter_offset(&key, t.trim(), c.jitter_minutes);
                Some(m.clamp(0, 1439) as u32)
            })
            .collect();
        v.sort_unstable();
        v.dedup();
        v
    } else {
        let (Some(mut start), Some(end)) = (parse_hm(&c.window_start), parse_hm(&c.window_end))
        else {
            return vec![];
        };
        let now = chrono::Local::now();
        if day == now.date_naive() {
            start = start.max(now.hour() * 60 + now.minute() + 5);
        }
        random_slots(
            start,
            end,
            c.per_day,
            c.min_gap_minutes,
            &mut rand::thread_rng(),
        )
    };
    let times: Vec<String> = mins.iter().map(|m| fmt_hm(*m)).collect();
    st.plans.insert(
        key.clone(),
        DayPlan {
            sig,
            times: times.clone(),
        },
    );
    // giữ lịch 10 ngày gần nhất
    while st.plans.len() > 10 {
        let k = st.plans.keys().next().cloned().unwrap_or_default();
        st.plans.remove(&k);
    }
    save_post_state(dir, &st);
    if c.schedule_mode != "fixed" && !times.is_empty() {
        tracing::info!("Lịch đăng ngày {key}: {}", times.join(", "));
    }
    times
}

/// Giờ đăng đến hạn hôm nay (trễ tối đa 3 tiếng, phòng máy ngủ), trả về khoá "YYYY-MM-DD HH:MM"
pub fn post_due(c: &crate::config::PublishCfg, dir: &Path) -> Option<String> {
    use chrono::Timelike;
    if !c.has_schedule() {
        return None;
    }
    let now = chrono::Local::now();
    let date = now.format("%Y-%m-%d").to_string();
    let mins = now.hour() * 60 + now.minute();
    let plan = plan_for(c, dir, now.date_naive());
    let st = load_post_state(dir);
    plan.iter().find_map(|t| {
        let m = parse_hm(t)?;
        let key = format!("{date} {t}");
        (mins >= m && mins - m <= 180 && !st.done.contains(&key)).then_some(key)
    })
}

/// Các lượt đăng sắp tới (tối đa n): (nhãn ngày, giờ)
pub fn upcoming(c: &crate::config::PublishCfg, dir: &Path, n: usize) -> Vec<(String, String)> {
    use chrono::Timelike;
    if !c.has_schedule() {
        return vec![];
    }
    let now = chrono::Local::now();
    let mins = now.hour() * 60 + now.minute();
    let st = load_post_state(dir);
    let mut out = vec![];
    for d in 0..7 {
        let day = now.date_naive() + chrono::Duration::days(d);
        let date = day.format("%Y-%m-%d").to_string();
        let label = match d {
            0 => "hôm nay".to_string(),
            1 => "ngày mai".to_string(),
            _ => day.format("%d/%m").to_string(),
        };
        for t in plan_for(c, dir, day) {
            let past = d == 0 && parse_hm(&t).is_some_and(|m| m + 180 < mins);
            if past || st.done.contains(&format!("{date} {t}")) {
                continue;
            }
            out.push((label.clone(), t));
            if out.len() >= n {
                return out;
            }
        }
    }
    out
}

/// Lượt đăng kế tiếp, để hiển thị
pub fn next_post(c: &crate::config::PublishCfg, dir: &Path) -> String {
    upcoming(c, dir, 1)
        .first()
        .map(|(d, t)| format!("{d} {t}"))
        .unwrap_or_else(|| "chưa đặt lịch (chỉ đăng khi bấm)".into())
}

/// Lịch hôm nay kèm đã đăng chưa
pub fn today_plan(c: &crate::config::PublishCfg, dir: &Path) -> Vec<(String, bool)> {
    if !c.has_schedule() {
        return vec![];
    }
    let now = chrono::Local::now();
    let date = now.format("%Y-%m-%d").to_string();
    let st = load_post_state(dir);
    plan_for(c, dir, now.date_naive())
        .into_iter()
        .map(|t| {
            let done = st.done.contains(&format!("{date} {t}"));
            (t, done)
        })
        .collect()
}

pub fn mark_post_done(dir: &Path, key: &str) {
    let mut st = load_post_state(dir);
    st.done.push(key.to_string());
    let keep = st.done.len().saturating_sub(100);
    st.done.drain(..keep);
    save_post_state(dir, &st);
}

impl Engine {
    /// Nền tảng đã kết nối đủ để đăng
    pub fn connected(&self, platform: &str) -> bool {
        let c = &self.cfg;
        let s = &c.secrets;
        match platform {
            "facebook" => {
                !c.facebook.page_id.trim().is_empty() && !s.facebook_page_token.trim().is_empty()
            }
            "youtube" => {
                !c.youtube.client_id.trim().is_empty() && !s.youtube_refresh_token.trim().is_empty()
            }
            "tiktok" => {
                !c.tiktok.client_key.trim().is_empty() && !s.tiktok_refresh_token.trim().is_empty()
            }
            _ => false,
        }
    }

    /// Kênh đăng mặc định đã kết nối
    pub fn ready_targets(&self) -> Vec<String> {
        self.cfg
            .publish
            .targets
            .iter()
            .filter(|t| self.connected(t))
            .cloned()
            .collect()
    }

    /// Sửa config.toml trên đĩa (đọc lại trước để không ghi đè thay đổi khác)
    pub fn update_config(&self, f: impl FnOnce(&mut Config)) -> Result<()> {
        let path = self.data_dir.join("config.toml");
        let mut cfg = Config::load_or_default(&path)?;
        f(&mut cfg);
        cfg.save(&path)
    }

    /// Đăng dự án lên các nền tảng (bỏ qua nơi đã đăng thành công). Lỗi ở 1 nơi không chặn nơi khác.
    pub async fn publish(&self, id: &str, targets: &[String]) -> Result<Project> {
        self.publish_with(id, targets, false).await
    }

    /// `stagger`: đăng các nền tảng theo thứ tự ngẫu nhiên, cách nhau 1–4 phút (đăng theo lịch / tự động)
    pub async fn publish_with(
        &self,
        id: &str,
        targets: &[String],
        stagger: bool,
    ) -> Result<Project> {
        let mut p = Project::load(&self.data_dir, id)?;
        let video = p
            .main_video()
            .context("Dự án chưa có video, dựng video trước đã")?;
        let video = std::path::PathBuf::from(video);
        if targets.is_empty() {
            bail!("Chưa chọn kênh đăng (hoặc chưa kết nối kênh nào trong Cài đặt → Kênh đăng)");
        }
        let mut ok = 0;
        let mut errs = vec![];
        let mut order: Vec<String> = targets.to_vec();
        let stagger = stagger && self.cfg.publish.stagger;
        if stagger {
            use rand::seq::SliceRandom;
            order.shuffle(&mut rand::thread_rng());
        }
        let mut posted_any = false;
        for t in &order {
            if p.posted_to(t).is_some() {
                tracing::info!("{}: đã đăng trước đó, bỏ qua", label(t));
                ok += 1;
                continue;
            }
            if stagger && posted_any {
                use rand::Rng;
                let wait = rand::thread_rng().gen_range(50..=240u64);
                tracing::info!(
                    "Chờ {} phút {} giây rồi đăng tiếp lên {} (giờ đăng không đều cho tự nhiên)",
                    wait / 60,
                    wait % 60,
                    label(t)
                );
                tokio::time::sleep(std::time::Duration::from_secs(wait)).await;
            }
            posted_any = true;
            tracing::info!("Đăng lên {}…", label(t));
            let now = chrono::Local::now().to_rfc3339();
            p.posts.retain(|x| !(x.platform == *t && x.error.is_some()));
            match self.publish_one(&p, &video, t).await {
                Ok((pid, url, note)) => {
                    tracing::info!("{}: xong {url}", label(t));
                    if let Some(n) = &note {
                        tracing::warn!("{}: {n}", label(t));
                    }
                    p.posts.push(Post {
                        platform: t.clone(),
                        id: pid,
                        url,
                        at: now,
                        error: None,
                        note,
                        stats: None,
                    });
                    ok += 1;
                }
                Err(e) => {
                    tracing::warn!("{}: {e:#}", label(t));
                    errs.push(format!("{}: {e:#}", label(t)));
                    p.posts.push(Post {
                        platform: t.clone(),
                        at: now,
                        error: Some(format!("{e:#}")),
                        ..Default::default()
                    });
                }
            }
        }
        if ok > 0 {
            p.queued = None;
        }
        p.save(&self.data_dir)?;
        if ok == 0 {
            bail!("{}", errs.join("\n"));
        }
        Ok(p)
    }

    async fn publish_one(
        &self,
        p: &Project,
        video: &Path,
        platform: &str,
    ) -> Result<(String, String, Option<String>)> {
        if !self.connected(platform) {
            bail!("chưa kết nối");
        }
        let (title, desc, tags) = meta(p);
        let thumb = if self.cfg.publish.thumbnail {
            self.thumbnail(p).await
        } else {
            None
        };
        let c = &self.cfg;
        let s = &c.secrets;
        match platform {
            "facebook" => {
                if p.duration > 90.5 {
                    bail!(
                        "Reels Facebook tối đa 90 giây (video dài {:.0} giây)",
                        p.duration
                    );
                }
                let fb = facebook::Fb::new(
                    &self.http,
                    &c.facebook.graph_version,
                    &c.facebook.page_id,
                    &s.facebook_page_token,
                );
                let text = format!("{title}\n\n{desc}");
                let vid = fb.post_reel(video, &text).await?;
                let mut note = None;
                if let Some(t) = &thumb {
                    if let Err(e) = fb.set_thumbnail(&vid, t).await {
                        note = Some(format!("không đặt được ảnh bìa: {e:#}"));
                    }
                }
                Ok((
                    vid.clone(),
                    format!("https://www.facebook.com/reel/{vid}"),
                    note,
                ))
            }
            "youtube" => {
                if p.duration > 180.0 {
                    bail!("Shorts tối đa 3 phút");
                }
                let tok = youtube::access_token(
                    &self.http,
                    &c.youtube.client_id,
                    &s.youtube_client_secret,
                    &s.youtube_refresh_token,
                )
                .await?;
                let u = youtube::Upload {
                    title: &title,
                    description: &desc,
                    tags,
                    privacy: &c.youtube.privacy,
                    category_id: &c.youtube.category_id,
                    language: if p.language == "en" { "en" } else { "vi" },
                };
                let file = if self.cfg.video.youtube_2k {
                    match self.youtube_video(p, video).await {
                        Ok(f) => f,
                        Err(e) => {
                            tracing::warn!("{e:#}, đăng bản 1080p");
                            video.to_path_buf()
                        }
                    }
                } else {
                    video.to_path_buf()
                };
                let id = youtube::upload(&self.http, &tok, &file, &u).await?;
                let mut note = None;
                if let Some(t) = &thumb {
                    tracing::info!("YouTube: chờ xử lý video để đặt ảnh bìa…");
                    if let Err(e) = youtube::set_thumbnail(&self.http, &tok, &id, t).await {
                        note = Some(format!("không đặt được ảnh bìa: {e:#}"));
                    }
                }
                if p.series.is_some() {
                    if let Err(e) = self.add_to_series_playlist(p, &tok, &id).await {
                        let n = format!("{e:#}");
                        note = Some(match note {
                            Some(x) => format!("{x}; {n}"),
                            None => n,
                        });
                    }
                }
                Ok((id.clone(), format!("https://youtube.com/shorts/{id}"), note))
            }
            "tiktok" => {
                let tk = tiktok::refresh(
                    &self.http,
                    &c.tiktok.client_key,
                    &s.tiktok_client_secret,
                    &s.tiktok_refresh_token,
                )
                .await?;
                if !tk.refresh.is_empty() && tk.refresh != s.tiktok_refresh_token {
                    let r = tk.refresh.clone();
                    self.update_config(|cfg| cfg.secrets.tiktok_refresh_token = r)?;
                }
                let text = format!("{title}\n\n{desc}");
                // gắn ảnh bìa vào khung cuối: đăng thẳng thì TikTok lấy làm ảnh bìa, đăng từ hộp nháp thì bạn chọn khung cuối
                let (file, cover, note) = match &thumb {
                    Some(t) => match self.tiktok_video(p, video, t).await {
                        Ok((f, ms)) => (f, Some(ms), None),
                        Err(e) => (
                            video.to_path_buf(),
                            None,
                            Some(format!("không gắn được ảnh bìa: {e:#}")),
                        ),
                    },
                    None => (video.to_path_buf(), None, None),
                };
                let id = tiktok::upload(
                    &self.http,
                    &tk.access,
                    &file,
                    &c.tiktok.mode,
                    &text,
                    &c.tiktok.privacy,
                    cover,
                )
                .await?;
                let note = note.or_else(|| {
                    (cover.is_some() && c.tiktok.mode != "direct").then(|| {
                        "ảnh bìa nằm ở khung cuối video: khi đăng từ hộp nháp, bấm Chọn ảnh bìa rồi kéo về cuối".to_string()
                    })
                });
                let url = if c.tiktok.mode == "direct" {
                    "https://www.tiktok.com/profile".to_string()
                } else {
                    String::new() // nằm trong hộp nháp của app TikTok
                };
                Ok((id, url, note))
            }
            _ => bail!("nền tảng không hỗ trợ"),
        }
    }

    /// Duyệt và xếp vào hàng chờ đăng theo giờ
    pub fn queue_post(&self, id: &str) -> Result<Project> {
        let mut p = Project::load(&self.data_dir, id)?;
        p.main_video().context("Dự án chưa có video")?;
        p.queued = Some(chrono::Local::now().to_rfc3339());
        p.rejected = false;
        p.save(&self.data_dir)?;
        Ok(p)
    }

    /// Hàng chờ đăng, cũ nhất trước
    pub fn queued(&self) -> Vec<Project> {
        let mut v: Vec<Project> = Project::list(&self.data_dir)
            .into_iter()
            .filter(|p| p.queued.is_some() && !p.rejected)
            .collect();
        v.sort_by(|a, b| a.queued.cmp(&b.queued));
        v
    }

    /// Đến giờ đăng: đăng video đầu hàng chờ. Trả về dự án đã đăng (nếu có).
    pub async fn publish_next(&self) -> Result<Option<Project>> {
        let Some(p) = self.queued().into_iter().next() else {
            tracing::info!("Đến giờ đăng nhưng hàng chờ trống");
            return Ok(None);
        };
        let targets = self.ready_targets();
        let r = self.publish_with(&p.id, &targets, true).await;
        if let Err(e) = &r {
            // lỗi hết các kênh: bỏ khỏi hàng chờ để không kẹt các video sau
            if let Ok(mut q) = Project::load(&self.data_dir, &p.id) {
                q.queued = None;
                let _ = q.save(&self.data_dir);
            }
            tracing::warn!("Đăng theo lịch lỗi: {e:#}");
        }
        let done = r?;
        Ok(Some(done))
    }

    /// Ghi lại video đầy đủ hoặc bản nhẹ (≤ 48 MB) để gửi qua Telegram
    pub async fn telegram_copy(&self, p: &Project) -> Result<std::path::PathBuf> {
        let v = std::path::PathBuf::from(p.main_video().context("Dự án chưa có video")?);
        let size = std::fs::metadata(&v)?.len();
        if size <= 48 * 1024 * 1024 {
            return Ok(v);
        }
        let out = p.dir(&self.data_dir).join("telegram.mp4");
        let ff = crate::ffmpeg::Ff::new(&self.cfg.tools.ffmpeg, &self.data_dir)?;
        // giữ 1080p, chia bitrate cho vừa 46 MB (Bot API giới hạn 50 MB)
        let dur = if p.duration > 1.0 { p.duration } else { 60.0 };
        let kbps = ((46.0 * 8192.0 / dur) as u64)
            .saturating_sub(128)
            .clamp(1500, 9000);
        let args: Vec<String> = [
            "-y".to_string(),
            "-i".into(),
            v.to_string_lossy().to_string(),
            "-c:v".into(),
            "libx264".into(),
            "-preset".into(),
            "veryfast".into(),
            "-b:v".into(),
            format!("{kbps}k"),
            "-maxrate".into(),
            format!("{}k", kbps * 12 / 10),
            "-bufsize".into(),
            format!("{}k", kbps * 2),
            "-pix_fmt".into(),
            "yuv420p".into(),
            "-c:a".into(),
            "aac".into(),
            "-b:a".into(),
            "128k".into(),
            "-movflags".into(),
            "+faststart".into(),
            out.to_string_lossy().to_string(),
        ]
        .to_vec();
        ff.run(&args).await?;
        Ok(out)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::script::Script;

    #[test]
    fn random_slots_spread_with_gap() {
        let mut r = rand::thread_rng();
        for _ in 0..50 {
            let v = random_slots(8 * 60, 22 * 60, 3, 120, &mut r);
            assert_eq!(v.len(), 3);
            assert!(v.windows(2).all(|w| w[1] - w[0] >= 120));
            assert!(v.iter().all(|m| (480..1320).contains(m)));
        }
        // khung hẹp: tự giảm số bài
        assert!(random_slots(600, 700, 5, 60, &mut r).len() <= 2);
    }

    #[test]
    fn jitter_is_stable_within_day_and_bounded() {
        let a = jitter_offset("2026-12-30", "11:30", 25);
        assert_eq!(a, jitter_offset("2026-12-30", "11:30", 25));
        assert!((-25..=32).contains(&a));
        assert_ne!(a.rem_euclid(30), 0);
        // các ngày khác nhau ra giờ khác nhau (ít nhất 1 trong 5 ngày)
        let days: std::collections::HashSet<i64> = (1..=5)
            .map(|d| jitter_offset(&format!("2027-01-0{d}"), "11:30", 25))
            .collect();
        assert!(days.len() > 1);
        assert_eq!(jitter_offset("2026-12-30", "11:30", 0), 0);
    }

    #[test]
    fn meta_builds_hashtags() {
        let mut p = Project::new("x", "it_explain", 45);
        p.script = Some(Script {
            title: "Docker là gì".into(),
            caption: "Giải thích dễ hiểu".into(),
            hashtags: vec!["docker".into(), "#devops".into(), "học IT".into()],
            ..Default::default()
        });
        let (t, d, tags) = meta(&p);
        assert_eq!(t, "Docker là gì");
        assert_eq!(tags, vec!["#docker", "#devops", "#họcIT"]);
        assert!(d.starts_with("Giải thích dễ hiểu") && d.ends_with("#họcIT"));
    }
}
