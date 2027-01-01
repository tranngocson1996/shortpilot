//! Bot Telegram chạy nền (giống PagePilot): gửi video chờ duyệt kèm nút 🚀 Đăng / 🗓 Xếp lịch / 🔁 Làm lại / ❌ Bỏ,
//! reply vào video để yêu cầu sửa, nhắn chủ đề hoặc link GitHub để làm video mới, và các lệnh /ideas /auto /queue /status.
use crate::config::Config;
use crate::project::Project;
use crate::publish::label;
use crate::telegram::Tg;
use crate::{autopilot, Engine};
use anyhow::{Context, Result};
use serde_json::{json, Value};
use std::future::Future;
use std::path::{Path, PathBuf};
use std::pin::Pin;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;
use std::time::Duration;

pub type BoxFut<T> = Pin<Box<dyn Future<Output = T> + Send>>;

/// Chạy việc nặng (viết kịch bản, dựng, đăng) — app desktop chạy qua hàng đợi chung để không dựng 2 video cùng lúc
pub trait Runner: Send + Sync {
    fn run(&self, label: String, fut: BoxFut<Result<Value>>) -> BoxFut<Result<Value>>;
}

/// Runner cho CLI: mỗi lúc 1 việc
#[derive(Default)]
pub struct Serial(Arc<tokio::sync::Mutex<()>>);

impl Runner for Serial {
    fn run(&self, label: String, fut: BoxFut<Result<Value>>) -> BoxFut<Result<Value>> {
        let m = self.0.clone();
        Box::pin(async move {
            let _g = m.lock().await;
            tracing::info!("Bắt đầu: {label}");
            fut.await
        })
    }
}

const HELP: &str = "ShortPilot bot\n\n\
✍️ Nhắn 1 chủ đề (vd: Docker là gì) → làm video\n\
🎙 Hoặc gửi tin nhắn thoại nói chủ đề / góp ý\n\
🔗 Nhắn link GitHub → video review repo\n\
↩️ Reply vào video + góp ý → viết lại và dựng lại\n\n\
/ideas – chủ đề hot, bấm số để làm\n\
/auto – chạy tự động ngay (quét tin, làm video)\n\
/batch 5 – tạo lô 5 video, gửi từng video để duyệt\n\
/queue – video đang chờ đăng\n\
/status – tình trạng\n\
/thongke – video nào hiệu quả, thể loại nào nên làm nhiều\n\
/loat – các loạt video; /loat 1 – làm tập tiếp theo của loạt số 1\n\
/auto_on – video tự động làm xong thì đăng luôn\n\
/auto_off – quay lại duyệt từng video\n\n\
Mỗi video: 🚀 Đăng ngay · 🗓 Xếp lịch · 🔁 Làm lại · ❌ Bỏ";

fn tg_of(cfg: &Config) -> Option<Tg> {
    let t = cfg.secrets.telegram_bot_token.trim();
    (!t.is_empty() && cfg.telegram.chat_id != 0).then(|| Tg::new(t, cfg.telegram.chat_id))
}

fn short(s: &str, n: usize) -> String {
    let t: String = s.chars().take(n).collect();
    if s.chars().count() > n {
        format!("{t}…")
    } else {
        t
    }
}

impl Engine {
    pub fn telegram(&self) -> Option<Tg> {
        tg_of(&self.cfg)
    }

