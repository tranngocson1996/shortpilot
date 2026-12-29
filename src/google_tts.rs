//! Google Cloud Text-to-Speech: giọng tiếng Việt nam/nữ ổn định (Standard, Wavenet, Neural2).
//! Miễn phí 1 triệu ký tự/tháng (Wavenet/Neural2) — cần API key có bật Text-to-Speech API.
//! Dùng thẻ <mark> trong SSML để lấy mốc thời gian từng câu.
use crate::tts::{Speech, Word};
use anyhow::{anyhow, bail, Result};
use base64::Engine as _;
use serde_json::{json, Value};
use std::time::Duration;

/// Tên giọng kiểu Google ("vi-VN-Wavenet-D"), khác Edge ("vi-VN-NamMinhNeural")
pub fn is_google_voice(v: &str) -> bool {
    let parts: Vec<&str> = v.split('-').collect();
    parts.len() >= 4 && !v.ends_with("Neural")
}

fn xml_esc(s: &str) -> String {
    s.replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;")
}

/// Tách câu theo dấu . ! ? … (giữ dấu)
pub fn sentences(text: &str) -> Vec<String> {
    let mut out = vec![];
    let mut cur = String::new();
    for c in text.chars() {
        cur.push(c);
        if matches!(c, '.' | '!' | '?' | '…') && !cur.trim().is_empty() {
            out.push(cur.trim().to_string());
            cur.clear();
        }
    }
    if !cur.trim().is_empty() {
        out.push(cur.trim().to_string());
    }
    out
}

fn ssml(sents: &[String]) -> String {
    let mut s = String::from("<speak>");
    for (i, t) in sents.iter().enumerate() {
        s += &format!("<mark name=\"s{i}\"/>{} ", xml_esc(t));
    }
    s += &format!("<mark name=\"end\"/></speak>");
    s
}

/// "+10%" → 1.10
fn speaking_rate(rate: &str) -> f64 {
    let n: f64 = rate.trim().trim_end_matches('%').parse().unwrap_or(0.0);
    (1.0 + n / 100.0).clamp(0.25, 4.0)
}

/// Độ dài WAV PCM 16-bit mono
fn wav_duration(wav: &[u8], sample_rate: u32) -> f64 {
    let data = wav.len().saturating_sub(44);
    data as f64 / (2.0 * sample_rate as f64)
}

fn parse_marks(v: &Value, sents: &[String], duration: f64) -> Vec<Word> {
    let mut marks: Vec<(String, f64)> = v["timepoints"]
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(|t| {
            Some((
                t["markName"].as_str()?.to_string(),
                t["timeSeconds"].as_f64()?,
            ))
        })
        .collect();
    marks.sort_by(|a, b| a.1.partial_cmp(&b.1).unwrap_or(std::cmp::Ordering::Equal));
    let time_of = |name: &str| marks.iter().find(|(n, _)| n == name).map(|(_, t)| *t);
    let mut out = vec![];
    for (i, t) in sents.iter().enumerate() {
        let Some(start) = time_of(&format!("s{i}")) else {
            continue;
        };
        let end = time_of(&format!("s{}", i + 1))
            .or_else(|| time_of("end"))
            .unwrap_or(duration)
            .min(duration);
        out.push(Word {
            text: t.clone(),
            start,
            end: end.max(start + 0.05),
        });
    }
    out
}

const SR: u32 = 24000;

async fn synth(
    http: &reqwest::Client,
    key: &str,
    voice: &str,
    rate: &str,
    sents: &[String],
) -> Result<(Vec<u8>, Vec<Word>)> {
    let lang: String = voice.split('-').take(2).collect::<Vec<_>>().join("-");
    let body = json!({
        "input": {"ssml": ssml(sents)},
        "voice": {"languageCode": lang, "name": voice},
        "audioConfig": {"audioEncoding": "LINEAR16", "sampleRateHertz": SR, "speakingRate": speaking_rate(rate)},
        "enableTimePointing": ["SSML_MARK"]
    });
    let resp = http
        .post("https://texttospeech.googleapis.com/v1beta1/text:synthesize")
        .query(&[("key", key)])
        .json(&body)
        .timeout(Duration::from_secs(90))
        .send()
        .await?;
    let status = resp.status();
    let v: Value = resp.json().await.unwrap_or(Value::Null);
    if !status.is_success() {
        bail!(
            "Google TTS HTTP {status}: {}",
            v["error"]["message"].as_str().unwrap_or("")
        );
    }
    let audio = base64::engine::general_purpose::STANDARD.decode(
        v["audioContent"]
            .as_str()
            .ok_or_else(|| anyhow!("Google TTS không trả âm thanh"))?,
    )?;
    let dur = wav_duration(&audio, SR);
    Ok((audio.clone(), parse_marks(&v, sents, dur)))
}

