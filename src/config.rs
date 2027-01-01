//! Cấu hình app (config.toml trong thư mục dữ liệu). Mọi mục đều có giá trị mặc định.
use anyhow::{Context, Result};
use serde::{Deserialize, Serialize};
use std::path::Path;

pub const DEFAULT_TOML: &str = include_str!("../config.example.toml");

#[derive(Debug, Deserialize, Serialize, Clone, Default)]
pub struct Config {
    #[serde(default)]
    pub channel: Channel,
    #[serde(default)]
    pub models: Models,
    /// Nhà cung cấp AI chuẩn OpenAI (Gemini, Groq, OpenRouter, LM Studio, Ollama…), thử theo thứ tự trước Claude
    #[serde(default)]
    pub llm: Vec<LlmProvider>,
    #[serde(default)]
    pub voice: VoiceCfg,
    #[serde(default)]
    pub video: VideoCfg,
    #[serde(default)]
    pub stock: StockCfg,
    /// Nguồn tin hot để gợi ý chủ đề
    #[serde(default)]
    pub sources: Sources,
    /// Chế độ tự động: đến giờ quét nguồn, chọn chủ đề, viết kịch bản và dựng video
    #[serde(default)]
    pub autopilot: Autopilot,
    #[serde(default)]
    pub tools: Tools,
    /// Facebook Page (đăng Reels)
    #[serde(default)]
    pub facebook: FacebookCfg,
    /// Kênh YouTube (đăng Shorts)
    #[serde(default)]
    pub youtube: YoutubeCfg,
    /// TikTok (Content Posting API)
    #[serde(default)]
    pub tiktok: TiktokCfg,
    /// Bot Telegram: nhận video để duyệt, ra lệnh làm video
    #[serde(default)]
    pub telegram: TelegramCfg,
    /// Đăng bài: kênh nào, tự đăng hay chờ duyệt, giờ đăng
    #[serde(default)]
    pub publish: PublishCfg,
    #[serde(default)]
    pub secrets: Secrets,
}

#[derive(Debug, Deserialize, Serialize, Clone)]
#[serde(default)]
pub struct FacebookCfg {
    pub page_id: String,
    /// Tên page (hiển thị)
    pub page_name: String,
    pub graph_version: String,
}

impl Default for FacebookCfg {
    fn default() -> Self {
        Self {
            page_id: String::new(),
            page_name: String::new(),
            graph_version: "v24.0".into(),
        }
    }
}

#[derive(Debug, Deserialize, Serialize, Clone)]
#[serde(default)]
pub struct YoutubeCfg {
    /// OAuth client ID (loại Desktop app) trong Google Cloud Console
    pub client_id: String,
    /// Tên kênh đã kết nối (hiển thị)
    pub channel_title: String,
    /// public | unlisted | private
    pub privacy: String,
    /// 28 = Khoa học & Công nghệ, 27 = Giáo dục, 22 = Mọi người & Blog
    pub category_id: String,
}

impl Default for YoutubeCfg {
    fn default() -> Self {
        Self {
            client_id: String::new(),
            channel_title: String::new(),
            privacy: "public".into(),
            category_id: "28".into(),
        }
    }
}

#[derive(Debug, Deserialize, Serialize, Clone)]
#[serde(default)]
pub struct TiktokCfg {
    /// Client key của app trên developers.tiktok.com
    pub client_key: String,
    /// Tên tài khoản đã kết nối (hiển thị)
    pub user_name: String,
    /// "inbox" = gửi vào hộp thư nháp TikTok, bạn bấm đăng trong app (thêm nhạc hot được)
    /// "direct" = đăng thẳng (app chưa qua kiểm duyệt của TikTok chỉ đăng được chế độ riêng tư)
    pub mode: String,
    /// Quyền xem khi đăng thẳng: PUBLIC_TO_EVERYONE | MUTUAL_FOLLOW_FRIENDS | FOLLOWER_OF_CREATOR | SELF_ONLY
    pub privacy: String,
}

