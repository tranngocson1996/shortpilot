//! Facebook Page: kết nối (giống PagePilot) và đăng Reels qua Graph API.
use anyhow::{bail, Context, Result};
use serde_json::{json, Value};
use std::path::Path;

pub struct Fb<'a> {
    http: &'a reqwest::Client,
    version: String,
    page_id: String,
    token: String,
}

fn check(v: &Value) -> Result<()> {
    if let Some(e) = v.get("error") {
        bail!(
            "Facebook lỗi: {} (code {})",
            e["message"].as_str().unwrap_or("?"),
            e["code"]
        );
    }
    Ok(())
}

impl<'a> Fb<'a> {
    pub fn new(http: &'a reqwest::Client, version: &str, page_id: &str, token: &str) -> Self {
        Self {
            http,
            version: if version.is_empty() {
                "v24.0".into()
            } else {
                version.into()
            },
            page_id: page_id.trim().into(),
            token: token.trim().into(),
        }
    }

    fn base(&self) -> String {
        format!("https://graph.facebook.com/{}", self.version)
    }

    /// Tên, ảnh đại diện, người theo dõi
    pub async fn page_info(&self) -> Result<Value> {
        let v: Value = self
            .http
            .get(format!("{}/{}", self.base(), self.page_id))
            .query(&[
                (
                    "fields",
                    "id,name,followers_count,fan_count,picture.type(large){url},link",
                ),
                ("access_token", self.token.as_str()),
            ])
            .send()
            .await?
            .json()
            .await?;
        check(&v)?;
        Ok(json!({
            "id": v["id"],
            "name": v["name"],
            "followers": v["followers_count"].as_i64().or(v["fan_count"].as_i64()),
            "picture": v["picture"]["data"]["url"],
            "link": v["link"],
            "missing": self.missing_scopes().await,
        }))
    }

    /// Quyền bắt buộc còn thiếu trong token
    pub async fn missing_scopes(&self) -> Vec<String> {
        const REQUIRED: [&str; 3] = [
            "pages_show_list",
            "pages_manage_posts",
            "pages_read_engagement",
        ];
        let Ok(r) = self
            .http
            .get(format!("{}/debug_token", self.base()))
            .query(&[
                ("input_token", self.token.as_str()),
                ("access_token", self.token.as_str()),
            ])
            .send()
            .await
        else {
            return vec![];
        };
        let v: Value = r.json().await.unwrap_or(Value::Null);
        let scopes: Vec<String> = v["data"]["scopes"]
            .as_array()
            .map(|a| {
                a.iter()
                    .filter_map(|x| x.as_str().map(String::from))
                    .collect()
            })
            .unwrap_or_default();
        if scopes.is_empty() {
            return vec![];
        }
        REQUIRED
            .iter()
            .filter(|r| !scopes.iter().any(|s| s == *r))
            .map(|r| r.to_string())
            .collect()
    }

    /// Đăng Reel (3 bước: start → tải file lên rupload → finish). Trả về video id.
    pub async fn post_reel(&self, video: &Path, description: &str) -> Result<String> {
        let bytes = tokio::fs::read(video)
            .await
            .context("không đọc được file video")?;
        let url = format!("{}/{}/video_reels", self.base(), self.page_id);
        let v: Value = self
            .http
            .post(&url)
            .json(&json!({"upload_phase": "start", "access_token": self.token}))
            .send()
            .await?
            .json()
            .await?;
        check(&v)?;
        let vid = v["video_id"]
            .as_str()
            .context("Facebook không trả video_id")?
            .to_string();
        let up = v["upload_url"]
            .as_str()
            .map(String::from)
            .unwrap_or_else(|| {
                format!(
                    "https://rupload.facebook.com/video-upload/{}/{vid}",
                    self.version
                )
            });
        tracing::info!(
            "Facebook: tải video lên ({:.1} MB)",
            bytes.len() as f64 / 1e6
        );
        let size = bytes.len();
        let r: Value = self
            .http
            .post(&up)
            .header("Authorization", format!("OAuth {}", self.token))
            .header("offset", "0")
            .header("file_size", size.to_string())
            .header("Content-Type", "application/octet-stream")
            .body(bytes)
            .timeout(std::time::Duration::from_secs(900))
            .send()
            .await?
            .json()
            .await?;
        check(&r)?;
        if r["success"] != true {
            bail!("Facebook: tải video lên không thành công ({r})");
        }
        let f: Value = self
            .http
            .post(&url)
            .form(&[
                ("upload_phase", "finish"),
                ("video_id", vid.as_str()),
                ("video_state", "PUBLISHED"),
                ("description", description),
                ("access_token", self.token.as_str()),
            ])
            .send()
            .await?
            .json()
            .await?;
        check(&f)?;
        if f["success"] != true {
            bail!("Facebook: không đăng được Reel ({f})");
        }
        Ok(vid)
    }
}

