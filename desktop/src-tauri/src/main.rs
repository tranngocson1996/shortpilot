// ShortPilot desktop (Tauri) — chạy trên macOS và Windows.
// Giao diện HTML trong ../ui gọi các lệnh dưới đây; lõi là thư viện `shortpilot` (dùng chung với CLI).
#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

use serde_json::{json, Value};
use shortpilot::config::Config;
use shortpilot::project::Project;
use shortpilot::script::{self, Script};
use shortpilot::{ffmpeg, tts, Engine};
use std::collections::VecDeque;
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use tauri::menu::{Menu, MenuItem};
use tauri::tray::TrayIconBuilder;
use tauri::{Manager, RunEvent, State, WindowEvent};
use tauri_plugin_autostart::ManagerExt;

// ---------------- Nhật ký (tracing → bộ nhớ, giao diện đọc dần) ----------------

#[derive(Default)]
struct LogState {
    lines: VecDeque<String>,
    total: u64,
}

#[derive(Clone, Default)]
struct LogSink(Arc<Mutex<LogState>>);

impl LogSink {
    fn push(&self, line: &str) {
        let mut st = self.0.lock().unwrap();
        st.lines.push_back(line.trim_end().to_string());
        st.total += 1;
        while st.lines.len() > 3000 {
            st.lines.pop_front();
        }
    }
    fn note(&self, msg: &str) {
        self.push(&format!(
            "[{}] {msg}",
            chrono::Local::now().format("%H:%M:%S")
        ));
    }
    fn last(&self) -> String {
        self.0
            .lock()
            .unwrap()
            .lines
            .back()
            .cloned()
            .unwrap_or_default()
    }
}

impl std::io::Write for LogSink {
    fn write(&mut self, buf: &[u8]) -> std::io::Result<usize> {
        for line in String::from_utf8_lossy(buf).lines() {
            if !line.trim().is_empty() {
                self.push(line);
            }
        }
        Ok(buf.len())
    }
    fn flush(&mut self) -> std::io::Result<()> {
        Ok(())
    }
}

impl<'a> tracing_subscriber::fmt::MakeWriter<'a> for LogSink {
    type Writer = LogSink;
    fn make_writer(&'a self) -> Self::Writer {
        self.clone()
    }
}

// ---------------- Trạng thái app ----------------

struct St {
    data_dir: PathBuf,
    logs: LogSink,
    busy: Mutex<Option<(String, tauri::async_runtime::JoinHandle<()>)>>,
    /// tạm dừng bot Telegram khi đang tự lấy chat_id
    bot_pause: Arc<AtomicBool>,
}

impl St {
    fn cfg_path(&self) -> PathBuf {
        self.data_dir.join("config.toml")
    }
    fn engine(&self) -> Result<Engine, String> {
        Engine::open(&self.data_dir).map_err(err)
    }
}

fn err(e: impl std::fmt::Display) -> String {
    format!("{e:#}")
}

impl St {
    fn is_busy(&self) -> bool {
        self.busy
            .lock()
            .unwrap()
            .as_ref()
            .is_some_and(|(_, h)| !h.inner().is_finished())
    }
}

/// Bot Telegram chạy việc nặng qua cùng hàng đợi với giao diện: chờ rảnh rồi mới chạy
struct DeskRunner(tauri::AppHandle);

impl shortpilot::bot::Runner for DeskRunner {
    fn run(
        &self,
        label: String,
        fut: shortpilot::bot::BoxFut<anyhow::Result<Value>>,
    ) -> shortpilot::bot::BoxFut<anyhow::Result<Value>> {
        let app = self.0.clone();
        Box::pin(async move {
            let st = app.state::<St>();
            while st.is_busy() {
                tokio::time::sleep(std::time::Duration::from_secs(2)).await;
            }
            job(&st, &label, async move {
                fut.await.map_err(|e| format!("{e:#}"))
            })
            .await
            .map_err(|e| anyhow::anyhow!(e))
        })
    }
}

/// Chạy 1 tác vụ dài (mỗi lúc 1 tác vụ, huỷ được), trả kết quả JSON
async fn job<F>(st: &St, label: &str, fut: F) -> Result<Value, String>
where
    F: std::future::Future<Output = Result<Value, String>> + Send + 'static,
{
    if st
        .busy
        .lock()
        .unwrap()
        .as_ref()
        .is_some_and(|(_, h)| !h.inner().is_finished())
    {
        return Err("Đang chạy một tác vụ khác, chờ xong đã.".into());
    }
    st.logs.note(&format!("Bắt đầu: {label}"));
    let (tx, rx) = tokio::sync::oneshot::channel();
    let handle = tauri::async_runtime::spawn(async move {
        let _ = tx.send(fut.await);
    });
    *st.busy.lock().unwrap() = Some((label.to_string(), handle));
    let res = rx.await.unwrap_or_else(|_| Err("Đã huỷ".into()));
    *st.busy.lock().unwrap() = None;
    match &res {
        Ok(_) => st.logs.note(&format!("Xong: {label}")),
        Err(e) => st.logs.note(&format!("Lỗi {label}: {e}")),
    }
    res
}

