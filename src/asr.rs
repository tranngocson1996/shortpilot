//! Nhận dạng giọng nói trên máy bằng TinyASR (Telegram, Apache-2.0, chạy CPU, không cần mạng sau khi tải gói).
//! Dùng để:
//! - căn phụ đề chính xác từng chữ: nghe lại giọng đọc vừa tạo, lấy mốc thời gian thật của từng từ rồi khớp với kịch bản
//!   (chữ hiển thị vẫn đúng chính tả của kịch bản, chỉ lấy thời gian từ máy nghe);
//! - đổi tin nhắn thoại Telegram thành chữ (nói chủ đề cho bot thay vì gõ).
//!
//! Gói ngôn ngữ tải lần đầu từ huggingface.co/TelegramMessenger/TinyASR (~37 MB mỗi gói + VAD 2 MB).
use crate::tts::Word;
use anyhow::{bail, Context, Result};
use std::collections::HashMap;
use std::io::Read;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, OnceLock};

const BASE: &str = "https://huggingface.co/TelegramMessenger/TinyASR/resolve/main/models";

/// Gói chứa ngôn ngữ (gói tiếng Anh dùng chung với es/it/pt)
fn pack(lang: &str) -> &'static str {
    match lang {
        "en" => "en-es-it-pt.tzf",
        _ => "vi.tzf",
    }
}

fn dir(data_dir: &Path) -> PathBuf {
    data_dir.join("models").join("tinyasr")
}

/// Tải + giải nén 1 file (bỏ qua nếu đã có)
async fn fetch(http: &reqwest::Client, data_dir: &Path, name: &str) -> Result<PathBuf> {
    let d = dir(data_dir);
    let out = d.join(name);
    if std::fs::metadata(&out).is_ok_and(|m| m.len() > 1000) {
        return Ok(out);
    }
    std::fs::create_dir_all(&d)?;
    tracing::info!("TinyASR: tải {name} (lần đầu)…");
    let r = http
        .get(format!("{BASE}/{name}.gz"))
        .timeout(std::time::Duration::from_secs(600))
        .send()
        .await?;
    if !r.status().is_success() {
        bail!("không tải được {name} (HTTP {})", r.status());
    }
    let gz = r.bytes().await?;
    let mut raw = vec![];
    flate2::read::GzDecoder::new(&gz[..])
        .read_to_end(&mut raw)
        .with_context(|| format!("giải nén {name} lỗi"))?;
    let tmp = d.join(format!("{name}.part"));
    std::fs::write(&tmp, &raw)?;
    std::fs::rename(&tmp, &out)?;
    Ok(out)
}

/// Mô hình đã nạp (giữ trong bộ nhớ, ~120 MB mỗi gói)
fn cache() -> &'static Mutex<HashMap<String, Arc<tinyasr::Models>>> {
    static C: OnceLock<Mutex<HashMap<String, Arc<tinyasr::Models>>>> = OnceLock::new();
    C.get_or_init(|| Mutex::new(HashMap::new()))
}

async fn models(
    http: &reqwest::Client,
    data_dir: &Path,
    lang: &str,
) -> Result<Arc<tinyasr::Models>> {
    let p = pack(lang);
    if let Some(m) = cache().lock().unwrap().get(p) {
        return Ok(m.clone());
    }
    let asr = fetch(http, data_dir, p).await?;
    let vad = fetch(http, data_dir, "silero_vad.onnx").await?;
    let m = tokio::task::spawn_blocking(move || -> Result<tinyasr::Models> {
        let a = std::fs::read(&asr)?;
        let v = std::fs::read(&vad)?;
        let mut m = tinyasr::Models::load(tinyasr::Files { asr: &a, vad: &v })
            .map_err(|e| anyhow::anyhow!("nạp TinyASR lỗi: {e}"))?;
        m.set_threads(
            std::thread::available_parallelism()
                .map(|n| n.get().min(4))
                .unwrap_or(2),
        );
        Ok(m)
    })
    .await??;
    let m = Arc::new(m);
    cache().lock().unwrap().insert(p.to_string(), m.clone());
    Ok(m)
}

/// Đọc file âm thanh bất kỳ → PCM 16 kHz mono f32 (qua ffmpeg)
async fn pcm16k(ff: &crate::ffmpeg::Ff, audio: &Path) -> Result<Vec<f32>> {
    let tmp = std::env::temp_dir().join(format!("sp-asr-{}.f32", uuid::Uuid::new_v4().simple()));
    let args: Vec<String> = [
        "-y",
        "-i",
        &audio.to_string_lossy(),
        "-ac",
        "1",
        "-ar",
        "16000",
        "-f",
        "f32le",
        &tmp.to_string_lossy(),
    ]
    .iter()
    .map(|s| s.to_string())
    .collect();
    ff.run(&args)
        .await
        .context("không đọc được file âm thanh")?;
    let raw = std::fs::read(&tmp)?;
    let _ = std::fs::remove_file(&tmp);
    Ok(raw
        .chunks_exact(4)
        .map(|b| f32::from_le_bytes([b[0], b[1], b[2], b[3]]))
        .collect())
}

