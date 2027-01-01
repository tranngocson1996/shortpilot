//! TikTok: đăng nhập (Login Kit cho desktop, PKCE) và đăng video qua Content Posting API.
//! App TikTok là của chính bạn (developers.tiktok.com); chưa qua kiểm duyệt thì đăng thẳng chỉ ở chế độ riêng tư,
//! nên mặc định gửi vào hộp nháp (inbox) để bạn bấm đăng trong app TikTok.
use crate::oauth;
use anyhow::{bail, Context, Result};
use serde_json::{json, Value};
use std::path::Path;
use std::time::Duration;

/// Địa chỉ quay về cố định, cần khai báo đúng trong Login Kit (Desktop) của app TikTok
pub const REDIRECT_PORT: u16 = 53682;
pub const REDIRECT_URI: &str = "http://127.0.0.1:53682/callback/";
const API: &str = "https://open.tiktokapis.com/v2";

fn terr(v: &Value) -> Option<String> {
    // OAuth: {"error": "...", "error_description": "..."}; API: {"error": {"code": "ok" | "...", "message": "..."}}
    match v.get("error")? {
        Value::String(s) => Some(format!(
            "{s}: {}",
            v["error_description"].as_str().unwrap_or("")
        )),
        e if e["code"].as_str().is_some_and(|c| c != "ok") => Some(format!(
            "{} ({})",
            e["message"].as_str().unwrap_or(""),
            e["code"].as_str().unwrap_or("")
        )),
        _ => None,
    }
}

pub struct Tokens {
    pub access: String,
    pub refresh: String,
}

async fn token_call(http: &reqwest::Client, form: &[(&str, &str)]) -> Result<Tokens> {
    let v: Value = http
        .post(format!("{API}/oauth/token/"))
        .form(form)
        .send()
        .await?
        .json()
        .await?;
    if let Some(e) = terr(&v) {
        bail!("TikTok không cấp token: {e}");
    }
    Ok(Tokens {
        access: v["access_token"]
            .as_str()
            .context("TikTok không trả access token")?
            .into(),
        refresh: v["refresh_token"].as_str().unwrap_or_default().into(),
    })
}

/// Mở trình duyệt để đăng nhập TikTok. Trả về token (refresh token dùng 180 ngày, mỗi lần làm mới sẽ đổi).
pub async fn connect(
    http: &reqwest::Client,
    client_key: &str,
    secret: &str,
    mode: &str,
) -> Result<Tokens> {
    if client_key.trim().is_empty() || secret.trim().is_empty() {
        bail!("Chưa nhập Client key / Client secret của app TikTok");
    }
    let lb = oauth::loopback(REDIRECT_PORT, "/callback/").await?;
    let pk = oauth::pkce();
    let state = oauth::random_string(24);
    let scope = if mode == "direct" {
        "user.info.basic,video.publish,video.upload,video.list"
    } else {
        "user.info.basic,video.upload,video.list"
    };
    let url = reqwest::Url::parse_with_params(
        "https://www.tiktok.com/v2/auth/authorize/",
        &[
            ("client_key", client_key.trim()),
            ("scope", scope),
            ("response_type", "code"),
            ("redirect_uri", REDIRECT_URI),
            ("state", state.as_str()),
            ("code_challenge", pk.challenge_hex.as_str()),
            ("code_challenge_method", "S256"),
        ],
    )?;
    oauth::open_url(url.as_str())?;
    tracing::info!("TikTok: đang chờ bạn đăng nhập trên trình duyệt…");
    let code = lb.wait_code(&state, Duration::from_secs(300)).await?;
    token_call(
        http,
        &[
            ("client_key", client_key.trim()),
            ("client_secret", secret.trim()),
            ("code", code.as_str()),
            ("grant_type", "authorization_code"),
            ("redirect_uri", REDIRECT_URI),
            ("code_verifier", pk.verifier.as_str()),
        ],
    )
    .await
}

/// Làm mới access token. TikTok trả refresh token MỚI — phải lưu lại.
pub async fn refresh(
    http: &reqwest::Client,
    client_key: &str,
    secret: &str,
    refresh: &str,
) -> Result<Tokens> {
    if refresh.trim().is_empty() {
        bail!("Chưa kết nối TikTok");
    }
    token_call(
        http,
        &[
            ("client_key", client_key.trim()),
            ("client_secret", secret.trim()),
            ("grant_type", "refresh_token"),
            ("refresh_token", refresh.trim()),
        ],
    )
    .await
    .map_err(|e| anyhow::anyhow!("{e:#}. Kết nối TikTok lại trong Cài đặt → Kênh đăng."))
}

/// Tên + ảnh đại diện
pub async fn user_info(http: &reqwest::Client, token: &str) -> Result<Value> {
    let v: Value = http
        .get(format!("{API}/user/info/"))
        .query(&[("fields", "open_id,display_name,avatar_url")])
        .bearer_auth(token)
        .send()
        .await?
        .json()
        .await?;
    if let Some(e) = terr(&v) {
        bail!("TikTok: {e}");
    }
    let u = &v["data"]["user"];
    Ok(json!({"name": u["display_name"], "picture": u["avatar_url"]}))
}

