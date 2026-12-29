//! Giọng có sẵn trong hệ điều hành (không cần mạng): macOS `say` (vd Linh tiếng Việt, Samantha tiếng Anh),
//! Windows System.Speech. Tên giọng trong app: "sys:<tên>". Chất lượng thấp hơn Edge/Google, dùng làm dự phòng.
use crate::tts::{Speech, VoiceInfo, Word};
use anyhow::{bail, Context, Result};

pub fn is_sys_voice(v: &str) -> bool {
    v.starts_with("sys:")
}

const SR: u32 = 24000;

/// Lấy phần PCM 16-bit từ file WAV (tìm chunk "data")
fn pcm_of(wav: &[u8]) -> &[u8] {
    let mut i = 12;
    while i + 8 <= wav.len() {
        let id = &wav[i..i + 4];
        let size = u32::from_le_bytes([wav[i + 4], wav[i + 5], wav[i + 6], wav[i + 7]]) as usize;
        if id == b"data" {
            return &wav[i + 8..(i + 8 + size).min(wav.len())];
        }
        i += 8 + size + (size & 1);
    }
    &[]
}

async fn synth(text: &str, voice: &str, rate: &str, out: &std::path::Path) -> Result<()> {
    let pct: f64 = rate.trim().trim_end_matches('%').parse().unwrap_or(0.0);
    if cfg!(target_os = "macos") {
        let wpm = (175.0 * (1.0 + pct / 100.0)).round() as u32;
        let st = tokio::process::Command::new("say")
            .args([
                "-v",
                voice,
                "-r",
                &wpm.to_string(),
                "--file-format=WAVE",
                &format!("--data-format=LEI16@{SR}"),
                "-o",
            ])
            .arg(out)
            .arg(text)
            .status()
            .await
            .context("không chạy được lệnh say")?;
        if !st.success() {
            bail!("say lỗi với giọng {voice}");
        }
    } else if cfg!(windows) {
        let r = (pct / 10.0).round().clamp(-10.0, 10.0) as i32;
        let esc = |s: &str| s.replace('\'', "''");
        let ps = format!(
            "Add-Type -AssemblyName System.Speech; $s=New-Object System.Speech.Synthesis.SpeechSynthesizer; $s.SelectVoice('{}'); $s.Rate={r}; \
             $f=New-Object System.Speech.AudioFormat.SpeechAudioFormatInfo({SR},[System.Speech.AudioFormat.AudioBitsPerSample]::Sixteen,[System.Speech.AudioFormat.AudioChannel]::Mono); \
             $s.SetOutputToWaveFile('{}',$f); $s.Speak('{}'); $s.Dispose()",
            esc(voice),
            esc(&out.to_string_lossy()),
            esc(text)
        );
        let mut cmd = tokio::process::Command::new("powershell");
        cmd.args(["-NoProfile", "-Command", &ps]);
        #[cfg(windows)]
        cmd.creation_flags(0x0800_0000);
        if !cmd.status().await?.success() {
            bail!("System.Speech lỗi với giọng {voice}");
        }
    } else {
        bail!("Giọng hệ thống chỉ hỗ trợ macOS / Windows");
    }
    Ok(())
}

pub async fn speak(text: &str, voice: &str, rate: &str) -> Result<Speech> {
    let name = voice.trim_start_matches("sys:");
    let tmp = std::env::temp_dir().join(format!("sp-sys-{}", std::process::id()));
    std::fs::create_dir_all(&tmp)?;
    let mut pcm: Vec<u8> = vec![];
    let mut sents: Vec<Word> = vec![];
    for (i, s) in crate::google_tts::sentences(text).iter().enumerate() {
        let f = tmp.join(format!("s{i}.wav"));
        synth(s, name, rate, &f).await?;
        let wav = std::fs::read(&f)?;
        let start = pcm.len() as f64 / (2.0 * SR as f64);
        pcm.extend_from_slice(pcm_of(&wav));
        // nghỉ 0.15s giữa các câu
        pcm.extend(std::iter::repeat_n(0u8, (SR as f64 * 0.15) as usize * 2));
        let end = pcm.len() as f64 / (2.0 * SR as f64) - 0.15;
        sents.push(Word {
            text: s.clone(),
            start,
            end: end.max(start + 0.1),
        });
    }
    let _ = std::fs::remove_dir_all(&tmp);
    let duration = pcm.len() as f64 / (2.0 * SR as f64);
    let words = sents
        .iter()
        .flat_map(|s| crate::tts::spread(&s.text, s.start, s.end))
        .collect();
    Ok(Speech {
        audio: crate::google_tts::wav_bytes(&pcm, SR),
        ext: "wav",
        words,
        sentences: sents,
        duration,
    })
}

/// Giọng hệ thống theo ngôn ngữ ("vi", "en")
pub async fn voices(locale: &str) -> Vec<VoiceInfo> {
    let lc = locale.to_lowercase().replace('-', "_");
    if cfg!(target_os = "macos") {
        let Ok(out) = tokio::process::Command::new("say")
            .args(["-v", "?"])
            .output()
            .await
        else {
            return vec![];
        };
        let mut seen = std::collections::HashSet::new();
        return String::from_utf8_lossy(&out.stdout)
            .lines()
            .filter_map(|l| {
                let (left, _) = l.split_once('#')?;
                let loc = left.split_whitespace().last()?.to_string();
                let name = left.trim_end().trim_end_matches(&loc).trim().to_string();
                (loc.to_lowercase().starts_with(&lc) && seen.insert(name.clone())).then(|| {
                    VoiceInfo {
                        id: format!("sys:{name}"),
                        name: name.clone(),
                        gender: if [
                            "Linh", "Samantha", "Ava", "Allison", "Susan", "Victoria", "Zoe",
                        ]
                        .iter()
                        .any(|f| name.starts_with(f))
                        {
                            "Female".into()
                        } else {
                            "Male".into()
                        },
                        locale: loc.replace('_', "-"),
                    }
                })
            })
            .collect();
    }
    vec![]
}
