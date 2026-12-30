//! Bước 2: giọng đọc bằng Microsoft Edge TTS (miễn phí, có giọng tiếng Việt HoaiMy / NamMinh).
//! Gọi thẳng websocket của Edge, nhận mp3 + mốc thời gian từng từ (dùng làm phụ đề karaoke).
use anyhow::{anyhow, bail, Context, Result};
use futures::{SinkExt, StreamExt};
use serde::{Deserialize, Serialize};
use serde_json::Value;

use std::sync::atomic::{AtomicI64, Ordering};
use std::time::Duration;
use tokio_tungstenite::tungstenite::client::IntoClientRequest;
use tokio_tungstenite::tungstenite::http::HeaderValue;
use tokio_tungstenite::tungstenite::Message;

const TOKEN: &str = "6A5AA1D4EAFF4E9FB37E23D68491D6F4";
const CHROMIUM: &str = "143.0.3650.75";
/// mp3 24kHz 48kbps mono: 6000 byte = 1 giây
const BYTES_PER_SEC: f64 = 6000.0;

/// Lệch giờ máy so với máy chủ (giây), tự chỉnh khi bị từ chối 403
static SKEW: AtomicI64 = AtomicI64::new(0);

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Word {
    pub text: String,
    pub start: f64,
    pub end: f64,
}

pub struct Speech {
    /// âm thanh (mp3 với Edge, wav với Google)
    pub audio: Vec<u8>,
    /// đuôi file: "mp3" | "wav"
    pub ext: &'static str,
    pub words: Vec<Word>,
    /// mốc từng câu (text = câu)
    pub sentences: Vec<Word>,
    pub duration: f64,
}

fn sec_ms_gec() -> String {
    crate::edge_drm::token(
        chrono::Utc::now().timestamp() + SKEW.load(Ordering::Relaxed),
        TOKEN,
    )
}

fn js_date() -> String {
    chrono::Utc::now()
        .format("%a %b %d %Y %H:%M:%S GMT+0000 (Coordinated Universal Time)")
        .to_string()
}

fn xml_esc(s: &str) -> String {
    s.replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;")
        .replace('"', "&quot;")
        .replace('\'', "&apos;")
}

/// "vi-VN-HoaiMyNeural" → "Microsoft Server Speech Text to Speech Voice (vi-VN, HoaiMyNeural)"
fn full_voice_name(v: &str) -> String {
    let parts: Vec<&str> = v.splitn(3, '-').collect();
    if v.starts_with("Microsoft") || parts.len() < 3 {
        return v.to_string();
    }
    format!(
        "Microsoft Server Speech Text to Speech Voice ({}-{}, {})",
        parts[0], parts[1], parts[2]
    )
}

fn ua() -> String {
    let major = CHROMIUM.split('.').next().unwrap_or("143");
    format!("Mozilla/5.0 (Windows NT 10.0; Win64; x64) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/{major}.0.0.0 Safari/537.36 Edg/{major}.0.0.0")
}

/// Chia văn bản dài thành các đoạn ≤ max byte, cắt ở cuối câu
fn chunks(text: &str, max: usize) -> Vec<String> {
    let mut out = vec![];
    let mut cur = String::new();
    for sentence in text.split_inclusive(['.', '!', '?', '\n']) {
        if cur.len() + sentence.len() > max && !cur.is_empty() {
            out.push(std::mem::take(&mut cur));
        }
        if sentence.len() > max {
            for w in sentence.split_whitespace() {
                if cur.len() + w.len() + 1 > max && !cur.is_empty() {
                    out.push(std::mem::take(&mut cur));
                }
                cur.push_str(w);
                cur.push(' ');
            }
        } else {
            cur.push_str(sentence);
        }
    }
    if !cur.trim().is_empty() {
        out.push(cur);
    }
    out.into_iter()
        .map(|s| s.trim().to_string())
        .filter(|s| !s.is_empty())
        .collect()
}

