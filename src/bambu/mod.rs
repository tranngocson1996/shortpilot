//! Giọng đọc tiếng Việt chạy ngay trên máy (mô hình Bambu Breeze, không cần mạng sau khi tải).
//! Tên giọng trong app: "bambu:<mã>". Mô hình tự tải lần đầu dùng (~390 MB).
pub mod engine;
pub mod text;

use crate::tts::{Speech, VoiceInfo, Word};
use anyhow::{bail, Context, Result};
use sha2::{Digest, Sha256};
use std::io::Write;
use std::path::{Path, PathBuf};
use std::sync::OnceLock;
use std::time::Duration;

/// Mã, tên, giới tính, miền; thứ tự trùng với voices.bin (mỗi giọng 256 số f32)
const VOICES: [(&str, &str, &str, &str); 10] = [
    ("vi_nu2_bac", "An Nhiên", "Female", "Bắc"),
    ("vi_nam1_bac", "Nhật Minh", "Male", "Bắc"),
    ("vi_nam10_bac", "Hoàng Long", "Male", "Bắc"),
    ("vi_nu1_bac", "Bảo Ngọc", "Female", "Bắc"),
    ("vi_nu4_bac", "Khánh Linh", "Female", "Bắc"),
    ("vi_nu6_nam", "Tường Vy", "Female", "Nam"),
    ("vi_nam2_bac", "Gia Huy", "Male", "Bắc"),
    ("vi_nam4_bac", "Thanh Phong", "Male", "Bắc"),
    ("vi_nam7_nam", "Anh Khoa", "Male", "Nam"),
    ("vi_nam8_nam", "Tuấn Kiệt", "Male", "Nam"),
];
const STYLES: &[u8] = include_bytes!("voices.bin");
const STYLE_BYTES: usize = 256 * 4;

struct Asset {
    name: &'static str,
    url: &'static str,
    size: u64,
    sha256: &'static str,
}

/// Ghim đúng phiên bản đã đối chiếu, kiểm tra SHA-256 trước khi dùng
const BERT: Asset = Asset {
    name: "bambu_bert.onnx",
    url: "https://huggingface.co/Achilles822/bambu-breeze/resolve/53ef1c1b81d01ba277741dbb8bfc3ab4ab722548/onnx/bambu_bert.onnx",
    size: 23_083_902,
    sha256: "3ff4915c23214f70a25fdf16f0f14ea0c0f2049510ea9cda80788dcf68f4d009",
};
const SYNTH: Asset = Asset {
    name: "bambu_synth.onnx",
    url: "https://huggingface.co/Achilles822/bambu-breeze/resolve/53ef1c1b81d01ba277741dbb8bfc3ab4ab722548/onnx/bambu_synth.onnx",
    size: 302_127_276,
    sha256: "5150e76b5edaa0f5971c63276b802137078302e81c31f65ee3e88e09c132e09c",
};
const DICT: Asset = Asset {
    name: "sea_g2p.bin",
    url: "https://raw.githubusercontent.com/pnnbao97/sea-g2p/2bc1c28968e50f03dd9ce937c0069800306cddef/python/sea_g2p/sea_g2p.bin",
    size: 62_829_820,
    sha256: "4346e690d0711ebc5231e7a42c5c88aaf6e40377e894b4617c018fd81c6f4096",
};
const ASSETS: [&Asset; 3] = [&BERT, &SYNTH, &DICT];

pub fn is_bambu_voice(v: &str) -> bool {
    v.starts_with("bambu:")
}

pub fn voices() -> Vec<VoiceInfo> {
    VOICES
        .iter()
        .map(|(id, name, gender, region)| VoiceInfo {
            id: format!("bambu:{id}"),
            name: format!("{name} (miền {region})"),
            gender: gender.to_string(),
            locale: "vi-VN".into(),
        })
        .collect()
}

fn dir() -> PathBuf {
    crate::default_data_dir().join("voices").join("bambu")
}

fn present(dir: &Path, a: &Asset) -> bool {
    std::fs::metadata(dir.join(a.name)).is_ok_and(|m| m.len() == a.size)
}

/// Đã tải đủ mô hình chưa
pub fn installed() -> bool {
    let d = dir();
    ASSETS.iter().all(|a| present(&d, a))
}