impl Default for TiktokCfg {
    fn default() -> Self {
        Self {
            client_key: String::new(),
            user_name: String::new(),
            mode: "inbox".into(),
            privacy: "SELF_ONLY".into(),
        }
    }
}

#[derive(Debug, Deserialize, Serialize, Clone, Default)]
#[serde(default)]
pub struct TelegramCfg {
    pub chat_id: i64,
}

#[derive(Debug, Deserialize, Serialize, Clone)]
#[serde(default)]
pub struct PublishCfg {
    /// Kênh đăng mặc định: "facebook", "youtube", "tiktok"
    pub targets: Vec<String>,
    /// Video tự động làm xong thì đăng luôn, không chờ duyệt
    pub auto: bool,
    /// "random" = mỗi ngày tự bốc `per_day` giờ ngẫu nhiên trong khung giờ (giống PagePilot)
    /// "fixed" = đăng theo các giờ cố định trong `times` (có lệch ± `jitter_minutes`)
    pub schedule_mode: String,
    /// Số video đăng mỗi ngày (chế độ random); 0 = chỉ đăng khi bấm
    pub per_day: u32,
    /// Khung giờ đăng (chế độ random)
    pub window_start: String,
    pub window_end: String,
    /// Hai video liền nhau cách nhau ít nhất (phút)
    pub min_gap_minutes: u32,
    /// Giờ đăng cố định (chế độ fixed), ví dụ ["11:30", "20:00"]
    pub times: Vec<String>,
    /// Kèm ảnh bìa tự tạo (Facebook, YouTube; TikTok: gắn vào khung cuối để chọn làm ảnh bìa)
    pub thumbnail: bool,
    /// Lệch giờ đăng ngẫu nhiên ± số phút mỗi ngày (vd 11:30 → 11:13 hôm nay, 11:52 ngày mai) cho giống người đăng tay
    pub jitter_minutes: u32,
    /// Đăng theo lịch / tự động: các nền tảng cách nhau vài phút, thứ tự ngẫu nhiên
    pub stagger: bool,
}

impl PublishCfg {
    /// Có lịch đăng tự động không (không thì chỉ đăng khi bấm)
    pub fn has_schedule(&self) -> bool {
        if self.schedule_mode == "fixed" {
            !self.times.is_empty()
        } else {
            self.per_day > 0
        }
    }
}

impl Default for PublishCfg {
    fn default() -> Self {
        Self {
            targets: vec!["facebook".into(), "youtube".into(), "tiktok".into()],
            auto: false,
            schedule_mode: "random".into(),
            per_day: 2,
            window_start: "08:00".into(),
            window_end: "22:00".into(),
            min_gap_minutes: 120,
            times: vec!["11:30".into(), "20:00".into()],
            thumbnail: true,
            jitter_minutes: 25,
            stagger: true,
        }
    }
}

#[derive(Debug, Deserialize, Serialize, Clone)]
pub struct LlmProvider {
    pub name: String,
    pub base_url: String,
    #[serde(default)]
    pub api_key: String,
    /// "auto" = tự chọn model phù hợp từ danh sách của nhà cung cấp
    #[serde(default = "d_auto")]
    pub model: String,
    #[serde(default = "d_true")]
    pub enabled: bool,
}

#[derive(Debug, Deserialize, Serialize, Clone)]
#[serde(default)]
pub struct Channel {
    /// Tên kênh (hiện ở màn hình kết)
    pub name: String,
    /// @handle in mờ trên video, ví dụ "@hoidanit"
    pub handle: String,
    pub language: String,
    /// Mô tả ngắn người xem của kênh, AI dùng để chọn giọng văn
    pub audience: String,
    /// Câu kêu gọi cuối video
    pub cta: String,
    /// Câu chào ngay sau hook (tuỳ chọn), {date} = ngày hôm nay. VD: "Mình là Sơn, series 30 ngày học Docker, ngày {date}."
    pub intro: String,
}

