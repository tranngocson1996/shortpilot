//! Thử tìm ảnh thật: cargo run --example img_find -- "Tesla Cybertruck"
#[tokio::main]
async fn main() {
    let q = std::env::args()
        .nth(1)
        .unwrap_or_else(|| "server room".into());
    let http = reqwest::Client::new();
    let dir = std::env::temp_dir();
    let mut used = std::collections::HashSet::new();
    match shortpilot::images::find(&http, &q, &dir, "img-test", &mut used).await {
        Some(f) => println!("{} | {}", f.path.display(), f.credit),
        None => println!("không có"),
    }
}