    /// Gửi video qua Telegram kèm nút duyệt
    pub async fn send_for_review(&self, id: &str) -> Result<()> {
        let tg = self
            .telegram()
            .context("Chưa kết nối bot Telegram (Cài đặt → Telegram)")?;
        let mut p = Project::load(&self.data_dir, id)?;
        tg.typing("upload_video").await;
        let file = self.telegram_copy(&p).await?;
        let s = p.script.clone().unwrap_or_default();
        let targets = self.ready_targets();
        let to = if targets.is_empty() {
            "chưa kết nối kênh đăng nào".to_string()
        } else {
            targets
                .iter()
                .map(|t| label(t))
                .collect::<Vec<_>>()
                .join(", ")
        };
        let caption =
            format!(
            "🎬 {}\n\n{}\n{}\n\n⏱ {:.0}s · {} · đăng lên: {to}\n↩️ Reply tin này để yêu cầu sửa",
            s.title,
            short(&s.caption, 500),
            s.hashtags.join(" "),
            p.duration,
            if p.auto { "🤖 tự động" } else { "làm tay" },
        );
        let mut row1 =
            vec![json!({"text": "🚀 Đăng ngay", "callback_data": format!("pub:{}", p.id)})];
        if self.cfg.publish.has_schedule() {
            row1.push(json!({"text": "🗓 Xếp lịch", "callback_data": format!("q:{}", p.id)}));
        }
        let buttons = json!([
            row1,
            [{"text": "🔁 Làm lại", "callback_data": format!("re:{}", p.id)}, {"text": "❌ Bỏ", "callback_data": format!("no:{}", p.id)}]
        ]);
        let thumb = self.thumbnail(&p).await;
        let mid = tg
            .send_video(&file, &caption, Some(buttons), thumb.as_deref())
            .await?;
        p.tg_msg = Some(mid);
        p.save(&self.data_dir)?;
        Ok(())
    }

    /// Sau khi chế độ tự động dựng xong 1 video: tự đăng (bật "đăng luôn") hoặc gửi Telegram chờ duyệt
    pub async fn after_auto_render(&self, id: &str) {
        let targets = self.ready_targets();
        let tg = self.telegram();
        if self.cfg.publish.auto && !targets.is_empty() {
            if self.cfg.publish.has_schedule() {
                if self.queue_post(id).is_ok() {
                    let next = crate::publish::next_post(&self.cfg.publish, &self.data_dir);
                    tracing::info!("Tự động: đã xếp lịch đăng ({next})");
                    if let (Some(tg), Ok(p)) = (tg, Project::load(&self.data_dir, id)) {
                        let t = p.script.map(|s| s.title).unwrap_or_default();
                        let _ = tg
                            .send_text(&format!("🗓 Đã xếp lịch đăng {next}: {t}"))
                            .await;
                    }
                }
            } else {
                let r = self.publish_with(id, &targets, true).await;
                if let Some(tg) = tg {
                    let _ = tg.send_text(&publish_report(&r)).await;
                }
            }
        } else if tg.is_some() {
            if let Err(e) = self.send_for_review(id).await {
                tracing::warn!("Không gửi được video qua Telegram: {e:#}");
            }
        }
    }
}

fn publish_report(r: &Result<Project>) -> String {
    match r {
        Ok(p) => {
            let title = p
                .script
                .as_ref()
                .map(|s| s.title.clone())
                .unwrap_or_default();
            let lines: Vec<String> = p
                .posts
                .iter()
                .map(|x| match &x.error {
                    None if x.url.is_empty() => format!(
                        "✅ {}: đã gửi vào hộp nháp, mở app TikTok để bấm đăng",
                        label(&x.platform)
                    ),
                    None => format!("✅ {}: {}", label(&x.platform), x.url),
                    Some(e) => format!("❌ {}: {}", label(&x.platform), short(e, 200)),
                })
                .collect();
            format!("📣 Đã đăng: {title}\n{}", lines.join("\n"))
        }
        Err(e) => format!("❌ Đăng lỗi:\n{}", short(&format!("{e:#}"), 900)),
    }
}

