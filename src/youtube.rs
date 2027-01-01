//! YouTube: đăng nhập OAuth (app desktop của chính bạn trên Google Cloud) và đăng Shorts qua YouTube Data API v3.
use crate::oauth;
use anyhow::{bail, Context, Result};
use serde_json::{json, Value};
use std::path::Path;
use std::time::Duration;

/// youtube (quản lý danh sách phát cho loạt video, gồm cả tải lên) + yt-analytics (tỉ lệ xem hết, sub có được)
const SCOPES: &str = "https://www.googleapis.com/auth/youtube.upload https://www.googleapis.com/auth/youtube.readonly https://www.googleapis.com/auth/youtube https://www.googleapis.com/auth/yt-analytics.readonly";

fn gerr(v: &Value) -> Option<String> {
    let e = v.get("error")?;
    Some(match e {
        Value::String(s) => format!("{s}: {}", v["error_description"].as_str().unwrap_or("")),
        _ => e["message"].as_str().unwrap_or("lỗi không rõ").to_string(),
    })
}

/// Mở trình duyệt để bạn đăng nhập Google, trả về refresh token
pub async fn connect(http: &reqwest::Client, client_id: &str, secret: &str) -> Result<String> {
    if client_id.trim().is_empty() {
        bail!("Chưa nhập OAuth Client ID của YouTube");
    }
    let lb = oauth::loopback(0, "/").await?;
    let pk = oauth::pkce();
    let state = oauth::random_string(24);
    let url = reqwest::Url::parse_with_params(
        "https://accounts.google.com/o/oauth2/v2/auth",
        &[
            ("client_id", client_id.trim()),
            ("redirect_uri", lb.redirect_uri.as_str()),
            ("response_type", "code"),
            ("scope", SCOPES),
            ("access_type", "offline"),
            ("prompt", "consent"),
            ("code_challenge", pk.challenge_b64.as_str()),
            ("code_challenge_method", "S256"),
            ("state", state.as_str()),
        ],
    )?;
    let redirect = lb.redirect_uri.clone();
    oauth::open_url(url.as_str())?;
    tracing::info!("YouTube: đang chờ bạn đăng nhập Google trên trình duyệt…");
    let code = lb.wait_code(&state, Duration::from_secs(300)).await?;
    let v: Value = http
        .post("https://oauth2.googleapis.com/token")
        .form(&[
            ("code", code.as_str()),
            ("client_id", client_id.trim()),
            ("client_secret", secret.trim()),
            ("redirect_uri", redirect.as_str()),
            ("grant_type", "authorization_code"),
            ("code_verifier", pk.verifier.as_str()),
        ])
        .send()
        .await?
        .json()
        .await?;
    if let Some(e) = gerr(&v) {
        bail!("Google không cấp token: {e}");
    }
    v["refresh_token"]
        .as_str()
        .map(String::from)
        .context("Google không trả refresh token (thử gỡ quyền app tại myaccount.google.com/permissions rồi kết nối lại)")
}

pub async fn access_token(
    http: &reqwest::Client,
    client_id: &str,
    secret: &str,
    refresh: &str,
) -> Result<String> {
    if refresh.trim().is_empty() {
        bail!("Chưa kết nối YouTube");
    }
    let v: Value = http
        .post("https://oauth2.googleapis.com/token")
        .form(&[
            ("client_id", client_id.trim()),
            ("client_secret", secret.trim()),
            ("refresh_token", refresh.trim()),
            ("grant_type", "refresh_token"),
        ])
        .send()
        .await?
        .json()
        .await?;
    if let Some(e) = gerr(&v) {
        if e.contains("invalid_grant") {
            bail!("Kết nối YouTube đã hết hạn, vào Cài đặt → Kênh đăng → Kết nối YouTube lại. (Nếu cứ 7 ngày lại hết hạn: Google Cloud → OAuth consent screen → bấm Publish app.)");
        }
        bail!("YouTube: {e}");
    }
    v["access_token"]
        .as_str()
        .map(String::from)
        .context("Google không trả access token")
}

/// Kênh của tài khoản: {title, picture, subscribers}
pub async fn channel(http: &reqwest::Client, token: &str) -> Result<Value> {
    let v: Value = http
        .get("https://www.googleapis.com/youtube/v3/channels")
        .query(&[("part", "snippet,statistics"), ("mine", "true")])
        .bearer_auth(token)
        .send()
        .await?
        .json()
        .await?;
    if let Some(e) = gerr(&v) {
        bail!("YouTube: {e}");
    }
    let c = v["items"]
        .get(0)
        .context("Tài khoản Google này chưa có kênh YouTube")?;
    Ok(json!({
        "id": c["id"],
        "title": c["snippet"]["title"],
        "picture": c["snippet"]["thumbnails"]["default"]["url"],
        "subscribers": c["statistics"]["subscriberCount"].as_str().and_then(|s| s.parse::<i64>().ok()),
    }))
}

