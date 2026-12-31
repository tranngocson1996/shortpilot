//! Kiểm thử giao diện Cài đặt: bấm từng ô tích, kiểm tra trạng thái + giá trị lưu + backend đọc được
use serde_json::{json, Value};
#[tokio::main]
async fn main() -> anyhow::Result<()> {
    let dir = shortpilot::default_data_dir();
    let cfg = shortpilot::config::Config::load_or_default(&dir.join("config.toml"))?;
    let work = std::env::temp_dir().join("sp-ui-test");
    let _ = std::fs::remove_dir_all(&work);
    std::fs::create_dir_all(&work)?;
    for f in ["app.js", "style.css"] {
        std::fs::copy(format!("desktop/ui/{f}"), work.join(f))?;
    }
    let settings = json!({"config": cfg, "data_dir": "/tmp", "templates": shortpilot::script::templates(), "ffmpeg": "/usr/bin/ffmpeg",
        "scene_kinds": shortpilot::script::SCENE_KINDS, "start": null, "best_voice": {"vi": "vi-VN-NamMinhNeural", "en": "en-US-AndrewMultilingualNeural"}});
    let stub = format!(
        r#"<script>
window.__disk = {s};
window.__saved = [];
window.__TAURI__ = {{ core: {{ convertFileSrc: (p) => p, invoke: async (cmd, args) => {{
  switch (cmd) {{
    case "get_settings": {{ const v = JSON.parse(JSON.stringify(window.__disk)); return v; }}
    case "save_settings": window.__saved.push(JSON.parse(JSON.stringify(args))); window.__disk.config = JSON.parse(JSON.stringify(args.config)); return null;
    case "voices": return [];
    case "publish_status": return {{ connected: [], queue: [], next: "-", telegram: false, tiktok_redirect: "" }};
    case "get_autostart": return false;
    case "status": return {{ busy: null, last: "" }};
    case "logs": return {{ lines: [], next: 0 }};
    case "list_projects": return [];
    default: return null;
  }} }} }},
  opener: {{ openUrl() {{}}, openPath() {{}}, revealItemInDir() {{}} }}, dialog: {{ open: async () => null }},
  app: {{ getVersion: async () => "0.0.0" }}, updater: {{ check: async () => null }}, process: {{ relaunch() {{}} }} }};
</script>"#,
        s = settings
    );
    let html = std::fs::read_to_string("desktop/ui/index.html")?.replace(
        r#"<script src="app.js"></script>"#,
        &format!("{stub}<script src=\"app.js\"></script>"),
    );
    std::fs::write(work.join("index.html"), html)?;
    let bin = shortpilot::toon::find_browser("").expect("không có Chrome/Edge");
    let mut b = shortpilot::cdp::Browser::launch(&bin, &work).await?;
    b.call(
        "Page.navigate",
        json!({"url": format!("file://{}", work.join("index.html").display())}),
    )
    .await?;
    tokio::time::sleep(std::time::Duration::from_secs(2)).await;
    let js = r#"(async () => {
      const sleep = (ms) => new Promise((r) => setTimeout(r, ms));
      go("settings"); await sleep(1200);
      const ids = [...document.querySelectorAll('#settings input[type=checkbox]')].map((el) => el.dataset.p ? `[data-p="${el.dataset.p}"]` : el.id ? `#${el.id}` : el.dataset.tgt ? `[data-tgt="${el.dataset.tgt}"]` : null).filter(Boolean);
      const out = [];
      for (const sel of ids) {
        const el = document.querySelector(sel); if (!el) { out.push({ sel, err: "mất phần tử" }); continue; }
        const before = el.checked; const lab = el.id ? document.querySelector(`label[for="${el.id}"]`) : null; (lab || el).click(); await sleep(700);
        const now = document.querySelector(sel);
        const p = el.dataset.p;
        out.push({ sel, before, after: now ? now.checked : null, cfg: p ? getPath(CFG, p) : null, saved: p && window.__saved.length ? getPath(window.__saved.at(-1).config, p) : null });
      }
      // mở lại trang Cài đặt (tải lại cấu hình đã lưu) xem còn giữ không
      go("settings"); await sleep(1200);
      for (const r of out) { const el = document.querySelector(r.sel); r.reopen = el ? el.checked : null; }
      return { out, last: window.__saved.at(-1)?.config || null, nsaved: window.__saved.length };
    })()"#;
    let r = b.eval(js).await?;
    b.close().await;
    let mut bad = 0;
    for x in r["out"].as_array().unwrap_or(&vec![]) {
        let ok = x["before"] != x["after"]
            && (x["cfg"].is_null() || x["cfg"] == x["after"])
            && (x["saved"].is_null() || x["saved"] == x["after"])
            && x["reopen"] == x["after"];
        if !ok {
            bad += 1;
        }
        println!(
            "{} {:<38} trước={} sau={} CFG={} lưu={} mở lại={}",
            if ok { "✅" } else { "❌" },
            x["sel"].as_str().unwrap_or(""),
            x["before"],
            x["after"],
            x["cfg"],
            x["saved"],
            x["reopen"]
        );
    }
    println!("số lần lưu: {}", r["nsaved"]);
    if let Some(last) = r.get("last").filter(|v| !v.is_null()) {
        match serde_json::from_value::<shortpilot::config::Config>(last.clone()) {
            Ok(_) => println!("✅ backend đọc được bản lưu"),
            Err(e) => println!("❌ BACKEND TỪ CHỐI BẢN LƯU: {e}"),
        }
    }
    println!("{} ô lỗi", bad);
    let _: Value = Value::Null;
    Ok(())
}