/// Vòng lặp bot. Đọc lại cấu hình mỗi vòng (đổi token/chat trong app là bot nhận ngay).
/// `pause` = true khi app đang tự lấy chat_id (tránh 2 nơi cùng đọc tin).
pub async fn run(data_dir: PathBuf, runner: Arc<dyn Runner>, pause: Arc<AtomicBool>) {
    let mut offset = 0i64;
    let mut active = String::new();
    loop {
        let cfg = Config::load_or_default(&data_dir.join("config.toml")).unwrap_or_default();
        let Some(tg) = tg_of(&cfg).filter(|_| !pause.load(Ordering::Relaxed)) else {
            tokio::time::sleep(Duration::from_secs(5)).await;
            continue;
        };
        let key = format!(
            "{}:{}",
            cfg.secrets.telegram_bot_token, cfg.telegram.chat_id
        );
        if key != active {
            active = key;
            offset = 0;
            tg.set_commands().await;
            tracing::info!("Bot Telegram đang chạy");
        }
        match tg.get_updates(offset).await {
            Ok(updates) => {
                for u in updates {
                    offset = u["update_id"].as_i64().unwrap_or(offset) + 1;
                    let (dd, rn, tg) = (data_dir.clone(), runner.clone(), tg.clone());
                    tokio::spawn(async move {
                        if let Err(e) = handle(&dd, rn, &tg, &u).await {
                            tracing::warn!("Bot Telegram: {e:#}");
                            let _ = tg
                                .send_text(&format!("❌ {}", short(&format!("{e:#}"), 900)))
                                .await;
                        }
                    });
                }
            }
            Err(e) => {
                tracing::warn!("Telegram: {e:#}");
                tokio::time::sleep(Duration::from_secs(10)).await;
            }
        }
    }
}

fn engine(dir: &Path) -> Result<Engine> {
    Engine::open(dir)
}

/// Làm video mới (từ chủ đề, link repo hoặc ý tưởng) rồi gửi duyệt
fn make_video(
    dir: PathBuf,
    tg: Tg,
    topic: String,
    idea: Option<crate::ideas::Idea>,
) -> BoxFut<Result<Value>> {
    Box::pin(async move {
        let eng = engine(&dir)?;
        let lang = if eng.cfg.autopilot.language == "en" {
            "en"
        } else {
            "vi"
        };
        let template = match &idea {
            Some(i) if i.template == "repo_review" => "repo_review".to_string(),
            Some(_) => eng.cfg.autopilot.news_template.clone(),
            None if crate::repo::parse_repo(&topic).is_some() => "repo_review".into(),
            None => "it_explain".into(),
        };
        let voice = Some(eng.best_voice(lang));
        let secs = eng.cfg.video.target_seconds.max(30);
        tg.typing("typing").await;
        let p = match &idea {
            Some(i) => eng.new_from_idea(i, &template, secs, voice, lang).await?,
            None => {
                eng.new_project(&topic, &template, secs, voice, lang)
                    .await?
            }
        };
        let title = p
            .script
            .as_ref()
            .map(|s| s.title.clone())
            .unwrap_or_default();
        let _ = tg
            .send_text(&format!(
                "✍️ Kịch bản xong: {title}\n🎬 Đang dựng video (1–3 phút)…"
            ))
            .await;
        eng.render(&p.id).await?;
        eng.send_for_review(&p.id).await?;
        Ok(json!(p.id))
    })
}