// ---------------- Lệnh cho giao diện ----------------

#[tauri::command]
fn get_settings(st: State<St>) -> Result<Value, String> {
    let cfg = Config::load_or_default(&st.cfg_path()).map_err(err)?;
    let ff = ffmpeg::locate(&cfg.tools.ffmpeg, &st.data_dir);
    let best = st
        .engine()
        .map(|e| json!({"vi": e.best_voice("vi"), "en": e.best_voice("en")}))
        .unwrap_or_default();
    Ok(json!({
        "best_voice": best,
        "config": cfg,
        "data_dir": st.data_dir,
        "templates": script::templates(),
        "ffmpeg": ff,
        "scene_kinds": script::SCENE_KINDS,
        "music": shortpilot::music::library(),
        // SHORTPILOT_SCREEN=projects|settings|log|project:<id>: mở thẳng màn hình đó (tiện kiểm thử)
        "start": std::env::var("SHORTPILOT_SCREEN").ok(),
    }))
}

#[tauri::command]
fn save_settings(st: State<St>, config: Value, disconnect: Option<String>) -> Result<(), String> {
    let mut cfg: Config = serde_json::from_value(config).map_err(err)?;
    // giá trị app tự ghi (kết nối kênh, TikTok đổi token mỗi lần đăng, chat_id) — giao diện có thể giữ bản cũ
    if let Ok(disk) = Config::load(&st.cfg_path()) {
        let d = disconnect.as_deref().unwrap_or("");
        if d != "youtube" && !disk.secrets.youtube_refresh_token.is_empty() {
            cfg.secrets.youtube_refresh_token = disk.secrets.youtube_refresh_token;
            cfg.youtube.channel_title = disk.youtube.channel_title;
        }
        if d != "tiktok" && !disk.secrets.tiktok_refresh_token.is_empty() {
            cfg.secrets.tiktok_refresh_token = disk.secrets.tiktok_refresh_token;
            cfg.tiktok.user_name = disk.tiktok.user_name;
        }
        // giao diện còn 0 (chưa tải lại sau khi tự lấy chat ID) thì giữ giá trị trên đĩa; nhập tay thì theo giao diện
        if cfg.telegram.chat_id == 0 && disk.telegram.chat_id != 0 {
            cfg.telegram.chat_id = disk.telegram.chat_id;
        }
    }
    cfg.save(&st.cfg_path()).map_err(err)
}

#[tauri::command]
fn status(st: State<St>) -> Value {
    let busy = st
        .busy
        .lock()
        .unwrap()
        .as_ref()
        .filter(|(_, h)| !h.inner().is_finished())
        .map(|(l, _)| l.clone());
    json!({"busy": busy, "last": st.logs.last()})
}

#[tauri::command]
fn logs(st: State<St>, since: u64) -> Value {
    let s = st.logs.0.lock().unwrap();
    let first = s.total - s.lines.len() as u64;
    let skip = since.saturating_sub(first) as usize;
    let lines: Vec<&String> = s.lines.iter().skip(skip).collect();
    json!({"lines": lines, "next": s.total})
}

#[tauri::command]
fn clear_logs(st: State<St>) {
    let mut s = st.logs.0.lock().unwrap();
    s.lines.clear();
}

#[tauri::command]
fn cancel(st: State<St>) {
    if let Some((label, h)) = st.busy.lock().unwrap().take() {
        h.abort();
        st.logs.note(&format!("Đã huỷ: {label}"));
    }
}

#[tauri::command]
fn list_projects(st: State<St>) -> Vec<Project> {
    Project::list(&st.data_dir)
}

#[tauri::command]
fn get_project(st: State<St>, id: String) -> Result<Value, String> {
    let p = Project::load(&st.data_dir, &id).map_err(err)?;
    let dir = p.dir(&st.data_dir);
    let cover = dir.join("cover.jpg");
    let thumb = dir.join("thumb.jpg");
    Ok(
        json!({"project": p, "dir": dir, "cover": cover.exists().then_some(cover), "thumb": thumb.exists().then_some(thumb), "headline": shortpilot::thumb::headline(&p, &dir)}),
    )
}

#[tauri::command]
fn save_script(
    st: State<St>,
    id: String,
    script: Script,
    seconds: Option<u32>,
    voice: Option<String>,
    hook: Option<usize>,
    music: Option<String>,
) -> Result<Project, String> {
    let mut p = Project::load(&st.data_dir, &id).map_err(err)?;
    if p.status == "rendering" {
        return Err("Video đang dựng, chờ xong rồi sửa".into());
    }
    let cfg = Config::load_or_default(&st.cfg_path()).map_err(err)?;
    let lang = p.language.clone();
    p.script = Some(script::normalize(script, &cfg, &lang));
    if let Some(s) = seconds {
        p.seconds = s;
    }
    if let Some(v) = voice {
        p.voice = Some(v);
    }
    if let Some(h) = hook {
        p.hook = h;
    }
    if let Some(m) = music {
        p.music = Some(m).filter(|x| !x.is_empty());
    }
    if p.status != "done" {
        p.status = "ready".into();
    }
    p.save(&st.data_dir).map_err(err)?;
    Ok(p)
}

