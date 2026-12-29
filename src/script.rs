//! Bước 1: chủ đề → kịch bản video (danh sách cảnh), theo template của từng thể loại.
use crate::claude::Ask;
use crate::config::Config;
use crate::llm::Llm;
use anyhow::{bail, Result};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};

#[derive(Debug, Clone, Serialize, Deserialize, Default)]
pub struct Script {
    pub title: String,
    #[serde(default)]
    pub caption: String,
    #[serde(default)]
    pub hashtags: Vec<String>,
    pub scenes: Vec<Scene>,
}

#[derive(Debug, Clone, Serialize, Deserialize, Default)]
pub struct Scene {
    /// hook | bullets | diagram | compare | code | terminal | stock | outro
    #[serde(rename = "type")]
    pub kind: String,
    /// Lời đọc
    pub narration: String,
    /// Chữ chính trên màn hình
    #[serde(default)]
    pub text: String,
    /// Gạch đầu dòng hoặc dòng terminal
    #[serde(default)]
    pub items: Vec<String>,
    #[serde(default)]
    pub code: String,
    #[serde(default)]
    pub lang: String,
    /// Từ khoá tiếng Anh tìm video nền
    #[serde(default)]
    pub keywords: String,
    /// Icon minh hoạ: logo công nghệ ("docker", "python") hoặc biểu tượng chung ("server", "database")
    #[serde(default)]
    pub icons: Vec<String>,
    /// Nhân vật người que (cảnh "stick") / hoạt hình 3D (cảnh "toon"), tối đa 2
    #[serde(default)]
    pub actors: Vec<Actor>,
    /// Bối cảnh 3D (cảnh "toon"): office | home | street | classroom | server_room | space | park | stage | globe
    #[serde(default)]
    pub setting: String,
    /// Kiểu camera 3D: dolly | orbit | pan | close | wide
    #[serde(default)]
    pub camera: String,
}

pub const SETTINGS: [&str; 9] = [
    "office",
    "home",
    "street",
    "classroom",
    "server_room",
    "space",
    "park",
    "stage",
    "globe",
];
pub const CAMERAS: [&str; 5] = ["dolly", "orbit", "pan", "close", "wide"];

#[derive(Debug, Clone, Serialize, Deserialize, Default)]
pub struct Actor {
    #[serde(default)]
    pub name: String,
    /// stand | point | think | shrug | wave | laptop | celebrate | facepalm | run
    #[serde(default)]
    pub pose: String,
    /// neutral | happy | sad | angry | surprised | confused
    #[serde(default)]
    pub mood: String,
    /// Câu trong bóng thoại (ngắn)
    #[serde(default)]
    pub say: String,
}

pub const SCENE_KINDS: [&str; 10] = [
    "hook", "bullets", "diagram", "compare", "code", "terminal", "stock", "stick", "toon", "outro",
];

#[derive(Debug, Clone, Serialize)]
pub struct Template {
    pub id: &'static str,
    pub group: &'static str,
    pub name: &'static str,
    pub description: &'static str,
    /// false = sắp có (chưa dùng được)
    pub ready: bool,
    /// Giọng đọc hợp với thể loại (người dùng vẫn đổi được)
    pub voice: &'static str,
    /// Giao diện: "dark" (nền tối) | "paper" (nền giấy, người que)
    pub theme: &'static str,
    #[serde(skip)]
    pub guide: &'static str,
}

const MALE: &str = "vi-VN-NamMinhNeural";
const FEMALE: &str = "vi-VN-HoaiMyNeural";