/// Nghe file âm thanh → các từ kèm mốc thời gian (giây)
pub async fn transcribe(
    http: &reqwest::Client,
    data_dir: &Path,
    ff: &crate::ffmpeg::Ff,
    audio: &Path,
    lang: &str,
) -> Result<Vec<Word>> {
    let m = models(http, data_dir, lang).await?;
    let pcm = pcm16k(ff, audio).await?;
    let lang = lang.to_string();
    let words = tokio::task::spawn_blocking(move || {
        let langs = [lang.as_str()];
        tinyasr::Transcription::new(&m, &pcm, &langs, tinyasr::DEFAULT_BEAM)
            .flatten()
            .map(|w| Word {
                text: w.text,
                start: w.start as f64,
                end: w.end as f64,
            })
            .collect::<Vec<_>>()
    })
    .await?;
    Ok(words)
}

/// Ngôn ngữ để nghe lại theo mã giọng (không rõ thì đoán theo chữ có dấu tiếng Việt)
pub fn lang_of(voice: &str, text: &str) -> &'static str {
    if voice.starts_with("vi-") || voice.starts_with("bambu:") {
        "vi"
    } else if voice.starts_with("en-") {
        "en"
    } else if text.chars().any(|c| {
        matches!(c, 'ă' | 'â' | 'đ' | 'ê' | 'ô' | 'ơ' | 'ư' | 'Đ')
            || ('\u{1EA0}'..='\u{1EF9}').contains(&c)
    }) {
        "vi"
    } else {
        "en"
    }
}

/// Chuỗi đã bỏ dấu câu, chữ thường, để so khớp
fn norm(s: &str) -> String {
    s.chars()
        .filter(|c| c.is_alphanumeric())
        .flat_map(char::to_lowercase)
        .collect()
}

/// Mức giống nhau 0..1 của 2 từ (tỉ lệ ký tự chung theo vị trí đầu/cuối), đủ để nhận "docker"≈"đốc" thì không, nhưng
/// "ai"≈"ai", "github"≈"github" chắc chắn
fn sim(a: &str, b: &str) -> f64 {
    if a == b {
        return 1.0;
    }
    if a.is_empty() || b.is_empty() {
        return 0.0;
    }
    let (a, b): (Vec<char>, Vec<char>) = (a.chars().collect(), b.chars().collect());
    // khoảng cách Levenshtein
    let mut prev: Vec<usize> = (0..=b.len()).collect();
    for i in 1..=a.len() {
        let mut cur = vec![i; b.len() + 1];
        for j in 1..=b.len() {
            let c = usize::from(a[i - 1] != b[j - 1]);
            cur[j] = (prev[j] + 1).min(cur[j - 1] + 1).min(prev[j - 1] + c);
        }
        prev = cur;
    }
    1.0 - prev[b.len()] as f64 / a.len().max(b.len()) as f64
}