#[tauri::command]
fn delete_project(st: State<St>, id: String) -> Result<(), String> {
    Project::delete(&st.data_dir, &id).map_err(err)
}

#[tauri::command]
async fn new_project(
    st: State<'_, St>,
    topic: String,
    template: String,
    seconds: u32,
    voice: Option<String>,
    language: Option<String>,
    series: Option<String>,
) -> Result<Value, String> {
    let eng = st.engine()?;
    job(&st, "Viết kịch bản", async move {
        let lang = language.as_deref().unwrap_or("vi");
        match series.filter(|s| !s.is_empty()) {
            // loạt video: chủ đề trống = AI tự chọn chủ đề hợp loạt
            Some(sid) => {
                eng.new_series_episode(&sid, Some(&topic), seconds, voice, lang)
                    .await
            }
            None => {
                eng.new_project(&topic, &template, seconds, voice, lang)
                    .await
            }
        }
        .map(|p| json!(p))
        .map_err(err)
    })
    .await
}

/// Hiệu quả video đã đăng (số liệu đã lưu, không gọi mạng)
#[tauri::command]
fn stats_report(st: State<St>) -> Result<Value, String> {
    Ok(st.engine()?.stats_report())
}

/// Lấy số liệu mới từ YouTube / Facebook / TikTok
#[tauri::command]
async fn refresh_stats(st: State<'_, St>) -> Result<Value, String> {
    let eng = st.engine()?;
    let (n, notes) = eng.refresh_stats(true).await.map_err(err)?;
    Ok(json!({"updated": n, "notes": notes, "report": eng.stats_report()}))
}

#[tauri::command]
fn series_list(st: State<St>) -> Result<Value, String> {
    let eng = st.engine()?;
    let all = Project::list(&st.data_dir);
    Ok(json!(eng
        .series_list()
        .into_iter()
        .map(|s| {
            let eps = all
                .iter()
                .filter(|p| p.series.as_deref() == Some(s.id.as_str()))
                .count();
            let mut v = json!(s);
            v["episodes"] = json!(eps);
            v
        })
        .collect::<Vec<_>>()))
}

#[tauri::command]
fn save_series(st: State<St>, series: shortpilot::series::Series) -> Result<Value, String> {
    st.engine()?
        .save_series(series)
        .map(|s| json!(s))
        .map_err(err)
}

#[tauri::command]
fn delete_series(st: State<St>, id: String) -> Result<(), String> {
    st.engine()?.delete_series(&id).map_err(err)
}

#[tauri::command]
async fn rewrite(st: State<'_, St>, id: String, note: String) -> Result<Value, String> {
    let eng = st.engine()?;
    job(&st, "Viết lại kịch bản", async move {
        eng.rewrite(&id, &note).await.map(|p| json!(p)).map_err(err)
    })
    .await
}

#[tauri::command]
async fn render(st: State<'_, St>, id: String) -> Result<Value, String> {
    let eng = st.engine()?;
    job(&st, "Dựng video", async move {
        eng.render(&id).await.map(|p| json!(p)).map_err(err)
    })
    .await
}

#[tauri::command]
fn get_ideas(st: State<St>) -> Result<Value, String> {
    Ok(json!(st.engine()?.last_ideas()))
}

#[tauri::command]
async fn find_ideas(st: State<'_, St>, language: String, hint: String) -> Result<Value, String> {
    let eng = st.engine()?;
    job(&st, "Tìm chủ đề hot", async move {
        eng.find_ideas(&language, &hint)
            .await
            .map(|l| json!(l))
            .map_err(err)
    })
    .await
}

#[tauri::command]
async fn new_from_idea(
    st: State<'_, St>,
    idea: shortpilot::ideas::Idea,
    template: String,
    seconds: u32,
    voice: Option<String>,
    language: String,
) -> Result<Value, String> {
    let eng = st.engine()?;
    job(&st, "Viết kịch bản từ tin hot", async move {
        eng.new_from_idea(&idea, &template, seconds, voice, &language)
            .await
            .map(|p| json!(p))
            .map_err(err)
    })
    .await
}

#[tauri::command]
async fn render_ab(st: State<'_, St>, id: String) -> Result<Value, String> {
    let eng = st.engine()?;
    job(&st, "Dựng 3 bản hook A/B/C", async move {
        eng.render_ab(&id).await.map(|p| json!(p)).map_err(err)
    })
    .await
}

#[tauri::command]
fn autopilot_status(st: State<St>) -> Result<Value, String> {
    let cfg = Config::load_or_default(&st.cfg_path()).map_err(err)?;
    let a = shortpilot::autopilot::load_state(&st.data_dir);
    Ok(json!({
        "enabled": cfg.autopilot.enabled,
        "next": shortpilot::autopilot::next_run(&cfg.autopilot.times),
        "last_run": a.last_run,
        "last_result": a.last_result,
        "seen": shortpilot::autopilot::load_seen(&st.data_dir).len(),
    }))
}

