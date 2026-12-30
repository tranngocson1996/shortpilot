//! Chạy mô hình Bambu Breeze (2 mạng ONNX nối nhau, CPU) và ghép các câu thành một bài đọc.
use super::text::{self, Front, GAP_SENTENCE};
use anyhow::{anyhow, bail, Result};
use ort::{environment::Environment, session::Session, value::Tensor};
use std::path::Path;
use std::sync::OnceLock;

pub const SR: usize = 24_000;

/// Đoạn chữ và mốc thời gian (giây)
#[derive(Debug, Clone)]
pub struct Span {
    pub text: String,
    pub start: f64,
    pub end: f64,
}

pub struct Spoken {
    pub wav: Vec<f32>,
    /// mốc từng câu
    pub sentences: Vec<Span>,
    /// mốc từng vế (tách ở dấu câu), dùng để rải mốc từng từ cho phụ đề
    pub phrases: Vec<Span>,
}

pub struct Engine {
    bert: Session,
    synth: Session,
}

fn oe(e: impl std::fmt::Display) -> anyhow::Error {
    anyhow!("mô hình giọng Bambu: {e}")
}

fn open(p: &Path) -> Result<Session> {
    let threads = std::thread::available_parallelism()
        .map_or(2, |n| n.get() / 2)
        .clamp(1, 8);
    // môi trường chạy dùng chung cho cả app, không gửi số liệu về Microsoft
    static ENV: OnceLock<Environment> = OnceLock::new();
    let env = match ENV.get() {
        Some(e) => e,
        None => {
            let e = ort::init().with_telemetry(false).build().map_err(oe)?;
            ENV.get_or_init(|| e)
        }
    };
    Session::builder(env)
        .map_err(oe)?
        .with_intra_threads(threads)
        .map_err(oe)?
        .with_intra_op_spinning(false)
        .map_err(oe)?
        .commit_from_file(p)
        .map_err(oe)
}

impl Engine {
    pub fn open(bert: &Path, synth: &Path) -> Result<Self> {
        Ok(Self {
            bert: open(bert)?,
            synth: open(synth)?,
        })
    }

    /// Đọc 1 đoạn mã âm → (sóng âm, độ dài từng mã kể cả mã 0 hai đầu)
    pub fn run(&mut self, ids: &[i64], style: &[f32], speed: f32) -> Result<(Vec<f32>, Vec<i64>)> {
        let mut x = vec![0i64];
        x.extend_from_slice(ids);
        x.push(0);
        let n = x.len();
        let tokens = || Tensor::from_array(([1usize, n], x.clone())).map_err(oe);
        let bd = {
            let out = self
                .bert
                .run(ort::inputs!["input_ids" => tokens()?])
                .map_err(oe)?;
            let (_, d) = out[0].try_extract_tensor::<f32>().map_err(oe)?;
            d.to_vec()
        };
        let dim = bd.len() / n;
        let out = self
            .synth
            .run(ort::inputs![
                "input_ids" => tokens()?,
                "bd" => Tensor::from_array(([1usize, n, dim], bd)).map_err(oe)?,
                "style" => Tensor::from_array(([1usize, style.len()], style.to_vec())).map_err(oe)?,
                "speed" => Tensor::from_array(([1usize], vec![speed])).map_err(oe)?,
            ])
            .map_err(oe)?;
        let (_, wav) = out["wav"].try_extract_tensor::<f32>().map_err(oe)?;
        let (_, frames) = out["frames"].try_extract_tensor::<i64>().map_err(oe)?;
        Ok((wav.to_vec(), frames[..n.min(frames.len())].to_vec()))
    }

    /// Đọc nhiều cảnh liền nhau; câu không bao giờ bị ghép qua ranh giới cảnh
    pub fn speak(
        &mut self,
        front: &Front,
        texts: &[String],
        style: &[f32],
        speed: f32,
    ) -> Result<Spoken> {
        let mut out = Spoken {
            wav: vec![],
            sentences: vec![],
            phrases: vec![],
        };
        // (im lặng cuối đoạn trước, khoảng nghỉ cần có)
        let mut prev: Option<(usize, f64)> = None;
        for t in texts {
            let mut parts = text::split(t);
            if let Some(l) = parts.last_mut() {
                l.1 = GAP_SENTENCE;
            }
            for (chunk, gap) in parts {
                for (piece, ids) in pieces(front, &chunk) {
                    let (wav, frames) = self.run(&ids, style, speed)?;
                    if wav.iter().any(|v| !v.is_finite()) || frames.iter().sum::<i64>() <= 0 {
                        bail!("mô hình giọng Bambu trả âm thanh hỏng ở câu: {piece}");
                    }
                    let ends = token_ends(&frames, wav.len());
                    let wav = clean_edges(wav, &ends, &ids);
                    let (lead, tail) = edge_silence(&wav);
                    if let Some((before, want)) = prev {
                        let pad = ((want * SR as f64) as usize).saturating_sub(before + lead);
                        out.wav.extend(std::iter::repeat_n(0.0, pad));
                    }
                    let base = out.wav.len() as f64 / SR as f64;
                    let ph = phrases(&piece, &ids, &ends, base);
                    out.sentences.extend(sentences(&ph));
                    out.phrases.extend(ph);
                    out.wav.extend(wav);
                    prev = Some((tail, gap));
                }
            }
        }
        // chừa khoảng lặng cuối để đoạn sau nối vào không bị dính
        if let Some((tail, _)) = prev {
            let pad = (SR * 2 / 5).saturating_sub(tail);
            out.wav.extend(std::iter::repeat_n(0.0, pad));
        }
        if out.sentences.is_empty() {
            bail!("không có chữ nào đọc được");
        }
        Ok(out)
    }
}

