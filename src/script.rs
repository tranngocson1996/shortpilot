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
    /// 3 cách mở đầu để thử A/B/C (chỉ khác cảnh đầu, phần sau giữ nguyên)
    #[serde(default)]
    pub hooks: Vec<Hook>,
}

/// Một cách mở đầu video
#[derive(Debug, Clone, Serialize, Deserialize, Default)]
pub struct Hook {
    /// quote (câu thoại) | moment (khoảnh khắc tệ nhất) | problem (gọi tên vấn đề)
    pub style: String,
    /// Chữ lớn trên màn hình
    #[serde(default)]
    pub text: String,
    /// Lời đọc của cảnh mở đầu
    pub narration: String,
}

pub const HOOK_STYLES: [&str; 3] = ["quote", "moment", "problem"];

/// Tên kiểu hook để hiện cho người dùng
pub fn hook_label(style: &str, lang: &str) -> &'static str {
    match (style, lang == "en") {
        ("quote", false) => "Câu thoại",
        ("moment", false) => "Khoảnh khắc tệ nhất",
        ("problem", false) => "Gọi tên vấn đề",
        ("quote", true) => "Quote",
        ("moment", true) => "Worst moment",
        ("problem", true) => "Name the problem",
        _ => "Hook",
    }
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
    /// Cảnh "readme": câu trích NGUYÊN VĂN trong README để zoom tới và khoanh lại
    #[serde(default)]
    pub focus: String,
    /// Màu nhấn của cảnh: red | blue | green | orange | purple | yellow
    #[serde(default)]
    pub tone: String,
}

pub const TONES: [&str; 6] = ["red", "blue", "green", "orange", "purple", "yellow"];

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

pub const SCENE_KINDS: [&str; 14] = [
    "hook",
    "bullets",
    "diagram",
    "compare",
    "code",
    "terminal",
    "stock",
    "stick",
    "toon",
    "repo_intro",
    "readme",
    "usecase",
    "ask",
    "outro",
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
    /// Các loại cảnh thể loại này được dùng
    pub kinds: &'static [&'static str],
    #[serde(skip)]
    pub guide: &'static str,
}