/// Đọc 1 đoạn (≤ 3000 byte), thử lại tối đa `attempts` lần với thời gian chờ tăng dần
async fn speak_retry(
    part: &str,
    voice: &str,
    rate: &str,
    pitch: &str,
    attempts: usize,
) -> Result<(Vec<u8>, Vec<Word>)> {
    const WAIT: [u64; 10] = [1, 2, 4, 6, 8, 10, 15, 20, 25, 30];
    let mut last_err = anyhow!("không rõ");
    for attempt in 0..attempts {
        match speak_once(part, voice, rate, pitch).await {
            Ok(x) => return Ok(x),
            Err(e) => {
                tracing::warn!("Edge TTS lỗi (lần {}): {e:#}", attempt + 1);
                last_err = e;
                if attempt + 1 < attempts {
                    tokio::time::sleep(Duration::from_secs(WAIT[attempt.min(WAIT.len() - 1)]))
                        .await;
                }
            }
        }
    }
    Err(last_err
        .context("Edge TTS không đọc được (máy chủ Microsoft đang chập chờn, thử lại sau ít phút)"))
}

/// Ghép nhiều đoạn đã đọc: nối mp3 (cùng định dạng CBR) và dời mốc câu theo độ dài phía trước
fn join_parts(parts: Vec<(Vec<u8>, Vec<Word>)>, text: &str) -> Speech {
    let mut mp3 = vec![];
    let mut sentences: Vec<Word> = vec![];
    for (audio, ss) in parts {
        let offset = mp3.len() as f64 / BYTES_PER_SEC;
        sentences.extend(ss.into_iter().map(|w| Word {
            text: w.text,
            start: w.start + offset,
            end: w.end + offset,
        }));
        mp3.extend(audio);
    }
    let duration = mp3.len() as f64 / BYTES_PER_SEC;
    let mut words: Vec<Word> = sentences
        .iter()
        .flat_map(|s| spread(&s.text, s.start, s.end))
        .collect();
    if words.is_empty() {
        words = estimate_words(text, duration);
    }
    Speech {
        audio: mp3,
        ext: "mp3",
        words,
        sentences,
        duration,
    }
}

/// Khoá API cho các nhà cung cấp giọng trả phí / cần key
#[derive(Clone, Default)]
pub struct Keys {
    pub google: String,
    pub eleven: String,
}

impl Keys {
    pub fn from(cfg: &crate::config::Config) -> Self {
        Self {
            google: cfg.secrets.google_tts_key.clone(),
            eleven: cfg.secrets.elevenlabs_key.clone(),
        }
    }
}

/// Đọc bằng nhà cung cấp hợp với tên giọng:
/// ElevenLabs "el:<id>", Google "vi-VN-Wavenet-D" / "vi-VN-Chirp3-HD-Charon", Edge "vi-VN-NamMinhNeural"
pub async fn speak_any(
    http: &reqwest::Client,
    keys: &Keys,
    text: &str,
    voice: &str,
    rate: &str,
    pitch: &str,
) -> Result<Speech> {
    if crate::bambu::is_bambu_voice(voice) {
        crate::bambu::speak(http, &[text.to_string()], voice, rate).await
    } else if crate::systts::is_sys_voice(voice) {
        crate::systts::speak(text, voice, rate).await
    } else if crate::eleven::is_eleven_voice(voice) {
        crate::eleven::speak(http, &keys.eleven, text, voice, rate).await
    } else if crate::google_tts::is_google_voice(voice) {
        crate::google_tts::speak(http, &keys.google, text, voice, rate).await
    } else {
        speak(text, voice, rate, pitch).await
    }
}

/// Đọc văn bản thành mp3 + mốc thời gian từng câu và từng từ (Edge TTS)
pub async fn speak(text: &str, voice: &str, rate: &str, pitch: &str) -> Result<Speech> {
    let mut parts = vec![];
    for part in chunks(text, 3000) {
        parts.push(speak_retry(&part, voice, rate, pitch, 10).await?);
    }
    Ok(join_parts(parts, text))
}

