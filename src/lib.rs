//! ShortPilot: sản xuất video ngắn bằng AI. Thư viện dùng chung cho CLI và app desktop.
pub mod asr;
pub mod autopilot;
pub mod bambu;
pub mod bot;
pub mod cdp;
pub mod claude;
pub mod config;
pub mod edge_drm;
pub mod eleven;
pub mod facebook;
pub mod ffmpeg;
pub mod google_tts;
pub mod hf;
pub mod icons;
pub mod ideas;
pub mod images;
pub mod listicle;
pub mod llm;
pub mod manim;
pub mod music;
pub mod oauth;
pub mod pipeline;
pub mod project;
pub mod publish;
pub mod repo;
pub mod scene;
pub mod script;
pub mod series;
pub mod sfx;
pub mod sources;
pub mod stats;
pub mod stick;
pub mod stock;
pub mod systts;
pub mod telegram;
pub mod thumb;
pub mod tiktok;
pub mod toon;
pub mod tts;
pub mod youtube;

use anyhow::Result;
use config::Config;
use std::path::{Path, PathBuf};
use std::time::Duration;

/// macOS ~/Library/Application Support/ShortPilot · Windows %APPDATA%\ShortPilot
pub fn default_data_dir() -> PathBuf {
    dirs::data_dir()
        .unwrap_or_else(|| PathBuf::from("."))
        .join("ShortPilot")
}

pub struct Engine {
    pub cfg: Config,
    pub data_dir: PathBuf,
    pub llm: llm::Llm,
    pub http: reqwest::Client,
}

impl Engine {
    /// Mở theo thư mục dữ liệu (tạo config.toml mặc định nếu chưa có)
    pub fn open(data_dir: &Path) -> Result<Self> {
        std::fs::create_dir_all(data_dir)?;
        let cfg = Config::load_or_default(&data_dir.join("config.toml"))?;
        let http = reqwest::Client::builder()
            .user_agent("shortpilot/0.1")
            .connect_timeout(Duration::from_secs(15))
            .build()?;
        Ok(Self {
            llm: llm::Llm::new(
                cfg.secrets.anthropic_api_key.clone(),
                cfg.models.use_claude,
                cfg.llm.clone(),
            ),
            cfg,
            data_dir: data_dir.to_path_buf(),
            http,
        })
    }

    /// Kiểm tra từng phần: (tên, ổn?, chi tiết)
    pub async fn check(&self) -> Vec<(String, bool, String)> {
        let mut out = vec![];
        if !self.llm.available() {
            out.push((
                "AI".into(),
                false,
                "Chưa có nhà cung cấp AI nào (thêm LM Studio/Gemini/Groq hoặc key Claude)".into(),
            ));
        } else {
            let a = claude::Ask {
                model: &self.cfg.models.writer,
                system: "Trả lời đúng 1 từ.",
                user: "Nói: OK".into(),
                effort: "low",
                schema: None,
                tools: None,
            };
            match self.llm.ask(a).await {
                Ok(ans) => out.push((
                    "AI".into(),
                    true,
                    format!(
                        "{} trả lời: {}",
                        ans.provider,
                        ans.text.trim().chars().take(20).collect::<String>()
                    ),
                )),
                Err(e) => out.push(("AI".into(), false, format!("{e:#}"))),
            }
        }
        match tts::speak_any(
            &self.http,
            &tts::Keys::from(&self.cfg),
            "Xin chào",
            &self.cfg.voice.voice,
            &self.cfg.voice.rate,
            &self.cfg.voice.pitch,
        )
        .await
        {
            Ok(sp) => out.push((
                "Giọng đọc".into(),
                true,
                format!(
                    "{} · {:.1}s · {} mốc từ",
                    self.cfg.voice.voice,
                    sp.duration,
                    sp.words.len()
                ),
            )),
            Err(e) => out.push(("Giọng đọc".into(), false, format!("{e:#}"))),
        }
        match ffmpeg::ensure(&self.cfg.tools.ffmpeg, &self.data_dir, &self.http).await {
            Ok(ff) => {
                let v = ff.version().await.unwrap_or_default();
                out.push((
                    "ffmpeg".into(),
                    true,
                    format!("{} ({})", v, ff.bin.display()),
                ));
            }
            Err(e) => out.push(("ffmpeg".into(), false, format!("{e:#}"))),
        }
        let key = self.cfg.secrets.pexels_api_key.trim();
        if !self.cfg.stock.enabled {
            out.push(("Video nền".into(), true, "Đang tắt, dùng nền tự tạo".into()));
        } else if key.is_empty() {
            out.push((
                "Video nền".into(),
                false,
                "Chưa có Pexels API key (miễn phí tại pexels.com/api), tạm dùng nền tự tạo".into(),
            ));
        } else {
            let px = stock::Pexels {
                http: &self.http,
                key,
            };
            match px
                .find_video("programmer laptop", &Default::default())
                .await
            {
                Ok(Some(_)) => out.push(("Video nền".into(), true, "Pexels kết nối tốt".into())),
                Ok(None) => out.push((
                    "Video nền".into(),
                    true,
                    "Pexels kết nối được nhưng không có kết quả thử".into(),
                )),
                Err(e) => out.push(("Video nền".into(), false, format!("{e:#}"))),
            }
        }
        out
    }
}
