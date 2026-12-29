//! ElevenLabs: giọng đọc rất tự nhiên (tiếng Việt, tiếng Anh và nhiều ngôn ngữ), có mốc thời gian từng ký tự.
//! Tên giọng trong app: "el:<voice_id>". Cần API key (gói free ~10.000 ký tự/tháng).
use crate::tts::{Speech, VoiceInfo, Word};
use anyhow::{anyhow, bail, Result};
use base64::Engine as _;
use serde_json::{json, Value};
use std::time::Duration;

pub fn is_eleven_voice(v: &str) -> bool {
    v.starts_with("el:")
}

/// "+10%" → tốc độ ElevenLabs (0.7–1.2)
fn speed(rate: &str) -> f64 {
    let n: f64 = rate.trim().trim_end_matches('%').parse().unwrap_or(0.0);
    (1.0 + n / 100.0).clamp(0.7, 1.2)
}

/// Gom ký tự + mốc thời gian thành từng câu
pub fn sentences_from_alignment(chars: &[String], starts: &[f64], ends: &[f64]) -> Vec<Word> {
    let mut out = vec![];
    let mut text = String::new();
    let mut s0: Option<f64> = None;
    let mut last_end = 0.0;
    for (i, c) in chars.iter().enumerate() {
        let (st, en) = (
            starts.get(i).copied().unwrap_or(last_end),
            ends.get(i).copied().unwrap_or(last_end),
        );
        if s0.is_none() && !c.trim().is_empty() {
            s0 = Some(st);
        }
        text.push_str(c);
        if !c.trim().is_empty() {
            last_end = en;
        }
        if matches!(c.as_str(), "." | "!" | "?" | "…") {
            if let Some(s) = s0.take() {
                out.push(Word {
                    text: text.trim().to_string(),
                    start: s,
                    end: last_end,
                });
            }
            text.clear();
        }
    }
    if let Some(s) = s0 {
        if !text.trim().is_empty() {
            out.push(Word {
                text: text.trim().to_string(),
                start: s,
                end: last_end,
            });
        }
    }
    out
}

pub async fn speak(
    http: &reqwest::Client,
    key: &str,
    text: &str,
    voice: &str,
    rate: &str,
) -> Result<Speech> {
    if key.trim().is_empty() {
        bail!("Giọng ElevenLabs cần API key (Cài đặt → Giọng đọc)");
    }
    let id = voice.trim_start_matches("el:");
    let body = json!({
        "text": text,
        "model_id": "eleven_multilingual_v2",
        "voice_settings": {"stability": 0.45, "similarity_boost": 0.8, "style": 0.15, "use_speaker_boost": true, "speed": speed(rate)}
    });
    let mut last = String::new();
    for attempt in 0..3 {
        let resp = http
            .post(format!(
                "https://api.elevenlabs.io/v1/text-to-speech/{id}/with-timestamps"
            ))
            .query(&[("output_format", "mp3_44100_128")])
            .header("xi-api-key", key)
            .json(&body)
            .timeout(Duration::from_secs(180))
            .send()
            .await?;
        let status = resp.status();
        let v: Value = resp.json().await.unwrap_or(Value::Null);
        if status.is_success() {
            let audio = base64::engine::general_purpose::STANDARD.decode(
                v["audio_base64"]
                    .as_str()
                    .ok_or_else(|| anyhow!("ElevenLabs không trả âm thanh"))?,
            )?;
            let al = &v["alignment"];
            let chars: Vec<String> = al["characters"]
                .as_array()
                .into_iter()
                .flatten()
                .map(|c| c.as_str().unwrap_or("").to_string())
                .collect();
            let f = |k: &str| -> Vec<f64> {
                al[k]
                    .as_array()
                    .into_iter()
                    .flatten()
                    .map(|x| x.as_f64().unwrap_or(0.0))
                    .collect()
            };
            let sents = sentences_from_alignment(
                &chars,
                &f("character_start_times_seconds"),
                &f("character_end_times_seconds"),
            );
            // mp3 128kbps: 16000 byte = 1 giây
            let duration = audio.len() as f64 / 16000.0;
            let words = sents
                .iter()
                .flat_map(|s| crate::tts::spread(&s.text, s.start, s.end))
                .collect();
            return Ok(Speech {
                audio,
                ext: "mp3",
                words,
                sentences: sents,
                duration,
            });
        }
        last = format!(
            "HTTP {status}: {}",
            v["detail"]["message"]
                .as_str()
                .or(v["detail"].as_str())
                .unwrap_or("")
        );
        if status.as_u16() == 429 || status.is_server_error() {
            tokio::time::sleep(Duration::from_secs(3 * (attempt + 1))).await;
            continue;
        }
        break;
    }
    bail!("ElevenLabs lỗi {last}")
}

pub async fn voices(http: &reqwest::Client, key: &str) -> Result<Vec<VoiceInfo>> {
    let v: Value = http
        .get("https://api.elevenlabs.io/v1/voices")
        .header("xi-api-key", key)
        .timeout(Duration::from_secs(20))
        .send()
        .await?
        .error_for_status()?
        .json()
        .await?;
    Ok(v["voices"]
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(|x| {
            Some(VoiceInfo {
                id: format!("el:{}", x["voice_id"].as_str()?),
                name: x["name"].as_str().unwrap_or("").to_string(),
                gender: if x["labels"]["gender"] == "female" {
                    "Female".into()
                } else {
                    "Male".into()
                },
                locale: "multi".into(),
            })
        })
        .collect())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn groups_characters_into_sentences() {
        let text = "Hi. Yes!";
        let chars: Vec<String> = text.chars().map(|c| c.to_string()).collect();
        let starts: Vec<f64> = (0..chars.len()).map(|i| i as f64 * 0.1).collect();
        let ends: Vec<f64> = starts.iter().map(|s| s + 0.1).collect();
        let s = sentences_from_alignment(&chars, &starts, &ends);
        assert_eq!(s.len(), 2);
        assert_eq!(s[0].text, "Hi.");
        assert_eq!(s[1].text, "Yes!");
        assert!((s[1].start - 0.4).abs() < 1e-9);
        assert!((speed("+10%") - 1.1).abs() < 1e-9);
    }
}