/// Khớp các từ của kịch bản với các từ máy nghe được (quy hoạch động, giữ đúng thứ tự),
/// lấy mốc thời gian cho từng từ của kịch bản. Trả None nếu khớp quá ít (máy nghe sai nhiều, giữ cách cũ).
pub fn align(script_text: &str, heard: &[Word], duration: f64) -> Option<Vec<Word>> {
    let toks: Vec<&str> = script_text.split_whitespace().collect();
    if toks.is_empty() || heard.is_empty() {
        return None;
    }
    let a: Vec<String> = toks.iter().map(|t| norm(t)).collect();
    let b: Vec<String> = heard.iter().map(|w| norm(&w.text)).collect();
    let (n, m) = (a.len(), b.len());
    // chi phí: bỏ 1 từ = 1, ghép 2 từ = 1 - giống nhau (ghép từ khác hẳn vẫn rẻ hơn bỏ cả 2)
    let mut d = vec![vec![0f64; m + 1]; n + 1];
    let mut bt = vec![vec![0u8; m + 1]; n + 1]; // 0 ghép, 1 bỏ từ kịch bản, 2 bỏ từ nghe
    for i in 1..=n {
        d[i][0] = i as f64;
        bt[i][0] = 1;
    }
    for j in 1..=m {
        d[0][j] = j as f64;
        bt[0][j] = 2;
    }
    for i in 1..=n {
        for j in 1..=m {
            let s = sim(&a[i - 1], &b[j - 1]);
            let pair = d[i - 1][j - 1] + 1.6 * (1.0 - s);
            let del = d[i - 1][j] + 1.0;
            let ins = d[i][j - 1] + 1.0;
            (d[i][j], bt[i][j]) = if pair <= del && pair <= ins {
                (pair, 0)
            } else if del <= ins {
                (del, 1)
            } else {
                (ins, 2)
            };
        }
    }
    // lần ngược: từ kịch bản i ↔ từ nghe j
    let mut map: Vec<Option<usize>> = vec![None; n];
    let mut exact = 0usize;
    let (mut i, mut j) = (n, m);
    while i > 0 || j > 0 {
        match bt[i][j] {
            0 if i > 0 && j > 0 => {
                map[i - 1] = Some(j - 1);
                if sim(&a[i - 1], &b[j - 1]) >= 0.75 {
                    exact += 1;
                }
                i -= 1;
                j -= 1;
            }
            1 if i > 0 => i -= 1,
            _ => j -= 1,
        }
    }
    if (exact as f64) < 0.5 * n as f64 {
        return None;
    }
    // từ không khớp: chia đều trong khoảng giữa 2 từ khớp kề bên
    let mut out: Vec<Word> = Vec::with_capacity(n);
    let mut k = 0;
    let mut prev_j: Option<usize> = None;
    while k < n {
        if let Some(j) = map[k] {
            // từ đọc khác chữ viết ("40" → "bốn mươi"): bắt đầu từ chữ nghe đầu tiên chưa khớp ngay trước nó
            let first = prev_j.map(|p| p + 1).unwrap_or(0);
            let start = if j > first && sim(&a[k], &b[j]) < 0.75 {
                heard[first].start
            } else {
                heard[j].start
            };
            out.push(Word {
                text: toks[k].to_string(),
                start,
                end: heard[j].end.max(start + 0.05),
            });
            prev_j = Some(j);
            k += 1;
            continue;
        }
        let s = k;
        while k < n && map[k].is_none() {
            k += 1;
        }
        let t0 = out.last().map(|w| w.end).unwrap_or(0.0);
        let t1 = if k < n {
            heard[map[k].unwrap()].start
        } else {
            duration.max(t0 + 0.1)
        };
        let step = ((t1 - t0) / (k - s) as f64).max(0.05);
        for (q, tok) in toks[s..k].iter().enumerate() {
            let st = t0 + step * q as f64;
            out.push(Word {
                text: tok.to_string(),
                start: st,
                end: st + step,
            });
        }
    }
    // mốc phải tăng dần
    for q in 1..out.len() {
        if out[q].start < out[q - 1].start {
            out[q].start = out[q - 1].start;
        }
        if out[q].end < out[q].start {
            out[q].end = out[q].start + 0.05;
        }
    }
    Some(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn w(t: &str, s: f64) -> Word {
        Word {
            text: t.into(),
            start: s,
            end: s + 0.3,
        }
    }

    #[test]
    fn aligns_with_typos_and_missing_words() {
        let heard = vec![
            w("Docker", 0.0),
            w("là", 0.4),
            w("gì", 0.7),
            w("nó", 1.2),
            w("đóng", 1.5),
            w("gói", 1.8),
            w("ứng", 2.1),
            w("dụng", 2.4),
        ];
        let out = align("Docker là gì? Nó đóng gói cả ứng dụng.", &heard, 3.0).unwrap();
        let texts: Vec<&str> = out.iter().map(|x| x.text.as_str()).collect();
        assert_eq!(
            texts,
            vec!["Docker", "là", "gì?", "Nó", "đóng", "gói", "cả", "ứng", "dụng."]
        );
        assert_eq!(out[3].start, 1.2);
        // "cả" không nghe thấy: nằm giữa "gói" (kết thúc 2.1) và "ứng" (2.1)
        assert!(out[6].start >= 2.0 && out[6].start <= 2.1);
        assert!(out.windows(2).all(|p| p[1].start >= p[0].start));
    }

    #[test]
    fn number_read_as_words_starts_at_first_word() {
        let heard = vec![
            w("trong", 0.0),
            w("bốn", 0.4),
            w("mươi", 0.7),
            w("giây", 1.0),
        ];
        let out = align("trong 40 giây", &heard, 1.5).unwrap();
        assert_eq!(out[1].text, "40");
        assert_eq!(out[1].start, 0.4);
    }

    #[test]
    fn rejects_unrelated_audio() {
        let heard = vec![w("xin", 0.0), w("chào", 0.3), w("các", 0.6), w("bạn", 0.9)];
        assert!(align(
            "Kubernetes điều phối container trên nhiều máy chủ",
            &heard,
            2.0
        )
        .is_none());
    }

    #[test]
    fn similarity() {
        assert_eq!(sim("ai", "ai"), 1.0);
        assert!(sim("github", "githup") > 0.8);
        assert!(sim("docker", "xin") < 0.3);
    }
}
