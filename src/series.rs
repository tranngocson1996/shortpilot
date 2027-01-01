//! Loạt video (series): cùng một chủ đề lớn, đánh số tập, mở đầu nhắc "tập N", kết thúc hẹn tập sau để người
//! xem follow chờ. Tên loạt + số tập hiện trên tiêu đề và ảnh bìa; YouTube gom vào một danh sách phát.
//! Mỗi loạt có thể đặt số tập mỗi lượt tự động.
use crate::project::Project;
use crate::Engine;
use anyhow::{bail, Context, Result};
use serde::{Deserialize, Serialize};
use serde_json::json;
use std::path::Path;

#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq)]
#[serde(default)]
pub struct Series {
    pub id: String,
    /// Tên loạt, vd "Repo miễn phí mỗi ngày"
    pub name: String,
    /// Thể loại video của loạt
    pub template: String,
    /// Loạt nói về gì (AI dùng để chọn chủ đề từng tập)
    pub about: String,
    /// Số tập mỗi lượt tự động (0 = chỉ làm tay)
    pub per_run: usize,
    /// Số tập kế tiếp
    pub next: u32,
    /// Danh sách phát YouTube của loạt (tự tạo lần đầu đăng)
    pub playlist: String,
    pub created: String,
}

fn path(dir: &Path) -> std::path::PathBuf {
    dir.join("series.json")
}

pub fn load_all(dir: &Path) -> Vec<Series> {
    std::fs::read_to_string(path(dir))
        .ok()
        .and_then(|s| serde_json::from_str(&s).ok())
        .unwrap_or_default()
}

pub fn save_all(dir: &Path, all: &[Series]) -> Result<()> {
    std::fs::write(path(dir), serde_json::to_string_pretty(all)?)?;
    Ok(())
}

pub fn get(dir: &Path, id: &str) -> Option<Series> {
    load_all(dir).into_iter().find(|s| s.id == id)
}

fn update(dir: &Path, id: &str, f: impl FnOnce(&mut Series)) -> Result<()> {
    let mut all = load_all(dir);
    if let Some(s) = all.iter_mut().find(|s| s.id == id) {
        f(s);
    }
    save_all(dir, &all)
}

/// Dặn thêm cho AI viết kịch bản tập `ep`
pub fn context(s: &Series, ep: u32, prev: &[String], lang: &str) -> String {
    let prev_list = if prev.is_empty() {
        String::new()
    } else {
        format!(
            "\n- Các tập trước (KHÔNG lặp lại chủ đề, có thể nhắc lại 1 câu nếu liên quan): {}",
            prev.join(" / ")
        )
    };
    if lang == "en" {
        format!(
            "[SERIES] This video is EPISODE {ep} of the series \"{name}\" ({about}).\n\
             - First scene: say the series name and episode number briefly in the narration (e.g. \"{name}, episode {ep}:\") then go straight into the hook.\n\
             - Outro: tease the next episode concretely and ask viewers to follow so they don't miss episode {next} (e.g. \"Follow for episode {next} tomorrow\").{prev_list}",
            name = s.name,
            about = s.about,
            next = ep + 1,
        )
    } else {
        format!(
            "[LOẠT VIDEO] Video này là TẬP {ep} của loạt \"{name}\" ({about}).\n\
             - Cảnh mở đầu: lời đọc nhắc ngắn tên loạt + số tập (vd \"{name}, tập {ep}:\") rồi vào hook ngay.\n\
             - Cảnh outro: hẹn tập sau thật cụ thể và kêu gọi follow để không lỡ tập {next} (vd \"Follow để xem tập {next} ngày mai\").{prev_list}",
            name = s.name,
            about = s.about,
            next = ep + 1,
        )
    }
}

/// Tiêu đề có tên loạt + số tập (không gắn 2 lần)
pub fn titled(s: &Series, ep: u32, title: &str) -> String {
    let tag = format!("{} #{ep}", s.name.trim());
    if title.contains(&tag) {
        return title.to_string();
    }
    let t = format!("{tag}: {}", title.trim());
    t.chars().take(95).collect()
}

fn new_id(name: &str) -> String {
    let slug: String = name
        .to_lowercase()
        .chars()
        .filter(|c| c.is_ascii_alphanumeric())
        .take(12)
        .collect();
    format!(
        "{}-{}",
        if slug.is_empty() { "loat".into() } else { slug },
        &uuid::Uuid::new_v4().simple().to_string()[..4]
    )
}

impl Engine {
    pub fn series_list(&self) -> Vec<Series> {
        load_all(&self.data_dir)
    }

    /// Thêm / sửa loạt (id rỗng = thêm mới). Trả về loạt đã lưu.
    pub fn save_series(&self, mut s: Series) -> Result<Series> {
        s.name = s.name.trim().to_string();
        if s.name.is_empty() {
            bail!("Chưa đặt tên loạt video");
        }
        crate::script::template(&s.template)?;
        let mut all = load_all(&self.data_dir);
        match all.iter_mut().find(|x| x.id == s.id && !s.id.is_empty()) {
            Some(x) => {
                // giữ số tập và danh sách phát đang có
                s.next = x.next;
                s.playlist = x.playlist.clone();
                s.created = x.created.clone();
                *x = s.clone();
            }
            None => {
                s.id = new_id(&s.name);
                s.next = s.next.max(1);
                s.created = chrono::Local::now().to_rfc3339();
                all.push(s.clone());
            }
        }
        save_all(&self.data_dir, &all)?;
        Ok(s)
    }

