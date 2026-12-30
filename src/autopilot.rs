//! Chế độ tự động (giống PagePilot): đến giờ thì quét nguồn tin công nghệ / repo GitHub mới,
//! bỏ tin đã làm, nhờ AI chọn chủ đề, viết kịch bản và dựng video vào danh sách chờ duyệt.
use crate::ideas::Idea;
use crate::project::Project;
use crate::{script, Engine};
use anyhow::Result;
use chrono::{Local, NaiveTime, Timelike};
use serde::{Deserialize, Serialize};
use std::collections::{HashMap, HashSet};
use std::path::Path;

#[derive(Debug, Default, Serialize, Deserialize)]
pub struct State {
    /// "YYYY-MM-DD HH:MM" các lượt đã chạy
    #[serde(default)]
    pub done: Vec<String>,
    /// lần chạy gần nhất (RFC3339) + kết quả
    #[serde(default)]
    pub last_run: String,
    #[serde(default)]
    pub last_result: String,
}

fn state_path(dir: &Path) -> std::path::PathBuf {
    dir.join("autopilot.json")
}

pub fn load_state(dir: &Path) -> State {
    std::fs::read_to_string(state_path(dir))
        .ok()
        .and_then(|s| serde_json::from_str(&s).ok())
        .unwrap_or_default()
}

pub fn save_state(dir: &Path, st: &State) {
    let _ = std::fs::write(
        state_path(dir),
        serde_json::to_string_pretty(st).unwrap_or_default(),
    );
}

/// Tin (URL) đã làm video, để không làm lại
fn seen_path(dir: &Path) -> std::path::PathBuf {
    dir.join("seen.json")
}

pub fn load_seen(dir: &Path) -> HashMap<String, String> {
    std::fs::read_to_string(seen_path(dir))
        .ok()
        .and_then(|s| serde_json::from_str(&s).ok())
        .unwrap_or_default()
}

fn mark_seen(dir: &Path, url: &str) {
    if url.is_empty() {
        return;
    }
    let mut m = load_seen(dir);
    m.insert(url.to_string(), Local::now().format("%Y-%m-%d").to_string());
    // giữ tối đa ~3000 tin gần nhất
    if m.len() > 3000 {
        let mut v: Vec<(String, String)> = m.into_iter().collect();
        v.sort_by(|a, b| b.1.cmp(&a.1));
        v.truncate(3000);
        m = v.into_iter().collect();
    }
    let _ = std::fs::write(
        seen_path(dir),
        serde_json::to_string(&m).unwrap_or_default(),
    );
}

/// Giờ chạy đến hạn: đã qua giờ hẹn hôm nay (trong vòng 3 tiếng, phòng khi máy mở muộn) và chưa chạy
pub fn due(times: &[String], st: &State) -> Option<String> {
    let now = Local::now();
    for t in times {
        let Ok(hm) = NaiveTime::parse_from_str(t.trim(), "%H:%M") else {
            continue;
        };
        let key = format!("{} {}", now.format("%Y-%m-%d"), hm.format("%H:%M"));
        let mins_now = now.hour() * 60 + now.minute();
        let mins_t = hm.hour() * 60 + hm.minute();
        if mins_now >= mins_t && mins_now - mins_t <= 180 && !st.done.contains(&key) {
            return Some(key);
        }
    }
    None
}

/// Lượt chạy kế tiếp (để hiển thị)
pub fn next_run(times: &[String]) -> String {
    let now = Local::now();
    let mut ts: Vec<NaiveTime> = times
        .iter()
        .filter_map(|t| NaiveTime::parse_from_str(t.trim(), "%H:%M").ok())
        .collect();
    ts.sort();
    match ts.iter().find(|t| **t > now.time()) {
        Some(t) => format!("hôm nay {}", t.format("%H:%M")),
        None => ts
            .first()
            .map(|t| format!("ngày mai {}", t.format("%H:%M")))
            .unwrap_or_else(|| "chưa đặt giờ".into()),
    }
}

/// Chọn ý tưởng cho 1 lượt: trộn repo GitHub và tin công nghệ
fn pick(ideas: Vec<Idea>, n: usize) -> Vec<Idea> {
    let (repos, news): (Vec<Idea>, Vec<Idea>) =
        ideas.into_iter().partition(|i| i.template == "repo_review");
    let mut out = vec![];
    let (mut r, mut w) = (repos.into_iter(), news.into_iter());
    while out.len() < n {
        let before = out.len();
        if let Some(x) = r.next() {
            out.push(x);
        }
        if out.len() < n {
            if let Some(x) = w.next() {
                out.push(x);
            }
        }
        if out.len() == before {
            break;
        }
    }
    out
}

