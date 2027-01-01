//! Bot Telegram (giống PagePilot): gửi video để duyệt bằng nút bấm, nhận lệnh.
use anyhow::{bail, Result};
use reqwest::multipart::{Form, Part};
use serde_json::{json, Value};
use std::path::Path;
use std::time::Duration;

#[derive(Clone)]
pub struct Tg {
    http: reqwest::Client,
    base: String,
    pub chat_id: i64,
}

impl Tg {
    pub fn new(token: &str, chat_id: i64) -> Self {
        let http = reqwest::Client::builder()
            .timeout(Duration::from_secs(600))
            .connect_timeout(Duration::from_secs(15))
            .build()
            .unwrap_or_default();
        Self {
            http,
            base: format!("https://api.telegram.org/bot{}", token.trim()),
            chat_id,
        }
    }

    async fn call(&self, method: &str, body: Value) -> Result<Value> {
        let v: Value = self
            .http
            .post(format!("{}/{method}", self.base))
            .json(&body)
            .send()
            .await?
            .json()
            .await?;
        if v["ok"] != true {
            bail!(
                "Telegram {method} lỗi: {}",
                v["description"].as_str().unwrap_or("?")
            );
        }
        Ok(v["result"].clone())
    }

    pub async fn get_me(&self) -> Result<Value> {
        self.call("getMe", json!({})).await
    }

    /// Chờ người dùng nhắn bot (vd /start) → (chat_id, tên)
    pub async fn wait_chat_id(&self) -> Result<(i64, String)> {
        let mut offset = 0;
        loop {
            for u in self.get_updates(offset).await? {
                offset = u["update_id"].as_i64().unwrap_or(offset) + 1;
                if let Some(chat) = u["message"]["chat"].as_object() {
                    let id = chat.get("id").and_then(|v| v.as_i64()).unwrap_or(0);
                    let name = chat
                        .get("first_name")
                        .or(chat.get("title"))
                        .and_then(|v| v.as_str())
                        .unwrap_or("")
                        .to_string();
                    // xác nhận đã đọc để bot chính không xử lý lại
                    let _ = self.get_updates_short(offset).await;
                    return Ok((id, name));
                }
            }
        }
    }

    pub async fn send_text(&self, text: &str) -> Result<i64> {
        let r = self
            .call(
                "sendMessage",
                json!({"chat_id": self.chat_id, "text": text, "disable_web_page_preview": true}),
            )
            .await?;
        Ok(r["message_id"].as_i64().unwrap_or(0))
    }

    pub async fn send_with_buttons(&self, text: &str, buttons: Value) -> Result<i64> {
        let r = self
            .call(
                "sendMessage",
                json!({"chat_id": self.chat_id, "text": text, "disable_web_page_preview": true,
                       "reply_markup": {"inline_keyboard": buttons}}),
            )
            .await?;
        Ok(r["message_id"].as_i64().unwrap_or(0))
    }

    /// Gửi video (≤ 50 MB) kèm chú thích và nút bấm
    pub async fn send_video(
        &self,
        path: &Path,
        caption: &str,
        buttons: Option<Value>,
        cover: Option<&Path>,
    ) -> Result<i64> {
        let bytes = tokio::fs::read(path).await?;
        let mut form = Form::new()
            .text("chat_id", self.chat_id.to_string())
            .text("caption", caption.chars().take(1000).collect::<String>())
            .text("supports_streaming", "true")
            .text("width", "1080")
            .text("height", "1920")
            .part(
                "video",
                Part::bytes(bytes)
                    .file_name("video.mp4")
                    .mime_str("video/mp4")?,
            );
        if let Some(b) = buttons {
            form = form.text("reply_markup", json!({"inline_keyboard": b}).to_string());
        }
        // ảnh bìa hiển thị trong khung chat
        if let Some(c) = cover.and_then(|c| std::fs::read(c).ok()) {
            form = form.text("cover", "attach://coverimg").part(
                "coverimg",
                Part::bytes(c)
                    .file_name("cover.jpg")
                    .mime_str("image/jpeg")?,
            );
        }
        let v: Value = self
            .http
            .post(format!("{}/sendVideo", self.base))
            .multipart(form)
            .send()
            .await?
            .json()
            .await?;
        if v["ok"] != true {
            bail!(
                "Telegram sendVideo lỗi: {}",
                v["description"].as_str().unwrap_or("?")
            );
        }
        Ok(v["result"]["message_id"].as_i64().unwrap_or(0))
    }

    /// Tải file người dùng gửi (tin nhắn thoại…), tối đa 20 MB theo giới hạn Bot API
    pub async fn download(&self, file_id: &str) -> Result<Vec<u8>> {
        let f = self.call("getFile", json!({"file_id": file_id})).await?;
        let path = f["file_path"].as_str().unwrap_or_default();
        if path.is_empty() {
            bail!("Telegram không trả đường dẫn file");
        }
        let url = format!("{}/{path}", self.base.replacen("/bot", "/file/bot", 1));
        Ok(self.http.get(url).send().await?.bytes().await?.to_vec())
    }

    pub async fn typing(&self, action: &str) {
        let _ = self
            .call(
                "sendChatAction",
                json!({"chat_id": self.chat_id, "action": action}),
            )
            .await;
    }

    pub async fn remove_buttons(&self, message_id: i64) {
        let _ = self
            .call(
                "editMessageReplyMarkup",
                json!({"chat_id": self.chat_id, "message_id": message_id, "reply_markup": {"inline_keyboard": []}}),
            )
            .await;
    }

    pub async fn answer_callback(&self, id: &str, text: &str) {
        let _ = self
            .call(
                "answerCallbackQuery",
                json!({"callback_query_id": id, "text": text}),
            )
            .await;
    }

    /// Đăng menu lệnh (hiện khi gõ "/")
    pub async fn set_commands(&self) {
        let cmds = json!([
            {"command": "new", "description": "Làm video từ chủ đề: /new Docker là gì"},
            {"command": "ideas", "description": "Xem chủ đề hot, bấm số để làm video"},
            {"command": "auto", "description": "Chạy tự động ngay: quét tin và làm video"},
            {"command": "batch", "description": "Tạo lô video: /batch 5"},
            {"command": "queue", "description": "Video đang xếp lịch đăng"},
            {"command": "status", "description": "Tình trạng app và kênh đăng"},
            {"command": "thongke", "description": "Video nào hiệu quả, thể loại nào nên làm nhiều"},
            {"command": "loat", "description": "Loạt video: /loat 1 làm tập tiếp theo"},
            {"command": "auto_on", "description": "Video tự động làm xong thì đăng luôn"},
            {"command": "auto_off", "description": "Quay lại duyệt từng video"},
            {"command": "help", "description": "Hướng dẫn"}
        ]);
        let _ = self.call("setMyCommands", json!({"commands": cmds})).await;
    }

    pub async fn get_updates(&self, offset: i64) -> Result<Vec<Value>> {
        let r = self
            .call(
                "getUpdates",
                json!({"offset": offset, "timeout": 50, "allowed_updates": ["message", "callback_query"]}),
            )
            .await?;
        Ok(r.as_array().cloned().unwrap_or_default())
    }

    async fn get_updates_short(&self, offset: i64) -> Result<Vec<Value>> {
        let r = self
            .call("getUpdates", json!({"offset": offset, "timeout": 0}))
            .await?;
        Ok(r.as_array().cloned().unwrap_or_default())
    }
}