impl Default for Channel {
    fn default() -> Self {
        Self {
            name: "Kênh của tôi".into(),
            handle: String::new(),
            language: "Tiếng Việt".into(),
            audience: "Người đi làm và sinh viên quan tâm công nghệ".into(),
            cta: "Follow để xem thêm mẹo IT mỗi ngày".into(),
            intro: String::new(),
        }
    }
}

#[derive(Debug, Deserialize, Serialize, Clone)]
#[serde(default)]
pub struct Models {
    /// Model Claude viết kịch bản
    pub writer: String,
    /// low | medium | high
    pub effort: String,
    /// Dùng Claude khi các nhà miễn phí lỗi hoặc hết lượt
    pub use_claude: bool,
}

impl Default for Models {
    fn default() -> Self {
        Self {
            writer: "claude-opus-5-5".into(),
            effort: "medium".into(),
            use_claude: true,
        }
    }
}

#[derive(Debug, Deserialize, Serialize, Clone)]
#[serde(default)]
pub struct VoiceCfg {
    /// "edge" (Microsoft Edge TTS, miễn phí)
    pub provider: String,
    pub voice: String,
    /// Tốc độ đọc, ví dụ "+10%"
    pub rate: String,
    /// Cao độ, ví dụ "+0Hz"
    pub pitch: String,
    /// Nghe lại giọng đọc bằng TinyASR (trên máy) để phụ đề khớp từng chữ
    pub asr_align: bool,
}

impl Default for VoiceCfg {
    fn default() -> Self {
        Self {
            provider: "edge".into(),
            voice: "vi-VN-HoaiMyNeural".into(),
            rate: "+20%".into(),
            pitch: "+0Hz".into(),
            asr_align: true,
        }
    }
}

#[derive(Debug, Deserialize, Serialize, Clone)]
#[serde(default)]
pub struct VideoCfg {
    /// Độ dài mục tiêu (giây)
    pub target_seconds: u32,
    /// Màu nhấn (chữ highlight, viền)
    pub accent: String,
    /// Màu nền (gradient từ → tới)
    pub bg_from: String,
    pub bg_to: String,
    /// Màu chữ phụ đề đang đọc
    pub sub_highlight: String,
    /// Nhạc nền: "auto" (AI chọn trong kho miễn phí) | "own" (nhạc của bạn ở `music`) | "off".
    /// Trống (cấu hình cũ) = "own" nếu đã chọn nhạc, không thì "auto"
    pub music_mode: String,
    /// File nhạc riêng (mp3/m4a) hoặc thư mục nhạc (AI chọn theo tên file)
    pub music: String,
    /// Âm lượng nhạc nền 0–1 (tự giảm khi có giọng đọc)
    pub music_volume: f32,
    /// Số từ tối đa mỗi cụm phụ đề
    pub sub_words: usize,
    /// Bộ mã hoá: "auto" (phần cứng nếu có) | "libx264"
    pub encoder: String,
    /// Hiệu ứng âm thanh (whoosh, pop, gõ phím…)
    pub sfx: bool,
    /// Âm lượng hiệu ứng 0–1
    pub sfx_volume: f32,
    /// Bộ âm thanh: "auto" (mỗi video một bộ hợp thể loại) | tech | toon | cine | soft | retro
    pub sfx_style: String,
    /// Thanh tiến độ chạy ở mép trên video
    pub progress_bar: bool,
    /// Đăng YouTube bằng bản 2K (1440×2560): YouTube nén bằng VP9 cho video ≥1440p nên xem nét hơn hẳn
    pub youtube_2k: bool,
    /// Giao diện: "auto" (mỗi thể loại một kiểu) | "light" (nền kem kiểu biên tập) | "dark" (nền tối)
    pub theme: String,
    /// Phụ đề chạy theo lời đọc: "auto" (tắt ở dạng tiêu đề to như Top N repo) | "on" | "off"
    pub subtitles: String,
    /// Cảnh đồ thị / biến hình dựng bằng Manim thật (tự cài Python + Manim lần đầu); tắt = bản mô phỏng
    pub manim: bool,
    /// Cảnh điện thoại dựng bằng block HyperFrames thật (tự cài Node.js + HyperFrames lần đầu)
    pub hyperframes: bool,
}