#[tauri::command]
async fn autopilot_run_now(st: State<'_, St>) -> Result<Value, String> {
    let eng = st.engine()?;
    job(&st, "Tự động: quét tin & làm video", async move {
        eng.autopilot_run().await.map(|v| json!(v)).map_err(err)
    })
    .await
}

#[tauri::command]
fn mark_reviewed(st: State<St>, id: String) -> Result<(), String> {
    let mut p = Project::load(&st.data_dir, &id).map_err(err)?;
    p.reviewed = true;
    p.save(&st.data_dir).map_err(err)
}

#[tauri::command]
fn get_autostart(app: tauri::AppHandle) -> bool {
    app.autolaunch().is_enabled().unwrap_or(false)
}

#[tauri::command]
fn set_autostart(app: tauri::AppHandle, on: bool) -> Result<(), String> {
    let a = app.autolaunch();
    if on { a.enable() } else { a.disable() }.map_err(err)
}

// ---------------- Kênh đăng & Telegram ----------------

#[tauri::command]
async fn fb_pages(
    st: State<'_, St>,
    app_id: String,
    app_secret: String,
    user_token: String,
) -> Result<Value, String> {
    let eng = st.engine()?;
    let list = shortpilot::facebook::list_pages(
        &eng.http,
        &eng.cfg.facebook.graph_version,
        &app_id,
        &app_secret,
        &user_token,
    )
    .await
    .map_err(err)?;
    Ok(json!(list))
}

#[tauri::command]
async fn fb_page_info(st: State<'_, St>) -> Result<Value, String> {
    let eng = st.engine()?;
    let c = &eng.cfg;
    if !eng.connected("facebook") {
        return Err("Chưa kết nối Facebook Page".into());
    }
    shortpilot::facebook::Fb::new(
        &eng.http,
        &c.facebook.graph_version,
        &c.facebook.page_id,
        &c.secrets.facebook_page_token,
    )
    .page_info()
    .await
    .map_err(err)
}

/// Lấy Page + token đã kết nối trong PagePilot trên cùng máy
#[tauri::command]
fn fb_from_pagepilot() -> Result<Value, String> {
    let (id, token) = shortpilot::facebook::from_pagepilot()
        .ok_or("Không thấy Page đã kết nối trong PagePilot trên máy này")?;
    Ok(json!({"id": id, "token": token}))
}

#[tauri::command]
async fn yt_connect(st: State<'_, St>) -> Result<Value, String> {
    let eng = st.engine()?;
    let c = &eng.cfg;
    let rt = shortpilot::youtube::connect(
        &eng.http,
        &c.youtube.client_id,
        &c.secrets.youtube_client_secret,
    )
    .await
    .map_err(err)?;
    let tok = shortpilot::youtube::access_token(
        &eng.http,
        &c.youtube.client_id,
        &c.secrets.youtube_client_secret,
        &rt,
    )
    .await
    .map_err(err)?;
    let ch = shortpilot::youtube::channel(&eng.http, &tok)
        .await
        .map_err(err)?;
    let title = ch["title"].as_str().unwrap_or("").to_string();
    eng.update_config(|c| {
        c.secrets.youtube_refresh_token = rt;
        c.youtube.channel_title = title;
    })
    .map_err(err)?;
    st.logs.note(&format!(
        "Đã kết nối YouTube: {}",
        ch["title"].as_str().unwrap_or("")
    ));
    Ok(ch)
}

#[tauri::command]
async fn yt_info(st: State<'_, St>) -> Result<Value, String> {
    let eng = st.engine()?;
    let c = &eng.cfg;
    let tok = shortpilot::youtube::access_token(
        &eng.http,
        &c.youtube.client_id,
        &c.secrets.youtube_client_secret,
        &c.secrets.youtube_refresh_token,
    )
    .await
    .map_err(err)?;
    shortpilot::youtube::channel(&eng.http, &tok)
        .await
        .map_err(err)
}

#[tauri::command]
async fn tt_connect(st: State<'_, St>) -> Result<Value, String> {
    let eng = st.engine()?;
    let c = &eng.cfg;
    let tk = shortpilot::tiktok::connect(
        &eng.http,
        &c.tiktok.client_key,
        &c.secrets.tiktok_client_secret,
        &c.tiktok.mode,
    )
    .await
    .map_err(err)?;
    let info = shortpilot::tiktok::user_info(&eng.http, &tk.access)
        .await
        .unwrap_or_default();
    let name = info["name"].as_str().unwrap_or("").to_string();
    eng.update_config(|c| {
        c.secrets.tiktok_refresh_token = tk.refresh;
        c.tiktok.user_name = name.clone();
    })
    .map_err(err)?;
    st.logs.note(&format!("Đã kết nối TikTok: {name}"));
    Ok(info)
}

#[tauri::command]
async fn tt_info(st: State<'_, St>) -> Result<Value, String> {
    let eng = st.engine()?;
    let c = &eng.cfg;
    let tk = shortpilot::tiktok::refresh(
        &eng.http,
        &c.tiktok.client_key,
        &c.secrets.tiktok_client_secret,
        &c.secrets.tiktok_refresh_token,
    )
    .await
    .map_err(err)?;
    if !tk.refresh.is_empty() && tk.refresh != c.secrets.tiktok_refresh_token {
        let r = tk.refresh.clone();
        eng.update_config(|c| c.secrets.tiktok_refresh_token = r)
            .map_err(err)?;
    }
    shortpilot::tiktok::user_info(&eng.http, &tk.access)
        .await
        .map_err(err)
}