/// Mô hình nhận tối đa 510 mã mỗi lượt: đoạn dài hơn thì cắt đôi ở khoảng trắng
fn pieces(front: &Front, chunk: &str) -> Vec<(String, Vec<i64>)> {
    const MAX: usize = 510;
    let ids = front.encode(chunk);
    if ids.is_empty() {
        return vec![];
    }
    if ids.len() <= MAX {
        return vec![(chunk.to_string(), ids)];
    }
    let mid = chunk.len() / 2;
    let cut = chunk
        .char_indices()
        .filter(|(i, c)| *c == ' ' && *i > 0)
        .min_by_key(|(i, _)| i.abs_diff(mid))
        .map(|(i, _)| i);
    match cut {
        Some(i) => {
            let mut v = pieces(front, chunk[..i].trim());
            v.extend(pieces(front, chunk[i..].trim()));
            v
        }
        None => vec![(chunk.to_string(), ids[..MAX].to_vec())],
    }
}

/// Mẫu kết thúc của từng mã
fn token_ends(frames: &[i64], len: usize) -> Vec<usize> {
    let sum: i64 = frames.iter().sum::<i64>().max(1);
    let hop = (len as f64 / sum as f64).round() as usize;
    let mut acc = 0usize;
    frames
        .iter()
        .map(|f| {
            acc += (*f).max(0) as usize;
            acc * hop
        })
        .collect()
}

/// Mã dấu câu, khoảng trắng, mã 0: chỗ không có tiếng nói
fn silent(id: i64) -> bool {
    matches!(id, 0..=6 | 9..=16)
}

/// Vị trí (tính cả mã 0 đầu) của mã có tiếng đầu tiên và cuối cùng
fn spoken_range(ids: &[i64]) -> Option<(usize, usize)> {
    let a = ids.iter().position(|t| !silent(*t))? + 1;
    let b = ids.iter().rposition(|t| !silent(*t))? + 1;
    Some((a, b))
}

/// Tắt tiếng lạ mà vài giọng phát ra trước từ đầu hoặc sau từ cuối; độ dài giữ nguyên
fn clean_edges(mut wav: Vec<f32>, ends: &[usize], ids: &[i64]) -> Vec<f32> {
    const STEP: usize = SR / 200; // 5 ms
    let n = wav.len() / STEP;
    let Some((a, b)) = spoken_range(ids).filter(|_| n >= 20) else {
        return wav;
    };
    let (first, last) = (ends[a - 1] / STEP, ends[b] / STEP);
    let level: Vec<f64> = wav[..n * STEP]
        .chunks(STEP)
        .map(|c| {
            let m = c.iter().map(|v| (*v as f64).powi(2)).sum::<f64>() / STEP as f64;
            10.0 * (m + 1e-10).log10()
        })
        .collect();
    let mut sorted = level.clone();
    sorted.sort_by(f64::total_cmp);
    let pos = 0.95 * (n - 1) as f64;
    let (lo, frac) = (pos.floor() as usize, pos.fract());
    let p95 = sorted[lo] + (sorted[(lo + 1).min(n - 1)] - sorted[lo]) * frac;
    let quiet: Vec<bool> = level.iter().map(|l| *l < p95 - 30.0).collect();
    let flen = 2 * STEP;
    let fade = |i: usize| 1.0 - i as f32 / (flen - 1) as f32;
    // 50 ms lặng đầu tiên sau từ cuối
    if let Some(q) = (last..n.saturating_sub(9)).find(|q| quiet[*q..*q + 10].iter().all(|x| *x)) {
        let c = (q + 4) * STEP;
        for (i, v) in wav[c..].iter_mut().enumerate() {
            *v *= if i < flen { fade(i) } else { 0.0 };
        }
    }
    // chỗ lặng nhất trong 160 ms trước từ đầu
    let (s, e) = (first.saturating_sub(32), first.min(n));
    if e - s > 8 {
        let best = (s..=e - 4)
            .min_by(|x, y| {
                let f = |i: usize| level[i..i + 4].iter().sum::<f64>();
                f(*x).total_cmp(&f(*y))
            })
            .unwrap_or(s);
        let c = (best + 2) * STEP;
        let k = flen.min(c);
        for i in 0..k {
            wav[c - k + i] *= fade(k - 1 - i);
        }
        wav[..c - k].fill(0.0);
    }
    wav
}

