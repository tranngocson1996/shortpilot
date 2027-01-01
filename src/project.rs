//! Mỗi video là 1 dự án: thư mục <dữ liệu>/projects/<id>/ chứa project.json, file tạm và video xuất ra.
use crate::script::Script;
use anyhow::{Context, Result};
use serde::{Deserialize, Serialize};
use std::path::{Path, PathBuf};

#[derive(Debug, Clone, Serialize, Deserialize, Default)]
pub struct Project {
    pub id: String,
    pub created: String,
    #[serde(default)]
    pub updated: String,
    pub topic: String,
    pub template: String,
    pub seconds: u32,
    /// draft (chưa có kịch bản) | ready (có kịch bản) | rendering | done | error
    pub status: String,
    #[serde(default)]
    pub script: Option<Script>,
    /// AI đã viết kịch bản
    #[serde(default)]
    pub provider: String,
    /// Giọng đọc riêng của video (trống = theo Cài đặt)
    #[serde(default)]
    pub voice: Option<String>,
    /// Nhạc nền của riêng video này: trống = theo Cài đặt | "off" | mã bài trong kho
    #[serde(default)]
    pub music: Option<String>,
    /// Bài đã dùng ở lần dựng gần nhất và lý do chọn
    #[serde(default)]
    pub music_pick: Option<MusicPick>,
    /// Hook dùng cho video chính (0 = A, 1 = B, 2 = C)
    #[serde(default)]
    pub hook: usize,
    /// Các bản thử hook A/B/C đã dựng
    #[serde(default)]
    pub variants: Vec<Variant>,
    /// Video ghép 3 đoạn hook để so sánh
    #[serde(default)]
    pub hooks_reel: Option<String>,
    /// Tạo bởi chế độ tự động
    #[serde(default)]
    pub auto: bool,
    /// Người dùng đã mở xem (video tự động)
    #[serde(default)]
    pub reviewed: bool,
    /// Repo GitHub (thể loại review repo)
    #[serde(default)]
    pub repo: Option<crate::repo::RepoInfo>,
    /// Ngôn ngữ video: "vi" | "en"
    #[serde(default = "d_vi")]
    pub language: String,
    /// đường dẫn video đã xuất
    #[serde(default)]
    pub video: Option<String>,
    #[serde(default)]
    pub duration: f64,
    #[serde(default)]
    pub error: Option<String>,
    /// Các lần đăng lên mạng xã hội
    #[serde(default)]
    pub posts: Vec<Post>,
    /// Đã duyệt, chờ đến giờ đăng (thời điểm xếp lịch, RFC3339)
    #[serde(default)]
    pub queued: Option<String>,
    /// Tin nhắn Telegram chứa video chờ duyệt (reply vào đó = yêu cầu sửa)
    #[serde(default)]
    pub tg_msg: Option<i64>,
    /// Đã bỏ (không đăng)
    #[serde(default)]
    pub rejected: bool,
    /// Chữ trên ảnh bìa do người dùng sửa ("dòng trắng|dòng màu"); trống = tự lấy
    #[serde(default)]
    pub thumb_text: Option<String>,
    /// Thuộc loạt video nào (id trong series.json) và là tập số mấy
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub series: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub episode: Option<u32>,
    /// Ghi công ảnh thật dùng trong video (giấy phép CC yêu cầu), thêm vào mô tả khi đăng
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub credits: Vec<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize, Default)]
pub struct Post {
    /// facebook | youtube | tiktok
    pub platform: String,
    pub id: String,
    pub url: String,
    pub at: String,
    #[serde(default)]
    pub error: Option<String>,
    /// Lưu ý (vd không đặt được ảnh bìa) — bài vẫn đăng thành công
    #[serde(default)]
    pub note: Option<String>,
    /// Số liệu lấy về từ nền tảng (lượt xem, tỉ lệ xem hết, follow…)
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub stats: Option<crate::stats::Stats>,
}

impl Project {
    /// Đã đăng thành công lên nền tảng này chưa
    pub fn posted_to(&self, platform: &str) -> Option<&Post> {
        self.posts
            .iter()
            .find(|p| p.platform == platform && p.error.is_none())
    }