/// Giọng dự phòng cùng giới tính khi máy chủ Edge ngắt kết nối liên tục với giọng Việt:
/// giọng Bambu nếu đã tải về máy (`offline`), không thì giọng Edge đa ngôn ngữ (đọc được tiếng Việt)
pub fn fallback_voice(voice: &str, offline: bool) -> Option<&'static str> {
    match (voice, offline) {
        ("vi-VN-NamMinhNeural", true) => Some("bambu:vi_nam1_bac"),
        ("vi-VN-NamMinhNeural", false) => Some("en-US-BrianMultilingualNeural"),
        ("vi-VN-HoaiMyNeural", true) => Some("bambu:vi_nu2_bac"),
        ("vi-VN-HoaiMyNeural", false) => Some("en-US-AvaMultilingualNeural"),
        _ => None,
    }
}

/// Đọc cả kịch bản: thử 1 lần gọi cho cả bài (ít bị máy chủ giới hạn nhất);
/// lỗi liên tục thì đọc từng cảnh (đoạn ngắn) rồi ghép lại.
pub async fn speak_scenes(
    texts: &[String],
    voice: &str,
    rate: &str,
    pitch: &str,
) -> Result<Speech> {
    let full = texts.join(" ");
    if full.len() <= 3000 {
        match speak_retry(&full, voice, rate, pitch, 3).await {
            Ok(x) => return Ok(join_parts(vec![x], &full)),
            Err(_) => tracing::warn!("Đọc cả bài không được, chuyển sang đọc từng cảnh"),
        }
    }
    // có giọng dự phòng thì không cần chờ lâu
    let attempts = if fallback_voice(voice, false).is_some() {
        2
    } else {
        8
    };
    let mut parts = vec![];
    for (i, t) in texts.iter().enumerate() {
        if i > 0 {
            tokio::time::sleep(Duration::from_millis(600)).await;
        }
        tracing::info!("Giọng đọc cảnh {}/{}", i + 1, texts.len());
        for part in chunks(t, 3000) {
            parts.push(speak_retry(&part, voice, rate, pitch, attempts).await?);
        }
    }
    Ok(join_parts(parts, &full))
}

/// Chia khoảng [start, end] cho các từ trong `text` theo độ dài từng từ
pub fn spread(text: &str, start: f64, end: f64) -> Vec<Word> {
    let ws: Vec<&str> = text.split_whitespace().collect();
    let total: usize = ws.iter().map(|w| w.chars().count() + 2).sum();
    if total == 0 || end <= start {
        return vec![];
    }
    let mut t = start;
    ws.iter()
        .map(|w| {
            let d = (end - start) * (w.chars().count() + 2) as f64 / total as f64;
            let word = Word {
                text: w
                    .trim_matches(|c: char| c.is_ascii_punctuation() || "…“”‘’".contains(c))
                    .to_string(),
                start: t,
                end: t + d,
            };
            t += d;
            word
        })
        .filter(|w| !w.text.is_empty())
        .collect()
}

/// Không có mốc từ máy chủ → chia thời gian theo độ dài từng từ
pub fn estimate_words(text: &str, duration: f64) -> Vec<Word> {
    spread(text, duration * 0.03, duration * 0.97)
}

