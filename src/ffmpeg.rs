//! Tìm và gọi ffmpeg (dựng video). App đóng gói sẽ kèm ffmpeg; khi chạy dev thì dùng bản trên máy.
use anyhow::{anyhow, bail, Result};
use std::path::{Path, PathBuf};
use std::process::Stdio;

pub struct Ff {
    pub bin: PathBuf,
}

fn exe(name: &str) -> String {
    if cfg!(windows) {
        format!("{name}.exe")
    } else {
        name.to_string()
    }
}

/// Thứ tự tìm: cấu hình → cạnh file chạy (bản đóng gói) → thư mục dữ liệu/bin → PATH → Homebrew
pub fn locate(configured: &str, data_dir: &Path) -> Option<PathBuf> {
    if !configured.trim().is_empty() {
        let p = PathBuf::from(configured.trim());
        return p.exists().then_some(p);
    }
    let mut cands: Vec<PathBuf> = vec![];
    if let Ok(me) = std::env::current_exe() {
        if let Some(dir) = me.parent() {
            cands.push(dir.join(exe("ffmpeg")));
            cands.push(dir.join("../Resources/bin").join(exe("ffmpeg")));
            cands.push(dir.join("bin").join(exe("ffmpeg")));
        }
    }
    cands.push(data_dir.join("bin").join(exe("ffmpeg")));
    if let Some(path) = std::env::var_os("PATH") {
        for d in std::env::split_paths(&path) {
            cands.push(d.join(exe("ffmpeg")));
        }
    }
    cands.push("/opt/homebrew/bin/ffmpeg".into());
    cands.push("/usr/local/bin/ffmpeg".into());
    cands.into_iter().find(|p| p.is_file())
}

impl Ff {
    pub fn new(configured: &str, data_dir: &Path) -> Result<Self> {
        let bin = locate(configured, data_dir).ok_or_else(|| {
            anyhow!("Không tìm thấy ffmpeg. macOS: brew install ffmpeg · Windows: winget install Gyan.FFmpeg · hoặc chọn đường dẫn trong Cài đặt")
        })?;
        Ok(Self { bin })
    }

    /// Chạy ffmpeg; lỗi thì trả 15 dòng cuối của stderr
    pub async fn run(&self, args: &[String]) -> Result<()> {
        let mut cmd = tokio::process::Command::new(&self.bin);
        cmd.args(["-hide_banner", "-loglevel", "error", "-nostdin", "-y"])
            .args(args)
            .stdout(Stdio::null())
            .stderr(Stdio::piped());
        #[cfg(windows)]
        cmd.creation_flags(0x0800_0000);
        tracing::debug!("ffmpeg {}", args.join(" "));
        let out = cmd
            .output()
            .await
            .map_err(|e| anyhow!("không chạy được ffmpeg: {e}"))?;
        if !out.status.success() {
            let err = String::from_utf8_lossy(&out.stderr);
            let tail: Vec<&str> = err
                .lines()
                .rev()
                .take(15)
                .collect::<Vec<_>>()
                .into_iter()
                .rev()
                .collect();
            bail!("ffmpeg lỗi: {}", tail.join("\n"));
        }
        Ok(())
    }

    pub async fn version(&self) -> Result<String> {
        let mut cmd = tokio::process::Command::new(&self.bin);
        cmd.arg("-version");
        #[cfg(windows)]
        cmd.creation_flags(0x0800_0000);
        let out = cmd.output().await?;
        Ok(String::from_utf8_lossy(&out.stdout)
            .lines()
            .next()
            .unwrap_or("")
            .to_string())
    }

    /// Bộ mã hoá cho bản xuất cuối: phần cứng nếu có (nhanh hơn nhiều), không thì libx264
    pub async fn encoder_args(&self, pref: &str) -> Vec<String> {
        let sw = || {
            [
                "-c:v",
                "libx264",
                "-preset",
                "medium",
                "-crf",
                "20",
                "-profile:v",
                "high",
            ]
            .map(String::from)
            .to_vec()
        };
        if pref == "libx264" {
            return sw();
        }
        let hw: &[&str] = if cfg!(target_os = "macos") {
            &[
                "-c:v",
                "h264_videotoolbox",
                "-b:v",
                "10M",
                "-profile:v",
                "high",
            ]
        } else if cfg!(windows) {
            &[
                "-c:v",
                "h264_nvenc",
                "-preset",
                "p5",
                "-cq",
                "21",
                "-b:v",
                "0",
            ]
        } else {
            return sw();
        };
        // thử mã hoá 1 khung hình để chắc phần cứng dùng được
        let mut test: Vec<String> = ["-f", "lavfi", "-i", "color=c=black:s=1080x1920:d=0.1"]
            .map(String::from)
            .to_vec();
        test.extend(hw.iter().map(|s| s.to_string()));
        test.extend(["-frames:v", "1", "-f", "null", "-"].map(String::from));
        if self.run(&test).await.is_ok() {
            hw.iter().map(|s| s.to_string()).collect()
        } else {
            sw()
        }
    }
}