/// Mô tả từng loại cảnh cho AI (chỉ gửi các loại thể loại dùng, để model nhỏ đỡ rối)
const KIND_DOC: &[(&str, &str)] = &[
    (
        "hook",
        r#""hook": cảnh mở đầu. text = câu tiêu đề gây tò mò, tối đa 8 từ. icons = [logo/biểu tượng chính của chủ đề]."#,
    ),
    (
        "bullets",
        r#""bullets": text = tiêu đề ngắn; items = 2–4 ý, mỗi ý tối đa 6 từ; icons = 1 icon cho mỗi ý (cùng thứ tự)."#,
    ),
    (
        "diagram",
        r#""diagram": sơ đồ luồng từ trên xuống, giải thích quy trình / cách hoạt động. text = tiêu đề; items = 2–4 bước, mỗi bước 1–3 từ (ví dụ "Dockerfile", "Image", "Container"); icons = 1 icon cho mỗi bước."#,
    ),
    (
        "compare",
        r#""compare": so sánh 2 thứ. text = tiêu đề; items = các dòng dạng "A | B": dòng đầu là tên 2 thứ (ví dụ "Máy ảo | Container"), các dòng sau là điểm khác nhau (ví dụ "Nặng vài GB | Nhẹ vài MB"), tối đa 4 dòng sau, mỗi vế tối đa 5 từ; icons = [icon vế trái, icon vế phải]."#,
    ),
    (
        "code",
        r#""code": text = tiêu đề ngắn; code = đoạn code ngắn, tối đa 11 dòng, mỗi dòng tối đa 34 ký tự; lang = ngôn ngữ (python, js, sql, bash, dockerfile…)."#,
    ),
    (
        "terminal",
        r#""terminal": text = tiêu đề ngắn; items = các dòng terminal, lệnh bắt đầu bằng "$ ", dòng kết quả không có "$". Tối đa 8 dòng, mỗi dòng tối đa 34 ký tự."#,
    ),
    (
        "stock",
        r#""stock": cảnh minh hoạ. text = một câu ngắn trên màn hình (tối đa 8 từ). icons = [1 icon minh hoạ]."#,
    ),
    (
        "stick",
        r#""stick": cảnh người que. text = tiêu đề nhỏ (có thể rỗng); actors = 1–2 nhân vật, mỗi nhân vật có name (ngắn, ví dụ "Dev mới", "Senior", "Sếp"), pose (stand, point, think, shrug, wave, laptop, celebrate, facepalm, run), mood (neutral, happy, sad, angry, surprised, confused), say (câu trong bóng thoại, tối đa 10 từ, có thể rỗng); icons = [0–1 đạo cụ, ví dụ "docker", "server", "bug"]."#,
    ),
    (
        "toon",
        r#""toon": cảnh hoạt hình 3D. text = tiêu đề lớn trên màn hình (thường chỉ cảnh đầu có, các cảnh khác để rỗng); setting = bối cảnh (office, home, street, classroom, server_room, space, park, stage, globe); camera = dolly | orbit | pan | close | wide; actors = 0–2 nhân vật (name gợi tả vai: "Dev", "Sếp", "Cô giáo", "Bác nông dân"…; pose như stick; mood như stick; say); icons = 0–2 đạo cụ nổi; items = các dòng chữ trên bảng (chỉ khi setting = classroom)."#,
    ),
    (
        "repo_intro",
        r#""repo_intro": giới thiệu repo. text = tiêu đề 2 phần ngăn bởi "|" (phần sau tô màu), ví dụ "Cho AI “mắt”|nhìn Internet 👁"; items = 2–3 nhãn rất ngắn (tối đa 3 từ, KHÔNG emoji), ví dụ "Reddit"; tone = màu nhấn."#,
    ),
    (
        "readme",
        r#""readme": zoom vào README thật. text = tiêu đề 2 phần ngăn bởi "|" (ví dụ "Agent thường|bị chặn ở đâu?"); focus = một câu trích NGUYÊN VĂN, ngắn (4–10 từ) có thật trong README, đúng chỗ đang nói tới; items = 0–2 nhãn ngắn, KHÔNG emoji (ví dụ "Cần đăng nhập"); tone = red khi nói vấn đề/cảnh báo, green khi nói điểm tốt, blue khi trung tính."#,
    ),
    (
        "usecase",
        r#""usecase": một cách áp dụng thực tế. text = tiêu đề 2 phần ngăn bởi "|" (KHÔNG emoji), ví dụ "Nghiên cứu|thị trường"; items = 0–2 dòng ví dụ minh hoạ ngắn; tone khác nhau giữa các cảnh usecase."#,
    ),
    (
        "ask",
        r#""ask": câu hỏi cuối video để kéo bình luận. text = câu hỏi ngắn."#,
    ),
    ("outro", r#""outro": cảnh kết. text = lời kêu gọi ngắn."#),
];

const K_IT: &[&str] = &[
    "hook", "bullets", "diagram", "compare", "code", "terminal", "stock", "outro",
];
const K_NEWS: &[&str] = &["hook", "bullets", "diagram", "compare", "stock", "outro"];
const K_STICK: &[&str] = &["stick", "diagram", "code", "outro"];
const K_TOON: &[&str] = &["toon", "diagram", "compare", "outro"];
const K_REPO: &[&str] = &[
    "repo_intro",
    "readme",
    "usecase",
    "ask",
    "terminal",
    "outro",
];

const MALE: &str = "vi-VN-NamMinhNeural";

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
            kinds: K_IT,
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
            kinds: K_IT,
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
            kinds: K_IT,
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
            kinds: K_NEWS,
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
            kinds: K_STICK,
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
            kinds: K_TOON,
            guide: include_str!("prompts/toon3d.md"),
        },
        Template {
            id: "repo_review",
            group: "IT",
            name: "Review repo GitHub",
            description: "Dán link repo (hoặc lấy từ GitHub Trending): chụp README thật, zoom + khoanh đoạn hay, gợi ý cách áp dụng",
            ready: true,
            voice: MALE,
            theme: "dark",
            kinds: K_REPO,
            guide: include_str!("prompts/repo_review.md"),
        },
        Template {
            id: "aff_review",
            group: "Bán hàng",
            name: "Review sản phẩm affiliate",
            description: "Sắp có (giai đoạn 2)",
            ready: false,
            voice: MALE,
            theme: "dark",
            kinds: K_NEWS,
            guide: "",
        },
        Template {
            id: "drama_story",
            group: "Drama",
            name: "Phim ngắn / drama",
            description: "Sắp có (giai đoạn 3)",
            ready: false,
            voice: MALE,
            theme: "dark",
            kinds: K_TOON,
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
    let wps = if lang == "en" { 2.8 } else { 3.3 };
    (seconds as f32 * wps).round() as u32
}

