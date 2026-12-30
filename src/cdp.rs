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
        let profile = work.join(format!("cdp-profile-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&profile);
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
        let list: Value = reqwest::get(format!("http://127.0.0.1:{port}/json/list"))
            .await?
            .json()
            .await?;
        let url = list
            .as_array()
            .into_iter()
            .flatten()
            .find(|t| t["type"] == "page")
            .and_then(|t| t["webSocketDebuggerUrl"].as_str())
            .ok_or_else(|| anyhow!("không thấy tab"))?
            .to_string();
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
        let _ = self.child.kill().await;
        let _ = std::fs::remove_dir_all(&self.profile);
    }
}