async fn download(http: &reqwest::Client, dir: &Path, a: &Asset) -> Result<()> {
    let part = dir.join(format!("{}.part", a.name));
    let mut resp = http
        .get(a.url)
        .timeout(Duration::from_secs(3600))
        .send()
        .await?
        .error_for_status()?;
    let mut f = std::fs::File::create(&part)?;
    let mut hash = Sha256::new();
    let (mut got, mut next_log) = (0u64, 0u64);
    while let Some(chunk) = resp.chunk().await? {
        f.write_all(&chunk)?;
        hash.update(&chunk);
        got += chunk.len() as u64;
        if got >= next_log {
            tracing::info!(
                "Tải giọng Bambu ({}): {} / {} MB",
                a.name,
                got / 1_048_576,
                a.size / 1_048_576
            );
            next_log += 30 * 1_048_576;
        }
    }
    f.sync_all()?;
    drop(f);
    let sum: String = hash.finalize().iter().map(|b| format!("{b:02x}")).collect();
    if sum != a.sha256 {
        let _ = std::fs::remove_file(&part);
        bail!("file {} tải về không đúng (sai mã kiểm tra)", a.name);
    }
    std::fs::rename(&part, dir.join(a.name))?;
    Ok(())
}

/// Có đủ file mô hình; thiếu thì tải (mỗi lúc chỉ 1 lượt tải)
async fn ensure(http: &reqwest::Client) -> Result<PathBuf> {
    static LOCK: tokio::sync::Mutex<()> = tokio::sync::Mutex::const_new(());
    let _one = LOCK.lock().await;
    let d = dir();
    std::fs::create_dir_all(&d)?;
    for a in ASSETS {
        if present(&d, a) {
            continue;
        }
        tracing::info!("Chưa có giọng Bambu trên máy, đang tải (~390 MB, chỉ tải 1 lần)…");
        let mut tries = 0;
        while let Err(e) = download(http, &d, a).await {
            tries += 1;
            if tries >= 3 {
                return Err(e).context("không tải được giọng Bambu, kiểm tra mạng rồi thử lại");
            }
            tracing::warn!("Tải giọng Bambu lỗi, thử lại: {e:#}");
            tokio::time::sleep(Duration::from_secs(3)).await;
        }
    }
    Ok(d)
}

fn style(voice: &str) -> Result<Vec<f32>> {
    let id = voice.trim_start_matches("bambu:");
    let i = VOICES
        .iter()
        .position(|v| v.0 == id)
        .with_context(|| format!("không có giọng Bambu \"{id}\""))?;
    Ok(STYLES[i * STYLE_BYTES..(i + 1) * STYLE_BYTES]
        .chunks_exact(4)
        .map(|b| f32::from_le_bytes([b[0], b[1], b[2], b[3]]))
        .collect())
}

/// "+10%" → 1.1
fn speed(rate: &str) -> f32 {
    let pct: f32 = rate.trim().trim_end_matches('%').parse().unwrap_or(0.0);
    (1.0 + pct / 100.0).clamp(0.5, 2.0)
}

/// Đọc các cảnh liền nhau thành 1 file wav, kèm mốc câu và mốc từ
pub async fn speak(
    http: &reqwest::Client,
    texts: &[String],
    voice: &str,
    rate: &str,
) -> Result<Speech> {
    let style = style(voice)?;
    let d = ensure(http).await?;
    let (texts, speed) = (texts.to_vec(), speed(rate));
    let sp = tokio::task::spawn_blocking(move || -> Result<engine::Spoken> {
        // từ điển phát âm mở 1 lần; mô hình thì mở lúc đọc rồi trả lại RAM (nạp ~1 giây)
        static FRONT: OnceLock<text::Front> = OnceLock::new();
        static BUSY: std::sync::Mutex<()> = std::sync::Mutex::new(());
        let _one = BUSY.lock().unwrap_or_else(|e| e.into_inner());
        let front = match FRONT.get() {
            Some(f) => f,
            None => {
                let f = text::Front::new(&d.join(DICT.name).to_string_lossy())
                    .context("không mở được từ điển phát âm")?;
                FRONT.get_or_init(|| f)
            }
        };
        engine::Engine::open(&d.join(BERT.name), &d.join(SYNTH.name))?
            .speak(front, &texts, &style, speed)
    })
    .await??;
    let pcm: Vec<u8> = sp
        .wav
        .iter()
        .flat_map(|v| ((v.clamp(-1.0, 1.0) * 32767.0) as i16).to_le_bytes())
        .collect();
    Ok(Speech {
        duration: sp.wav.len() as f64 / engine::SR as f64,
        audio: crate::google_tts::wav_bytes(&pcm, engine::SR as u32),
        ext: "wav",
        words: sp
            .phrases
            .iter()
            .flat_map(|p| crate::tts::spread(&p.text, p.start, p.end))
            .collect(),
        sentences: sp
            .sentences
            .into_iter()
            .map(|s| Word {
                text: s.text,
                start: s.start,
                end: s.end,
            })
            .collect(),
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn styles_match_voice_list() {
        assert_eq!(STYLES.len(), VOICES.len() * STYLE_BYTES);
        for v in voices() {
            assert!(is_bambu_voice(&v.id));
            assert!(style(&v.id).unwrap().iter().all(|x| x.is_finite()));
        }
        assert!(style("bambu:khong_co").is_err());
        assert_eq!(speed("+10%"), 1.1);
        assert_eq!(speed(""), 1.0);
    }
}
