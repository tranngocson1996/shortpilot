//! cargo run --example repo_shot -- owner/repo "đoạn cần tìm" ...
#[tokio::main]
async fn main() -> anyhow::Result<()> {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let http = reqwest::Client::new();
    let (info, raw, html) = shortpilot::repo::fetch(&http, &args[0]).await?;
    println!(
        "{} ⭐{} {} | README {} ký tự",
        info.full_name,
        info.stars,
        info.language,
        raw.len()
    );
    let work = std::env::temp_dir().join("sp-repo-test");
    std::fs::create_dir_all(&work)?;
    let b = shortpilot::toon::find_browser("").expect("browser");
    let t = std::time::Instant::now();
    let (tiles, h, rects, _images) =
        shortpilot::repo::shoot(&b, &work, &info.full_name, &html, &args[1..].to_vec()).await?;
    println!(
        "{} mảnh, cao {h}px, {:?} trong {:.1}s",
        tiles.len(),
        rects,
        t.elapsed().as_secs_f64()
    );
    Ok(())
}