/// Đọc văn bản (chia đoạn ≤ ~4000 byte vì giới hạn 5000 byte mỗi lần gọi), ghép WAV
/// Giọng Chirp 3 HD (gần giọng người thật) không hỗ trợ <mark> → đọc từng câu rồi ghép
async fn synth_plain(
    http: &reqwest::Client,
    key: &str,
    voice: &str,
    rate: &str,
    text: &str,
) -> Result<Vec<u8>> {
    let lang: String = voice.split('-').take(2).collect::<Vec<_>>().join("-");
    let mut with_rate = true;
    for _ in 0..3 {
        let mut audio = json!({"audioEncoding": "LINEAR16", "sampleRateHertz": SR});
        if with_rate {
            audio["speakingRate"] = json!(speaking_rate(rate));
        }
        let body = json!({"input": {"text": text}, "voice": {"languageCode": lang, "name": voice}, "audioConfig": audio});
        let resp = http
            .post("https://texttospeech.googleapis.com/v1/text:synthesize")
            .query(&[("key", key)])
            .json(&body)
            .timeout(Duration::from_secs(90))
            .send()
            .await?;
        let status = resp.status();
        let v: Value = resp.json().await.unwrap_or(Value::Null);
        if status.is_success() {
            let b64 = v["audioContent"]
                .as_str()
                .ok_or_else(|| anyhow!("Google TTS không trả âm thanh"))?;
            return Ok(base64::engine::general_purpose::STANDARD.decode(b64)?);
        }
        let msg = v["error"]["message"].as_str().unwrap_or("").to_string();
        if with_rate && msg.to_lowercase().contains("rate") {
            with_rate = false;
            continue;
        }
        if status.as_u16() == 429 || status.is_server_error() {
            tokio::time::sleep(Duration::from_secs(2)).await;
            continue;
        }
        bail!("Google TTS HTTP {status}: {msg}");
    }
    bail!("Google TTS lỗi nhiều lần")
}

async fn speak_chirp(
    http: &reqwest::Client,
    key: &str,
    text: &str,
    voice: &str,
    rate: &str,
) -> Result<Speech> {
    use futures::StreamExt;
    let sents = sentences(text);
    // đọc song song tối đa 4 câu, giữ đúng thứ tự
    type Fut = std::pin::Pin<Box<dyn std::future::Future<Output = Result<Vec<u8>>> + Send>>;
    let futs: Vec<Fut> = sents
        .iter()
        .map(|s| {
            let (http, key, voice, rate, s) = (
                http.clone(),
                key.to_string(),
                voice.to_string(),
                rate.to_string(),
                s.clone(),
            );
            Box::pin(async move { synth_plain(&http, &key, &voice, &rate, &s).await }) as Fut
        })
        .collect();
    let results: Vec<Result<Vec<u8>>> = futures::stream::iter(futs).buffered(4).collect().await;
    let mut pcm: Vec<u8> = vec![];
    let mut words_s: Vec<Word> = vec![];
    for (s, r) in sents.iter().zip(results) {
        let wav = r?;
        let start = pcm.len() as f64 / (2.0 * SR as f64);
        pcm.extend_from_slice(wav.get(44..).unwrap_or(&[]));
        let end = pcm.len() as f64 / (2.0 * SR as f64);
        words_s.push(Word {
            text: s.clone(),
            start: start + 0.05,
            end: (end - 0.05).max(start + 0.1),
        });
    }
    let duration = pcm.len() as f64 / (2.0 * SR as f64);
    let words = words_s
        .iter()
        .flat_map(|s| crate::tts::spread(&s.text, s.start, s.end))
        .collect();
    Ok(Speech {
        audio: wav_bytes(&pcm, SR),
        ext: "wav",
        words,
        sentences: words_s,
        duration,
    })
}

