//! Điều khiển trình duyệt Chrome/Edge qua DevTools Protocol (tối giản): mở trang, chạy JS, chụp màn hình.
use anyhow::{anyhow, bail, Context, Result};
use futures::{SinkExt, StreamExt};
use serde_json::{json, Value};
use std::path::{Path, PathBuf};
use std::time::Duration;
use tokio_tungstenite::tungstenite::Message;

type Ws =
    tokio_tungstenite::WebSocketStream<tokio_tungstenite::MaybeTlsStream<tokio::net::TcpStream>>;

pub struct Browser {
    child: tokio::process::Child,
    ws: Ws,
    next_id: u64,
    profile: PathBuf,
}

impl Browser {
    /// Mở trình duyệt ẩn và nối vào tab đầu tiên
    pub async fn launch(bin: &Path, work: &Path) -> Result<Self> {
        // Mỗi lần mở một thư mục hồ sơ mới: dựng video review repo mở trình duyệt 2 lần liền nhau, dùng chung
        // thư mục thì lần sau đọc nhầm cổng DevTools của trình duyệt cũ đang tắt dở ("không thấy tab", "Failed to fetch").
        static SEQ: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
        let stamp = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map(|d| d.as_millis())
            .unwrap_or_default();
        let seq = SEQ.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
        let profile = work.join(format!(
            "cdp-profile-{}-{stamp}-{seq}",
            std::process::id()
        ));
        std::fs::create_dir_all(&profile)?;
        let mut cmd = tokio::process::Command::new(bin);
        cmd.args([
            "--headless=new",
            "--no-first-run",
            "--no-default-browser-check",
            "--disable-extensions",
            "--hide-scrollbars",
            "--disable-background-timer-throttling",
            "--disable-renderer-backgrounding",
            "--disable-backgrounding-occluded-windows",
            "--ignore-gpu-blocklist",
            "--enable-unsafe-swiftshader",
            "--window-size=1080,1920",
            "--mute-audio",
            // không để Edge tự đăng nhập tài khoản Windows rồi đồng bộ lịch sử, dấu trang vào thư mục dự án
            "--disable-sync",
            "--disable-features=msImplicitSignin",
            "--remote-debugging-port=0",
        ])
        .arg(format!("--user-data-dir={}", profile.display()))
        .arg("about:blank")
        .stdout(std::process::Stdio::null())
        .stderr(std::process::Stdio::null())
        .kill_on_drop(true);
        #[cfg(windows)]
        cmd.creation_flags(0x0800_0000);
        let child = cmd
            .spawn()
            .with_context(|| format!("không mở được {}", bin.display()))?;
        // trình duyệt ghi cổng vào DevToolsActivePort
        let port_file = profile.join("DevToolsActivePort");
        let mut port = 0u16;
        for _ in 0..100 {
            if let Ok(s) = std::fs::read_to_string(&port_file) {
                if let Some(p) = s.lines().next().and_then(|l| l.trim().parse().ok()) {
                    port = p;
                    break;
                }
            }
            tokio::time::sleep(Duration::from_millis(100)).await;
        }
        if port == 0 {
            bail!("trình duyệt không mở cổng DevTools");
        }
        // tab có thể xuất hiện muộn hơn cổng DevTools một chút (máy đang bận) → hỏi lại tối đa ~10 giây
        let mut url = String::new();
        for _ in 0..100 {
            if let Ok(resp) = reqwest::get(format!("http://127.0.0.1:{port}/json/list")).await {
                let list: Value = resp.json().await.unwrap_or(Value::Null);
                if let Some(u) = list
                    .as_array()
                    .into_iter()
                    .flatten()
                    .find(|t| t["type"] == "page")
                    .and_then(|t| t["webSocketDebuggerUrl"].as_str())
                {
                    url = u.to_string();
                    break;
                }
            }
            tokio::time::sleep(Duration::from_millis(100)).await;
        }
        if url.is_empty() {
            bail!("trình duyệt không mở được tab");
        }
        let (ws, _) = tokio_tungstenite::connect_async(url).await?;
        Ok(Self {
            child,
            ws,
            next_id: 1,
            profile,
        })
    }

    /// Gửi lệnh và chờ kết quả
    pub async fn call(&mut self, method: &str, params: Value) -> Result<Value> {
        let id = self.next_id;
        self.next_id += 1;
        self.ws
            .send(Message::Text(
                json!({"id": id, "method": method, "params": params})
                    .to_string()
                    .into(),
            ))
            .await?;
        let wait = async {
            while let Some(msg) = self.ws.next().await {
                if let Message::Text(t) = msg? {
                    let v: Value = serde_json::from_str(t.as_str())?;
                    if v["id"].as_u64() == Some(id) {
                        if let Some(e) = v.get("error") {
                            bail!("{method}: {e}");
                        }
                        return Ok(v["result"].clone());
                    }
                }
            }
            bail!("mất kết nối trình duyệt")
        };
        tokio::time::timeout(Duration::from_secs(60), wait)
            .await
            .map_err(|_| anyhow!("{method} quá lâu"))?
    }

    /// Chạy JS (có thể trả Promise), lấy giá trị JSON
    pub async fn eval(&mut self, js: &str) -> Result<Value> {
        let r = self
            .call(
                "Runtime.evaluate",
                json!({"expression": js, "awaitPromise": true, "returnByValue": true}),
            )
            .await?;
        if let Some(e) = r.get("exceptionDetails") {
            bail!(
                "lỗi JS: {}",
                e["exception"]["description"]
                    .as_str()
                    .unwrap_or(&e.to_string())
            );
        }
        Ok(r["result"]["value"].clone())
    }

    pub async fn close(mut self) {
        let _ = self.call("Browser.close", json!({})).await;
        // chờ trình duyệt tự thoát rồi mới dọn: đang tắt dở thì Windows còn khoá file trong thư mục hồ sơ
        let _ = tokio::time::timeout(Duration::from_secs(5), self.child.wait()).await;
        let _ = self.child.kill().await;
        for _ in 0..20 {
            if std::fs::remove_dir_all(&self.profile).is_ok() || !self.profile.exists() {
                break;
            }
            tokio::time::sleep(Duration::from_millis(100)).await;
        }
    }
}