impl Default for VideoCfg {
    fn default() -> Self {
        Self {
            target_seconds: 45,
            accent: "#a78bfa".into(),
            bg_from: "#0f0c29".into(),
            bg_to: "#1e1b4b".into(),
            sub_highlight: "#facc15".into(),
            music_mode: String::new(),
            music: String::new(),
            music_volume: 0.15,
            sub_words: 3,
            encoder: "auto".into(),
            sfx: true,
            sfx_volume: 0.6,
            sfx_style: "auto".into(),
            progress_bar: true,
            youtube_2k: true,
            theme: "auto".into(),
            subtitles: "auto".into(),
            manim: true,
            hyperframes: true,
        }
    }
}

impl VideoCfg {
    pub fn music_mode(&self) -> &'static str {
        match self.music_mode.trim() {
            "auto" => "auto",
            "own" => "own",
            "off" => "off",
            _ if self.music.trim().is_empty() => "auto",
            _ => "own",
        }
    }
}

#[derive(Debug, Deserialize, Serialize, Clone)]
#[serde(default)]
pub struct StockCfg {
    /// Lấy video/ảnh nền từ Pexels (cần pexels_api_key, miễn phí)
    pub enabled: bool,
    /// Ưu tiên video (true) hay ảnh (false)
    pub prefer_video: bool,
}

impl Default for StockCfg {
    fn default() -> Self {
        Self {
            enabled: true,
            prefer_video: true,
        }
    }
}

#[derive(Debug, Deserialize, Serialize, Clone)]
#[serde(default)]
pub struct Sources {
    /// Mã quốc gia Google Trends ("VN", "US"…); trống = tắt
    pub google_trends_geo: String,
    pub rss: Vec<String>,
    /// Số tin top Hacker News (0 = tắt)
    pub hackernews_top: usize,
    pub github_trending: bool,
    /// Ngôn ngữ lập trình cho GitHub Trending (trống = tất cả), ví dụ ["python", "typescript"]
    pub github_languages: Vec<String>,
    /// Số repo mới (tạo trong 7 ngày) nhiều sao nhất (0 = tắt)
    pub github_new_repos: usize,
}

#[derive(Debug, Deserialize, Serialize, Clone)]
#[serde(default)]
pub struct Autopilot {
    pub enabled: bool,
    /// Giờ chạy mỗi ngày, ví dụ ["07:00", "19:00"]
    pub times: Vec<String>,
    /// Số video mỗi lượt
    pub per_run: usize,
    /// Dựng video luôn (không chỉ viết kịch bản)
    pub render: bool,
    /// Dựng 3 bản hook A/B/C
    pub ab: bool,
    /// Ngôn ngữ video: vi | en
    pub language: String,
    /// Thể loại cho tin công nghệ (repo GitHub luôn dùng review repo)
    pub news_template: String,
    /// Ưu tiên chủ đề, ví dụ "AI, bảo mật"
    pub hint: String,
    /// Số video từng thể loại mỗi lô / mỗi lượt tự động, vd {it_news = 2, repo_review = 1, toon3d = 1}.
    /// Trống = theo `per_run` (trộn repo + tin công nghệ)
    pub mix: std::collections::BTreeMap<String, usize>,
    /// Tự học theo số liệu thật: thể loại hiệu quả được làm nhiều hơn, AI chọn chủ đề giống video ăn khách
    pub learn: bool,
}

impl Default for Autopilot {
    fn default() -> Self {
        Self {
            enabled: false,
            times: vec!["07:00".into(), "19:00".into()],
            per_run: 2,
            render: true,
            ab: false,
            language: "vi".into(),
            news_template: "it_news".into(),
            hint: String::new(),
            mix: Default::default(),
            learn: true,
        }
    }
}