    pub fn delete_series(&self, id: &str) -> Result<()> {
        let mut all = load_all(&self.data_dir);
        all.retain(|s| s.id != id);
        save_all(&self.data_dir, &all)
    }

    /// Tiêu đề các tập đã làm của loạt (mới nhất cuối)
    fn episodes(&self, id: &str) -> Vec<(u32, String)> {
        let mut v: Vec<(u32, String)> = Project::list(&self.data_dir)
            .into_iter()
            .filter(|p| p.series.as_deref() == Some(id))
            .map(|p| {
                (
                    p.episode.unwrap_or(0),
                    p.script.map(|s| s.title).unwrap_or(p.topic),
                )
            })
            .collect();
        v.sort_by_key(|x| x.0);
        v
    }

    /// Viết kịch bản tập tiếp theo. `topic` trống = AI tự chọn chủ đề hợp loạt từ tin hot / GitHub.
    pub async fn new_series_episode(
        &self,
        series_id: &str,
        topic: Option<&str>,
        seconds: u32,
        voice: Option<String>,
        lang: &str,
    ) -> Result<Project> {
        let s = get(&self.data_dir, series_id).context("Không tìm thấy loạt video")?;
        let done = self.episodes(&s.id);
        let ep = s.next.max(done.iter().map(|x| x.0 + 1).max().unwrap_or(1));
        let prev: Vec<String> = done.iter().rev().take(12).map(|x| x.1.clone()).collect();
        let ctx = context(&s, ep, &prev, lang);
        let voice = voice.or_else(|| Some(self.best_voice(lang)));
        tracing::info!("Loạt \"{}\": viết tập {ep}", s.name);
        let mut p = match topic.map(str::trim).filter(|t| !t.is_empty()) {
            Some(t) => {
                self.new_project_ex(t, &s.template, seconds, voice, lang, Some(&ctx))
                    .await?
            }
            None if s.template == crate::listicle::TEMPLATE => {
                self.new_project(&s.about, &s.template, seconds, voice, lang)
                    .await?
            }
            // loạt kiến thức / mẹo: AI đề xuất chủ đề tập mới bám đúng loạt (tin hot dễ lạc đề)
            None if s.template != "repo_review" => {
                let t = self.series_topic(&s, ep, &prev, lang).await?;
                self.new_project_ex(&t, &s.template, seconds, voice, lang, Some(&ctx))
                    .await?
            }
            None => {
                let seen = crate::autopilot::load_seen(&self.data_dir)
                    .into_keys()
                    .collect();
                let repo = s.template == "repo_review";
                let hint = format!(
                    "Chủ đề cho tập {ep} của loạt \"{}\": {}. Không trùng các tập trước: {}",
                    s.name,
                    s.about,
                    prev.join(" / ")
                );
                let list = self
                    .find_ideas_mix(lang, &hint, &seen, Some(if repo { (1, 0) } else { (0, 1) }))
                    .await?;
                let idea = list
                    .ideas
                    .into_iter()
                    .find(|i| (i.template == "repo_review") == repo)
                    .context("Không tìm được chủ đề hợp loạt")?;
                let p = self
                    .new_from_idea_ex(&idea, &s.template, seconds, voice, lang, Some(&ctx))
                    .await?;
                crate::autopilot::mark_seen(&self.data_dir, &idea.source_url);
                p
            }
        };
        p.series = Some(s.id.clone());
        p.episode = Some(ep);
        if let Some(sc) = p.script.as_mut() {
            sc.title = titled(&s, ep, &sc.title);
            // câu mở đầu nhắc tên loạt + số tập (AI hay quên, hook viết riêng cũng không có)
            if let Some(first) = sc.scenes.first_mut() {
                let tag = if lang == "en" {
                    format!("{}, episode {ep}.", s.name.trim())
                } else {
                    format!("{}, tập {ep}.", s.name.trim())
                };
                let low = first.narration.to_lowercase();
                // AI đã nhắc (kể cả viết "tập hai") thì thôi
                let has = low.contains(&s.name.trim().to_lowercase())
                    || low.contains(&format!("tập {ep}"))
                    || low.contains(&format!("episode {ep}"));
                if !has {
                    first.narration = format!("{tag} {}", first.narration.trim());
                }
            }
            for h in sc.hooks.iter_mut() {
                let low = h.narration.to_lowercase();
                if !low.contains(&s.name.trim().to_lowercase())
                    && !low.contains(&format!("tập {ep}"))
                    && !low.contains(&format!("episode {ep}"))
                {
                    h.narration = if lang == "en" {
                        format!("{}, episode {ep}. {}", s.name.trim(), h.narration.trim())
                    } else {
                        format!("{}, tập {ep}. {}", s.name.trim(), h.narration.trim())
                    };
                }
            }
        }
        p.save(&self.data_dir)?;
        update(&self.data_dir, &s.id, |x| x.next = ep + 1)?;
        Ok(p)
    }