/// Giọng nam tiếng Việt mặc định (Edge, miễn phí)
pub const VI_MALE: &str = MALE;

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

/// Quy tắc câu chào sau hook (nếu kênh có cài câu chào)
fn intro_rule(cfg: &Config) -> String {
    let i = cfg.channel.intro.trim();
    if i.is_empty() {
        return String::new();
    }
    let date = chrono::Local::now().format("%-d/%-m").to_string();
    format!(
        "câu chào ngắn ngay sau hook, đọc gần như nguyên văn \"{}\" (đặt ở đầu cảnh thứ 2) → ",
        i.replace("{date}", &date)
    )
}

/// Câu kêu gọi cuối video theo ngôn ngữ
pub fn cta(cfg: &Config, lang: &str) -> String {
    if lang == "en" {
        "Follow for more tech tips every day!".into()
    } else {
        cfg.channel.cta.clone()
    }
}

fn schema(kinds: &[&str]) -> Value {
    let s = json!({"type": "string"});
    let has = |k: &str| kinds.contains(&k);
    // chỉ đưa các trường loại cảnh cần, model nhỏ đỡ phải điền trường thừa
    let mut props = serde_json::Map::new();
    props.insert("type".into(), json!({"type": "string", "enum": kinds}));
    props.insert("narration".into(), s.clone());
    props.insert("text".into(), s.clone());
    props.insert("items".into(), json!({"type": "array", "items": s}));
    props.insert("icons".into(), json!({"type": "array", "items": s}));
    if has("stock") || has("hook") {
        props.insert("keywords".into(), s.clone());
    }
    if has("code") {
        props.insert("code".into(), s.clone());
        props.insert("lang".into(), s.clone());
    }
    if has("stick") || has("toon") {
        props.insert(
            "actors".into(),
            json!({"type": "array", "items": {
                "type": "object", "additionalProperties": false, "required": ["name", "pose", "mood", "say"],
                "properties": {"name": s, "pose": {"type": "string", "enum": crate::stick::POSES}, "mood": {"type": "string", "enum": crate::stick::MOODS}, "say": s}
            }}),
        );
    }
    if has("toon") {
        props.insert(
            "setting".into(),
            json!({"type": "string", "enum": SETTINGS}),
        );
        props.insert("camera".into(), json!({"type": "string", "enum": CAMERAS}));
    }
    if has("readme") || has("repo_intro") {
        props.insert("focus".into(), s.clone());
        props.insert("tone".into(), json!({"type": "string", "enum": TONES}));
    }
    let required: Vec<String> = props.keys().cloned().collect();
    json!({
        "type": "object",
        "additionalProperties": false,
        "required": ["title", "caption", "hashtags", "hooks", "scenes"],
        "properties": {
            "title": s,
            "caption": s,
            "hashtags": {"type": "array", "items": s},
            "hooks": {
                "type": "array",
                "items": {
                    "type": "object",
                    "additionalProperties": false,
                    "required": ["style", "text", "narration"],
                    "properties": {"style": {"type": "string", "enum": HOOK_STYLES}, "text": s, "narration": s}
                }
            },
            "scenes": {"type": "array", "items": {"type": "object", "additionalProperties": false, "required": required, "properties": props}}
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
        .replace("{intro}", &intro_rule(cfg))
        .replace("{words}", &words_for(seconds, lang).to_string())
        .replace("{seconds}", &seconds.to_string());
    let kinds: String = KIND_DOC
        .iter()
        .filter(|(k, _)| t.kinds.contains(k))
        .map(|(_, d)| format!("- {d}"))
        .collect::<Vec<_>>()
        .join("\n");
    format!("{base}\n{}", t.guide)
        .replace("{icons}", &crate::icons::GENERIC.join(", "))
        .replace("{kinds}", &kinds)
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
    // model nhỏ hay viết thiếu: kiểm tra rồi bắt viết lại (tối đa 2 lần), kèm lý do
    let mut last: Option<(Script, String)> = None;
    for attempt in 0..3 {
        let (v, provider) = llm
            .ask_json(Ask {
                model: &cfg.models.writer,
                system: &system,
                user: user.clone(),
                effort: &cfg.models.effort,
                schema: Some(schema(t.kinds)),
                tools: None,
            })
            .await?;
        let script: Script = match serde_json::from_value(v) {
            Ok(s) => normalize(s, cfg, lang),
            Err(e) if attempt < 2 => {
                tracing::warn!("Kịch bản sai định dạng từ {provider}, viết lại: {e}");
                continue;
            }
            Err(e) => bail!("Kịch bản sai định dạng từ {provider}: {e}"),
        };
        match problems(&script, &t, seconds) {
            None => {
                let mut script = script;
                fill_hooks(llm, cfg, &mut script, lang).await;
                // hook A làm cảnh mở đầu
                let script = if script.hooks.is_empty() {
                    script
                } else {
                    script.with_hook(0)
                };
                return Ok((script, provider));
            }
            Some(why) => {
                tracing::warn!("Kịch bản chưa đạt ({provider}): {why} — viết lại");
                user += &format!("\n\nBản vừa rồi chưa đạt: {why}. Viết lại ĐẦY ĐỦ theo schema.");
                last = Some((script, provider));
            }
        }
    }
    let (mut script, provider) =
        last.ok_or_else(|| anyhow::anyhow!("AI không viết được kịch bản"))?;
    fill_hooks(llm, cfg, &mut script, lang).await;
    let script = if script.hooks.is_empty() {
        script
    } else {
        script.with_hook(0)
    };
    Ok((script, provider))
}

/// Bỏ hook chép câu ví dụ trong hướng dẫn hoặc quá dài
fn clean_hooks(s: &mut Script) {
    const EXAMPLES: [&str; 8] = [
        "dẹp đi em",
        "database production",
        "đếm hàng tồn",
        "lỗi đỏ và muốn bỏ nghề",
        "nhập hàng theo cảm tính",
        "lỗi đánh máy",
        "lỗ 20 triệu",
        "5 giờ chiều thứ sáu",
    ];
    s.hooks.retain(|h| {
        let low = h.narration.to_lowercase();
        !EXAMPLES.iter().any(|e| low.contains(e)) && h.narration.split_whitespace().count() <= 20
    });
}

/// Viết riêng 3 hook (lượt gọi nhỏ, model nhỏ làm tốt hơn) cho các kiểu còn thiếu
async fn fill_hooks(llm: &Llm, cfg: &Config, s: &mut Script, lang: &str) {
    for _ in 0..2 {
        clean_hooks(s);
        if s.hooks.len() >= 3 {
            return;
        }
        let ctx: String = s
            .scenes
            .iter()
            .take(3)
            .map(|x| x.narration.clone())
            .collect::<Vec<_>>()
            .join(" ");
        let language = if lang == "en" {
            "English (US)"
        } else {
            "tiếng Việt"
        };
        let system = format!(
            "Bạn viết câu mở đầu (hook) cho video ngắn, bằng {language}. Viết đúng 3 hook, mỗi hook dưới 15 từ, nói đúng nội dung video, có chi tiết cụ thể (con số, giờ giấc, câu nói), KHÔNG chung chung:\n\
             - style \"quote\": mở bằng nguyên văn một câu nói thật của ai đó gắn với tình huống trong video.\n\
             - style \"moment\": khoảnh khắc tệ nhất: thời điểm + hành động + cảm xúc.\n\
             - style \"problem\": \"Nếu bạn từng [nỗi đau người xem]…, xem / nghe chuyện này.\"\n\
             text = chữ lớn trên màn hình, dưới 8 từ."
        );
        let user = format!("Tiêu đề video: {}\nNội dung mở đầu: {}", s.title, ctx);
        let schema = json!({"type": "object", "additionalProperties": false, "required": ["hooks"], "properties": {"hooks": {"type": "array", "items": {
            "type": "object", "additionalProperties": false, "required": ["style", "text", "narration"],
            "properties": {"style": {"type": "string", "enum": HOOK_STYLES}, "text": {"type": "string"}, "narration": {"type": "string"}}}}}});
        let Ok((v, _)) = llm
            .ask_json(Ask {
                model: &cfg.models.writer,
                system: &system,
                user,
                effort: "low",
                schema: Some(schema),
                tools: None,
            })
            .await
        else {
            continue;
        };
        let got: Vec<Hook> = serde_json::from_value(v["hooks"].clone()).unwrap_or_default();
        for h in got {
            let st = h.style.trim().to_lowercase();
            if HOOK_STYLES.contains(&st.as_str())
                && !s.hooks.iter().any(|x| x.style == st)
                && !h.narration.trim().is_empty()
            {
                s.hooks.push(Hook {
                    style: st,
                    text: h.text.trim().to_string(),
                    narration: h.narration.trim().to_string(),
                });
            }
        }
        // giữ thứ tự A quote, B moment, C problem
        s.hooks
            .sort_by_key(|h| HOOK_STYLES.iter().position(|x| *x == h.style).unwrap_or(9));
    }
    clean_hooks(s);
}

/// Cụm từ sáo hay gặp trong lời văn AI (nhiều cụm trong 1 kịch bản → bắt viết lại)
const CLICHES: [&str; 20] = [
    "trong tích tắc",
    "trong 1 nốt nhạc",
    "trong một nốt nhạc",
    "thay đổi cuộc chơi",
    "không thể bỏ qua",
    "đừng bỏ lỡ",
    "khó tin",
    "bứt phá",
    "đột phá",
    "kỷ nguyên",
    "sức mạnh của",
    "siêu tốc",
    "cực nhanh",
    "cực đỉnh",
    "tuyệt vời",
    "hoàn hảo",
    "giải pháp tối ưu",
    "điểm hay nhất là",
    "chỉ với một câu lệnh",
    "biến ý tưởng thành",
];

fn cliches(s: &Script) -> Vec<&'static str> {
    let all = s
        .scenes
        .iter()
        .map(|x| format!("{} {}", x.narration, x.text))
        .chain(
            s.hooks
                .iter()
                .map(|h| format!("{} {}", h.narration, h.text)),
        )
        .chain([s.title.clone(), s.caption.clone()])
        .collect::<Vec<_>>()
        .join(" ")
        .to_lowercase();
    CLICHES
        .iter()
        .copied()
        .filter(|c| all.contains(c))
        .collect()
}

/// Kịch bản có đủ dùng không (đủ cảnh, đủ loại cảnh bắt buộc, có hook)
fn problems(s: &Script, t: &Template, seconds: u32) -> Option<String> {
    let body = s.scenes.iter().filter(|x| x.kind != "outro").count();
    let need = ((seconds as usize) / 10).clamp(4, 8);
    if body < need {
        return Some(format!(
            "chỉ có {body} cảnh (cần ít nhất {need} cảnh ngoài outro)"
        ));
    }
    if t.id == "repo_review" {
        let n = |k: &str| s.scenes.iter().filter(|x| x.kind == k).count();
        if n("readme") < 2 || n("usecase") < 1 {
            return Some(
                "cần ít nhất 2 cảnh readme (có focus trích nguyên văn README) và 1 cảnh usecase"
                    .into(),
            );
        }
    }
    if s.scenes
        .iter()
        .any(|x| x.narration.split_whitespace().count() > 45)
    {
        return Some("có cảnh lời đọc quá dài (tối đa ~40 từ mỗi cảnh)".into());
    }
    let c = cliches(s);
    if c.len() >= 2 {
        return Some(format!(
            "lời văn sáo, nghe như AI viết: \"{}\". Thay bằng chi tiết cụ thể (con số, tên, thao tác)",
            c.join("\", \"")
        ));
    }
    None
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
        // dấu "|" (tiêu đề 2 màu) chỉ các cảnh review repo hiểu, cảnh khác sẽ in nguyên ra màn hình
        if !matches!(
            sc.kind.as_str(),
            "repo_intro" | "readme" | "usecase" | "outro"
        ) {
            if let Some((a, _)) = sc.text.split_once('|') {
                sc.text = a.trim().to_string();
            }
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
        sc.tone = sc.tone.trim().to_lowercase();
        if !TONES.contains(&sc.tone.as_str()) {
            sc.tone = String::new();
        }
        sc.focus = sc.focus.trim().trim_matches('"').to_string();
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
            "hook" | "code" | "terminal" | "stick" | "toon" | "repo_intro" | "readme"
        ) {
            first.kind = "hook".into();
        }
        if first.text.trim().is_empty()
            && first.kind != "stick"
            && first.kind != "toon"
            && first.kind != "repo_intro"
        {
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
    // hook: giữ đúng 3 kiểu, theo thứ tự A câu thoại, B khoảnh khắc, C vấn đề
    let mut hooks: Vec<Hook> = vec![];
    for st in HOOK_STYLES {
        if let Some(h) = s
            .hooks
            .iter()
            .find(|h| h.style.trim().eq_ignore_ascii_case(st) && !h.narration.trim().is_empty())
        {
            hooks.push(Hook {
                style: st.into(),
                text: h.text.trim().to_string(),
                narration: h.narration.trim().to_string(),
            });
        }
    }
    // hook A phải khớp lời cảnh đầu (AI hay viết cảnh đầu dài hơn hook) → lấy bản đầy đủ
    if let (Some(h), Some(first)) = (hooks.first_mut(), s.scenes.first()) {
        let f = first.narration.trim();
        if h.style == "quote"
            && f.len() > h.narration.len()
            && f.starts_with(h.narration.trim_end_matches(['.', '?', '!']))
        {
            h.narration = f.to_string();
        }
    }
    // hook trùng nhau (AI chép lại) thì bỏ bản trùng
    let mut seen = std::collections::HashSet::new();
    hooks.retain(|h| seen.insert(h.narration.to_lowercase()));
    s.hooks = hooks;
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
    /// Kịch bản dùng hook thứ `i` cho cảnh mở đầu (phần sau giữ nguyên)
    pub fn with_hook(&self, i: usize) -> Script {
        let mut s = self.clone();
        if let (Some(h), Some(first)) = (self.hooks.get(i), s.scenes.first_mut()) {
            first.narration = h.narration.clone();
            if !h.text.trim().is_empty() {
                first.text = h.text.clone();
            }
        }
        s
    }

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
    fn hooks_ordered_and_swapped_into_first_scene() {
        let sc = Script {
            title: "T".into(),
            scenes: vec![
                Scene {
                    kind: "hook".into(),
                    narration: "cũ".into(),
                    text: "cũ".into(),
                    ..Default::default()
                },
                Scene {
                    kind: "outro".into(),
                    narration: "kết".into(),
                    ..Default::default()
                },
            ],
            hooks: vec![
                Hook {
                    style: "problem".into(),
                    text: "C".into(),
                    narration: "Nếu bạn từng…".into(),
                },
                Hook {
                    style: "Quote".into(),
                    text: "A".into(),
                    narration: "\"Thôi dẹp đi em.\"".into(),
                },
                Hook {
                    style: "moment".into(),
                    text: "".into(),
                    narration: "11 giờ đêm…".into(),
                },
                Hook {
                    style: "lạ".into(),
                    text: "".into(),
                    narration: "x".into(),
                },
            ],
            ..Default::default()
        };
        let n = normalize(sc, &Config::default(), "vi");
        assert_eq!(
            n.hooks.iter().map(|h| h.style.as_str()).collect::<Vec<_>>(),
            vec!["quote", "moment", "problem"]
        );
        let b = n.with_hook(1);
        assert_eq!(b.scenes[0].narration, "11 giờ đêm…");
        assert_eq!(b.scenes[0].text, "cũ"); // hook không có chữ thì giữ chữ cũ
        assert_eq!(b.scenes[1].narration, "kết");
        assert_eq!(n.with_hook(2).scenes[0].text, "C");
    }

    #[test]
    fn schema_lists_all_kinds() {
        assert_eq!(
            schema(SCENE_KINDS.as_slice())["properties"]["scenes"]["items"]["properties"]["type"]
                ["enum"]
                .as_array()
                .unwrap()
                .len(),
            14
        );
    }
}