pub struct Upload<'a> {
    pub title: &'a str,
    pub description: &'a str,
    pub tags: Vec<String>,
    pub privacy: &'a str,
    pub category_id: &'a str,
    pub language: &'a str,
}

/// Đăng video (dọc, ≤ 3 phút thì YouTube tự xếp vào Shorts). Trả về video id.
pub async fn upload(
    http: &reqwest::Client,
    token: &str,
    video: &Path,
    u: &Upload<'_>,
) -> Result<String> {
    let bytes = tokio::fs::read(video)
        .await
        .context("không đọc được file video")?;
    // tiêu đề tối đa 100 ký tự, không có < >
    let mut title: String = u.title.replace(['<', '>'], "");
    if !title.to_lowercase().contains("#shorts") && title.chars().count() <= 91 {
        title.push_str(" #Shorts");
    }
    let title: String = title.chars().take(100).collect();
    let tags: Vec<String> = u
        .tags
        .iter()
        .map(|t| t.trim_start_matches('#').to_string())
        .filter(|t| !t.is_empty())
        .take(15)
        .collect();
    let meta = json!({
        "snippet": {
            "title": title,
            "description": u.description.replace(['<', '>'], "").chars().take(4900).collect::<String>(),
            "tags": tags,
            "categoryId": if u.category_id.is_empty() { "28" } else { u.category_id },
            "defaultLanguage": u.language,
            "defaultAudioLanguage": u.language,
        },
        "status": {
            "privacyStatus": if u.privacy.is_empty() { "public" } else { u.privacy },
            "selfDeclaredMadeForKids": false,
        }
    });
    let r = http
        .post("https://www.googleapis.com/upload/youtube/v3/videos?uploadType=resumable&part=snippet,status")
        .bearer_auth(token)
        .header("X-Upload-Content-Length", bytes.len().to_string())
        .header("X-Upload-Content-Type", "video/mp4")
        .json(&meta)
        .send()
        .await?;
    if !r.status().is_success() {
        let v: Value = r.json().await.unwrap_or(Value::Null);
        bail!(
            "YouTube không nhận video: {}",
            gerr(&v).unwrap_or_else(|| v.to_string())
        );
    }
    let loc = r
        .headers()
        .get("location")
        .and_then(|h| h.to_str().ok())
        .context("YouTube không trả địa chỉ tải lên")?
        .to_string();
    tracing::info!(
        "YouTube: tải video lên ({:.1} MB)",
        bytes.len() as f64 / 1e6
    );
    let v: Value = http
        .put(&loc)
        .bearer_auth(token)
        .header("Content-Type", "video/mp4")
        .body(bytes)
        .timeout(Duration::from_secs(1800))
        .send()
        .await?
        .json()
        .await?;
    if let Some(e) = gerr(&v) {
        bail!("YouTube: {e}");
    }
    v["id"]
        .as_str()
        .map(String::from)
        .context("YouTube không trả id video")
}

/// Đặt ảnh bìa (chờ YouTube xử lý xong video, tối đa ~5 phút). Tài khoản phải xác minh số điện thoại.
pub async fn set_thumbnail(
    http: &reqwest::Client,
    token: &str,
    video_id: &str,
    image: &Path,
) -> Result<()> {
    for _ in 0..30 {
        let v: Value = http
            .get("https://www.googleapis.com/youtube/v3/videos")
            .query(&[("part", "processingDetails,status"), ("id", video_id)])
            .bearer_auth(token)
            .send()
            .await?
            .json()
            .await?;
        let st = v["items"][0]["processingDetails"]["processingStatus"]
            .as_str()
            .unwrap_or("");
        let up = v["items"][0]["status"]["uploadStatus"]
            .as_str()
            .unwrap_or("");
        if st == "succeeded" || up == "processed" {
            break;
        }
        if st == "failed" || up == "failed" || up == "rejected" {
            bail!("YouTube xử lý video lỗi");
        }
        tokio::time::sleep(Duration::from_secs(10)).await;
    }
    let bytes = tokio::fs::read(image).await?;
    let v: Value = http
        .post("https://www.googleapis.com/upload/youtube/v3/thumbnails/set")
        .query(&[("videoId", video_id)])
        .bearer_auth(token)
        .header("Content-Type", "image/jpeg")
        .body(bytes)
        .send()
        .await?
        .json()
        .await?;
    if let Some(e) = gerr(&v) {
        if e.to_lowercase().contains("permission") || e.contains("forbidden") || e.contains("verif")
        {
            bail!("kênh chưa được đặt ảnh bìa riêng ({e}). Xác minh số điện thoại tại youtube.com/verify rồi đăng lại");
        }
        bail!("{e}");
    }
    Ok(())
}