async fn speak_once(
    text: &str,
    voice: &str,
    rate: &str,
    pitch: &str,
) -> Result<(Vec<u8>, Vec<Word>)> {
    let conn_id = uuid::Uuid::new_v4().simple().to_string();
    let url = format!(
        "wss://speech.platform.bing.com/consumer/speech/synthesize/readaloud/edge/v1?TrustedClientToken={TOKEN}&ConnectionId={conn_id}&Sec-MS-GEC={}&Sec-MS-GEC-Version=2-{CHROMIUM}",
        sec_ms_gec()
    );
    let mut req = url.into_client_request()?;
    let h = req.headers_mut();
    h.insert("Pragma", HeaderValue::from_static("no-cache"));
    h.insert("Cache-Control", HeaderValue::from_static("no-cache"));
    h.insert(
        "Origin",
        HeaderValue::from_static("chrome-extension://jdiccldimpdaibmpdkjnbmckianbfold"),
    );
    h.insert(
        "Accept-Encoding",
        HeaderValue::from_static("gzip, deflate, br, zstd"),
    );
    h.insert(
        "Accept-Language",
        HeaderValue::from_static("en-US,en;q=0.9"),
    );
    h.insert("User-Agent", HeaderValue::from_str(&ua())?);
    let muid: String = (0..16)
        .map(|_| format!("{:02X}", rand::random::<u8>()))
        .collect();
    h.insert("Cookie", HeaderValue::from_str(&format!("muid={muid};"))?);

    let (mut ws, _) = match tokio::time::timeout(
        Duration::from_secs(20),
        tokio_tungstenite::connect_async(req),
    )
    .await
    {
        Err(_) => bail!("kết nối Edge TTS quá lâu"),
        Ok(Err(tokio_tungstenite::tungstenite::Error::Http(resp))) => {
            // 403 thường do giờ máy lệch → lấy giờ máy chủ để chỉnh rồi thử lại
            if let Some(date) = resp.headers().get("date").and_then(|d| d.to_str().ok()) {
                if let Ok(server) = chrono::DateTime::parse_from_rfc2822(date) {
                    SKEW.store(
                        server.timestamp() - chrono::Utc::now().timestamp(),
                        Ordering::Relaxed,
                    );
                }
            }
            bail!("Edge TTS từ chối kết nối: HTTP {}", resp.status());
        }
        Ok(Err(e)) => return Err(e).context("không kết nối được Edge TTS"),
        Ok(Ok(x)) => x,
    };

    let cfg = format!(
        "X-Timestamp:{}\r\nContent-Type:application/json; charset=utf-8\r\nPath:speech.config\r\n\r\n{}\r\n",
        js_date(),
        r#"{"context":{"synthesis":{"audio":{"metadataoptions":{"sentenceBoundaryEnabled":"true","wordBoundaryEnabled":"false"},"outputFormat":"audio-24khz-48kbitrate-mono-mp3"}}}}"#
    );
    ws.send(Message::Text(cfg.into())).await?;
    let ssml = format!(
        "<speak version='1.0' xmlns='http://www.w3.org/2001/10/synthesis' xml:lang='en-US'><voice name='{}'><prosody pitch='{}' rate='{}' volume='+0%'>{}</prosody></voice></speak>",
        full_voice_name(voice),
        xml_esc(pitch),
        xml_esc(rate),
        xml_esc(text)
    );
    let msg = format!(
        "X-RequestId:{}\r\nContent-Type:application/ssml+xml\r\nX-Timestamp:{}Z\r\nPath:ssml\r\n\r\n{ssml}",
        uuid::Uuid::new_v4().simple(),
        js_date()
    );
    ws.send(Message::Text(msg.into())).await?;

    let mut audio = vec![];
    let mut words = vec![];
    loop {
        let next = tokio::time::timeout(Duration::from_secs(30), ws.next())
            .await
            .map_err(|_| anyhow!("Edge TTS không trả lời"))?;
        let Some(msg) = next else { break };
        let msg = match msg {
            Ok(m) => m,
            Err(e) => {
                tracing::debug!(
                    "Edge TTS: lỗi sau {} byte âm thanh, {} từ",
                    audio.len(),
                    words.len()
                );
                return Err(e.into());
            }
        };
        match msg {
            Message::Text(t) => {
                let t = t.as_str();
                let (head, body) = t.split_once("\r\n\r\n").unwrap_or((t, ""));
                if head.contains("Path:turn.end") {
                    break;
                }
                if head.contains("Path:audio.metadata") {
                    let v: Value = serde_json::from_str(body).unwrap_or(Value::Null);
                    for m in v["Metadata"].as_array().into_iter().flatten() {
                        // mốc theo câu (ổn định hơn mốc theo từ): chia thời gian câu cho từng từ
                        if m["Type"] == "SentenceBoundary" || m["Type"] == "WordBoundary" {
                            let off = m["Data"]["Offset"].as_f64().unwrap_or(0.0) / 1e7;
                            let dur = m["Data"]["Duration"].as_f64().unwrap_or(0.0) / 1e7;
                            let txt = m["Data"]["text"]["Text"].as_str().unwrap_or("").to_string();
                            if !txt.trim().is_empty() {
                                words.push(Word {
                                    text: txt,
                                    start: off,
                                    end: off + dur,
                                });
                            }
                        }
                    }
                }
            }
            Message::Binary(b) => {
                if b.len() < 2 {
                    continue;
                }
                let hl = u16::from_be_bytes([b[0], b[1]]) as usize;
                if b.len() < 2 + hl {
                    continue;
                }
                let head = String::from_utf8_lossy(&b[2..2 + hl]);
                if head.contains("Path:audio") {
                    audio.extend_from_slice(&b[2 + hl..]);
                }
            }
            Message::Close(_) => break,
            _ => {}
        }
    }
    // đóng đúng chuẩn: gửi Close rồi chờ máy chủ đóng lại (đóng ngang hay bị chặn ở lần gọi sau)
    let _ = ws.close(None).await;
    let _ = tokio::time::timeout(Duration::from_secs(3), async {
        while let Some(Ok(_)) = ws.next().await {}
    })
    .await;
    if audio.is_empty() {
        bail!("Edge TTS không trả âm thanh (kiểm tra tên giọng)");
    }
    Ok((audio, words))
}

