//! Đăng video lên Facebook Reels, YouTube Shorts, TikTok; xếp lịch đăng.
use crate::config::Config;
use crate::project::{Post, Project};
use crate::{autopilot, facebook, tiktok, youtube, Engine};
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

/// Giờ đăng đến hạn (dùng chung logic với chế độ tự động)
pub fn post_due(times: &[String], dir: &Path) -> Option<String> {
    let st: autopilot::State = std::fs::read_to_string(post_state_path(dir))
        .ok()
        .and_then(|s| serde_json::from_str(&s).ok())
        .unwrap_or_default();
    autopilot::due(times, &st)
}

pub fn mark_post_done(dir: &Path, key: &str) {
    let mut st: autopilot::State = std::fs::read_to_string(post_state_path(dir))
        .ok()
        .and_then(|s| serde_json::from_str(&s).ok())
        .unwrap_or_default();
    st.done.push(key.to_string());
    let keep = st.done.len().saturating_sub(60);
    st.done.drain(..keep);
    let _ = std::fs::write(
        post_state_path(dir),
        serde_json::to_string_pretty(&st).unwrap_or_default(),
    );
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
        for t in targets {
            if p.posted_to(t).is_some() {
                tracing::info!("{}: đã đăng trước đó, bỏ qua", label(t));
                ok += 1;
                continue;
            }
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
                let id = youtube::upload(&self.http, &tok, video, &u).await?;
                let mut note = None;
                if let Some(t) = &thumb {
                    tracing::info!("YouTube: chờ xử lý video để đặt ảnh bìa…");
                    if let Err(e) = youtube::set_thumbnail(&self.http, &tok, &id, t).await {
                        note = Some(format!("không đặt được ảnh bìa: {e:#}"));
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
        let r = self.publish(&p.id, &targets).await;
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
        let crf = if size > 120 * 1024 * 1024 { "32" } else { "28" };
        let args: Vec<String> = [
            "-y",
            "-i",
            &v.to_string_lossy(),
            "-vf",
            "scale=720:-2",
            "-c:v",
            "libx264",
            "-preset",
            "veryfast",
            "-crf",
            crf,
            "-c:a",
            "aac",
            "-b:a",
            "96k",
            "-movflags",
            "+faststart",
            &out.to_string_lossy(),
        ]
        .iter()
        .map(|s| s.to_string())
        .collect();
        ff.run(&args).await?;
        Ok(out)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::script::Script;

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
