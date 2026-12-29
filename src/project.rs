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
    /// đường dẫn video đã xuất
    #[serde(default)]
    pub video: Option<String>,
    #[serde(default)]
    pub duration: f64,
    #[serde(default)]
    pub error: Option<String>,
}

pub fn projects_dir(data_dir: &Path) -> PathBuf {
    data_dir.join("projects")
}

impl Project {
    pub fn new(topic: &str, template: &str, seconds: u32) -> Self {
        let now = chrono::Local::now();
        let id = format!("{}-{}", now.format("%Y%m%d-%H%M%S"), &uuid::Uuid::new_v4().simple().to_string()[..4]);
        Self {
            id,
            created: now.to_rfc3339(),
            updated: now.to_rfc3339(),
            topic: topic.trim().to_string(),
            template: template.to_string(),
            seconds,
            status: "draft".into(),
            ..Default::default()
        }
    }

    pub fn dir(&self, data_dir: &Path) -> PathBuf {
        projects_dir(data_dir).join(&self.id)
    }

    pub fn save(&mut self, data_dir: &Path) -> Result<()> {
        self.updated = chrono::Local::now().to_rfc3339();
        let dir = self.dir(data_dir);
        std::fs::create_dir_all(&dir)?;
        std::fs::write(dir.join("project.json"), serde_json::to_string_pretty(self)?)?;
        Ok(())
    }

    pub fn load(data_dir: &Path, id: &str) -> Result<Self> {
        // chặn id kiểu "../" đi ra ngoài thư mục dự án
        anyhow::ensure!(!id.is_empty() && id.chars().all(|c| c.is_ascii_alphanumeric() || c == '-'), "id dự án không hợp lệ");
        let p = projects_dir(data_dir).join(id).join("project.json");
        let raw = std::fs::read_to_string(&p).with_context(|| format!("Không có dự án {id}"))?;
        Ok(serde_json::from_str(&raw)?)
    }

    /// Mọi dự án, mới nhất trước
    pub fn list(data_dir: &Path) -> Vec<Project> {
        let mut out: Vec<Project> = std::fs::read_dir(projects_dir(data_dir))
            .into_iter()
            .flatten()
            .flatten()
            .filter_map(|e| std::fs::read_to_string(e.path().join("project.json")).ok())
            .filter_map(|s| serde_json::from_str(&s).ok())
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