/// Chờ người dùng nhắn /start cho bot → lưu chat_id
#[tauri::command]
async fn tg_chat_id(st: State<'_, St>) -> Result<Value, String> {
    let eng = st.engine()?;
    let token = eng.cfg.secrets.telegram_bot_token.trim().to_string();
    if token.is_empty() {
        return Err("Chưa nhập token bot".into());
    }
    let tg = shortpilot::telegram::Tg::new(&token, 0);
    let me = tg
        .get_me()
        .await
        .map_err(|_| "Token bot Telegram sai".to_string())?;
    st.bot_pause.store(true, Ordering::Relaxed);
    // đợi vòng đọc tin hiện tại của bot kết thúc
    let r = tokio::time::timeout(std::time::Duration::from_secs(180), tg.wait_chat_id()).await;
    st.bot_pause.store(false, Ordering::Relaxed);
    let (id, name) = r
        .map_err(|_| "Hết 3 phút chờ. Mở Telegram, nhắn /start cho bot rồi bấm lại.".to_string())?
        .map_err(err)?;
    eng.update_config(|c| c.telegram.chat_id = id)
        .map_err(err)?;
    let tg = shortpilot::telegram::Tg::new(&token, id);
    let _ = tg
        .send_text("✅ Đã kết nối ShortPilot. Gõ /help để xem lệnh.")
        .await;
    Ok(json!({"id": id, "name": name, "bot": me["username"]}))
}

#[tauri::command]
async fn publish(st: State<'_, St>, id: String, targets: Vec<String>) -> Result<Value, String> {
    let eng = st.engine()?;
    job(&st, "Đăng video", async move {
        eng.publish(&id, &targets)
            .await
            .map(|p| json!(p))
            .map_err(err)
    })
    .await
}

#[tauri::command]
async fn send_telegram(st: State<'_, St>, id: String) -> Result<Value, String> {
    let eng = st.engine()?;
    job(&st, "Gửi video qua Telegram", async move {
        eng.send_for_review(&id)
            .await
            .map(|_| json!(true))
            .map_err(err)
    })
    .await
}

#[tauri::command]
fn queue_post(st: State<St>, id: String, on: bool) -> Result<Project, String> {
    let eng = st.engine()?;
    if on {
        eng.queue_post(&id).map_err(err)
    } else {
        let mut p = Project::load(&st.data_dir, &id).map_err(err)?;
        p.queued = None;
        p.save(&st.data_dir).map_err(err)?;
        Ok(p)
    }
}

/// Trang "Đăng bài": lịch hôm nay, hàng chờ (kèm giờ sẽ đăng), video chờ duyệt, đã đăng
#[tauri::command]
fn publish_overview(st: State<St>) -> Result<Value, String> {
    let eng = st.engine()?;
    let c = &eng.cfg.publish;
    let dir = &st.data_dir;
    let item = |p: &Project| {
        let thumb = p.dir(dir).join("thumb.jpg");
        let cover = p.dir(dir).join("cover.jpg");
        json!({
            "id": p.id, "title": p.script.as_ref().map(|s| s.title.clone()).unwrap_or(p.topic.clone()),
            "duration": p.duration, "posts": p.posts, "queued": p.queued, "auto": p.auto, "created": p.created,
            "template": p.template,
            "thumb": if thumb.exists() { Some(thumb) } else if cover.exists() { Some(cover) } else { None },
        })
    };
    let all = Project::list(dir);
    let has_video = |p: &Project| p.main_video().is_some();
    let posted_ok = |p: &Project| p.posts.iter().any(|x| x.error.is_none());
    let pending: Vec<Value> = all
        .iter()
        .filter(|p| has_video(p) && !posted_ok(p) && p.queued.is_none() && !p.rejected)
        .map(item)
        .collect();
    let queue = eng.queued();
    let slots = shortpilot::publish::upcoming(c, dir, queue.len().max(6));
    let queue: Vec<Value> = queue
        .iter()
        .enumerate()
        .map(|(i, p)| {
            let mut v = item(p);
            v["slot"] = json!(slots.get(i).map(|(d, t)| format!("{d} {t}")));
            v
        })
        .collect();
    let mut posted: Vec<&Project> = all.iter().filter(|p| posted_ok(p)).collect();
    let last = |p: &Project| {
        p.posts
            .iter()
            .filter(|x| x.error.is_none())
            .map(|x| x.at.clone())
            .max()
            .unwrap_or_default()
    };
    posted.sort_by_key(|p| std::cmp::Reverse(last(p)));
    let posted: Vec<Value> = posted.into_iter().take(40).map(item).collect();
    let connected: Vec<&str> = shortpilot::publish::PLATFORMS
        .iter()
        .map(|(k, _)| *k)
        .filter(|k| eng.connected(k))
        .collect();
    Ok(json!({
        "connected": connected,
        "targets": eng.ready_targets(),
        "telegram": eng.telegram().is_some(),
        "today": shortpilot::publish::today_plan(c, dir).into_iter().map(|(t, d)| json!({"time": t, "done": d})).collect::<Vec<_>>(),
        "upcoming": slots.iter().take(6).map(|(d, t)| format!("{d} {t}")).collect::<Vec<_>>(),
        "next": shortpilot::publish::next_post(c, dir),
        "pending": pending, "queue": queue, "posted": posted,
        "rejected": all.iter().filter(|p| p.rejected).count(),
    }))
}