pub fn templates() -> Vec<Template> {
    vec![
        Template {
            id: "it_explain",
            group: "IT",
            name: "Giải thích khái niệm",
            description: "API, Docker, cache… giải thích bằng ví dụ đời thường",
            ready: true,
            voice: MALE,
            theme: "dark",
            guide: include_str!("prompts/it_explain.md"),
        },
        Template {
            id: "it_tips",
            group: "IT",
            name: "Mẹo / lệnh hay",
            description: "Lệnh terminal, phím tắt, mẹo code dùng được ngay",
            ready: true,
            voice: MALE,
            theme: "dark",
            guide: include_str!("prompts/it_tips.md"),
        },
        Template {
            id: "it_mistake",
            group: "IT",
            name: "Lỗi hay gặp",
            description: "Code sai → vì sao sai → code đúng",
            ready: true,
            voice: MALE,
            theme: "dark",
            guide: include_str!("prompts/it_mistake.md"),
        },
        Template {
            id: "it_news",
            group: "IT",
            name: "Tin công nghệ nhanh",
            description: "Tóm tắt tin công nghệ từ nội dung bạn dán vào",
            ready: true,
            voice: MALE,
            theme: "dark",
            guide: include_str!("prompts/it_news.md"),
        },
        Template {
            id: "stick_story",
            group: "Người que",
            name: "Chuyện người que (IT)",
            description: "Hai nhân vật người que hỏi – đáp, tranh luận để giải thích kiến thức IT. Nền giấy trắng, vui, dễ hiểu",
            ready: true,
            voice: MALE,
            theme: "paper",
            guide: include_str!("prompts/stick_story.md"),
        },
        Template {
            id: "toon3d",
            group: "Hoạt hình 3D",
            name: "Hoạt hình 3D kể chuyện",
            description: "Nhân vật chibi 3D, bối cảnh 3D, camera chuyển động — kể chuyện lịch sử, khoa học, công nghệ, tin hot",
            ready: true,
            voice: MALE,
            theme: "dark",
            guide: include_str!("prompts/toon3d.md"),
        },
        Template {
            id: "aff_review",
            group: "Bán hàng",
            name: "Review sản phẩm affiliate",
            description: "Sắp có (giai đoạn 2)",
            ready: false,
            voice: FEMALE,
            theme: "dark",
            guide: "",
        },
        Template {
            id: "drama_story",
            group: "Drama",
            name: "Phim ngắn / drama",
            description: "Sắp có (giai đoạn 3)",
            ready: false,
            voice: FEMALE,
            theme: "dark",
            guide: "",
        },
    ]
}

pub fn template(id: &str) -> Result<Template> {
    match templates().into_iter().find(|t| t.id == id) {
        Some(t) if t.ready => Ok(t),
        Some(t) => bail!("Thể loại \"{}\" chưa làm xong", t.name),
        None => bail!("Không có thể loại {id}"),
    }
}

/// Số từ lời đọc ứng với số giây (tiếng Việt ~3 từ/giây, tiếng Anh ~2.6 từ/giây)
pub fn words_for(seconds: u32, lang: &str) -> u32 {
    let wps = if lang == "en" { 2.6 } else { 3.0 };
    (seconds as f32 * wps).round() as u32
}

/// Giọng nam tiếng Anh Mỹ mặc định (Edge, rất tự nhiên)
pub const EN_MALE: &str = "en-US-AndrewMultilingualNeural";

/// Giọng mặc định theo ngôn ngữ của video
pub fn default_voice(t: &Template, lang: &str) -> String {
    if lang == "en" {
        EN_MALE.into()
    } else {
        t.voice.into()
    }
}

/// Câu kêu gọi cuối video theo ngôn ngữ
pub fn cta(cfg: &Config, lang: &str) -> String {
    if lang == "en" {
        "Follow for more tech tips every day!".into()
    } else {
        cfg.channel.cta.clone()
    }
}

fn schema() -> Value {
    let s = json!({"type": "string"});
    json!({
        "type": "object",
        "additionalProperties": false,
        "required": ["title", "caption", "hashtags", "scenes"],
        "properties": {
            "title": s,
            "caption": s,
            "hashtags": {"type": "array", "items": s},
            "scenes": {
                "type": "array",
                "items": {
                    "type": "object",
                    "additionalProperties": false,
                    "required": ["type", "narration", "text", "items", "code", "lang", "keywords", "icons", "actors", "setting", "camera"],
                    "properties": {
                        "type": {"type": "string", "enum": SCENE_KINDS},
                        "narration": s,
                        "text": s,
                        "items": {"type": "array", "items": s},
                        "code": s,
                        "lang": s,
                        "keywords": s,
                        "icons": {"type": "array", "items": s},
                        "setting": s,
                        "camera": s,
                        "actors": {
                            "type": "array",
                            "items": {
                                "type": "object",
                                "additionalProperties": false,
                                "required": ["name", "pose", "mood", "say"],
                                "properties": {
                                    "name": s,
                                    "pose": {"type": "string", "enum": crate::stick::POSES},
                                    "mood": {"type": "string", "enum": crate::stick::MOODS},
                                    "say": s
                                }
                            }
                        }
                    }
                }
            }
        }
    })
}

