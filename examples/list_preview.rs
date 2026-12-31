//! Dựng thử trang list.html với vài repo thật (không cần AI), xuất khung hình mẫu
use serde_json::json;
#[tokio::main]
async fn main() -> anyhow::Result<()> {
    let work = std::env::temp_dir().join("sp-list-preview");
    let _ = std::fs::remove_dir_all(&work);
    std::fs::create_dir_all(&work)?;
    let http = reqwest::Client::builder()
        .user_agent("shortpilot")
        .build()?;
    let mut repos = vec![];
    for (k, f) in ["remotion-dev/remotion", "mrdoob/three.js", "3b1b/manim"]
        .iter()
        .enumerate()
    {
        repos.push(shortpilot::listicle::fetch_repo(&http, f, &work, k).await?);
    }
    repos[0].name = "Remotion".into();
    repos[1].name = "three.js".into();
    repos[2].name = "Manim".into();
    println!(
        "{:?}",
        repos
            .iter()
            .map(|r| (
                &r.full,
                r.stars,
                &r.created,
                &r.license,
                &r.og,
                r.cmds.len(),
                r.snippet.len()
            ))
            .collect::<Vec<_>>()
    );
    let fr = |s: f64| (s * 30.0) as u64;
    let mut scenes = vec![
        json!({"idx": 0, "kind": "list_intro", "frames": fr(3.0), "dur": 3.0, "text": "3 repo GitHub|làm video", "items": []}),
        json!({"idx": 1, "kind": "list_item", "n": 0, "enter": true, "widget": "card", "frames": fr(2.6), "dur": 2.6, "text": "Viết *React*, ra video", "tag": "TypeScript · Remotion License"}),
        json!({"idx": 2, "kind": "list_item", "n": 0, "widget": "stars", "frames": fr(2.6), "dur": 2.6, "text": "5 năm|đã hơn 30k sao"}),
        json!({"idx": 3, "kind": "list_item", "n": 0, "widget": "terminal", "frames": fr(3.2), "dur": 3.2, "text": "Cài bằng *một dòng*", "code": repos[0].cmds.join("\n")}),
        json!({"idx": 4, "kind": "list_item", "n": 1, "enter": true, "widget": "code", "frames": fr(3.2), "dur": 3.2, "text": "Cảnh 3D trong *trình duyệt*", "code": repos[1].snippet, "file": "main.js"}),
        json!({"idx": 5, "kind": "list_item", "n": 2, "enter": true, "widget": "check", "frames": fr(3.0), "dur": 3.0, "text": "Hợp với *ai*?", "items": ["Làm video giải thích toán", "Hình tự biến hình, đồ thị tự vẽ", "MIT · miễn phí, dùng thương mại thoải mái"]}),
        json!({"idx": 6, "kind": "graph", "frames": fr(3.4), "dur": 3.4, "text": "Sao tăng theo *cấp số nhân*", "items": ["thời gian", "số sao", "y = eˣ"], "widget_arg": "exp"}),
        json!({"idx": 7, "kind": "morph", "frames": fr(4.0), "dur": 4.0, "text": "Code thành *video*", "items": ["Code", "Khung hình", "Video"]}),
        json!({"idx": 8, "kind": "list_outro", "frames": fr(3.4), "dur": 3.4, "text": "Lưu lại|lúc cần mở ra", "items": []}),
    ];
    for s in scenes.iter_mut() {
        if s.get("n").is_none() {
            s["n"] = json!(-1);
        }
    }
    let spec = json!({"page": "list.html", "fps": 30, "lang": "vi", "handle": "@kenhcuaban", "theme": std::env::args().nth(1).unwrap_or("light".into()), "repos": shortpilot::listicle::spec_repos(&repos), "scenes": scenes});
    let browser = shortpilot::toon::find_browser("").expect("Chrome/Edge");
    shortpilot::toon::render_frames(&browser, &spec, &work).await?;
    println!("{}", work.display());
    Ok(())
}