impl Fb<'_> {
    /// Đặt ảnh bìa cho video/Reel đã đăng (thử lại vài lần trong lúc Facebook còn xử lý video)
    pub async fn set_thumbnail(&self, video_id: &str, image: &Path) -> Result<()> {
        let bytes = tokio::fs::read(image).await?;
        let mut last = String::new();
        for i in 0..6 {
            if i > 0 {
                tokio::time::sleep(std::time::Duration::from_secs(10)).await;
            }
            let form = reqwest::multipart::Form::new()
                .text("access_token", self.token.clone())
                .text("is_preferred", "true")
                .part(
                    "source",
                    reqwest::multipart::Part::bytes(bytes.clone())
                        .file_name("thumb.jpg")
                        .mime_str("image/jpeg")?,
                );
            let v: Value = self
                .http
                .post(format!("{}/{video_id}/thumbnails", self.base()))
                .multipart(form)
                .send()
                .await?
                .json()
                .await?;
            match check(&v) {
                Ok(()) => return Ok(()),
                Err(e) => {
                    last = format!("{e:#}");
                    // thiếu quyền thì thử lại cũng vô ích
                    if last.contains("(#200)")
                        || last.contains("permission")
                        || last.contains("code 10)")
                    {
                        break;
                    }
                }
            }
        }
        bail!("{last}")
    }
}

/// User token ngắn hạn (Graph API Explorer) → danh sách page {id, name, token}; token page không hết hạn
pub async fn list_pages(
    http: &reqwest::Client,
    version: &str,
    app_id: &str,
    app_secret: &str,
    user_token: &str,
) -> Result<Vec<Value>> {
    let base = format!("https://graph.facebook.com/{version}");
    let v: Value = http
        .get(format!("{base}/oauth/access_token"))
        .query(&[
            ("grant_type", "fb_exchange_token"),
            ("client_id", app_id.trim()),
            ("client_secret", app_secret.trim()),
            ("fb_exchange_token", user_token.trim()),
        ])
        .send()
        .await?
        .json()
        .await?;
    check(&v)?;
    let long_user = v["access_token"].as_str().unwrap_or_default().to_string();
    let pages: Value = http
        .get(format!("{base}/me/accounts"))
        .query(&[
            ("access_token", long_user.as_str()),
            ("fields", "id,name,access_token"),
        ])
        .send()
        .await?
        .json()
        .await?;
    check(&pages)?;
    let list: Vec<Value> = pages["data"]
        .as_array()
        .cloned()
        .unwrap_or_default()
        .iter()
        .map(|p| json!({"id": p["id"], "name": p["name"], "token": p["access_token"]}))
        .collect();
    if list.is_empty() {
        bail!("Không thấy Page nào. Kiểm tra quyền pages_show_list / pages_manage_posts khi tạo token (Page thuộc Business portfolio thì thêm business_management).");
    }
    Ok(list)
}

/// Lấy Page đã kết nối trong PagePilot (cùng máy) để khỏi làm lại: (page_id, token)
pub fn from_pagepilot() -> Option<(String, String)> {
    let p = dirs::data_dir()?.join("PagePilot").join("config.toml");
    let v: toml::Value = toml::from_str(&std::fs::read_to_string(p).ok()?).ok()?;
    let id = v.get("facebook")?.get("page_id")?.as_str()?.to_string();
    let tok = v
        .get("secrets")?
        .get("facebook_page_token")?
        .as_str()?
        .to_string();
    (!id.is_empty() && !tok.is_empty()).then_some((id, tok))
}