async fn handle(dir: &Path, runner: Arc<dyn Runner>, tg: &Tg, u: &Value) -> Result<()> {
    let dir = dir.to_path_buf();
    if let Some(cb) = u.get("callback_query") {
        if cb["message"]["chat"]["id"].as_i64() != Some(tg.chat_id) {
            return Ok(());
        }
        let cb_id = cb["id"].as_str().unwrap_or("");
        let msg_id = cb["message"]["message_id"].as_i64();
        let (action, arg) = cb["data"]
            .as_str()
            .unwrap_or("")
            .split_once(':')
            .unwrap_or(("", ""));
        let arg = arg.to_string();
        match action {
            "pub" => {
                tg.answer_callback(cb_id, "Đang đăng…").await;
                let eng = engine(&dir)?;
                let targets = eng.ready_targets();
                if targets.is_empty() {
                    tg.send_text("⚠️ Chưa kết nối kênh đăng nào. Vào app → Cài đặt → Kênh đăng.")
                        .await?;
                    return Ok(());
                }
                if let Some(m) = msg_id {
                    tg.remove_buttons(m).await;
                }
                tg.send_text(&format!(
                    "⏳ Đang đăng lên {}…",
                    targets
                        .iter()
                        .map(|t| label(t))
                        .collect::<Vec<_>>()
                        .join(", ")
                ))
                .await?;
                let d2 = dir.clone();
                let r = runner
                    .run(
                        "Đăng video".into(),
                        Box::pin(async move {
                            let eng = engine(&d2)?;
                            eng.publish(&arg, &targets).await.map(|p| json!(p))
                        }),
                    )
                    .await
                    .and_then(|v| serde_json::from_value::<Project>(v).map_err(Into::into));
                tg.send_text(&publish_report(&r)).await?;
            }
            "q" => {
                let eng = engine(&dir)?;
                eng.queue_post(&arg)?;
                tg.answer_callback(cb_id, "Đã xếp lịch").await;
                if let Some(m) = msg_id {
                    tg.remove_buttons(m).await;
                }
                let n = eng.queued().len();
                tg.send_text(&format!(
                    "🗓 Đã xếp lịch (thứ {n} trong hàng chờ). Lượt đăng tới: {}",
                    crate::publish::next_post(&eng.cfg.publish, &eng.data_dir)
                ))
                .await?;
            }
            "re" => {
                tg.answer_callback(cb_id, "Đang làm lại…").await;
                if let Some(m) = msg_id {
                    tg.remove_buttons(m).await;
                }
                redo(
                    dir,
                    runner,
                    tg,
                    arg,
                    "Viết lại hay hơn: hook mạnh hơn, góc nhìn khác, ví dụ cụ thể hơn.".into(),
                )
                .await?;
            }
            "no" => {
                let mut p = Project::load(&dir, &arg)?;
                p.rejected = true;
                p.queued = None;
                p.save(&dir)?;
                tg.answer_callback(cb_id, "Đã bỏ").await;
                if let Some(m) = msg_id {
                    tg.remove_buttons(m).await;
                }
                tg.send_text(&format!(
                    "🗑 Đã bỏ: {}",
                    p.script.map(|s| s.title).unwrap_or(p.topic)
                ))
                .await?;
            }
            "mk" => {
                let eng = engine(&dir)?;
                let i: usize = arg.parse().unwrap_or(usize::MAX);
                let Some(idea) = eng.last_ideas().ideas.get(i).cloned() else {
                    tg.answer_callback(cb_id, "Ý tưởng cũ, gõ /ideas lại").await;
                    return Ok(());
                };
                tg.answer_callback(cb_id, "Đang làm video…").await;
                tg.send_text(&format!("⏳ Đang viết kịch bản: {}", idea.title))
                    .await?;
                runner
                    .run(
                        "Làm video từ Telegram".into(),
                        make_video(dir, tg.clone(), String::new(), Some(idea)),
                    )
                    .await?;
            }
            _ => {}
        }
        return Ok(());
    }

    let msg = &u["message"];
    if msg["chat"]["id"].as_i64() != Some(tg.chat_id) {
        return Ok(());
    }
    let mut text = msg["text"].as_str().unwrap_or("").trim().to_string();
    // tin nhắn thoại: nghe bằng TinyASR trên máy rồi xử lý như chữ
    let voice_id = msg["voice"]["file_id"]
        .as_str()
        .or(msg["audio"]["file_id"].as_str());
    if text.is_empty() {
        if let Some(fid) = voice_id {
            tg.typing("typing").await;
            let eng = engine(&dir)?;
            let bytes = tg.download(fid).await?;
            let tmp =
                std::env::temp_dir().join(format!("sp-tg-{}.ogg", uuid::Uuid::new_v4().simple()));
            std::fs::write(&tmp, bytes)?;
            let ff = crate::ffmpeg::ensure(&eng.cfg.tools.ffmpeg, &dir, &eng.http).await?;
            let lang = if eng.cfg.autopilot.language == "en" {
                "en"
            } else {
                "vi"
            };
            let heard = crate::asr::transcribe(&eng.http, &dir, &ff, &tmp, lang).await;
            let _ = std::fs::remove_file(&tmp);
            text = heard?
                .iter()
                .map(|w| w.text.as_str())
                .collect::<Vec<_>>()
                .join(" ")
                .trim()
                .to_string();
            if text.is_empty() {
                tg.send_text("🎙 Không nghe rõ, nói lại giúp mình nhé.")
                    .await?;
                return Ok(());
            }
            tg.send_text(&format!("🎙 Nghe được: {text}")).await?;
        }
    }
    if text.is_empty() {
        return Ok(());
    }

    // reply vào video chờ duyệt = yêu cầu sửa
    if let Some(reply_id) = msg["reply_to_message"]["message_id"].as_i64() {
        if let Some(p) = Project::list(&dir)
            .into_iter()
            .find(|p| p.tg_msg == Some(reply_id))
        {
            return redo(dir, runner, tg, p.id, text).await;
        }
    }

    let cmd = text
        .split_whitespace()
        .next()
        .unwrap_or("")
        .split('@')
        .next()
        .unwrap_or("")
        .to_string();
    let rest = text[text.find(char::is_whitespace).unwrap_or(text.len())..]
        .trim()
        .to_string();
    match cmd.as_str() {
        "/start" | "/help" => {
            tg.send_text(HELP).await?;
        }
        "/new" if rest.is_empty() => {
            tg.send_text("Gõ kèm chủ đề, ví dụ: /new Git rebase khác merge thế nào")
                .await?;
        }
        "/ideas" | "/hot" => {
            let eng = engine(&dir)?;
            let mut list = eng.last_ideas();
            let old = chrono::DateTime::parse_from_rfc3339(&list.created)
                .map(|t| chrono::Local::now().signed_duration_since(t) > chrono::Duration::hours(6))
                .unwrap_or(true);
            if list.ideas.is_empty() || old || cmd == "/hot" {
                tg.send_text("🔎 Đang quét tin hot…").await?;
                let d2 = dir.clone();
                runner
                    .run(
                        "Tìm chủ đề hot".into(),
                        Box::pin(async move {
                            let eng = engine(&d2)?;
                            let (l, h) = (
                                eng.cfg.autopilot.language.clone(),
                                eng.cfg.autopilot.hint.clone(),
                            );
                            eng.find_ideas(&l, &h).await.map(|x| json!(x))
                        }),
                    )
                    .await?;
                list = engine(&dir)?.last_ideas();
            }
            let ideas: Vec<_> = list.ideas.iter().take(8).collect();
            if ideas.is_empty() {
                tg.send_text("Không tìm thấy chủ đề nào.").await?;
                return Ok(());
            }
            let lines: Vec<String> = ideas
                .iter()
                .enumerate()
                .map(|(i, x)| {
                    format!(
                        "{}. {}{}\n   {}",
                        i + 1,
                        if x.template == "repo_review" {
                            "⭐ "
                        } else {
                            ""
                        },
                        x.title,
                        short(&x.angle, 120)
                    )
                })
                .collect();
            let btns: Vec<Value> = (0..ideas.len())
                .map(|i| json!({"text": format!("{}", i + 1), "callback_data": format!("mk:{i}")}))
                .collect();
            let rows: Vec<Value> = btns.chunks(4).map(|c| json!(c)).collect();
            tg.send_with_buttons(
                &format!(
                    "🔥 Chủ đề hot — bấm số để làm video:\n\n{}",
                    lines.join("\n")
                ),
                json!(rows),
            )
            .await?;
        }
        "/batch" | "/lo" => {
            // /batch 5 = 5 video trộn repo + tin; /batch (không số) = theo số lượng từng loại đã chọn trong app
            let n: usize = rest.parse().unwrap_or(0);
            let eng = engine(&dir)?;
            let mix_total: usize = eng.cfg.autopilot.mix.values().sum();
            let count = if n > 0 {
                Some(n.min(10))
            } else if mix_total > 0 {
                None
            } else {
                Some(eng.cfg.autopilot.per_run.max(1))
            };
            let label = count.unwrap_or(mix_total);
            tg.send_text(&format!("🎬 Đang tạo lô {label} video (quét tin, viết, dựng). Xong video nào mình gửi video đó.")).await?;
            let d2 = dir.clone();
            let v = runner
                .run(
                    format!("Tạo lô {label} video (Telegram)"),
                    Box::pin(async move {
                        let eng = engine(&d2)?;
                        eng.autopilot_batch(count, Some("review"))
                            .await
                            .map(|v| json!(v.len()))
                    }),
                )
                .await?;
            tg.send_text(&format!("✅ Xong lô {v} video.")).await?;
        }
        "/auto" => {
            tg.send_text("🤖 Đang chạy tự động: quét tin, viết kịch bản, dựng video…")
                .await?;
            let d2 = dir.clone();
            let v = runner
                .run(
                    "Tự động: quét tin & làm video".into(),
                    Box::pin(async move {
                        let eng = engine(&d2)?;
                        eng.autopilot_run().await.map(|v| json!(v.len()))
                    }),
                )
                .await?;
            tg.send_text(&format!("🤖 Xong {} video.", v)).await?;
        }
        "/queue" => {
            let eng = engine(&dir)?;
            let q = eng.queued();
            let txt = if q.is_empty() {
                "🗓 Hàng chờ trống.".to_string()
            } else {
                format!(
                    "🗓 Hàng chờ ({}), lượt đăng tới {}:\n{}",
                    q.len(),
                    crate::publish::next_post(&eng.cfg.publish, &eng.data_dir),
                    q.iter()
                        .enumerate()
                        .map(|(i, p)| format!(
                            "{}. {}",
                            i + 1,
                            p.script
                                .as_ref()
                                .map(|s| s.title.as_str())
                                .unwrap_or(&p.topic)
                        ))
                        .collect::<Vec<_>>()
                        .join("\n")
                )
            };
            tg.send_text(&txt).await?;
        }
        "/status" => {
            let eng = engine(&dir)?;
            let c = &eng.cfg;
            let ch: Vec<String> = crate::publish::PLATFORMS
                .iter()
                .map(|(k, l)| format!("{} {l}", if eng.connected(k) { "✅" } else { "▫️" }))
                .collect();
            let all = Project::list(&dir);
            let today = chrono::Local::now().format("%Y-%m-%d").to_string();
            let posted_today = all
                .iter()
                .filter(|p| {
                    p.posts
                        .iter()
                        .any(|x| x.error.is_none() && x.at.starts_with(&today))
                })
                .count();
            tg.send_text(&format!(
                "📊 ShortPilot\nKênh đăng:\n{}\n\n🤖 Tự động: {} · lượt tới {}\n📣 Đăng: {} · giờ đăng {}\n🗓 Hàng chờ: {}\n✅ Hôm nay đã đăng: {posted_today} video",
                ch.join("\n"),
                if c.autopilot.enabled { "bật" } else { "tắt" },
                autopilot::next_run(&c.autopilot.times),
                if c.publish.auto { "tự đăng" } else { "chờ duyệt" },
                crate::publish::today_plan(&c.publish, &eng.data_dir).iter().map(|(t, d)| format!("{t}{}", if *d { "✓" } else { "" })).collect::<Vec<_>>().join(", "),
                eng.queued().len(),
            ))
            .await?;
        }
        "/thongke" | "/stats" => {
            tg.typing("typing").await;
            let eng = engine(&dir)?;
            if let Err(e) = eng.refresh_stats(false).await {
                tracing::warn!("Số liệu: {e:#}");
            }
            tg.send_text(&short(&eng.stats_text(), 3900)).await?;
        }
        "/loat" | "/series" => {
            let eng = engine(&dir)?;
            let all = eng.series_list();
            if all.is_empty() {
                tg.send_text("Chưa có loạt video nào. Tạo trong app → Tạo video → Loạt video.")
                    .await?;
                return Ok(());
            }
            let pick = rest
                .trim()
                .parse::<usize>()
                .ok()
                .filter(|n| (1..=all.len()).contains(n));
            let Some(k) = pick else {
                let lines: Vec<String> = all
                    .iter()
                    .enumerate()
                    .map(|(i, s)| format!("{}. {} — tập tới: {}", i + 1, s.name, s.next.max(1)))
                    .collect();
                tg.send_text(&format!(
                    "📚 Loạt video:\n{}\n\nGõ /loat <số> để làm tập tiếp theo.",
                    lines.join("\n")
                ))
                .await?;
                return Ok(());
            };
            let s = all[k - 1].clone();
            tg.send_text(&format!(
                "⏳ Đang viết tập {} của loạt \"{}\"…",
                s.next.max(1),
                s.name
            ))
            .await?;
            let (d2, tg2) = (dir.clone(), tg.clone());
            runner
                .run(
                    format!("Loạt {}: tập mới", s.name),
                    Box::pin(async move {
                        let eng = engine(&d2)?;
                        let lang = if eng.cfg.autopilot.language == "en" {
                            "en"
                        } else {
                            "vi"
                        };
                        let secs = eng.cfg.video.target_seconds.max(30);
                        let p = eng
                            .new_series_episode(&s.id, None, secs, None, lang)
                            .await?;
                        let _ = tg2
                            .send_text(&format!(
                                "✍️ Kịch bản xong: {}\n🎬 Đang dựng video…",
                                p.script
                                    .as_ref()
                                    .map(|x| x.title.clone())
                                    .unwrap_or_default()
                            ))
                            .await;
                        eng.render(&p.id).await?;
                        eng.send_for_review(&p.id).await?;
                        Ok(json!(p.id))
                    }),
                )
                .await?;
        }
        "/auto_on" | "/auto_off" => {
            let on = cmd == "/auto_on";
            engine(&dir)?.update_config(|c| c.publish.auto = on)?;
            tg.send_text(if on {
                "🤖 Đã bật: video tự động làm xong sẽ tự đăng (theo giờ đăng nếu có)."
            } else {
                "🙋 Đã tắt: mọi video gửi bạn duyệt trước khi đăng."
            })
            .await?;
        }
        c if c.starts_with('/') && c != "/new" => {
            tg.send_text("Lệnh không có. Gõ /help").await?;
        }
        _ => {
            let topic = if cmd == "/new" { rest } else { text };
            if topic.chars().count() < 4 {
                tg.send_text("Chủ đề ngắn quá, nhắn rõ hơn nhé (hoặc /help).")
                    .await?;
                return Ok(());
            }
            tg.send_text(&format!("⏳ Đang viết kịch bản: {}", short(&topic, 100)))
                .await?;
            runner
                .run(
                    "Làm video từ Telegram".into(),
                    make_video(dir, tg.clone(), topic, None),
                )
                .await?;
        }
    }
    Ok(())
}

/// Viết lại theo góp ý + dựng lại + gửi duyệt lại
async fn redo(
    dir: PathBuf,
    runner: Arc<dyn Runner>,
    tg: &Tg,
    id: String,
    note: String,
) -> Result<()> {
    tg.send_text(&format!(
        "🔁 Đang viết lại theo góp ý: {}",
        short(&note, 200)
    ))
    .await?;
    let tg2 = tg.clone();
    runner
        .run(
            "Làm lại video (Telegram)".into(),
            Box::pin(async move {
                let eng = engine(&dir)?;
                eng.rewrite(&id, &note).await?;
                let _ = tg2.send_text("🎬 Đang dựng lại…").await;
                eng.render(&id).await?;
                eng.send_for_review(&id).await?;
                Ok(json!(id))
            }),
        )
        .await?;
    Ok(())
}