/// Lấy ffmpeg; Windows chưa có thì tự tải bản build sẵn (gyan.dev, có libx264 + NVENC) vào <dữ liệu>/bin
pub async fn ensure(configured: &str, data_dir: &Path, http: &reqwest::Client) -> Result<Ff> {
    match Ff::new(configured, data_dir) {
        Ok(f) => Ok(f),
        Err(e) if cfg!(windows) && configured.trim().is_empty() => {
            tracing::info!("Chưa có ffmpeg, đang tải bản cho Windows (~90 MB, chỉ tải 1 lần)…");
            download_windows(http, data_dir)
                .await
                .map_err(|d| anyhow!("{e:#}. Tự tải cũng lỗi: {d:#}"))?;
            Ff::new(configured, data_dir)
        }
        Err(e) => Err(e),
    }
}

async fn download_windows(http: &reqwest::Client, data_dir: &Path) -> Result<()> {
    let bin = data_dir.join("bin");
    std::fs::create_dir_all(&bin)?;
    let zip = bin.join("ffmpeg-download.zip");
    let urls = [
        "https://www.gyan.dev/ffmpeg/builds/ffmpeg-release-essentials.zip",
        "https://github.com/BtbN/FFmpeg-Builds/releases/download/latest/ffmpeg-master-latest-win64-gpl.zip",
    ];
    let mut ok = false;
    for url in urls {
        let Ok(mut resp) = http
            .get(url)
            .timeout(std::time::Duration::from_secs(900))
            .send()
            .await
        else {
            continue;
        };
        if !resp.status().is_success() {
            continue;
        }
        let total = resp.content_length().unwrap_or(0);
        let mut f = std::fs::File::create(&zip)?;
        let (mut got, mut next_log) = (0u64, 0u64);
        use std::io::Write;
        while let Some(chunk) = resp.chunk().await? {
            f.write_all(&chunk)?;
            got += chunk.len() as u64;
            if got >= next_log {
                tracing::info!("Tải ffmpeg: {} / {} MB", got / 1_048_576, total / 1_048_576);
                next_log += 10 * 1_048_576;
            }
        }
        ok = got > 1_000_000;
        if ok {
            break;
        }
    }
    if !ok {
        bail!("không tải được ffmpeg");
    }
    let tmp = bin.join("ffmpeg-extract");
    let _ = std::fs::remove_dir_all(&tmp);
    std::fs::create_dir_all(&tmp)?;
    // Windows 10+ có sẵn tar (bsdtar) đọc được zip
    let mut cmd = tokio::process::Command::new("tar");
    cmd.arg("-xf").arg(&zip).arg("-C").arg(&tmp);
    #[cfg(windows)]
    cmd.creation_flags(0x0800_0000);
    if !cmd.status().await?.success() {
        bail!("giải nén ffmpeg lỗi");
    }
    fn find(dir: &Path, name: &str) -> Option<PathBuf> {
        for e in std::fs::read_dir(dir).ok()?.flatten() {
            let p = e.path();
            if p.is_dir() {
                if let Some(x) = find(&p, name) {
                    return Some(x);
                }
            } else if p.file_name().is_some_and(|n| n.eq_ignore_ascii_case(name)) {
                return Some(p);
            }
        }
        None
    }
    for name in ["ffmpeg.exe", "ffprobe.exe"] {
        if let Some(p) = find(&tmp, name) {
            std::fs::copy(&p, bin.join(name))?;
        }
    }
    let _ = std::fs::remove_dir_all(&tmp);
    let _ = std::fs::remove_file(&zip);
    if !bin.join("ffmpeg.exe").exists() {
        bail!("không thấy ffmpeg.exe trong gói tải về");
    }
    tracing::info!("Đã cài ffmpeg vào {}", bin.display());
    Ok(())
}

/// Dòng trong file danh sách concat của ffmpeg (đường dẫn có dấu ' cần thoát)
pub fn concat_line(path: &Path) -> String {
    format!(
        "file '{}'\n",
        path.to_string_lossy()
            .replace('\\', "/")
            .replace('\'', "'\\''")
    )
}

/// File danh sách ảnh có thời lượng (dùng concat demuxer để tạo lớp phủ thay đổi theo thời gian)
pub fn write_image_list(list: &Path, frames: &[(PathBuf, f64)]) -> Result<()> {
    let mut s = String::from("ffconcat version 1.0\n");
    for (p, d) in frames {
        s += &concat_line(p);
        s += &format!("duration {:.3}\n", d.max(0.001));
    }
    if let Some((p, _)) = frames.last() {
        s += &concat_line(p);
    }
    std::fs::write(list, s)?;
    Ok(())
}