/// (số mẫu im lặng ở đầu, ở cuối), ngưỡng −45 dB trên từng 10 ms
fn edge_silence(wav: &[f32]) -> (usize, usize) {
    const WIN: usize = SR / 100;
    let th = 10f32.powf(-45.0 / 20.0);
    let loud: Vec<usize> = wav
        .chunks_exact(WIN)
        .enumerate()
        .filter(|(_, c)| c.iter().map(|v| v.abs()).sum::<f32>() / WIN as f32 > th)
        .map(|(i, _)| i)
        .collect();
    match (loud.first(), loud.last()) {
        (Some(a), Some(b)) => (a * WIN, wav.len() - (b + 1) * WIN),
        _ => (wav.len(), wav.len()),
    }
}

/// Tách câu ở dấu câu theo đúng thời lượng mô hình trả về.
/// Số dấu trong chữ và trong mã âm phải bằng nhau (chuẩn hoá có thể thêm bớt dấu), không thì giữ cả câu.
fn phrases(piece: &str, ids: &[i64], ends: &[usize], base: f64) -> Vec<Span> {
    let Some((a, b)) = spoken_range(ids) else {
        return vec![];
    };
    let sec = |s: usize| base + s as f64 / SR as f64;
    let (t0, t1) = (sec(ends[a - 1]), sec(ends[b]));
    let whole = vec![Span {
        text: piece.to_string(),
        start: t0,
        end: t1,
    }];
    let mut texts = vec![String::new()];
    for w in piece.split_whitespace() {
        let cur = texts.last_mut().expect("luôn có 1 vế");
        if !cur.is_empty() {
            cur.push(' ');
        }
        cur.push_str(w);
        if w.ends_with([',', ';', ':', '.', '!', '?']) {
            texts.push(String::new());
        }
    }
    texts.retain(|t| t.chars().any(char::is_alphanumeric));
    // k: vị trí mã dấu câu nằm giữa phần có tiếng
    let marks: Vec<usize> = (a..b).filter(|k| matches!(ids[k - 1], 1..=6)).collect();
    if texts.len() != marks.len() + 1 {
        return whole;
    }
    let mut start = t0;
    let mut out = vec![];
    for (i, t) in texts.into_iter().enumerate() {
        let (end, next) = match marks.get(i) {
            Some(k) => (sec(ends[k - 1]), sec(ends[(k + 1).min(b)])),
            None => (t1, t1),
        };
        out.push(Span {
            text: t,
            start,
            end: end.max(start),
        });
        start = next.max(end);
    }
    out
}

/// Gộp các vế thành câu (kết thúc bằng . ! ?)
fn sentences(ph: &[Span]) -> Vec<Span> {
    let mut out: Vec<Span> = vec![];
    let mut open = false;
    for p in ph {
        match out.last_mut().filter(|_| open) {
            Some(l) => {
                l.text = format!("{} {}", l.text, p.text);
                l.end = p.end;
            }
            None => out.push(p.clone()),
        }
        open = !p.text.ends_with(['.', '!', '?']);
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn phrases_follow_token_times() {
        // [0] a , _ b . [0], mỗi mã dài 1 giây
        let ids = [43, 3, 16, 43, 4];
        let ends: Vec<usize> = (1..=7).map(|i| i * SR).collect();
        let p = phrases("Một, hai.", &ids, &ends, 10.0);
        assert_eq!(p.len(), 2);
        assert_eq!((p[0].start, p[0].end), (11.0, 12.0));
        assert_eq!((p[1].start, p[1].end), (14.0, 15.0));
        assert_eq!(sentences(&p).len(), 1);
        // số dấu không khớp → giữ cả câu
        assert_eq!(phrases("Một hai.", &ids, &ends, 0.0).len(), 1);
    }

    #[test]
    fn silence_at_edges() {
        let mut w = vec![0.0f32; SR / 10];
        w.extend(vec![0.5; SR / 10]);
        w.extend(vec![0.0; SR / 5]);
        assert_eq!(edge_silence(&w), (SR / 10, SR / 5));
    }
}
