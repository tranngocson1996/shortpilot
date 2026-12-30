//! Đăng nhập OAuth cho app desktop: mở trình duyệt, nhận mã trả về qua 127.0.0.1 (loopback), PKCE.
use anyhow::{bail, Context, Result};
use base64::Engine as _;
use rand::Rng;
use sha2::{Digest, Sha256};
use std::time::Duration;
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::TcpListener;

/// Chuỗi ngẫu nhiên an toàn cho URL (verifier / state)
pub fn random_string(n: usize) -> String {
    const CH: &[u8] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789-._~";
    let mut r = rand::thread_rng();
    (0..n)
        .map(|_| CH[r.gen_range(0..CH.len())] as char)
        .collect()
}

pub struct Pkce {
    pub verifier: String,
    /// BASE64URL(SHA256(verifier)) — chuẩn RFC 7636 (Google)
    pub challenge_b64: String,
    /// HEX(SHA256(verifier)) — TikTok desktop dùng kiểu này
    pub challenge_hex: String,
}

pub fn pkce() -> Pkce {
    let verifier = random_string(64);
    let d = Sha256::digest(verifier.as_bytes());
    Pkce {
        challenge_b64: base64::engine::general_purpose::URL_SAFE_NO_PAD.encode(d),
        challenge_hex: d.iter().map(|b| format!("{b:02x}")).collect(),
        verifier,
    }
}

/// Mở link bằng trình duyệt mặc định
pub fn open_url(url: &str) -> Result<()> {
    #[cfg(target_os = "macos")]
    let r = std::process::Command::new("open").arg(url).spawn();
    // không qua cmd (dấu & trong link sẽ bị cắt)
    #[cfg(target_os = "windows")]
    let r = std::process::Command::new("rundll32")
        .args(["url.dll,FileProtocolHandler", url])
        .spawn();
    #[cfg(all(unix, not(target_os = "macos")))]
    let r = std::process::Command::new("xdg-open").arg(url).spawn();
    r.map(|_| ()).context("không mở được trình duyệt")
}

pub struct Loopback {
    listener: TcpListener,
    pub redirect_uri: String,
}

/// Mở cổng nhận mã trên 127.0.0.1 (port 0 = cổng ngẫu nhiên), `path` ví dụ "/" hoặc "/callback/"
pub async fn loopback(port: u16, path: &str) -> Result<Loopback> {
    let listener = TcpListener::bind(("127.0.0.1", port))
        .await
        .with_context(|| {
            format!("cổng {port} đang bận, tắt app khác đang dùng cổng này rồi thử lại")
        })?;
    let port = listener.local_addr()?.port();
    Ok(Loopback {
        listener,
        redirect_uri: format!("http://127.0.0.1:{port}{path}"),
    })
}

impl Loopback {
    /// Chờ trình duyệt quay về với ?code=…&state=… (tối đa `wait`). Trả về code.
    pub async fn wait_code(self, state: &str, wait: Duration) -> Result<String> {
        tokio::time::timeout(wait, self.accept_loop(state))
            .await
            .map_err(|_| anyhow::anyhow!("hết thời gian chờ đăng nhập trên trình duyệt"))?
    }

    async fn accept_loop(self, state: &str) -> Result<String> {
        loop {
            let (mut sock, _) = self.listener.accept().await?;
            let mut buf = vec![0u8; 8192];
            let mut n = 0;
            while n < buf.len() {
                let k = sock.read(&mut buf[n..]).await.unwrap_or(0);
                if k == 0 {
                    break;
                }
                n += k;
                if buf[..n].windows(4).any(|w| w == b"\r\n\r\n") {
                    break;
                }
            }
            let req = String::from_utf8_lossy(&buf[..n]).to_string();
            let target = req.split_whitespace().nth(1).unwrap_or("/").to_string();
            let url = reqwest::Url::parse(&format!("http://127.0.0.1{target}"))?;
            let q: std::collections::HashMap<String, String> =
                url.query_pairs().into_owned().collect();
            let (ok, msg) = if let Some(code) = q.get("code") {
                if q.get("state").map(String::as_str) != Some(state) {
                    (false, "Sai mã state, thử kết nối lại.".to_string())
                } else {
                    reply(
                        &mut sock,
                        true,
                        "Đã kết nối xong. Quay lại ShortPilot nhé, có thể đóng tab này.",
                    )
                    .await;
                    return Ok(code.clone());
                }
            } else if let Some(e) = q.get("error") {
                let d = q.get("error_description").cloned().unwrap_or_default();
                reply(&mut sock, false, &format!("Không kết nối được: {e} {d}")).await;
                bail!("đăng nhập bị từ chối: {e} {d}");
            } else {
                (false, String::new()) // favicon… bỏ qua
            };
            if !msg.is_empty() || !ok {
                reply(&mut sock, ok, if msg.is_empty() { "…" } else { &msg }).await;
            }
        }
    }
}

async fn reply(sock: &mut tokio::net::TcpStream, ok: bool, msg: &str) {
    let color = if ok { "#16a34a" } else { "#dc2626" };
    let body = format!(
        "<!doctype html><meta charset=utf-8><title>ShortPilot</title><body style=\"font:18px system-ui;display:grid;place-items:center;height:90vh\"><div style=\"text-align:center\"><div style=\"font-size:48px;color:{color}\">{}</div><p>{}</p></div>",
        if ok { "✔" } else { "✖" },
        msg.replace('<', "&lt;")
    );
    let resp = format!(
        "HTTP/1.1 200 OK\r\nContent-Type: text/html; charset=utf-8\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
        body.len()
    );
    let _ = sock.write_all(resp.as_bytes()).await;
    let _ = sock.shutdown().await;
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn pkce_shapes() {
        let p = pkce();
        assert_eq!(p.verifier.len(), 64);
        assert_eq!(p.challenge_hex.len(), 64);
        assert_eq!(p.challenge_b64.len(), 43);
    }

    #[tokio::test]
    async fn loopback_gets_code() {
        let lb = loopback(0, "/cb/").await.unwrap();
        let uri = lb.redirect_uri.clone();
        let t = tokio::spawn(async move { lb.wait_code("xyz", Duration::from_secs(5)).await });
        let http = reqwest::Client::new();
        let _ = http.get(format!("{uri}favicon.ico")).send().await;
        let r = http
            .get(format!("{uri}?code=abc%2F1&state=xyz"))
            .send()
            .await
            .unwrap();
        assert!(r.text().await.unwrap().contains("Đã kết nối"));
        assert_eq!(t.await.unwrap().unwrap(), "abc/1");
    }
}