/// Tạo lô video theo số lượng từng thể loại (quét tin hot → viết → dựng). then: "queue" | "review" | "none".
/// Lưu lại lựa chọn để lần sau và lượt tự động theo giờ dùng cùng tỉ lệ.
#[tauri::command]
async fn batch_create(
    st: State<'_, St>,
    mix: Vec<(String, usize)>,
    then: String,
) -> Result<Value, String> {
    let eng = st.engine()?;
    let total: usize = mix.iter().map(|(_, n)| n).sum();
    if total == 0 {
        return Err("Chọn ít nhất 1 video".into());
    }
    let keep = mix.clone();
    eng.update_config(|c| c.autopilot.mix = keep.into_iter().collect())
        .map_err(err)?;
    let eng = st.engine()?;
    job(&st, &format!("Tạo lô {total} video"), async move {
        let then = Some(then.as_str()).filter(|t| !t.is_empty());
        eng.autopilot_mix(&mix, then)
            .await
            .map(|v| json!(v.len()))
            .map_err(err)
    })
    .await
}

/// Bỏ (không đăng) / lấy lại video
#[tauri::command]
fn reject_post(st: State<St>, id: String, on: bool) -> Result<(), String> {
    let mut p = Project::load(&st.data_dir, &id).map_err(err)?;
    p.rejected = on;
    if on {
        p.queued = None;
    }
    p.save(&st.data_dir).map_err(err)
}

/// Tạo lại ảnh bìa (text trống = tự lấy chữ cảnh mở đầu)
#[tauri::command]
async fn make_thumb(st: State<'_, St>, id: String, text: String) -> Result<String, String> {
    let mut p = Project::load(&st.data_dir, &id).map_err(err)?;
    p.thumb_text = Some(text.trim().to_string()).filter(|t| !t.is_empty());
    p.save(&st.data_dir).map_err(err)?;
    // để trống chữ = nhờ AI thiết kế lại từ đầu (tít, hình, màu mới)
    if p.thumb_text.is_none() {
        let _ = std::fs::remove_file(p.dir(&st.data_dir).join("thumb.json"));
    }
    let eng = st.engine()?;
    let f = eng.make_thumbnail(&id).await.map_err(err)?;
    Ok(f.to_string_lossy().to_string())
}

#[tauri::command]
fn publish_status(st: State<St>) -> Result<Value, String> {
    let eng = st.engine()?;
    let connected: Vec<&str> = shortpilot::publish::PLATFORMS
        .iter()
        .map(|(k, _)| *k)
        .filter(|k| eng.connected(k))
        .collect();
    Ok(json!({
        "connected": connected,
        "queue": eng.queued().iter().map(|p| json!({"id": p.id, "title": p.script.as_ref().map(|s| s.title.clone()).unwrap_or(p.topic.clone())})).collect::<Vec<_>>(),
        "next": shortpilot::publish::next_post(&eng.cfg.publish, &st.data_dir),
        "telegram": eng.telegram().is_some(),
        "tiktok_redirect": shortpilot::tiktok::REDIRECT_URI,
    }))
}

