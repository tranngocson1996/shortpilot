//! Video / ảnh nền miễn phí từ Pexels (cần API key miễn phí: https://www.pexels.com/api/).
use anyhow::{bail, Result};
use serde_json::Value;
use std::collections::HashSet;
use std::path::{Path, PathBuf};
use std::time::Duration;

#[derive(Debug, Clone)]
pub enum Media {
    Video(PathBuf),
    Image(PathBuf),
}

pub struct Pexels<'a> {
    pub http: &'a reqwest::Client,
    pub key: &'a str,
}

impl Pexels<'_> {
    async fn get(&self, url: &str, query: &[(&str, &str)]) -> Result<Value> {
        let resp = self
            .http
            .get(url)
            .header("Authorization", self.key)
            .query(query)
            .timeout(Duration::from_secs(30))
            .send()
            .await?;
        let status = resp.status();
        if !status.is_success() {
            bail!("Pexels HTTP {status}");
        }
        Ok(resp.json().await?)
    }

    /// Tìm video dọc phù hợp, bỏ qua video đã dùng trong cùng dự án
    pub async fn find_video(
        &self,
        query: &str,
        used: &HashSet<u64>,
    ) -> Result<Option<(u64, String)>> {
        let v = self
            .get(
                "https://api.pexels.com/videos/search",
                &[
                    ("query", query),
                    ("orientation", "portrait"),
                    ("per_page", "10"),
                    ("size", "medium"),
                ],
            )
            .await?;
        for vid in v["videos"].as_array().into_iter().flatten() {
            let id = vid["id"].as_u64().unwrap_or(0);
            if used.contains(&id) || vid["duration"].as_u64().unwrap_or(0) < 4 {
                continue;
            }
            let mut files: Vec<&Value> = vid["video_files"]
                .as_array()
                .into_iter()
                .flatten()
                .filter(|f| {
                    let (w, h) = (
                        f["width"].as_u64().unwrap_or(0),
                        f["height"].as_u64().unwrap_or(0),
                    );
                    h > w && w >= 720 && f["file_type"].as_str().unwrap_or("") == "video/mp4"
                })
                .collect();
            // bản nhỏ nhất mà vẫn ≥ 1080 ngang; không có thì bản lớn nhất
            files.sort_by_key(|f| f["width"].as_u64().unwrap_or(0));
            let pick = files
                .iter()
                .find(|f| f["width"].as_u64().unwrap_or(0) >= 1080)
                .or(files.last());
            if let Some(link) = pick.and_then(|f| f["link"].as_str()) {
                return Ok(Some((id, link.to_string())));
            }
        }
        Ok(None)
    }

    pub async fn find_photo(
        &self,
        query: &str,
        used: &HashSet<u64>,
    ) -> Result<Option<(u64, String)>> {
        let v = self
            .get(
                "https://api.pexels.com/v1/search",
                &[
                    ("query", query),
                    ("orientation", "portrait"),
                    ("per_page", "10"),
                ],
            )
            .await?;
        for p in v["photos"].as_array().into_iter().flatten() {
            let id = p["id"].as_u64().unwrap_or(0);
            if used.contains(&id) {
                continue;
            }
            if let Some(src) = p["src"]["large2x"]
                .as_str()
                .or(p["src"]["original"].as_str())
            {
                return Ok(Some((id, src.to_string())));
            }
        }
        Ok(None)
    }

    /// Tải 1 media cho từ khoá về thư mục `dir`. Có sẵn file cache thì dùng lại.
    pub async fn fetch(
        &self,
        query: &str,
        prefer_video: bool,
        dir: &Path,
        used: &mut HashSet<u64>,
    ) -> Result<Option<Media>> {
        let query = query.trim();
        if query.is_empty() {
            return Ok(None);
        }
        let order: [bool; 2] = if prefer_video {
            [true, false]
        } else {
            [false, true]
        };
        for want_video in order {
            let found = if want_video {
                self.find_video(query, used).await?
            } else {
                self.find_photo(query, used).await?
            };
            let Some((id, url)) = found else { continue };
            used.insert(id);
            let path = dir.join(format!(
                "pexels-{id}.{}",
                if want_video { "mp4" } else { "jpg" }
            ));
            if !path.exists() {
                let bytes = self
                    .http
                    .get(&url)
                    .timeout(Duration::from_secs(180))
                    .send()
                    .await?
                    .error_for_status()?
                    .bytes()
                    .await?;
                std::fs::write(&path, &bytes)?;
            }
            return Ok(Some(if want_video {
                Media::Video(path)
            } else {
                Media::Image(path)
            }));
        }
        Ok(None)
    }
}