impl Engine {
    /// Một lượt tự động. Trả về các dự án đã tạo.
    pub async fn autopilot_run(&self) -> Result<Vec<Project>> {
        self.autopilot_batch(None, None).await
    }

    /// Tạo lô video: `count` (mặc định theo Cài đặt), `then` = việc làm sau khi dựng xong mỗi video:
    /// "queue" xếp lịch đăng luôn · "review" gửi Telegram chờ duyệt · "none" để duyệt trong app · None theo Cài đặt
    pub async fn autopilot_batch(
        &self,
        count: Option<usize>,
        then: Option<&str>,
    ) -> Result<Vec<Project>> {
        let ap = self.cfg.autopilot.clone();
        let lang = if ap.language == "en" { "en" } else { "vi" };
        let seen: HashSet<String> = load_seen(&self.data_dir).into_keys().collect();
        tracing::info!("Tự động: quét nguồn (bỏ {} tin đã làm)", seen.len());
        let list = self.find_ideas_excluding(lang, &ap.hint, &seen).await?;
        let chosen = pick(list.ideas, count.unwrap_or(ap.per_run).clamp(1, 10));
        let mut out = vec![];
        for idea in chosen {
            let template = if idea.template == "repo_review" {
                "repo_review".to_string()
            } else if script::template(&ap.news_template).is_ok() {
                ap.news_template.clone()
            } else {
                "it_news".into()
            };
            let voice = Some(self.best_voice(lang));
            tracing::info!("Tự động: viết kịch bản \"{}\" ({template})", idea.title);
            let mut p = match self.new_from_idea(&idea, &template, 50, voice, lang).await {
                Ok(p) => p,
                Err(e) => {
                    tracing::warn!("Tự động: bỏ qua \"{}\": {e:#}", idea.title);
                    continue;
                }
            };
            mark_seen(&self.data_dir, &idea.source_url);
            p.auto = true;
            p.save(&self.data_dir)?;
            if ap.render {
                let r = if ap.ab {
                    self.render_ab(&p.id).await
                } else {
                    self.render(&p.id).await
                };
                match r {
                    Ok(x) => p = x,
                    Err(e) => tracing::warn!("Tự động: dựng \"{}\" lỗi: {e:#}", idea.title),
                }
                p = Project::load(&self.data_dir, &p.id).unwrap_or(p);
                p.auto = true;
                p.save(&self.data_dir)?;
                if p.status == "done" || !p.variants.is_empty() {
                    match then {
                        Some("queue") => {
                            if self.queue_post(&p.id).is_ok() {
                                tracing::info!("Đã xếp lịch đăng: {}", idea.title);
                            }
                        }
                        Some("review") => {
                            if let Err(e) = self.send_for_review(&p.id).await {
                                tracing::warn!("Không gửi được qua Telegram: {e:#}");
                            }
                        }
                        Some(_) => {}
                        None => self.after_auto_render(&p.id).await,
                    }
                }
            }
            out.push(p);
        }
        let mut st = load_state(&self.data_dir);
        st.last_run = Local::now().to_rfc3339();
        st.last_result = format!("{} video", out.len());
        save_state(&self.data_dir, &st);
        tracing::info!("Tự động: xong {} video", out.len());
        Ok(out)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn idea(t: &str, k: &str) -> Idea {
        Idea {
            title: t.into(),
            template: k.into(),
            ..Default::default()
        }
    }

    #[test]
    fn picks_mix_of_repo_and_news() {
        let v = vec![
            idea("n1", "it_news"),
            idea("n2", "it_news"),
            idea("r1", "repo_review"),
            idea("r2", "repo_review"),
        ];
        let p: Vec<String> = pick(v, 3).into_iter().map(|i| i.title).collect();
        assert_eq!(p, vec!["r1", "n1", "r2"]);
        assert_eq!(pick(vec![idea("n1", "it_news")], 2).len(), 1);
    }

    #[test]
    fn due_skips_done_times() {
        let now = Local::now();
        let past = (now - chrono::Duration::minutes(5))
            .format("%H:%M")
            .to_string();
        let mut st = State::default();
        if now.hour() == 0 && now.minute() < 5 {
            return; // qua nửa đêm, bỏ qua
        }
        let key = due(&[past.clone()], &st).expect("đến hạn");
        st.done.push(key);
        assert!(due(&[past], &st).is_none());
    }
}
