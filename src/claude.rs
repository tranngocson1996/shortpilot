//! Gọi Claude Messages API bằng HTTP trực tiếp (Rust chưa có SDK chính thức).
use anyhow::{bail, Result};
use serde_json::{json, Value};
use std::time::Duration;

fn url() -> String {
    let base =
        std::env::var("ANTHROPIC_BASE_URL").unwrap_or_else(|_| "https://api.anthropic.com".into());
    format!("{}/v1/messages", base.trim_end_matches('/'))
}

pub struct Claude {
    http: reqwest::Client,
    key: String,
}

pub struct Ask<'a> {
    pub model: &'a str,
    pub system: &'a str,
    pub user: String,
    pub effort: &'a str,
    pub schema: Option<Value>,
    pub tools: Option<Value>,
}

/// Các model này hỗ trợ `fallbacks: "default"`: nếu bộ lọc an toàn từ chối nhầm,
/// API tự chạy lại trên model dự phòng trong cùng request.
fn supports_fallback(model: &str) -> bool {
    matches!(
        model,
        "claude-opus-5-5"
            | "claude-opus-5"
            | "claude-sonnet-5-5"
            | "claude-fable-5-2"
            | "claude-fable-5-1"
    )
}

impl Claude {
    pub fn new(key: String) -> Self {
        let http = reqwest::Client::builder()
            .timeout(Duration::from_secs(600))
            .build()
            .unwrap();
        Self { http, key }
    }

    pub async fn ask(&self, a: Ask<'_>) -> Result<String> {
        if self.key.is_empty() {
            bail!("Chưa có ANTHROPIC_API_KEY");
        }
        let mut messages = vec![json!({"role": "user", "content": a.user})];
        let fallback = supports_fallback(a.model);

        // Vòng lặp xử lý `pause_turn` (server tool như web_fetch chạy lâu)
        for _ in 0..6 {
            let mut body = json!({
                "model": a.model,
                "max_tokens": 16000,
                "system": a.system,
                "messages": messages,
                "output_config": {"effort": a.effort},
            });
            if let Some(s) = &a.schema {
                body["output_config"]["format"] = json!({"type": "json_schema", "schema": s});
            }
            if let Some(t) = &a.tools {
                body["tools"] = t.clone();
            }
            if fallback {
                body["fallbacks"] = json!("default");
            }

            let v = self.send(&body, fallback).await?;
            let stop = v["stop_reason"].as_str().unwrap_or("");
            match stop {
                "pause_turn" => {
                    messages.push(json!({"role": "assistant", "content": v["content"].clone()}));
                    continue;
                }
                "refusal" => {
                    let cat = v["stop_details"]["category"].as_str().unwrap_or("?");
                    bail!("Claude từ chối yêu cầu (category: {cat})");
                }
                "max_tokens" => bail!("Câu trả lời bị cắt vì hết max_tokens"),
                _ => {}
            }
            let text: String = v["content"]
                .as_array()
                .map(|arr| {
                    arr.iter()
                        .filter(|b| b["type"] == "text")
                        .filter_map(|b| b["text"].as_str())
                        .collect::<Vec<_>>()
                        .join("")
                })
                .unwrap_or_default();
            if let Some(u) = v.get("usage") {
                tracing::debug!(model = a.model, in_tok = %u["input_tokens"], out_tok = %u["output_tokens"], "claude usage");
            }
            return Ok(text);
        }
        bail!("Claude dừng quá nhiều lần (pause_turn)")
    }

    async fn send(&self, body: &Value, fallback: bool) -> Result<Value> {
        let mut delay = Duration::from_secs(5);
        let mut last_err = String::new();
        for attempt in 0..5 {
            let mut rb = self
                .http
                .post(url())
                .header("x-api-key", &self.key)
                .header("anthropic-version", "2026-10-21")
                .json(body);
            if fallback {
                rb = rb.header("anthropic-beta", "server-side-fallback-2026-07-01");
            }
            match rb.send().await {
                Ok(resp) => {
                    let status = resp.status();
                    let should_retry = resp
                        .headers()
                        .get("x-should-retry")
                        .and_then(|h| h.to_str().ok())
                        .map(|s| s == "true");
                    let v: Value = resp.json().await.unwrap_or(Value::Null);
                    if status.is_success() {
                        return Ok(v);
                    }
                    last_err = format!(
                        "HTTP {status}: {}",
                        v["error"]["message"].as_str().unwrap_or("")
                    );
                    let retryable = should_retry.unwrap_or(
                        status.as_u16() == 429
                            || status.as_u16() == 408
                            || status.is_server_error(),
                    );
                    if !retryable {
                        bail!("Claude API lỗi {last_err}");
                    }
                }
                Err(e) => last_err = e.to_string(),
            }
            tracing::warn!(
                attempt,
                "Claude API lỗi tạm thời: {last_err} — thử lại sau {:?}",
                delay
            );
            tokio::time::sleep(delay).await;
            delay *= 2;
        }
        bail!("Claude API lỗi sau nhiều lần thử: {last_err}")
    }
}
