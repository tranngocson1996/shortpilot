//! Ảnh bìa (thumbnail) 1080×1920 cho video: khung hình trong video làm nền (làm mờ, tối), chữ tiêu đề to 2 màu,
//! nhãn trên cùng (sao GitHub / thể loại), @handle dưới. Dùng khi đăng Facebook Reels, YouTube Shorts,
//! và gắn vào khung cuối bản TikTok để chọn làm ảnh bìa.
use crate::project::Project;
use crate::scene::{esc, measure, render_png, H, W};
use crate::Engine;
use anyhow::{Context, Result};
use base64::Engine as _;
use std::path::PathBuf;

/// Bỏ emoji / ký hiệu ngoài bảng chữ (font vẽ ảnh không có emoji màu)
fn strip_symbols(s: &str) -> String {
    s.chars()
        .filter(|c| {
            let u = *c as u32;
            !(u >= 0x2190 && !(0x1E00..=0x1EFF).contains(&u) && !(0x2000..=0x206F).contains(&u))
                || c.is_alphanumeric()
        })
        .collect::<String>()
        .split_whitespace()
        .collect::<Vec<_>>()
        .join(" ")
}

/// Chữ trên ảnh bìa: do người dùng sửa → chữ màn hình cảnh mở đầu → tiêu đề. "Dòng trắng|dòng màu".
pub fn headline(p: &Project) -> String {
    if let Some(t) = p.thumb_text.as_deref().filter(|t| !t.trim().is_empty()) {
        return strip_symbols(t);
    }
    let s = p.script.clone().unwrap_or_default();
    let first = s.scenes.first().map(|x| x.text.clone()).unwrap_or_default();
    let t = if first.trim().chars().count() >= 6 {
        first
    } else {
        s.title.clone()
    };
    let t = strip_symbols(&t);
    if t.is_empty() {
        strip_symbols(&p.topic)
    } else {
        t
    }
}

/// Ngắt dòng theo bề rộng đo thật
fn wrap_measured(text: &str, px: f32, max_w: f32) -> Vec<String> {
    let mut lines = vec![];
    let mut cur = String::new();
    for w in text.split_whitespace() {
        let cand = if cur.is_empty() {
            w.to_string()
        } else {
            format!("{cur} {w}")
        };
        if !cur.is_empty() && measure(&cand, px, 900) > max_w {
            lines.push(std::mem::take(&mut cur));
            cur = w.to_string();
        } else {
            cur = cand;
        }
    }
    if !cur.is_empty() {
        lines.push(cur);
    }
    lines
}

/// Chọn cỡ chữ lớn nhất để cả tiêu đề nằm gọn (≤ 5 dòng, mỗi dòng ≤ max_w)
fn fit(white: &str, color: &str, max_w: f32) -> (f32, Vec<String>, Vec<String>) {
    let mut px = 150.0;
    loop {
        let a = wrap_measured(&white.to_uppercase(), px, max_w);
        let b = wrap_measured(&color.to_uppercase(), px, max_w - 40.0);
        let widest = a
            .iter()
            .chain(b.iter())
            .map(|l| measure(l, px, 900))
            .fold(0.0, f32::max);
        if (a.len() + b.len() <= 5 && widest <= max_w) || px <= 64.0 {
            return (px, a, b);
        }
        px -= 6.0;
    }
}

pub struct Style<'a> {
    pub accent: &'a str,
    pub highlight: &'a str,
    pub handle: &'a str,
    pub badge: String,
}