impl Default for Sources {
    fn default() -> Self {
        Self {
            google_trends_geo: "VN".into(),
            rss: vec![
                "https://vnexpress.net/rss/so-hoa.rss".into(),
                "https://genk.vn/rss/ai.rss".into(),
                "https://tinhte.vn/rss".into(),
                "https://www.theverge.com/rss/index.xml".into(),
            ],
            hackernews_top: 15,
            github_trending: true,
            github_languages: vec![],
            github_new_repos: 5,
        }
    }
}

#[derive(Debug, Deserialize, Serialize, Clone, Default)]
#[serde(default)]
pub struct Tools {
    /// Đường dẫn ffmpeg; trống = tự tìm
    pub ffmpeg: String,
    /// Trình duyệt Chrome/Edge để dựng hoạt hình 3D; trống = tự tìm
    pub browser: String,
}

#[derive(Debug, Deserialize, Serialize, Clone, Default)]
#[serde(default)]
pub struct Secrets {
    pub anthropic_api_key: String,
    pub pexels_api_key: String,
    /// Google Cloud Text-to-Speech API key (giọng Google)
    pub google_tts_key: String,
    /// ElevenLabs API key (giọng rất tự nhiên)
    pub elevenlabs_key: String,
    /// Token Page Facebook (không hết hạn)
    pub facebook_page_token: String,
    pub youtube_client_secret: String,
    pub youtube_refresh_token: String,
    pub tiktok_client_secret: String,
    pub tiktok_refresh_token: String,
    pub telegram_bot_token: String,
}

fn d_auto() -> String {
    "auto".into()
}
fn d_true() -> bool {
    true
}

impl Config {
    pub fn load(path: &Path) -> Result<Self> {
        let raw = std::fs::read_to_string(path)
            .with_context(|| format!("Không đọc được file cấu hình {}", path.display()))?;
        let mut cfg: Config = toml::from_str(&raw).context("config.toml sai định dạng")?;
        let env = |k: &str, v: &mut String| {
            if let Ok(x) = std::env::var(k) {
                if !x.is_empty() {
                    *v = x;
                }
            }
        };
        cfg.video.music_mode = cfg.video.music_mode().into();
        env("ANTHROPIC_API_KEY", &mut cfg.secrets.anthropic_api_key);
        env("PEXELS_API_KEY", &mut cfg.secrets.pexels_api_key);
        env("GOOGLE_TTS_KEY", &mut cfg.secrets.google_tts_key);
        env("ELEVENLABS_API_KEY", &mut cfg.secrets.elevenlabs_key);
        env("TELEGRAM_BOT_TOKEN", &mut cfg.secrets.telegram_bot_token);
        Ok(cfg)
    }

    /// Đọc cấu hình; chưa có file thì tạo cấu hình mặc định
    pub fn load_or_default(path: &Path) -> Result<Self> {
        if path.exists() {
            return Self::load(path);
        }
        let cfg: Config = toml::from_str(DEFAULT_TOML)?;
        cfg.save(path)?;
        Ok(cfg)
    }

    /// Ghi cấu hình ra TOML (chỉ chủ máy đọc được trên macOS/Linux)
    pub fn save(&self, path: &Path) -> Result<()> {
        if let Some(dir) = path.parent() {
            std::fs::create_dir_all(dir)?;
        }
        let text = format!(
            "# Tạo bởi ShortPilot — sửa trong app\n{}",
            toml::to_string_pretty(self)?
        );
        std::fs::write(path, text)?;
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            let _ = std::fs::set_permissions(path, std::fs::Permissions::from_mode(0o600));
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn example_parses() {
        let c: Config = toml::from_str(DEFAULT_TOML).unwrap();
        assert_eq!(c.voice.voice, "vi-VN-NamMinhNeural");
        assert!(c.video.target_seconds >= 15);
        assert_eq!(c.video.music_mode(), "auto");
    }

    #[test]
    fn old_config_keeps_own_music() {
        let c: Config = toml::from_str("[video]\nmusic = 'D:/nhac'").unwrap();
        assert_eq!(c.video.music_mode(), "own");
        let c: Config = toml::from_str("[video]\nmusic = ''").unwrap();
        assert_eq!(c.video.music_mode(), "auto");
    }
}
