//! Thử ghép video so sánh hook từ các bản đã dựng: cargo run --example hooks_reel -- <thư mục dự án>
use shortpilot::project::Variant;
#[tokio::main]
async fn main() -> anyhow::Result<()> {
    let dir = std::path::PathBuf::from(std::env::args().nth(1).expect("thư mục dự án"));
    let ff = shortpilot::ffmpeg::Ff::new("", &dir)?;
    let mut vs = vec![];
    for (l, st, end) in [("A", "quote", 4.2), ("B", "moment", 3.4)] {
        let p = dir.join(format!("video-{}.mp4", l.to_lowercase()));
        if p.exists() {
            vs.push(Variant {
                label: l.into(),
                style: st.into(),
                video: p.to_string_lossy().into(),
                hook_end: end,
                duration: 39.0,
            });
        }
    }
    let out = dir.join("hooks-abc.mp4");
    shortpilot::pipeline::hooks_reel(&ff, &vs, "vi", "#a78bfa", &dir.join("work"), &out).await?;
    println!("{}", out.display());
    Ok(())
}