/// SVG ảnh bìa. `frame_jpg` = khung hình nền (JPEG) hoặc rỗng (nền gradient)
pub fn svg(headline: &str, frame_jpg: &[u8], avatar: &str, st: &Style) -> String {
    let (white, color) = match headline.split_once('|') {
        Some((a, b)) => (a.trim().to_string(), b.trim().to_string()),
        None => {
            // không có "|": tô màu nửa sau
            let words: Vec<&str> = headline.split_whitespace().collect();
            let k = (words.len() as f32 * 0.5).ceil() as usize;
            (
                words[..k.min(words.len())].join(" "),
                words[k.min(words.len())..].join(" "),
            )
        }
    };
    let (px, a, b) = fit(&white, &color, 940.0);
    let lh = px * 1.12;
    let n = (a.len() + b.len()) as f32;
    let block = n * lh + if b.is_empty() { 0.0 } else { 30.0 };
    let mut y = 960.0 - block / 2.0 + px * 0.82;
    let mut body = String::new();
    // nền
    if frame_jpg.is_empty() {
        body += &format!(
            r##"<defs><linearGradient id="g" x1="0" y1="0" x2="0" y2="1"><stop offset="0" stop-color="#0f0c29"/><stop offset="1" stop-color="#1e1b4b"/></linearGradient></defs><rect width="{W}" height="{H}" fill="url(#g)"/>"##
        );
    } else {
        let b64 = base64::engine::general_purpose::STANDARD.encode(frame_jpg);
        body += &format!(
            r##"<defs><filter id="bl" x="-5%" y="-5%" width="110%" height="110%"><feGaussianBlur stdDeviation="9"/></filter></defs><image href="data:image/jpeg;base64,{b64}" x="-40" y="-40" width="{}" height="{}" preserveAspectRatio="xMidYMid slice" filter="url(#bl)"/>"##,
            W + 80,
            H + 80
        );
    }
    body += &format!(
        r##"<defs><linearGradient id="dk" x1="0" y1="0" x2="0" y2="1"><stop offset="0" stop-color="#000" stop-opacity="0.75"/><stop offset="0.35" stop-color="#000" stop-opacity="0.45"/><stop offset="0.58" stop-color="#000" stop-opacity="0.5"/><stop offset="0.68" stop-color="#000" stop-opacity="0.82"/><stop offset="1" stop-color="#000" stop-opacity="0.88"/></linearGradient></defs><rect width="{W}" height="{H}" fill="url(#dk)"/>"##
    );
    // nhãn trên
    if !st.badge.is_empty() {
        let bw = measure(&st.badge, 44.0, 800) + 64.0;
        let x = (W as f32 - bw) / 2.0;
        body += &format!(
            r##"<rect x="{x:.0}" y="{}" width="{bw:.0}" height="76" rx="38" fill="{}"/><text x="{}" y="{}" text-anchor="middle" font-size="44" font-weight="800" fill="#ffffff">{}</text>"##,
            y - px - 150.0,
            st.accent,
            W / 2,
            y - px - 97.0,
            esc(&st.badge)
        );
    }
    if !avatar.is_empty() {
        body += &format!(
            r##"<defs><clipPath id="av"><circle cx="{c}" cy="{cy}" r="70"/></clipPath></defs><circle cx="{c}" cy="{cy}" r="76" fill="#ffffff"/><image href="{avatar}" x="{x}" y="{y0}" width="140" height="140" clip-path="url(#av)"/>"##,
            c = W / 2,
            cy = y - px - 280.0,
            x = W / 2 - 70,
            y0 = y - px - 350.0,
        );
    }
    // dòng trắng viền đen
    for l in &a {
        body += &format!(
            r##"<text x="{}" y="{y:.0}" text-anchor="middle" font-size="{px}" font-weight="900" fill="#ffffff" stroke="#000000" stroke-width="{:.0}" stroke-linejoin="round" paint-order="stroke">{}</text>"##,
            W / 2,
            px * 0.12,
            esc(l)
        );
        y += lh;
    }
    // dòng màu trên nền khối màu nhấn
    if !b.is_empty() {
        y += 30.0;
        for l in &b {
            let w = measure(l, px, 900) + 56.0;
            body += &format!(
                r##"<rect x="{:.0}" y="{:.0}" width="{w:.0}" height="{:.0}" rx="18" fill="{}" transform="rotate(-2 {} {:.0})"/><text x="{}" y="{y:.0}" text-anchor="middle" font-size="{px}" font-weight="900" fill="#111111" transform="rotate(-2 {} {:.0})">{}</text>"##,
                (W as f32 - w) / 2.0,
                y - px * 0.92,
                px * 1.14,
                st.highlight,
                W / 2,
                y,
                W / 2,
                W / 2,
                y,
                esc(l)
            );
            y += lh;
        }
    }
    if !st.handle.trim().is_empty() {
        body += &format!(
            r##"<text x="{}" y="1640" text-anchor="middle" font-size="46" font-weight="800" fill="#ffffff" fill-opacity="0.9">{}</text>"##,
            W / 2,
            esc(st.handle.trim())
        );
    }
    crate::scene::svg_doc(W, H, &body)
}