pub async fn speak(
    http: &reqwest::Client,
    key: &str,
    text: &str,
    voice: &str,
    rate: &str,
) -> Result<Speech> {
    if key.trim().is_empty() {
        bail!("Giọng {voice} là giọng Google: cần Google TTS API key (Cài đặt → Giọng đọc)");
    }
    if voice.contains("Chirp") {
        return speak_chirp(http, key, text, voice, rate).await;
    }
    let all = sentences(text);
    let mut groups: Vec<Vec<String>> = vec![vec![]];
    let mut size = 0;
    for s in all {
        if size + s.len() > 4000 && !groups.last().unwrap().is_empty() {
            groups.push(vec![]);
            size = 0;
        }
        size += s.len() + 24;
        groups.last_mut().unwrap().push(s);
    }
    let mut pcm: Vec<u8> = vec![];
    let mut sents: Vec<Word> = vec![];
    for g in groups.iter().filter(|g| !g.is_empty()) {
        let (wav, ss) = synth(http, key, voice, rate, g).await?;
        let offset = pcm.len() as f64 / (2.0 * SR as f64);
        sents.extend(ss.into_iter().map(|w| Word {
            text: w.text,
            start: w.start + offset,
            end: w.end + offset,
        }));
        pcm.extend_from_slice(wav.get(44..).unwrap_or(&[]));
    }
    let duration = pcm.len() as f64 / (2.0 * SR as f64);
    let words = sents
        .iter()
        .flat_map(|s| crate::tts::spread(&s.text, s.start, s.end))
        .collect();
    Ok(Speech {
        audio: wav_bytes(&pcm, SR),
        ext: "wav",
        words,
        sentences: sents,
        duration,
    })
}

/// Bọc PCM 16-bit mono thành file WAV
pub fn wav_bytes(pcm: &[u8], sr: u32) -> Vec<u8> {
    let mut w = Vec::with_capacity(pcm.len() + 44);
    w.extend(b"RIFF");
    w.extend(((36 + pcm.len()) as u32).to_le_bytes());
    w.extend(b"WAVEfmt ");
    w.extend(16u32.to_le_bytes());
    w.extend(1u16.to_le_bytes());
    w.extend(1u16.to_le_bytes());
    w.extend(sr.to_le_bytes());
    w.extend((sr * 2).to_le_bytes());
    w.extend(2u16.to_le_bytes());
    w.extend(16u16.to_le_bytes());
    w.extend(b"data");
    w.extend((pcm.len() as u32).to_le_bytes());
    w.extend_from_slice(pcm);
    w
}

/// Danh sách giọng Google theo ngôn ngữ (bỏ loại không hỗ trợ <mark>)
pub async fn voices(
    http: &reqwest::Client,
    key: &str,
    lang: &str,
) -> Result<Vec<crate::tts::VoiceInfo>> {
    let v: Value = http
        .get("https://texttospeech.googleapis.com/v1/voices")
        .query(&[("key", key), ("languageCode", lang)])
        .timeout(Duration::from_secs(20))
        .send()
        .await?
        .error_for_status()?
        .json()
        .await?;
    let mut out: Vec<crate::tts::VoiceInfo> = v["voices"]
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(|x| {
            let name = x["name"].as_str()?.to_string();
            let ok = ["Standard", "Wavenet", "Neural2", "Chirp3-HD", "Chirp-HD"]
                .iter()
                .any(|k| name.contains(k));
            ok.then(|| crate::tts::VoiceInfo {
                gender: if x["ssmlGender"] == "FEMALE" {
                    "Female".into()
                } else {
                    "Male".into()
                },
                locale: x["languageCodes"][0].as_str().unwrap_or(lang).to_string(),
                name: name.clone(),
                id: name,
            })
        })
        .collect();
    out.sort_by(|a, b| a.id.cmp(&b.id));
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn detects_provider_and_parses_marks() {
        assert!(is_google_voice("vi-VN-Wavenet-D"));
        assert!(!is_google_voice("vi-VN-NamMinhNeural"));
        let s = sentences("Câu một. Câu hai? Hết");
        assert_eq!(s, vec!["Câu một.", "Câu hai?", "Hết"]);
        assert!(ssml(&s).contains("<mark name=\"s1\"/>Câu hai?"));
        let v = json!({"timepoints": [{"markName": "s0", "timeSeconds": 0.1}, {"markName": "s1", "timeSeconds": 1.5}, {"markName": "s2", "timeSeconds": 2.8}, {"markName": "end", "timeSeconds": 3.4}]});
        let w = parse_marks(&v, &s, 3.6);
        assert_eq!(w.len(), 3);
        assert_eq!((w[1].start, w[1].end), (1.5, 2.8));
        assert_eq!(w[2].end, 3.4);
        assert!((speaking_rate("+10%") - 1.1).abs() < 1e-9);
        assert_eq!(wav_bytes(&[0u8; 48000], 24000).len(), 48044);
    }
}
