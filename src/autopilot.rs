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

pub(crate) fn mark_seen(dir: &Path, url: &str) {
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

/// Có làm video "công cụ AI mới" thì nhắc AI chọn đủ tin về công cụ / tính năng dùng được ngay
fn tool_hint(hint: &str, tools: usize) -> String {
    if tools == 0 {
        return hint.to_string();
    }
    let need = format!("ít nhất {} tin về công cụ hoặc tính năng AI mới mà người xem dùng được ngay (đặt template = ai_tool)", tools + 1);
    if hint.trim().is_empty() {
        need
    } else {
        format!("{}; {need}", hint.trim())
    }
}

/// Ghép ý tưởng với thể loại theo số lượng: repo cho review repo, tin khác cho các thể loại còn lại;
/// xếp xen kẽ (vòng tròn) các thể loại
fn assign(ideas: Vec<Idea>, mix: &[(String, usize)]) -> Vec<(Idea, String)> {
    let (mut repos, mut news): (Vec<Idea>, Vec<Idea>) =
        ideas.into_iter().partition(|i| i.template == "repo_review");
    repos.reverse();
    news.reverse();
    let has_tool = mix.iter().any(|(t, n)| t == "ai_tool" && *n > 0);
    let mut left: Vec<(String, usize)> = mix.to_vec();
    let mut out = vec![];
    loop {
        let mut any = false;
        for (t, n) in left.iter_mut() {
            if *n == 0 {
                continue;
            }
            let pool = if t == "repo_review" {
                &mut repos
            } else {
                &mut news
            };
            // công cụ AI: ưu tiên tin đúng là công cụ; các thể loại khác nhường tin đó lại
            let at = pool
                .iter()
                .rposition(|i| !has_tool || (i.template == "ai_tool") == (t == "ai_tool"))
                .or(pool.len().checked_sub(1));
            if let Some(i) = at.map(|k| pool.remove(k)) {
                out.push((i, t.clone()));
                *n -= 1;
                any = true;
            } else {
                *n = 0;
            }
        }
        if !any {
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
        // lượt tự động: cập nhật số liệu trước để tự học theo số mới nhất
        if count.is_none() && crate::stats::due(&self.data_dir) {
            if let Err(e) = self.refresh_stats(false).await {
                tracing::warn!("Không cập nhật được số liệu: {e:#}");
            }
        }
        if count.is_none() && ap.mix.values().sum::<usize>() > 0 {
            let mut mix: Vec<(String, usize)> =
                ap.mix.iter().map(|(k, v)| (k.clone(), *v)).collect();
            if ap.learn {
                let learned = crate::stats::adapt_mix(
                    &mix,
                    &crate::stats::template_scores(&Project::list(&self.data_dir)),
                );
                if learned != mix {
                    tracing::info!(
                        "Tự học: đổi số video theo hiệu quả: {}",
                        learned
                            .iter()
                            .zip(&mix)
                            .filter(|(a, b)| a.1 != b.1)
                            .map(|(a, b)| format!("{} {}→{}", a.0, b.1, a.1))
                            .collect::<Vec<_>>()
                            .join(", ")
                    );
                    mix = learned;
                }
            }
            let mut out = self.autopilot_mix(&mix, then).await?;
            out.extend(self.autopilot_series(then).await);
            return Ok(out);
        }
        let lang = if ap.language == "en" { "en" } else { "vi" };
        let seen: HashSet<String> = load_seen(&self.data_dir).into_keys().collect();
        tracing::info!("Tự động: quét nguồn (bỏ {} tin đã làm)", seen.len());
        let tools = if ap.news_template == "ai_tool" { 4 } else { 0 };
        let list = self
            .find_ideas_excluding(lang, &tool_hint(&ap.hint, tools), &seen)
            .await?;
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
            if let Some(p) = self.make_from_idea(&idea, &template, lang, then).await? {
                out.push(p);
            }
        }
        if count.is_none() {
            out.extend(self.autopilot_series(then).await);
        }
        let mut st = load_state(&self.data_dir);
        st.last_run = Local::now().to_rfc3339();
        st.last_result = format!("{} video", out.len());
        save_state(&self.data_dir, &st);
        tracing::info!("Tự động: xong {} video", out.len());
        Ok(out)
    }

    /// Tạo lô theo số lượng từng thể loại, vd [("it_news", 2), ("repo_review", 1), ("toon3d", 1)].
    /// Repo lấy từ GitHub, thể loại khác lấy từ tin công nghệ hot; thứ tự xen kẽ để hàng chờ không liền 1 loại.
    pub async fn autopilot_mix(
        &self,
        mix: &[(String, usize)],
        then: Option<&str>,
    ) -> Result<Vec<Project>> {
        let ap = self.cfg.autopilot.clone();
        let lang = if ap.language == "en" { "en" } else { "vi" };
        let mix: Vec<(String, usize)> = mix
            .iter()
            .filter(|(t, n)| *n > 0 && script::template(t).map(|x| x.ready).unwrap_or(false))
            .map(|(t, n)| (t.clone(), (*n).min(10)))
            .collect();
        let repos: usize = mix
            .iter()
            .filter(|(t, _)| t == "repo_review")
            .map(|(_, n)| n)
            .sum();
        let others: usize = mix
            .iter()
            .filter(|(t, _)| t != "repo_review")
            .map(|(_, n)| n)
            .sum();
        let tools: usize = mix
            .iter()
            .filter(|(t, _)| t == "ai_tool")
            .map(|(_, n)| n)
            .sum();
        if repos + others == 0 {
            anyhow::bail!("Chưa chọn số video nào");
        }
        let seen: HashSet<String> = load_seen(&self.data_dir).into_keys().collect();
        tracing::info!(
            "Tạo lô: {} (bỏ {} tin đã làm)",
            mix.iter()
                .map(|(t, n)| format!(
                    "{n} {}",
                    script::template(t).map(|x| x.name).unwrap_or_default()
                ))
                .collect::<Vec<_>>()
                .join(", "),
            seen.len()
        );
        let list = self
            .find_ideas_mix(
                lang,
                &tool_hint(&ap.hint, tools),
                &seen,
                Some((repos, others)),
            )
            .await?;
        let plan = assign(list.ideas, &mix);
        if plan.len() < repos + others {
            tracing::warn!(
                "Chỉ tìm được {} / {} chủ đề phù hợp",
                plan.len(),
                repos + others
            );
        }
        let mut out = vec![];
        for (idea, template) in plan {
            if let Some(p) = self.make_from_idea(&idea, &template, lang, then).await? {
                out.push(p);
            }
        }
        let mut st = load_state(&self.data_dir);
        st.last_run = Local::now().to_rfc3339();
        st.last_result = format!("{} video", out.len());
        save_state(&self.data_dir, &st);
        tracing::info!("Tạo lô: xong {} video", out.len());
        Ok(out)
    }

    /// Viết kịch bản + dựng 1 video từ ý tưởng, rồi làm việc sau (`then`). None nếu bỏ qua.
    async fn make_from_idea(
        &self,
        idea: &Idea,
        template: &str,
        lang: &str,
        then: Option<&str>,
    ) -> Result<Option<Project>> {
        let voice = Some(self.best_voice(lang));
        tracing::info!("Tự động: viết kịch bản \"{}\" ({template})", idea.title);
        let p = match self.new_from_idea(idea, template, 50, voice, lang).await {
            Ok(p) => p,
            Err(e) => {
                tracing::warn!("Tự động: bỏ qua \"{}\": {e:#}", idea.title);
                return Ok(None);
            }
        };
        mark_seen(&self.data_dir, &idea.source_url);
        self.finish_auto(p, &idea.title, then).await.map(Some)
    }

    /// Video tự động vừa viết xong kịch bản: dựng (nếu bật) rồi làm việc sau (`then`)
    pub(crate) async fn finish_auto(
        &self,
        mut p: Project,
        title: &str,
        then: Option<&str>,
    ) -> Result<Project> {
        let ap = &self.cfg.autopilot;
        p.auto = true;
        p.save(&self.data_dir)?;
        if !ap.render {
            return Ok(p);
        }
        let r = if ap.ab {
            self.render_ab(&p.id).await
        } else {
            self.render(&p.id).await
        };
        match r {
            Ok(x) => p = x,
            Err(e) => tracing::warn!("Tự động: dựng \"{title}\" lỗi: {e:#}"),
        }
        p = Project::load(&self.data_dir, &p.id).unwrap_or(p);
        p.auto = true;
        p.save(&self.data_dir)?;
        if p.status == "done" || !p.variants.is_empty() {
            match then {
                Some("queue") => {
                    if self.queue_post(&p.id).is_ok() {
                        tracing::info!("Đã xếp lịch đăng: {title}");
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
        Ok(p)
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
    fn assigns_by_type_interleaved() {
        let v = vec![
            idea("n1", "it_news"),
            idea("r1", "repo_review"),
            idea("n2", "it_explain"),
            idea("n3", "it_news"),
            idea("r2", "repo_review"),
        ];
        let mix = vec![
            ("it_news".to_string(), 2),
            ("repo_review".to_string(), 1),
            ("toon3d".to_string(), 1),
        ];
        let got: Vec<(String, String)> = assign(v, &mix)
            .into_iter()
            .map(|(i, t)| (i.title, t))
            .collect();
        assert_eq!(
            got,
            vec![
                ("n1".into(), "it_news".into()),
                ("r1".into(), "repo_review".into()),
                ("n2".into(), "toon3d".into()),
                ("n3".into(), "it_news".into()),
            ]
        );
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
    fn tool_ideas_go_to_tool_videos() {
        let v = vec![
            idea("n1", "it_news"),
            idea("t1", "ai_tool"),
            idea("n2", "it_news"),
        ];
        let got: Vec<(String, String)> = assign(v, &[("it_news".into(), 1), ("ai_tool".into(), 2)])
            .into_iter()
            .map(|(i, t)| (i.title, t))
            .collect();
        let want = [("n1", "it_news"), ("t1", "ai_tool"), ("n2", "ai_tool")];
        assert_eq!(got, want.map(|(a, b)| (a.to_string(), b.to_string())));
        // lô không có video công cụ thì giữ nguyên thứ tự AI chọn
        let v = vec![idea("t1", "ai_tool"), idea("n1", "it_news")];
        assert_eq!(assign(v, &[("it_news".into(), 1)])[0].0.title, "t1");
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