fn system_prompt(cfg: &Config, t: &Template, seconds: u32, lang: &str) -> String {
    let language = if lang == "en" {
        "English (US). Viết TOÀN BỘ narration, text, items, say, title, caption, hashtags bằng tiếng Anh Mỹ tự nhiên, kiểu nói của creator Mỹ trên TikTok (bỏ qua các ví dụ tiếng Việt bên dưới, chỉ học cấu trúc)"
    } else {
        cfg.channel.language.as_str()
    };
    let base = include_str!("prompts/system.md")
        .replace("{channel}", &cfg.channel.name)
        .replace("{audience}", &cfg.channel.audience)
        .replace("{language}", language)
        .replace("{cta}", &cta(cfg, lang))
        .replace("{words}", &words_for(seconds, lang).to_string())
        .replace("{seconds}", &seconds.to_string());
    format!("{base}\n{}", t.guide).replace("{icons}", &crate::icons::GENERIC.join(", "))
}

/// Gọi AI viết kịch bản. Trả về (kịch bản, tên nhà cung cấp AI)
pub async fn write(
    llm: &Llm,
    cfg: &Config,
    template_id: &str,
    topic: &str,
    seconds: u32,
    previous: Option<(&Script, &str)>,
    lang: &str,
) -> Result<(Script, String)> {
    let t = template(template_id)?;
    let system = system_prompt(cfg, &t, seconds, lang);
    let mut user = format!(
        "Chủ đề: {}\n\nViết kịch bản theo đúng schema JSON.",
        topic.trim()
    );
    if let Some((old, note)) = previous {
        user += &format!(
            "\n\nĐây là bản trước:\n{}\n\nViết lại theo góp ý sau (giữ những gì không bị góp ý): {}",
            serde_json::to_string_pretty(old)?,
            if note.trim().is_empty() { "hay hơn, hook mạnh hơn" } else { note.trim() }
        );
    }
    let (v, provider) = llm
        .ask_json(Ask {
            model: &cfg.models.writer,
            system: &system,
            user,
            effort: &cfg.models.effort,
            schema: Some(schema()),
            tools: None,
        })
        .await?;
    let script: Script = serde_json::from_value(v)
        .map_err(|e| anyhow::anyhow!("Kịch bản sai định dạng từ {provider}: {e}"))?;
    Ok((normalize(script, cfg, lang), provider))
}