fn fmt_stars(n: u64) -> String {
    if n >= 1000 {
        format!("{:.1}k", n as f64 / 1000.0).replace(".0k", "k")
    } else {
        n.to_string()
    }
}

impl Engine {
    /// Tạo (lại) ảnh bìa thumb.jpg trong thư mục dự án
    pub async fn make_thumbnail(&self, id: &str) -> Result<PathBuf> {
        let p = Project::load(&self.data_dir, id)?;
        let dir = p.dir(&self.data_dir);
        let ff = crate::ffmpeg::Ff::new(&self.cfg.tools.ffmpeg, &self.data_dir)?;
        // khung hình nền: khoảng 1/3 video (đã qua hook, thường là hình minh hoạ rõ nhất)
        let mut frame = vec![];
        if let Some(v) = p.main_video() {
            let t = if p.duration > 6.0 {
                p.duration * 0.33
            } else {
                1.0
            };
            let fp = dir.join("thumb-frame.jpg");
            let args: Vec<String> = [
                "-y",
                "-ss",
                &format!("{t:.2}"),
                "-i",
                &v,
                "-frames:v",
                "1",
                "-vf",
                "scale=540:-2",
                "-q:v",
                "4",
                &fp.to_string_lossy(),
            ]
            .iter()
            .map(|s| s.to_string())
            .collect();
            if ff.run(&args).await.is_ok() {
                frame = std::fs::read(&fp).unwrap_or_default();
            }
            let _ = std::fs::remove_file(&fp);
        }
        let badge = match &p.repo {
            Some(r) if p.language == "en" => format!("GITHUB · {} STARS", fmt_stars(r.stars)),
            Some(r) => format!("GITHUB · {} SAO", fmt_stars(r.stars)),
            None => crate::script::template(&p.template)
                .map(|t| t.name.to_uppercase())
                .unwrap_or_default(),
        };
        // GitHub hay trả JPEG dù ghi png: sửa lại loại ảnh để vẽ được
        let avatar = p
            .repo
            .as_ref()
            .map(|r| match r.avatar.split_once(";base64,") {
                Some((_, b)) if b.starts_with("/9j/") => format!("data:image/jpeg;base64,{b}"),
                Some((_, b)) if b.starts_with("iVBOR") => format!("data:image/png;base64,{b}"),
                _ => r.avatar.clone(),
            })
            .unwrap_or_default();
        let st = Style {
            accent: &self.cfg.video.accent,
            highlight: &self.cfg.video.sub_highlight,
            handle: &self.cfg.channel.handle,
            badge: strip_symbols(&badge),
        };
        let svg = svg(&headline(&p), &frame, &avatar, &st);
        let png = dir.join("thumb.png");
        let png2 = png.clone();
        tokio::task::spawn_blocking(move || render_png(&svg, W, H, &png2))
            .await
            .context("vẽ ảnh bìa lỗi")??;
        let jpg = dir.join("thumb.jpg");
        let args: Vec<String> = [
            "-y",
            "-i",
            &png.to_string_lossy(),
            "-q:v",
            "3",
            &jpg.to_string_lossy(),
        ]
        .iter()
        .map(|s| s.to_string())
        .collect();
        ff.run(&args).await.context("không lưu được ảnh bìa")?;
        let _ = std::fs::remove_file(&png);
        Ok(jpg)
    }