    /// AI đề xuất chủ đề tập mới cho loạt, không trùng các tập trước
    async fn series_topic(
        &self,
        s: &Series,
        ep: u32,
        prev: &[String],
        lang: &str,
    ) -> Result<String> {
        let (v, _) = self
            .llm
            .ask_json(crate::claude::Ask {
                model: &self.cfg.models.writer,
                system: &format!(
                    "Bạn lên chủ đề cho loạt video ngắn \"{}\" ({}) của kênh \"{}\" (người xem: {}). Đề xuất chủ đề cho tập {ep}: bám ĐÚNG chủ đề của loạt, cụ thể, dùng được ngay, gây tò mò, không trùng các tập trước. Ngôn ngữ: {}.",
                    s.name,
                    s.about,
                    self.cfg.channel.name,
                    self.cfg.channel.audience,
                    if lang == "en" { "English (US)" } else { "Tiếng Việt" }
                ),
                user: format!(
                    "Các tập trước: {}",
                    if prev.is_empty() { "(chưa có)".to_string() } else { prev.join(" / ") }
                ),
                effort: "low",
                schema: Some(json!({"type": "object", "additionalProperties": false,
                    "required": ["title", "angle"],
                    "properties": {"title": {"type": "string"}, "angle": {"type": "string"}}})),
                tools: None,
            })
            .await?;
        let title = v["title"].as_str().unwrap_or("").trim().to_string();
        if title.is_empty() {
            bail!("AI không đề xuất được chủ đề cho tập {ep}");
        }
        Ok(format!(
            "{title}\nGóc kể: {}",
            v["angle"].as_str().unwrap_or("").trim()
        ))
    }

    /// Lượt tự động: làm các tập của những loạt có đặt số tập mỗi lượt
    pub async fn autopilot_series(&self, then: Option<&str>) -> Vec<Project> {
        let lang = if self.cfg.autopilot.language == "en" {
            "en"
        } else {
            "vi"
        };
        let mut out = vec![];
        for s in load_all(&self.data_dir)
            .into_iter()
            .filter(|s| s.per_run > 0)
        {
            for _ in 0..s.per_run.min(5) {
                match self.new_series_episode(&s.id, None, 50, None, lang).await {
                    Ok(p) => {
                        let title = p
                            .script
                            .as_ref()
                            .map(|x| x.title.clone())
                            .unwrap_or_default();
                        match self.finish_auto(p, &title, then).await {
                            Ok(p) => out.push(p),
                            Err(e) => tracing::warn!("Loạt \"{}\": {e:#}", s.name),
                        }
                    }
                    Err(e) => tracing::warn!("Loạt \"{}\": bỏ qua lượt này: {e:#}", s.name),
                }
            }
        }
        out
    }

    /// Đưa video YouTube vào danh sách phát của loạt (tạo danh sách phát lần đầu)
    pub async fn add_to_series_playlist(
        &self,
        p: &Project,
        token: &str,
        video_id: &str,
    ) -> Result<()> {
        let Some(s) = p.series.as_deref().and_then(|id| get(&self.data_dir, id)) else {
            return Ok(());
        };
        let mut pl = s.playlist.clone();
        if pl.is_empty() {
            let v: serde_json::Value = self
                .http
                .post("https://www.googleapis.com/youtube/v3/playlists?part=snippet,status")
                .bearer_auth(token)
                .json(&json!({
                    "snippet": {"title": s.name, "description": s.about},
                    "status": {"privacyStatus": "public"}
                }))
                .send()
                .await?
                .json()
                .await?;
            if let Some(e) = v["error"]["message"].as_str() {
                bail!("không tạo được danh sách phát ({e}) — kết nối lại YouTube để cấp quyền");
            }
            pl = v["id"].as_str().unwrap_or("").to_string();
            let keep = pl.clone();
            update(&self.data_dir, &s.id, |x| x.playlist = keep)?;
        }
        let v: serde_json::Value = self
            .http
            .post("https://www.googleapis.com/youtube/v3/playlistItems?part=snippet")
            .bearer_auth(token)
            .json(&json!({"snippet": {"playlistId": pl, "resourceId": {"kind": "youtube#video", "videoId": video_id}}}))
            .send()
            .await?
            .json()
            .await?;
        if let Some(e) = v["error"]["message"].as_str() {
            bail!("không thêm được vào danh sách phát: {e}");
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn titles_and_context() {
        let s = Series {
            name: "Repo miễn phí".into(),
            about: "repo GitHub thay app trả phí".into(),
            ..Default::default()
        };
        assert_eq!(
            titled(&s, 3, "Thay Notion"),
            "Repo miễn phí #3: Thay Notion"
        );
        assert_eq!(
            titled(&s, 3, "Repo miễn phí #3: Thay Notion"),
            "Repo miễn phí #3: Thay Notion"
        );
        let c = context(&s, 3, &["A".into()], "vi");
        assert!(c.contains("TẬP 3") && c.contains("tập 4") && c.contains("A"));
    }
}