    /// Video sẽ đăng: bản chính, không có thì bản hook A
    pub fn main_video(&self) -> Option<String> {
        self.video
            .clone()
            .filter(|v| std::path::Path::new(v).exists())
            .or_else(|| self.variants.first().map(|v| v.video.clone()))
    }
}

#[derive(Debug, Clone, Serialize, Deserialize, Default)]
pub struct MusicPick {
    /// Mã bài trong kho miễn phí, hoặc đường dẫn file của người dùng
    pub track: String,
    pub title: String,
    #[serde(default)]
    pub artist: String,
    /// true = kho miễn phí CC0
    #[serde(default)]
    pub free: bool,
    /// AI đánh giá nội dung và lý do chọn
    #[serde(default)]
    pub why: String,
    /// Dấu vết kịch bản lúc chọn (trống = lần sau chọn lại)
    #[serde(default)]
    pub key: String,
}

#[derive(Debug, Clone, Serialize, Deserialize, Default)]
pub struct Variant {
    /// "A" | "B" | "C"
    pub label: String,
    pub style: String,
    pub video: String,
    /// thời điểm hết hook (giây)
    pub hook_end: f64,
    pub duration: f64,
}

fn d_vi() -> String {
    "vi".into()
}

pub fn projects_dir(data_dir: &Path) -> PathBuf {
    data_dir.join("projects")
}

impl Project {
    pub fn new(topic: &str, template: &str, seconds: u32) -> Self {
        let now = chrono::Local::now();
        let id = format!(
            "{}-{}",
            now.format("%Y%m%d-%H%M%S"),
            &uuid::Uuid::new_v4().simple().to_string()[..4]
        );
        Self {
            id,
            created: now.to_rfc3339(),
            updated: now.to_rfc3339(),
            topic: topic.trim().to_string(),
            template: template.to_string(),
            seconds,
            status: "draft".into(),
            language: "vi".into(),
            ..Default::default()
        }
    }

    /// Thư mục dữ liệu bị chuyển chỗ → trỏ lại đường dẫn video theo vị trí hiện tại
    fn fix_paths(&mut self, data_dir: &Path) {
        let v = self.dir(data_dir).join("video.mp4");
        if v.exists() {
            self.video = Some(v.to_string_lossy().to_string());
        }
    }

    pub fn dir(&self, data_dir: &Path) -> PathBuf {
        projects_dir(data_dir).join(&self.id)
    }

    pub fn save(&mut self, data_dir: &Path) -> Result<()> {
        self.updated = chrono::Local::now().to_rfc3339();
        let dir = self.dir(data_dir);
        std::fs::create_dir_all(&dir)?;
        std::fs::write(
            dir.join("project.json"),
            serde_json::to_string_pretty(self)?,
        )?;
        Ok(())
    }

    pub fn load(data_dir: &Path, id: &str) -> Result<Self> {
        // chặn id kiểu "../" đi ra ngoài thư mục dự án
        anyhow::ensure!(
            !id.is_empty() && id.chars().all(|c| c.is_ascii_alphanumeric() || c == '-'),
            "id dự án không hợp lệ"
        );
        let p = projects_dir(data_dir).join(id).join("project.json");
        let raw = std::fs::read_to_string(&p).with_context(|| format!("Không có dự án {id}"))?;
        let mut pr: Project = serde_json::from_str(&raw)?;
        pr.fix_paths(data_dir);
        Ok(pr)
    }

    /// Mọi dự án, mới nhất trước
    pub fn list(data_dir: &Path) -> Vec<Project> {
        let mut out: Vec<Project> = std::fs::read_dir(projects_dir(data_dir))
            .into_iter()
            .flatten()
            .flatten()
            .filter_map(|e| std::fs::read_to_string(e.path().join("project.json")).ok())
            .filter_map(|s| serde_json::from_str::<Project>(&s).ok())
            .map(|mut p| {
                p.fix_paths(data_dir);
                p
            })
            .collect();
        out.sort_by(|a, b| b.id.cmp(&a.id));
        out
    }

    pub fn delete(data_dir: &Path, id: &str) -> Result<()> {
        let p = Self::load(data_dir, id)?;
        std::fs::remove_dir_all(p.dir(data_dir))?;
        Ok(())
    }
}
