//! Hiệu ứng âm thanh: whoosh khi chuyển cảnh, pop khi hiện ý mới, tiếng gõ phím khi hiện code,
//! boom ở mở đầu, ding ở cảnh kết. Tự tổng hợp bằng ffmpeg (không lo bản quyền). Có 5 bộ âm thanh
//! (công nghệ, hoạt hình, điện ảnh, nhẹ nhàng, 8-bit): mỗi video dùng trọn một bộ.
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
}

/// Bộ âm thanh: mỗi video dùng trọn một bộ để nghe liền mạch, video sau đổi bộ khác cho đỡ nhàm.
/// (id, tên hiển thị)
pub const PACKS: &[(&str, &str)] = &[
    ("tech", "Công nghệ (bíp số, gõ phím)"),
    ("toon", "Hoạt hình (bong bóng, xylophone)"),
    ("cine", "Điện ảnh (whoosh trầm, boom vang)"),
    ("soft", "Nhẹ nhàng (tối giản)"),
    ("retro", "Game 8-bit"),
];

/// Bộ âm thanh cho video: cài đặt chọn sẵn một bộ thì dùng bộ đó; "auto" thì chọn theo thể loại,
/// mỗi video (theo id) một bộ trong các bộ hợp thể loại. Dựng lại video vẫn giữ đúng bộ cũ.
pub fn pick(style: &str, template: &str, id: &str) -> &'static str {
    if let Some((p, _)) = PACKS.iter().find(|(p, _)| *p == style) {
        return p;
    }
    let fit: &[&'static str] = match template {
        "toon3d" | "stick_story" | "drama_story" => &["toon", "cine", "retro"],
        "it_news" | "aff_review" => &["cine", "tech", "soft"],
        "repo_list" | "ai_tool" => &["soft", "tech", "cine"],
        _ => &["tech", "cine", "soft", "retro"],
    };
    let h = id
        .bytes()
        .fold(2166136261u32, |h, b| (h ^ b as u32).wrapping_mul(16777619));
    fit[h as usize % fit.len()]
}

