//! Gợi ý chủ đề video từ tin hot (giống PagePilot): gom tin → AI chọn chủ đề hợp kênh + góc kể chuyện.
use crate::claude::Ask;
use crate::project::Project;
use crate::sources::{self, Candidate};
use crate::{script, Engine};
use anyhow::{bail, Result};
use serde::{Deserialize, Serialize};
use serde_json::json;

#[derive(Debug, Clone, Serialize, Deserialize, Default)]
pub struct Idea {
    /// Tiêu đề video gợi ý
    pub title: String,
    /// Góc kể / câu chuyện xoay quanh tin
    pub angle: String,
    /// Vì sao đang hot
    pub why: String,
    /// Thể loại gợi ý
    pub template: String,
    #[serde(default)]
    pub source_title: String,
    #[serde(default)]
    pub source_url: String,
    #[serde(default)]
    pub source_summary: String,
}

#[derive(Debug, Clone, Serialize, Deserialize, Default)]
pub struct IdeaList {
    pub created: String,
    pub language: String,
    pub ideas: Vec<Idea>,
}

fn path(e: &Engine) -> std::path::PathBuf {
    e.data_dir.join("ideas.json")
}

impl Engine {
    pub fn last_ideas(&self) -> IdeaList {
        std::fs::read_to_string(path(self))
            .ok()
            .and_then(|s| serde_json::from_str(&s).ok())
            .unwrap_or_default()
    }

    /// Gom tin hot rồi nhờ AI chọn ~8 chủ đề hợp kênh
    pub async fn find_ideas(&self, lang: &str, hint: &str) -> Result<IdeaList> {
        self.find_ideas_excluding(lang, hint, &Default::default())
            .await
    }

    /// Như find_ideas nhưng bỏ các tin đã làm (theo URL)
    pub async fn find_ideas_excluding(
        &self,
        lang: &str,
        hint: &str,
        exclude: &std::collections::HashSet<String>,
    ) -> Result<IdeaList> {
        self.find_ideas_mix(lang, hint, exclude, None).await
    }

