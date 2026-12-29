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