/// Bộ hẹn giờ chạy nền: 30 giây kiểm tra 1 lần, đến giờ thì chạy 1 lượt tự động
fn spawn_scheduler(app: tauri::AppHandle) {
    tauri::async_runtime::spawn(async move {
        loop {
            tokio::time::sleep(std::time::Duration::from_secs(30)).await;
            let st = app.state::<St>();
            let Ok(eng) = st.engine() else { continue };
            // giờ đăng: đăng video đầu hàng chờ
            if !st.is_busy() {
                if let Some(key) = shortpilot::publish::post_due(&eng.cfg.publish, &st.data_dir) {
                    shortpilot::publish::mark_post_done(&st.data_dir, &key);
                    if !eng.queued().is_empty() {
                        st.logs.note(&format!("Đến giờ đăng ({key})"));
                        let Ok(eng2) = st.engine() else { continue };
                        let r = job(&st, "Đăng video theo lịch", async move {
                            eng2.publish_next().await.map(|p| json!(p)).map_err(err)
                        })
                        .await;
                        if let Some(tg) = eng.telegram() {
                            let msg = match &r {
                                Ok(v) => format!(
                                    "📣 Đã đăng theo lịch: {}",
                                    v["script"]["title"].as_str().unwrap_or("")
                                ),
                                Err(e) => format!("❌ Đăng theo lịch lỗi: {e}"),
                            };
                            let _ = tg.send_text(&msg).await;
                        }
                    }
                }
            }
            // số liệu video đã đăng: 6 giờ cập nhật 1 lần (để tự học)
            if shortpilot::stats::due(&st.data_dir) {
                if let Ok(e) = st.engine() {
                    tauri::async_runtime::spawn(async move {
                        if let Err(err) = e.refresh_stats(false).await {
                            tracing::warn!("Số liệu: {err:#}");
                        }
                    });
                }
            }
            if !eng.cfg.autopilot.enabled {
                continue;
            }
            let mut ast = shortpilot::autopilot::load_state(&st.data_dir);
            let Some(key) = shortpilot::autopilot::due(&eng.cfg.autopilot.times, &ast) else {
                continue;
            };
            if st
                .busy
                .lock()
                .unwrap()
                .as_ref()
                .is_some_and(|(_, h)| !h.inner().is_finished())
            {
                continue; // đang bận việc khác, lát kiểm tra lại
            }
            ast.done.push(key.clone());
            let keep = ast.done.len().saturating_sub(60);
            ast.done.drain(..keep);
            shortpilot::autopilot::save_state(&st.data_dir, &ast);
            st.logs.note(&format!("Đến giờ tự động ({key})"));
            let _ = job(&st, "Tự động: quét tin & làm video", async move {
                eng.autopilot_run()
                    .await
                    .map(|v| json!(v.len()))
                    .map_err(err)
            })
            .await;
        }
    });
}

fn show_main(app: &tauri::AppHandle) {
    if let Some(w) = app.get_webview_window("main") {
        let _ = w.show();
        let _ = w.unminimize();
        let _ = w.set_focus();
    }
}

#[tauri::command]
async fn check(st: State<'_, St>) -> Result<Value, String> {
    let eng = st.engine()?;
    job(&st, "Kiểm tra kết nối", async move {
        let r = eng.check().await;
        Ok(json!(r
            .into_iter()
            .map(|(n, ok, d)| json!({"name": n, "ok": ok, "detail": d}))
            .collect::<Vec<_>>()))
    })
    .await
}

#[tauri::command]
async fn voices(st: State<'_, St>, locale: String) -> Result<Value, String> {
    let eng = st.engine()?;
    // giọng Edge (miễn phí) + giọng Google (khi có key)
    let mut out: Vec<Value> = tts::voices(&eng.http, &locale)
        .await
        .unwrap_or_default()
        .into_iter()
        .map(|v| json!({"id": v.id, "gender": v.gender, "locale": v.locale, "provider": "Edge"}))
        .collect();
    // giọng Bambu chạy trên máy, không cần mạng (tự tải lần đầu dùng)
    if locale.starts_with("vi") {
        out.extend(shortpilot::bambu::voices().into_iter().map(|v| json!({"id": v.id, "gender": v.gender, "locale": v.locale, "provider": "Bambu", "name": v.name})));
    }
    let key = eng.cfg.secrets.google_tts_key.trim().to_string();
    if !key.is_empty() {
        let lang = if locale.contains('-') {
            locale.clone()
        } else if locale == "vi" {
            "vi-VN".into()
        } else {
            locale.clone()
        };
        match shortpilot::google_tts::voices(&eng.http, &key, &lang).await {
            Ok(vs) => out.extend(vs.into_iter().map(|v| json!({"id": v.id, "gender": v.gender, "locale": v.locale, "provider": "Google"}))),
            Err(e) => tracing::warn!("Không lấy được giọng Google: {e:#}"),
        }
    }
    // giọng hệ thống (máy đọc) không đưa vào danh sách chọn: nghe quá máy
    let ek = eng.cfg.secrets.elevenlabs_key.trim().to_string();
    if !ek.is_empty() && locale.starts_with("vi") {
        match shortpilot::eleven::voices(&eng.http, &ek).await {
            Ok(vs) => out.extend(vs.into_iter().map(|v| json!({"id": v.id, "gender": v.gender, "locale": "multi", "provider": "ElevenLabs", "name": v.name}))),
            Err(e) => tracing::warn!("Không lấy được giọng ElevenLabs: {e:#}"),
        }
    }
    if out.is_empty() {
        return Err("Không lấy được danh sách giọng".into());
    }
    Ok(json!(out))
}

/// Tải (nếu chưa có) 1 bài trong kho nhạc miễn phí để nghe thử
#[tauri::command]
async fn preview_music(st: State<'_, St>, id: String) -> Result<PathBuf, String> {
    let eng = st.engine()?;
    let t = shortpilot::music::library()
        .iter()
        .find(|t| t.id == id)
        .ok_or("Không có bài này")?;
    shortpilot::music::ensure(&eng.http, &eng.data_dir, t)
        .await
        .map_err(err)
}