/// Sửa các lỗi nhỏ AI hay mắc: loại cảnh lạ, cảnh rỗng, hashtag thiếu #, thiếu outro
pub fn normalize(mut s: Script, cfg: &Config, lang: &str) -> Script {
    s.scenes.retain(|sc| !sc.narration.trim().is_empty());
    for sc in &mut s.scenes {
        sc.kind = sc.kind.trim().to_lowercase();
        if !SCENE_KINDS.contains(&sc.kind.as_str()) {
            sc.kind = if !sc.code.trim().is_empty() {
                "code".into()
            } else if !sc.items.is_empty() {
                "bullets".into()
            } else {
                "stock".into()
            };
        }
        if sc.kind == "code" && sc.code.trim().is_empty() {
            sc.kind = "stock".into();
        }
        if (sc.kind == "bullets" || sc.kind == "terminal" || sc.kind == "diagram")
            && sc.items.is_empty()
        {
            sc.kind = "stock".into();
        }
        if sc.kind == "diagram" && sc.items.len() < 2 {
            sc.kind = "bullets".into();
        }
        if sc.kind == "compare" && sc.items.iter().filter(|r| r.contains('|')).count() < 2 {
            // không đúng dạng "A | B" → chuyển thành gạch đầu dòng
            sc.kind = if sc.items.is_empty() {
                "stock".into()
            } else {
                "bullets".into()
            };
            sc.items = sc.items.iter().map(|r| r.replace('|', "–")).collect();
        }
        sc.icons = sc
            .icons
            .iter()
            .map(|i| crate::icons::norm(i))
            .filter(|i| !i.is_empty())
            .collect();
        sc.actors.truncate(2);
        sc.setting = sc.setting.trim().to_lowercase().replace(' ', "_");
        if sc.kind == "toon" && !SETTINGS.contains(&sc.setting.as_str()) {
            sc.setting = "park".into();
        }
        sc.camera = sc.camera.trim().to_lowercase();
        if !CAMERAS.contains(&sc.camera.as_str()) {
            sc.camera = String::new();
        }
        for a in &mut sc.actors {
            a.pose = a.pose.trim().to_lowercase();
            a.mood = a.mood.trim().to_lowercase();
            if !crate::stick::POSES.contains(&a.pose.as_str()) {
                a.pose = "stand".into();
            }
            if !crate::stick::MOODS.contains(&a.mood.as_str()) {
                a.mood = "neutral".into();
            }
        }
        sc.narration = sc.narration.trim().to_string();
        sc.items.retain(|i| !i.trim().is_empty());
    }
    if let Some(first) = s.scenes.first_mut() {
        if !matches!(
            first.kind.as_str(),
            "hook" | "code" | "terminal" | "stick" | "toon"
        ) {
            first.kind = "hook".into();
        }
        if first.text.trim().is_empty() && first.kind != "stick" && first.kind != "toon" {
            first.text = s.title.clone();
        }
    }
    if s.scenes.last().is_some_and(|l| l.kind != "outro") {
        s.scenes.push(Scene {
            kind: "outro".into(),
            narration: cta(cfg, lang),
            text: cta(cfg, lang),
            ..Default::default()
        });
    }
    s.hashtags = s
        .hashtags
        .iter()
        .map(|h| h.trim().replace(' ', ""))
        .filter(|h| !h.is_empty() && h != "#")
        .map(|h| {
            if h.starts_with('#') {
                h
            } else {
                format!("#{h}")
            }
        })
        .collect();
    s
}

impl Script {
    /// Nội dung đăng bài: caption + hashtag
    pub fn post_text(&self) -> String {
        format!("{}\n\n{}", self.caption.trim(), self.hashtags.join(" "))
            .trim()
            .to_string()
    }
    pub fn word_count(&self) -> usize {
        self.scenes
            .iter()
            .map(|s| s.narration.split_whitespace().count())
            .sum()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn normalize_fixes_common_mistakes() {
        let s = Script {
            title: "Docker là gì".into(),
            hashtags: vec!["docker".into(), "#IT".into(), " ".into()],
            scenes: vec![
                Scene {
                    kind: "intro".into(),
                    narration: "Bạn đã bao giờ…".into(),
                    ..Default::default()
                },
                Scene {
                    kind: "code".into(),
                    narration: "Đây là".into(),
                    ..Default::default()
                },
                Scene {
                    kind: "bullets".into(),
                    narration: "".into(),
                    ..Default::default()
                },
            ],
            ..Default::default()
        };
        let n = normalize(s, &Config::default(), "vi");
        assert_eq!(n.scenes[0].kind, "hook");
        assert_eq!(n.scenes[0].text, "Docker là gì");
        assert_eq!(n.scenes[1].kind, "stock");
        assert_eq!(n.scenes.last().unwrap().kind, "outro");
        assert_eq!(n.hashtags, vec!["#docker", "#IT"]);
    }

    #[test]
    fn schema_lists_all_kinds() {
        assert_eq!(
            schema()["properties"]["scenes"]["items"]["properties"]["type"]["enum"]
                .as_array()
                .unwrap()
                .len(),
            10
        );
    }
}