    /// `want` = (số repo GitHub, số tin khác) cần có: AI chọn đủ từng loại; thiếu repo thì lấy thẳng từ GitHub
    pub async fn find_ideas_mix(
        &self,
        lang: &str,
        hint: &str,
        exclude: &std::collections::HashSet<String>,
        want: Option<(usize, usize)>,
    ) -> Result<IdeaList> {
        tracing::info!("Gom tin hot (Google Trends, báo, Hacker News, GitHub)");
        let mut cands: Vec<Candidate> = sources::collect(&self.http, &self.cfg.sources).await;
        cands.retain(|c| !exclude.contains(&c.url));
        let is_repo = |c: &Candidate| c.source.starts_with("GitHub");
        // chỉ cần 1 loại thì bỏ hẳn loại kia khỏi danh sách để AI không chọn nhầm
        match want {
            Some((0, _)) => cands.retain(|c| !is_repo(c)),
            Some((_, 0)) => cands.retain(is_repo),
            _ => {}
        }
        if cands.is_empty() {
            bail!("Không lấy được tin nào (kiểm tra mạng hoặc nguồn tin trong Cài đặt)");
        }
        tracing::info!("Có {} tin, nhờ AI chọn chủ đề", cands.len());
        let list: String = cands
            .iter()
            .enumerate()
            .take(80)
            .map(|(i, c)| {
                format!(
                    "[{i}] ({}) {} — {}",
                    c.source,
                    c.title,
                    sources::truncate(&c.summary, 160)
                )
            })
            .collect::<Vec<_>>()
            .join("\n");
        let templates: Vec<String> = script::templates()
            .into_iter()
            .filter(|t| t.ready)
            .map(|t| format!("{} ({})", t.id, t.name))
            .collect();
        let language = if lang == "en" {
            "English (US) — viết title, angle, why bằng tiếng Anh"
        } else {
            "Tiếng Việt"
        };
        let system = format!(
            "Bạn là biên tập viên nội dung video ngắn (TikTok, Shorts, Reels) cho kênh \"{}\". Người xem: {}.\n\
             Nhiệm vụ: từ danh sách tin đang hot, chọn {pick} có tiềm năng viral nhất VÀ hợp kênh, rồi nghĩ góc kể chuyện hấp dẫn xoay quanh tin đó \
             (câu chuyện, tình huống hài, giải thích dễ hiểu, bài học rút ra…). Ưu tiên tin công nghệ / AI / đời sống số; tin thể thao, giải trí chỉ chọn nếu có góc liên hệ thú vị với công nghệ hoặc người đi làm.\n\
             Không chọn tin về chính trị, tôn giáo, tai nạn thương tâm, nội dung người lớn.\n\
             Ngôn ngữ: {language}.\n\
             template: chọn 1 trong: {}.\n\
             source: số thứ tự [i] của tin gốc.",
            self.cfg.channel.name,
            self.cfg.channel.audience,
            templates.join(", "),
            pick = match want {
                None => "8 tin".to_string(),
                Some((r, o)) => {
                    let mut parts = vec![];
                    if r > 0 {
                        parts.push(format!("{} tin GitHub (nguồn ghi GitHub…)", r + 1));
                    }
                    if o > 0 {
                        parts.push(format!("{} tin KHÁC GitHub (báo, Hacker News, Google Trends…)", o + 2));
                    }
                    format!("đúng {}", parts.join(" và "))
                }
            }
        );
        let user = format!(
            "{}Danh sách tin:\n{list}",
            if hint.trim().is_empty() {
                String::new()
            } else {
                format!("Ưu tiên chủ đề: {}\n\n", hint.trim())
            }
        );
        // tự học: cho AI biết video nào của kênh đang ăn khách
        let learned = if self.cfg.autopilot.learn {
            crate::stats::insights(&crate::project::Project::list(&self.data_dir))
        } else {
            String::new()
        };
        let user = if learned.is_empty() {
            user
        } else {
            format!("{learned}\n\n{user}")
        };
        let schema = json!({
            "type": "object", "additionalProperties": false, "required": ["ideas"],
            "properties": {"ideas": {"type": "array", "items": {
                "type": "object", "additionalProperties": false,
                "required": ["title", "angle", "why", "template", "source"],
                "properties": {"title": {"type": "string"}, "angle": {"type": "string"}, "why": {"type": "string"}, "template": {"type": "string"}, "source": {"type": "integer"}}
            }}}
        });
        let (v, provider) = self
            .llm
            .ask_json(Ask {
                model: &self.cfg.models.writer,
                system: &system,
                user,
                effort: "low",
                schema: Some(schema),
                tools: None,
            })
            .await?;
        let ready: Vec<String> = script::templates()
            .into_iter()
            .filter(|t| t.ready)
            .map(|t| t.id.to_string())
            .collect();
        let ideas: Vec<Idea> = v["ideas"]
            .as_array()
            .into_iter()
            .flatten()
            .filter_map(|x| {
                let src = x["source"].as_u64().and_then(|i| cands.get(i as usize));
                let t = x["template"]
                    .as_str()
                    .unwrap_or("")
                    .split_whitespace()
                    .next()
                    .unwrap_or("")
                    .to_string();
                Some(Idea {
                    title: x["title"].as_str()?.to_string(),
                    angle: x["angle"].as_str().unwrap_or("").to_string(),
                    why: x["why"].as_str().unwrap_or("").to_string(),
                    // tin từ GitHub Trending → dạng review repo
                    template: if src.is_some_and(|c| c.source.starts_with("GitHub")) {
                        "repo_review".into()
                    } else if ready.contains(&t) {
                        t
                    } else {
                        "it_explain".into()
                    },
                    source_title: src.map(|c| c.title.clone()).unwrap_or_default(),
                    source_url: src.map(|c| c.url.clone()).unwrap_or_default(),
                    source_summary: src.map(|c| c.summary.clone()).unwrap_or_default(),
                })
            })
            .collect();
        let mut ideas = ideas;
        // AI chọn thiếu repo: lấy thêm thẳng từ danh sách GitHub (repo nhiều sao nằm trước)
        if let Some((r, _)) = want {
            let have = ideas.iter().filter(|i| i.template == "repo_review").count();
            if have < r {
                let used: std::collections::HashSet<String> =
                    ideas.iter().map(|i| i.source_url.clone()).collect();
                for c in cands
                    .iter()
                    .filter(|c| is_repo(c) && !used.contains(&c.url))
                    .take(r - have)
                {
                    ideas.push(Idea {
                        title: c.title.clone(),
                        angle: sources::truncate(&c.summary, 200),
                        why: c.source.clone(),
                        template: "repo_review".into(),
                        source_title: c.title.clone(),
                        source_url: c.url.clone(),
                        source_summary: c.summary.clone(),
                    });
                }
            }
        }
        tracing::info!("{provider} gợi ý {} chủ đề", ideas.len());
        let out = IdeaList {
            created: chrono::Local::now().to_rfc3339(),
            language: lang.into(),
            ideas,
        };
        std::fs::write(path(self), serde_json::to_string_pretty(&out)?)?;
        Ok(out)
    }

    /// Tạo video từ 1 ý tưởng: đọc bài gốc để có thông tin thật rồi viết kịch bản
    pub async fn new_from_idea(
        &self,
        idea: &Idea,
        template: &str,
        seconds: u32,
        voice: Option<String>,
        lang: &str,
    ) -> Result<Project> {
        self.new_from_idea_ex(idea, template, seconds, voice, lang, None)
            .await
    }

    /// Như new_from_idea, `extra` = dặn thêm cho AI (loạt video)
    pub async fn new_from_idea_ex(
        &self,
        idea: &Idea,
        template: &str,
        seconds: u32,
        voice: Option<String>,
        lang: &str,
        extra: Option<&str>,
    ) -> Result<Project> {
        let article = sources::article_text(&self.http, &idea.source_url, 3500).await;
        let topic = format!(
            "{}\nGóc kể chuyện: {}\nTin gốc: {} — {}\nNguồn: {}\n{}\nChỉ dùng thông tin có trong tin gốc / bài báo ở trên, không bịa số liệu.",
            idea.title,
            idea.angle,
            idea.source_title,
            idea.source_summary,
            idea.source_url,
            if article.is_empty() { String::new() } else { format!("Nội dung bài báo:\n{article}") }
        );
        let mut p = self
            .new_project_ex(&topic, template, seconds, voice, lang, extra)
            .await?;
        // chủ đề hiển thị ngắn gọn
        p.topic = format!("{} (từ tin hot: {})", idea.title, idea.source_title);
        p.save(&self.data_dir)?;
        Ok(p)
    }
}