/// Chia khúc theo luật TikTok: ≤ 64 MB gửi 1 lần; lớn hơn thì khúc 10 MB, khúc cuối gộp phần dư
fn chunks(size: usize) -> (usize, usize) {
    const MB: usize = 1024 * 1024;
    if size <= 64 * MB {
        (size, 1)
    } else {
        let c = 10 * MB;
        (c, size / c)
    }
}

/// Đăng video. mode "inbox" = vào hộp nháp; "direct" = đăng thẳng với `title` và `privacy`.
/// Trả về publish_id.
pub async fn upload(
    http: &reqwest::Client,
    token: &str,
    video: &Path,
    mode: &str,
    title: &str,
    privacy: &str,
    cover_ms: Option<u64>,
) -> Result<String> {
    let bytes = tokio::fs::read(video)
        .await
        .context("không đọc được file video")?;
    let size = bytes.len();
    let (chunk, count) = chunks(size);
    let source = json!({"source": "FILE_UPLOAD", "video_size": size, "chunk_size": chunk, "total_chunk_count": count});
    let (url, body) = if mode == "direct" {
        // quyền xem phải nằm trong danh sách TikTok cho phép với tài khoản này
        let ci: Value = http
            .post(format!("{API}/post/publish/creator_info/query/"))
            .bearer_auth(token)
            .header("Content-Type", "application/json; charset=UTF-8")
            .body("{}")
            .send()
            .await?
            .json()
            .await?;
        if let Some(e) = terr(&ci) {
            bail!("TikTok: {e}");
        }
        let opts: Vec<String> = ci["data"]["privacy_level_options"]
            .as_array()
            .map(|a| {
                a.iter()
                    .filter_map(|x| x.as_str().map(String::from))
                    .collect()
            })
            .unwrap_or_default();
        let level = if opts.iter().any(|o| o == privacy) {
            privacy.to_string()
        } else {
            opts.iter()
                .find(|o| *o == "SELF_ONLY")
                .or(opts.first())
                .cloned()
                .unwrap_or("SELF_ONLY".into())
        };
        (
            format!("{API}/post/publish/video/init/"),
            json!({
                "post_info": {
                    "title": title.chars().take(2000).collect::<String>(),
                    "privacy_level": level,
                    "disable_duet": false, "disable_comment": false, "disable_stitch": false,
                    "brand_content_toggle": false, "brand_organic_toggle": false,
                    "is_aigc": true,
                    "video_cover_timestamp_ms": cover_ms.unwrap_or(0),
                },
                "source_info": source,
            }),
        )
    } else {
        (
            format!("{API}/post/publish/inbox/video/init/"),
            json!({"source_info": source}),
        )
    };
    let v: Value = http
        .post(url)
        .bearer_auth(token)
        .header("Content-Type", "application/json; charset=UTF-8")
        .body(body.to_string())
        .send()
        .await?
        .json()
        .await?;
    if let Some(e) = terr(&v) {
        if e.contains("unaudited_client") {
            bail!("TikTok: app chưa qua kiểm duyệt chỉ đăng thẳng được khi tài khoản TikTok để riêng tư. Đổi chế độ TikTok sang \"Gửi vào hộp nháp\" trong Cài đặt.");
        }
        bail!("TikTok: {e}");
    }
    let publish_id = v["data"]["publish_id"]
        .as_str()
        .context("TikTok không trả publish_id")?
        .to_string();
    let up = v["data"]["upload_url"]
        .as_str()
        .context("TikTok không trả upload_url")?
        .to_string();
    tracing::info!("TikTok: tải video lên ({:.1} MB)", size as f64 / 1e6);
    for i in 0..count {
        let start = i * chunk;
        let end = if i + 1 == count { size } else { start + chunk };
        let r = http
            .put(&up)
            .header("Content-Type", "video/mp4")
            .header(
                "Content-Range",
                format!("bytes {}-{}/{}", start, end - 1, size),
            )
            .body(bytes[start..end].to_vec())
            .timeout(Duration::from_secs(900))
            .send()
            .await?;
        let st = r.status().as_u16();
        if st != 201 && st != 206 && !r.status().is_success() {
            bail!("TikTok: tải khúc {}/{} lỗi (HTTP {st})", i + 1, count);
        }
    }
    // chờ TikTok xử lý (tối đa ~2 phút)
    for _ in 0..24 {
        tokio::time::sleep(Duration::from_secs(5)).await;
        let s: Value = http
            .post(format!("{API}/post/publish/status/fetch/"))
            .bearer_auth(token)
            .header("Content-Type", "application/json; charset=UTF-8")
            .body(json!({"publish_id": publish_id}).to_string())
            .send()
            .await?
            .json()
            .await?;
        match s["data"]["status"].as_str().unwrap_or("") {
            "PUBLISH_COMPLETE" | "SEND_TO_USER_INBOX" => return Ok(publish_id),
            "FAILED" => bail!(
                "TikTok xử lý video lỗi: {}",
                s["data"]["fail_reason"].as_str().unwrap_or("?")
            ),
            _ => {}
        }
    }
    // vẫn đang xử lý: coi như đã gửi
    Ok(publish_id)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn chunk_rules() {
        assert_eq!(chunks(30_000_000), (30_000_000, 1));
        let big = 100 * 1024 * 1024 + 123;
        let (c, n) = chunks(big);
        assert_eq!(c, 10 * 1024 * 1024);
        assert_eq!(n, 10); // khúc cuối 10 MB + phần dư
    }
}