/// Công thức tổng hợp bằng bộ lọc lavfi của ffmpeg, theo bộ âm thanh
fn recipe(pack: &str, s: Sfx) -> &'static str {
    use Sfx::*;
    match (pack, s) {
        ("tech", Whoosh) => "anoisesrc=d=0.32:c=white:a=0.8:r=48000,highpass=f=2500,lowpass=f=9000,afade=t=in:d=0.18:curve=exp,afade=t=out:st=0.18:d=0.14",
        ("tech", Pop) => "aevalsrc='0.55*sgn(sin(2*PI*(1250+900*t)*t))*exp(-30*t)':d=0.09:s=48000,lowpass=f=6000",
        ("tech", Click) => "aevalsrc='(random(0)*2-1)*exp(-320*t)+0.5*sin(2*PI*3000*t)*exp(-220*t)':d=0.03:s=48000,highpass=f=1500",
        ("tech", Boom) => "aevalsrc='0.9*sin(2*PI*(55*t+25*(1-exp(-8*t))))*exp(-4*t)+0.25*sgn(sin(2*PI*110*t))*exp(-14*t)':d=0.9:s=48000,lowpass=f=900,acrusher=bits=8:mix=0.35",
        ("tech", Ding) => "aevalsrc='0.45*sin(2*PI*880*t)*exp(-9*t)*lt(t,0.12)+0.45*sin(2*PI*1320*t)*exp(-6*(t-0.1))*gte(t,0.1)':d=0.7:s=48000",
        ("toon", Whoosh) => "aevalsrc='0.5*sin(2*PI*(350*t+1400*t*t))*(1-exp(-40*t))*exp(-3*t)':d=0.42:s=48000,afade=t=out:st=0.3:d=0.12,volume=2",
        ("toon", Pop) => "aevalsrc='0.9*sin(2*PI*(500*t+3800*t*exp(-35*t)))*exp(-26*t)':d=0.14:s=48000",
        ("toon", Click) => "aevalsrc='0.7*sin(2*PI*820*t)*exp(-90*t)+0.3*sin(2*PI*1640*t)*exp(-140*t)':d=0.07:s=48000",
        ("toon", Boom) => "aevalsrc='0.8*sin(2*PI*(180*t+0.6*sin(2*PI*14*t)*8))*exp(-3.2*t)':d=0.9:s=48000,lowpass=f=1500",
        ("toon", Ding) => "aevalsrc='0.4*sin(2*PI*1046.5*t)*exp(-10*t)+0.4*sin(2*PI*1318.5*t)*exp(-10*(t-0.09))*gte(t,0.09)+0.45*sin(2*PI*1568*t)*exp(-6*(t-0.18))*gte(t,0.18)':d=0.9:s=48000",
        ("cine", Whoosh) => "anoisesrc=d=0.75:c=brown:a=0.9:r=48000,lowpass=f=1100,highpass=f=80,afade=t=in:d=0.5:curve=exp,afade=t=out:st=0.5:d=0.25:curve=exp,volume=2.2",
        ("cine", Pop) => "aevalsrc='0.9*sin(2*PI*(120*t+300*t*exp(-25*t)))*exp(-14*t)':d=0.3:s=48000,lowpass=f=1200",
        ("cine", Click) => "anoisesrc=d=0.06:c=white:a=1:r=48000,bandpass=f=1800:width_type=o:w=1.5,afade=t=out:d=0.06:curve=exp,volume=3",
        ("cine", Boom) => "aevalsrc='0.95*sin(2*PI*(38*t+22*(1-exp(-5*t))))*exp(-2.2*t)+0.3*(random(0)*2-1)*exp(-9*t)':d=1.8:s=48000,lowpass=f=420,aecho=0.8:0.6:90|180:0.35|0.2",
        ("cine", Ding) => "aevalsrc='0.4*sin(2*PI*659.3*t)*exp(-2.5*t)+0.25*sin(2*PI*987.8*t)*exp(-3.5*t)+0.12*sin(2*PI*1975.5*t)*exp(-6*t)':d=2.2:s=48000,aecho=0.8:0.7:120|240:0.3|0.18,volume=2",
        ("soft", Whoosh) => "anoisesrc=d=0.45:c=pink:a=0.6:r=48000,bandpass=f=900:width_type=o:w=1.6,afade=t=in:d=0.25:curve=qsin,afade=t=out:st=0.25:d=0.2:curve=qsin,volume=5",
        ("soft", Pop) => "aevalsrc='0.6*sin(2*PI*900*t)*exp(-40*t)':d=0.1:s=48000",
        ("soft", Click) => "aevalsrc='0.4*sin(2*PI*1500*t)*exp(-160*t)':d=0.035:s=48000,volume=2",
        ("soft", Boom) => "aevalsrc='0.7*sin(2*PI*70*t)*exp(-5*t)':d=0.7:s=48000",
        ("soft", Ding) => "aevalsrc='0.35*sin(2*PI*1174.7*t)*exp(-5*t)+0.15*sin(2*PI*2349.3*t)*exp(-8*t)':d=1.0:s=48000,volume=1.8",
        ("retro", Whoosh) => "aevalsrc='0.35*sgn(sin(2*PI*(200*t+1800*t*t)))*exp(-3*t)':d=0.35:s=48000,acrusher=bits=6:mix=1,volume=2.2",
        ("retro", Pop) => "aevalsrc='0.35*sgn(sin(2*PI*988*t))*lt(t,0.06)+0.35*sgn(sin(2*PI*1319*t))*gte(t,0.06)*exp(-12*(t-0.06))':d=0.22:s=48000,volume=2.2",
        ("retro", Click) => "aevalsrc='0.3*sgn(sin(2*PI*1800*t))*exp(-120*t)':d=0.04:s=48000,volume=2.2",
        ("retro", Boom) => "anoisesrc=d=0.7:c=white:a=0.8:r=48000,lowpass=f=1500,acrusher=bits=4:samples=8:mix=1,afade=t=out:st=0:d=0.7:curve=exp,volume=2.2",
        ("retro", Ding) => "aevalsrc='0.3*sgn(sin(2*PI*523.3*t))*lt(t,0.08)+0.3*sgn(sin(2*PI*659.3*t))*gte(t,0.08)*lt(t,0.16)+0.3*sgn(sin(2*PI*784*t))*gte(t,0.16)*lt(t,0.24)+0.3*sgn(sin(2*PI*1046.5*t))*gte(t,0.24)*exp(-5*(t-0.24))':d=0.7:s=48000,volume=2.2",
        // bộ mặc định cũ
        (_, Whoosh) => "anoisesrc=d=0.5:c=pink:a=0.9:r=48000,bandpass=f=1400:width_type=o:w=2.2,afade=t=in:d=0.3:curve=exp,afade=t=out:st=0.3:d=0.2:curve=exp",
        (_, Pop) => "aevalsrc='0.9*sin(2*PI*(380*t+2600*t*exp(-28*t)))*exp(-22*t)':d=0.16:s=48000",
        (_, Click) => "aevalsrc='(random(0)*2-1)*exp(-260*t)+0.4*sin(2*PI*2200*t)*exp(-180*t)':d=0.035:s=48000,highpass=f=900",
        (_, Boom) => "aevalsrc='0.95*sin(2*PI*(46*t+30*(1-exp(-6*t))))*exp(-3.5*t)':d=1.0:s=48000,lowpass=f=300",
        (_, Ding) => "aevalsrc='0.5*sin(2*PI*1318.5*t)*exp(-4.5*t)+0.28*sin(2*PI*1975.5*t)*exp(-6*t)+0.12*sin(2*PI*2637*t)*exp(-9*t)':d=1.3:s=48000",
    }
}

