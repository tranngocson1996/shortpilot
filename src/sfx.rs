//! Hiệu ứng âm thanh: whoosh khi chuyển cảnh, pop khi hiện ý mới, tiếng gõ phím khi hiện code,
//! boom ở mở đầu, ding ở cảnh kết. Tự tổng hợp bằng ffmpeg (không lo bản quyền).
//! Muốn dùng âm thanh riêng: thả file whoosh / pop / click / boom / ding (.wav/.mp3) vào <dữ liệu>/sfx.
use crate::ffmpeg::Ff;
use anyhow::Result;
use std::path::{Path, PathBuf};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Sfx {
    Whoosh,
    Pop,
    Click,
    Boom,
    Ding,
}

impl Sfx {
    pub fn name(self) -> &'static str {
        match self {
            Sfx::Whoosh => "whoosh",
            Sfx::Pop => "pop",
            Sfx::Click => "click",
            Sfx::Boom => "boom",
            Sfx::Ding => "ding",
        }
    }
    /// Âm lượng tương đối giữa các hiệu ứng
    fn gain(self) -> f32 {
        match self {
            Sfx::Whoosh => 0.55,
            Sfx::Pop => 0.6,
            Sfx::Click => 0.35,
            Sfx::Boom => 0.8,
            Sfx::Ding => 0.45,
        }
    }
    /// Công thức tổng hợp bằng bộ lọc lavfi của ffmpeg
    fn recipe(self) -> &'static str {
        match self {
            Sfx::Whoosh => "anoisesrc=d=0.5:c=pink:a=0.9:r=48000,bandpass=f=1400:width_type=o:w=2.2,afade=t=in:d=0.3:curve=exp,afade=t=out:st=0.3:d=0.2:curve=exp",
            Sfx::Pop => "aevalsrc='0.9*sin(2*PI*(380*t+2600*t*exp(-28*t)))*exp(-22*t)':d=0.16:s=48000",
            Sfx::Click => "aevalsrc='(random(0)*2-1)*exp(-260*t)+0.4*sin(2*PI*2200*t)*exp(-180*t)':d=0.035:s=48000,highpass=f=900",
            Sfx::Boom => "aevalsrc='0.95*sin(2*PI*(46*t+30*(1-exp(-6*t))))*exp(-3.5*t)':d=1.0:s=48000,lowpass=f=300",
            Sfx::Ding => "aevalsrc='0.5*sin(2*PI*1318.5*t)*exp(-4.5*t)+0.28*sin(2*PI*1975.5*t)*exp(-6*t)+0.12*sin(2*PI*2637*t)*exp(-9*t)':d=1.3:s=48000",
        }
    }
}

const ALL: [Sfx; 5] = [Sfx::Whoosh, Sfx::Pop, Sfx::Click, Sfx::Boom, Sfx::Ding];

/// File âm thanh cho từng hiệu ứng: file của người dùng nếu có, không thì tự tạo
pub async fn ensure(ff: &Ff, data_dir: &Path) -> Result<Vec<(Sfx, PathBuf)>> {
    let user = data_dir.join("sfx");
    let gen = data_dir.join("sfx").join(".generated");
    std::fs::create_dir_all(&gen)?;
    let mut out = vec![];
    for s in ALL {
        let custom = ["wav", "mp3", "m4a", "ogg"]
            .iter()
            .map(|e| user.join(format!("{}.{e}", s.name())))
            .find(|p| p.exists());
        let path = match custom {
            Some(p) => p,
            None => {
                let p = gen.join(format!("{}-v1.wav", s.name()));
                if !p.exists() {
                    ff.run(&[
                        "-f".into(),
                        "lavfi".into(),
                        "-i".into(),
                        s.recipe().into(),
                        "-ac".into(),
                        "1".into(),
                        p.to_string_lossy().to_string(),
                    ])
                    .await?;
                }
                p
            }
        };
        out.push((s, path));
    }
    Ok(out)
}

/// Ghép mọi hiệu ứng theo thời điểm thành 1 track wav dài `total` giây
pub async fn build_track(
    ff: &Ff,
    files: &[(Sfx, PathBuf)],
    events: &[(f64, Sfx)],
    total: f64,
    volume: f32,
    out: &Path,
) -> Result<bool> {
    let events: Vec<&(f64, Sfx)> = events
        .iter()
        .filter(|(t, _)| *t >= 0.0 && *t < total)
        .collect();
    if events.is_empty() || volume <= 0.0 {
        return Ok(false);
    }
    let mut args: Vec<String> = vec![];
    let mut fc = String::new();
    for (i, (t, s)) in events.iter().enumerate() {
        let Some((_, p)) = files.iter().find(|(k, _)| k == s) else {
            continue;
        };
        args.extend(["-i".into(), p.to_string_lossy().to_string()]);
        let ms = (t * 1000.0).round() as u64;
        fc += &format!("[{i}:a]aresample=48000,aformat=channel_layouts=mono,volume={:.3},adelay=delays={ms}:all=1[e{i}];", s.gain() * volume);
    }
    for i in 0..events.len() {
        fc += &format!("[e{i}]");
    }
    fc += &format!("amix=inputs={}:normalize=0:duration=longest,apad=whole_dur={total:.3},atrim=0:{total:.3}[a]", events.len());
    args.extend([
        "-filter_complex".into(),
        fc,
        "-map".into(),
        "[a]".into(),
        "-c:a".into(),
        "pcm_s16le".into(),
        out.to_string_lossy().to_string(),
    ]);
    ff.run(&args).await?;
    Ok(true)
}