    /// Ảnh bìa có sẵn, chưa có thì tạo
    pub async fn thumbnail(&self, p: &Project) -> Option<PathBuf> {
        let f = p.dir(&self.data_dir).join("thumb.jpg");
        if f.exists() {
            return Some(f);
        }
        match self.make_thumbnail(&p.id).await {
            Ok(f) => Some(f),
            Err(e) => {
                tracing::warn!("Không tạo được ảnh bìa: {e:#}");
                None
            }
        }
    }

    /// Bản video cho TikTok: thêm ảnh bìa làm 3 khung cuối (0.1 giây) để chọn làm ảnh bìa trong TikTok.
    /// Trả về (đường dẫn, mốc ảnh bìa tính bằng ms).
    pub async fn tiktok_video(
        &self,
        p: &Project,
        video: &std::path::Path,
        thumb: &std::path::Path,
    ) -> Result<(PathBuf, u64)> {
        let out = p.dir(&self.data_dir).join("tiktok.mp4");
        let ff = crate::ffmpeg::Ff::new(&self.cfg.tools.ffmpeg, &self.data_dir)?;
        let mut args: Vec<String> = [
            "-y", "-i", &video.to_string_lossy(), "-loop", "1", "-t", "0.1", "-i", &thumb.to_string_lossy(),
            "-filter_complex",
            "[0:v]fps=30,format=yuv420p,setsar=1[a];[1:v]scale=1080:1920,fps=30,format=yuv420p,setsar=1[b];[a][b]concat=n=2:v=1:a=0[v];[0:a]apad=pad_dur=0.1[au]",
            "-map", "[v]", "-map", "[au]",
        ]
        .iter()
        .map(|s| s.to_string())
        .collect();
        args.extend(ff.encoder_args(&self.cfg.video.encoder).await);
        args.extend(["-c:a", "aac", "-b:a", "160k", "-movflags", "+faststart"].map(String::from));
        args.push(out.to_string_lossy().to_string());
        ff.run(&args)
            .await
            .context("không ghép được ảnh bìa vào video TikTok")?;
        Ok((out, (p.duration * 1000.0) as u64 + 50))
    }
}

impl Engine {
    /// Bản 2K (1440×2560) để đăng YouTube: phóng to bằng lanczos, bitrate cao. YouTube xếp video ≥1440p vào
    /// bộ nén VP9/AV1 nên chữ và hình nét hơn nhiều so với bản 1080p (nén AVC).
    pub async fn youtube_video(&self, p: &Project, video: &std::path::Path) -> Result<PathBuf> {
        let out = p.dir(&self.data_dir).join("youtube-2k.mp4");
        let fresh = std::fs::metadata(&out)
            .and_then(|o| Ok(o.modified()? >= std::fs::metadata(video)?.modified()?))
            .unwrap_or(false);
        if fresh {
            return Ok(out);
        }
        tracing::info!("YouTube: tạo bản 2K (1440×2560) cho nét hơn…");
        let ff = crate::ffmpeg::Ff::new(&self.cfg.tools.ffmpeg, &self.data_dir)?;
        let args: Vec<String> = [
            "-y",
            "-i",
            &video.to_string_lossy(),
            "-vf",
            "scale=1440:2560:flags=lanczos",
            "-c:v",
            "libx264",
            "-preset",
            "veryfast",
            "-crf",
            "16",
            "-profile:v",
            "high",
            "-pix_fmt",
            "yuv420p",
            "-c:a",
            "copy",
            "-movflags",
            "+faststart",
            &out.to_string_lossy(),
        ]
        .iter()
        .map(|s| s.to_string())
        .collect();
        ff.run(&args)
            .await
            .context("không tạo được bản 2K cho YouTube")?;
        Ok(out)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn strips_emoji_keeps_vietnamese() {
        assert_eq!(
            strip_symbols("Biến PDF thành|dữ liệu AI đọc được 📄"),
            "Biến PDF thành|dữ liệu AI đọc được"
        );
        assert_eq!(strip_symbols("Đừng — làm thế!"), "Đừng — làm thế!");
    }

    #[test]
    fn stars_format() {
        assert_eq!(fmt_stars(12345), "12.3k");
        assert_eq!(fmt_stars(2000), "2k");
        assert_eq!(fmt_stars(950), "950");
    }
}