#[derive(Debug, Clone, Serialize)]
pub struct VoiceInfo {
    pub id: String,
    pub name: String,
    pub gender: String,
    pub locale: String,
}

/// Danh sách giọng Edge theo ngôn ngữ (ví dụ "vi", "en")
pub async fn voices(http: &reqwest::Client, locale_prefix: &str) -> Result<Vec<VoiceInfo>> {
    let url = format!(
        "https://speech.platform.bing.com/consumer/speech/synthesize/readaloud/voices/list?trustedclienttoken={TOKEN}&Sec-MS-GEC={}&Sec-MS-GEC-Version=2-{CHROMIUM}",
        sec_ms_gec()
    );
    let v: Value = http
        .get(url)
        .header("User-Agent", ua())
        .timeout(Duration::from_secs(20))
        .send()
        .await?
        .error_for_status()?
        .json()
        .await?;
    Ok(v.as_array()
        .into_iter()
        .flatten()
        .filter(|x| {
            x["Locale"]
                .as_str()
                .unwrap_or("")
                .to_lowercase()
                .starts_with(&locale_prefix.to_lowercase())
        })
        .map(|x| VoiceInfo {
            id: x["ShortName"].as_str().unwrap_or("").into(),
            name: x["FriendlyName"].as_str().unwrap_or("").into(),
            gender: x["Gender"].as_str().unwrap_or("").into(),
            locale: x["Locale"].as_str().unwrap_or("").into(),
        })
        .collect())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn voice_name_and_chunks() {
        assert_eq!(
            full_voice_name("vi-VN-HoaiMyNeural"),
            "Microsoft Server Speech Text to Speech Voice (vi-VN, HoaiMyNeural)"
        );
        let c = chunks("Câu một. Câu hai! Câu ba?", 12);
        assert_eq!(c, vec!["Câu một.", "Câu hai!", "Câu ba?"]);
        assert_eq!(sec_ms_gec().len(), 81);
    }

    #[test]
    fn vietnamese_voices_have_fallback() {
        assert_eq!(
            fallback_voice("vi-VN-NamMinhNeural", false),
            Some("en-US-BrianMultilingualNeural")
        );
        assert_eq!(
            fallback_voice("vi-VN-HoaiMyNeural", true),
            Some("bambu:vi_nu2_bac")
        );
        assert_eq!(fallback_voice("en-US-BrianMultilingualNeural", true), None);
    }

    #[test]
    fn estimate_spreads_words() {
        let w = estimate_words("Xin chào, các bạn!", 2.0);
        assert_eq!(w.len(), 4);
        assert_eq!(w[1].text, "chào");
        assert!(w[3].end <= 2.0 && w[0].start > 0.0);
    }
}