#[tauri::command]
async fn preview_voice(
    st: State<'_, St>,
    text: String,
    voice: String,
    rate: String,
) -> Result<String, String> {
    let eng = st.engine()?;
    let sp = tts::speak_any(
        &eng.http,
        &shortpilot::tts::Keys::from(&eng.cfg),
        &text,
        &voice,
        &rate,
        "+0Hz",
    )
    .await
    .map_err(err)?;
    let p = st.data_dir.join(format!(
        "preview-{}.{}",
        chrono::Local::now().timestamp_millis(),
        sp.ext
    ));
    // xoá bản nghe thử cũ
    for e in std::fs::read_dir(&st.data_dir)
        .into_iter()
        .flatten()
        .flatten()
    {
        if e.file_name().to_string_lossy().starts_with("preview-") {
            let _ = std::fs::remove_file(e.path());
        }
    }
    std::fs::write(&p, sp.audio).map_err(err)?;
    Ok(p.to_string_lossy().to_string())
}

#[tauri::command]
async fn list_models(
    st: State<'_, St>,
    base_url: String,
    api_key: String,
) -> Result<Vec<String>, String> {
    let eng = st.engine()?;
    let p = shortpilot::config::LlmProvider {
        name: "test".into(),
        base_url,
        api_key,
        model: "auto".into(),
        enabled: true,
    };
    eng.llm().list_models(&p).await.map_err(err)
}

fn main() {
    let data_dir = shortpilot::default_data_dir();
    let _ = std::fs::create_dir_all(&data_dir);
    let sink = LogSink::default();
    {
        use tracing_subscriber::prelude::*;
        let filter = tracing_subscriber::EnvFilter::try_from_default_env()
            .unwrap_or_else(|_| "info,usvg=error,resvg=error,fontdb=error".into());
        let ui = tracing_subscriber::fmt::layer()
            .with_writer(sink.clone())
            .with_ansi(false)
            .with_target(false)
            .without_time();
        let stdout = tracing_subscriber::fmt::layer().with_target(false);
        tracing_subscriber::registry()
            .with(filter)
            .with(ui)
            .with(stdout)
            .init();
    }
    let app = tauri::Builder::default()
        .plugin(tauri_plugin_opener::init())
        .plugin(tauri_plugin_dialog::init())
        .plugin(tauri_plugin_autostart::init(
            tauri_plugin_autostart::MacosLauncher::LaunchAgent,
            None,
        ))
        // tự cập nhật: tải bản mới (có chữ ký) từ repo shortpilot-releases, cài rồi mở lại
        .plugin(tauri_plugin_updater::Builder::new().build())
        .plugin(tauri_plugin_process::init())
        .manage(St {
            data_dir,
            logs: sink,
            busy: Mutex::new(None),
            bot_pause: Arc::new(AtomicBool::new(false)),
        })
        .invoke_handler(tauri::generate_handler![
            stats_report,
            refresh_stats,
            series_list,
            save_series,
            delete_series,
            get_settings,
            save_settings,
            status,
            logs,
            clear_logs,
            cancel,
            list_projects,
            get_project,
            save_script,
            delete_project,
            new_project,
            rewrite,
            render,
            check,
            autopilot_status,
            autopilot_run_now,
            mark_reviewed,
            get_autostart,
            set_autostart,
            render_ab,
            get_ideas,
            find_ideas,
            new_from_idea,
            voices,
            preview_voice,
            preview_music,
            list_models,
            fb_pages,
            fb_page_info,
            fb_from_pagepilot,
            yt_connect,
            yt_info,
            tt_connect,
            tt_info,
            tg_chat_id,
            publish,
            send_telegram,
            queue_post,
            make_thumb,
            publish_overview,
            batch_create,
            reject_post,
            publish_status
        ])
        .setup(|app| {
            // icon trên thanh menu (macOS) / khay hệ thống (Windows): đóng cửa sổ app vẫn chạy để tự động làm video
            let open = MenuItem::with_id(app, "open", "Mở ShortPilot", true, None::<&str>)?;
            let quit = MenuItem::with_id(app, "quit", "Thoát ShortPilot", true, None::<&str>)?;
            let menu = Menu::with_items(app, &[&open, &quit])?;
            TrayIconBuilder::new()
                .icon(app.default_window_icon().unwrap().clone())
                .tooltip("ShortPilot")
                .menu(&menu)
                .on_menu_event(|app, ev| match ev.id.as_ref() {
                    "open" => show_main(app),
                    "quit" => app.exit(0),
                    _ => {}
                })
                .build(app)?;
            spawn_scheduler(app.handle().clone());
            // bot Telegram chạy nền (nhận lệnh, nút duyệt)
            {
                let st = app.state::<St>();
                let runner: Arc<dyn shortpilot::bot::Runner> =
                    Arc::new(DeskRunner(app.handle().clone()));
                tauri::async_runtime::spawn(shortpilot::bot::run(
                    st.data_dir.clone(),
                    runner,
                    st.bot_pause.clone(),
                ));
            }
            Ok(())
        })
        .on_window_event(|w, ev| {
            if let WindowEvent::CloseRequested { api, .. } = ev {
                api.prevent_close();
                let _ = w.hide();
            }
        })
        .build(tauri::generate_context!())
        .expect("không mở được ShortPilot");
    app.run(|handle, ev| {
        #[cfg(target_os = "macos")]
        if let RunEvent::Reopen { .. } = ev {
            show_main(handle);
        }
        let _ = (handle, &ev);
    });
}