const ALL: [Sfx; 5] = [Sfx::Whoosh, Sfx::Pop, Sfx::Click, Sfx::Boom, Sfx::Ding];

/// File âm thanh cho từng hiệu ứng của bộ `pack`: file riêng của người dùng nếu có
/// (<dữ liệu>/sfx/<bộ>/pop.wav hoặc <dữ liệu>/sfx/pop.wav), không thì tự tạo
pub async fn ensure(ff: &Ff, data_dir: &Path, pack: &str) -> Result<Vec<(Sfx, PathBuf)>> {
    let user = data_dir.join("sfx");
    let gen = data_dir.join("sfx").join(".generated");
    std::fs::create_dir_all(&gen)?;
    let mut out = vec![];
    for s in ALL {
        let custom = [user.join(pack), user.clone()]
            .iter()
            .flat_map(|d| {
                ["wav", "mp3", "m4a", "ogg"]
                    .iter()
                    .map(move |e| d.join(format!("{}.{e}", s.name())))
            })
            .find(|p| p.exists());
        let path = match custom {
            Some(p) => p,
            None => {
                let p = gen.join(format!("{pack}-{}-v1.wav", s.name()));
                if !p.exists() {
                    ff.run(&[
                        "-f".into(),
                        "lavfi".into(),
                        "-i".into(),
                        recipe(pack, s).into(),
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn pick_is_stable_and_fits_template() {
        assert_eq!(pick("retro", "it_explain", "x"), "retro");
        let a = pick("auto", "toon3d", "20270101-1");
        assert_eq!(a, pick("auto", "toon3d", "20270101-1"));
        assert!(["toon", "cine", "retro"].contains(&a));
        let used: std::collections::HashSet<_> = (0..20)
            .map(|i| pick("auto", "it_explain", &format!("id{i}")))
            .collect();
        assert!(used.len() >= 3);
    }
}
