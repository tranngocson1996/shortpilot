//! Dựng thử 4 block HyperFrames qua đường của app (data dir tạm)
#[tokio::main]
async fn main() -> anyhow::Result<()> {
    let data = std::path::PathBuf::from("/tmp/sp-data");
    let out = std::env::temp_dir().join("sp-hf-blocks");
    std::fs::create_dir_all(&out)?;
    let http = reqwest::Client::new();
    let ff = shortpilot::ffmpeg::Ff::new("", &data)?;
    let browser = shortpilot::toon::find_browser("").expect("browser");
    let v = |xs: &[&str]| xs.iter().map(|x| x.to_string()).collect::<Vec<_>>();
    let cases = [
        (
            "ai_chat",
            "Hỏi AI",
            v(&[
                "Docker khác máy ảo ở điểm nào?",
                "Docker dùng chung nhân hệ điều hành nên nhẹ, khởi động trong vài giây.",
                "Máy ảo giả lập cả một máy tính.",
                "Điểm khác chính:",
                "Container chỉ vài chục MB",
                "Bật lên trong 1–2 giây",
            ]),
        ),
        (
            "ai_table",
            "So sánh",
            v(&[
                "Nên học ngôn ngữ nào để làm AI?",
                "Tuỳ mục tiêu, nhưng đây là lựa chọn phổ biến nhất.",
                "Mới bắt đầu | Python | Dễ đọc, nhiều thư viện",
                "Web AI | TypeScript | Chạy cả trình duyệt",
                "Tốc độ cao | Rust | Nhanh, an toàn",
            ]),
        ),
        (
            "notes",
            "Bài học",
            v(&[
                "Điều không ai nói",
                "khi học lập trình.",
                "code chạy được chưa phải xong",
                "đọc lỗi kỹ hơn đọc tutorial",
                "commit nhỏ, commit thường xuyên",
                "hỏi AI nhưng phải hiểu",
            ]),
        ),
    ];
    for (id, text, items) in cases {
        let o = out.join(format!("{id}.mp4"));
        let t = std::time::Instant::now();
        shortpilot::hf::render_block(&http, &data, &ff, &browser, id, text, &items, "vi", 7.0, &o)
            .await?;
        println!("{id}: {:.1}s → {}", t.elapsed().as_secs_f64(), o.display());
    }
    Ok(())
}
