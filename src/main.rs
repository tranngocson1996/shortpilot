//! ShortPilot bản dòng lệnh (dùng để chạy thử / tự động hoá). App desktop nằm ở desktop/.
use anyhow::Result;
use clap::{Parser, Subcommand};
use shortpilot::project::Project;
use shortpilot::{script, Engine};
use std::path::PathBuf;

#[derive(Parser)]
#[command(name = "shortpilot", about = "Sản xuất video ngắn bằng AI")]
struct Cli {
    /// Thư mục dữ liệu (mặc định giống app desktop)
    #[arg(long, global = true)]
    data_dir: Option<PathBuf>,
    #[command(subcommand)]
    cmd: Cmd,
}

#[derive(Subcommand)]
enum Cmd {
    /// Tạo video mới từ chủ đề (viết kịch bản, rồi dựng nếu có --render)
    New {
        topic: String,
        #[arg(long, default_value = "it_explain")]
        template: String,
        #[arg(long)]
        seconds: Option<u32>,
        #[arg(long)]
        render: bool,
        /// Giọng đọc, ví dụ vi-VN-HoaiMyNeural (mặc định theo thể loại)
        #[arg(long)]
        voice: Option<String>,
        /// Ngôn ngữ: vi | en
        #[arg(long, default_value = "vi")]
        lang: String,
    },
    /// Tạo dự án từ file kịch bản JSON có sẵn (không cần AI)
    FromJson {
        file: PathBuf,
        #[arg(long)]
        render: bool,
        #[arg(long, default_value = "it_explain")]
        template: String,
    },
    /// Dựng (lại) video cho dự án
    Render {
        id: String,
        /// Dựng 3 bản chỉ khác hook A/B/C + video so sánh hook
        #[arg(long)]
        ab: bool,
    },
    /// Danh sách dự án
    List,
    /// Danh sách thể loại
    Templates,
    /// Danh sách giọng Edge TTS theo ngôn ngữ
    Voices {
        #[arg(default_value = "vi")]
        locale: String,
    },
    /// Đọc thử 1 câu ra file mp3
    Say {
        text: String,
        #[arg(long, default_value = "say.mp3")]
        out: PathBuf,
        /// Giọng (mặc định theo Cài đặt), ví dụ bambu:vi_nam1_bac
        #[arg(long)]
        voice: Option<String>,
    },
    /// Gợi ý chủ đề từ tin hot (Google Trends, báo, Hacker News, GitHub)
    Ideas {
        #[arg(long, default_value = "vi")]
        lang: String,
        /// Ưu tiên chủ đề, ví dụ "AI"
        #[arg(long, default_value = "")]
        hint: String,
    },
    /// Chạy 1 lượt tự động: quét nguồn, chọn chủ đề, viết kịch bản, dựng video (dùng với Task Scheduler / cron)
    Autopilot,
    /// Thử dựng 3D bằng trình duyệt (kiểm tra WebGL, tốc độ)
    Toon3dTest,
    /// Kiểm tra AI, giọng đọc, ffmpeg, Pexels
    Check,
    /// Đăng video của dự án lên Facebook Reels / YouTube Shorts / TikTok
    Publish {
        id: String,
        /// Kênh, ví dụ facebook,youtube (mặc định theo Cài đặt)
        #[arg(long, value_delimiter = ',')]
        to: Vec<String>,
    },
    /// Tạo (lại) ảnh bìa thumb.jpg cho dự án
    Thumb {
        id: String,
        /// Chữ trên ảnh bìa, "dòng trắng|dòng màu" (mặc định lấy chữ cảnh mở đầu)
        #[arg(long)]
        text: Option<String>,
    },
    /// Nghe file âm thanh bằng TinyASR (trên máy), in từng từ kèm mốc thời gian; --text để thử khớp với kịch bản
    Asr {
        file: PathBuf,
        #[arg(long, default_value = "vi")]
        lang: String,
        #[arg(long)]
        text: Option<String>,
    },
    /// Gửi video của dự án qua Telegram để duyệt
    SendTelegram { id: String },
    /// Loạt video: không tham số = liệt kê; --add "Tên" --template it_tips --about "…" = thêm;
    /// --next <id> = viết tập tiếp theo (thêm --render để dựng luôn)
    Series {
        #[arg(long)]
        add: Option<String>,
        #[arg(long, default_value = "it_tips")]
        template: String,
        #[arg(long, default_value = "")]
        about: String,
        #[arg(long)]
        next: Option<String>,
        /// Chủ đề tập này (trống = AI tự chọn)
        #[arg(long)]
        topic: Option<String>,
        #[arg(long)]
        render: bool,
    },
    /// Hiệu quả các video đã đăng (lượt xem, tỉ lệ xem hết, follow) và thể loại nên làm nhiều
    Stats {
        /// Lấy số liệu mới từ YouTube / Facebook / TikTok
        #[arg(long)]
        refresh: bool,
    },
    /// Chạy liên tục: bot Telegram + giờ tự động + giờ đăng (giống PagePilot)
    Bot,
    /// Kết nối kênh YouTube (mở trình duyệt đăng nhập Google)
    ConnectYoutube,
    /// Kết nối tài khoản TikTok (mở trình duyệt đăng nhập)
    ConnectTiktok,
}

#[tokio::main]
async fn main() -> Result<()> {
    tracing_subscriber::fmt()
        .with_env_filter(
            tracing_subscriber::EnvFilter::try_from_default_env()
                .unwrap_or_else(|_| "info,usvg=error,resvg=error,fontdb=error".into()),
        )
        .with_target(false)
        .init();
    let cli = Cli::parse();
    let dir = cli.data_dir.unwrap_or_else(shortpilot::default_data_dir);
    let eng = Engine::open(&dir)?;
    match cli.cmd {
        Cmd::New {
            topic,
            template,
            seconds,
            render,
            voice,
            lang,
        } => {
            let p = eng
                .new_project(
                    &topic,
                    &template,
                    seconds.unwrap_or(eng.cfg.video.target_seconds),
                    voice,
                    &lang,
                )
                .await?;
            println!(
                "Dự án {}\n{}",
                p.id,
                serde_json::to_string_pretty(&p.script)?
            );
            if render {
                let p = eng.render(&p.id).await?;
                println!("Video: {}", p.video.unwrap_or_default());
            }
        }
        Cmd::FromJson {
            file,
            render,
            template,
        } => {
            let sc: script::Script = serde_json::from_str(&std::fs::read_to_string(&file)?)?;
            let mut p = Project::new(&sc.title, &template, eng.cfg.video.target_seconds);
            p.script = Some(script::normalize(sc, &eng.cfg, "vi"));
            p.status = "ready".into();
            p.provider = "file".into();
            p.voice = script::template("it_explain")
                .ok()
                .map(|t| t.voice.to_string());
            p.save(&eng.data_dir)?;
            println!("Dự án {}", p.id);
            if render {
                let p = eng.render(&p.id).await?;
                println!("Video: {}", p.video.unwrap_or_default());
            }
        }
        Cmd::Render { id, ab } => {
            let p = if ab {
                eng.render_ab(&id).await?
            } else {
                eng.render(&id).await?
            };
            for v in &p.variants {
                println!("Bản {}: {} (hook đến {:.1}s)", v.label, v.video, v.hook_end);
            }
            if let Some(r) = &p.hooks_reel {
                println!("So sánh hook: {r}");
            }
            println!("Video: {}", p.video.unwrap_or_default());
        }
        Cmd::List => {
            for p in Project::list(&eng.data_dir) {
                println!(
                    "{}  [{}]  {}  {}",
                    p.id,
                    p.status,
                    p.template,
                    p.script
                        .as_ref()
                        .map(|s| s.title.as_str())
                        .unwrap_or(&p.topic)
                );
            }
        }
        Cmd::Templates => {
            for t in script::templates() {
                println!(
                    "{:12} {:9} {}{}",
                    t.id,
                    t.group,
                    t.name,
                    if t.ready { "" } else { " (sắp có)" }
                );
            }
        }
        Cmd::Voices { locale } => {
            for v in shortpilot::tts::voices(&eng.http, &locale).await? {
                println!("{:28} {:7} {}", v.id, v.gender, v.name);
            }
        }
        Cmd::Say { text, out, voice } => {
            let v = &eng.cfg.voice;
            let sp = shortpilot::tts::speak_any(
                &eng.http,
                &shortpilot::tts::Keys::from(&eng.cfg),
                &text,
                voice.as_deref().unwrap_or(&v.voice),
                &v.rate,
                &v.pitch,
            )
            .await?;
            std::fs::write(&out, &sp.audio)?;
            println!(
                "{:.2}s, {} từ: {}",
                sp.duration,
                sp.words.len(),
                sp.words
                    .iter()
                    .map(|w| format!("{}@{:.2}", w.text, w.start))
                    .collect::<Vec<_>>()
                    .join(" ")
            );
        }
        Cmd::Ideas { lang, hint } => {
            let l = eng.find_ideas(&lang, &hint).await?;
            for (i, x) in l.ideas.iter().enumerate() {
                println!(
                    "{i}. [{}] {}\n   Góc kể: {}\n   Vì sao hot: {}\n   Nguồn: {}\n",
                    x.template, x.title, x.angle, x.why, x.source_title
                );
            }
        }
        Cmd::Autopilot => {
            for p in eng.autopilot_run().await? {
                println!(
                    "{}  [{}]  {}",
                    p.id,
                    p.status,
                    p.script
                        .as_ref()
                        .map(|s| s.title.as_str())
                        .unwrap_or(&p.topic)
                );
            }
        }
        Cmd::Toon3dTest => {
            let b = shortpilot::toon::find_browser("")
                .ok_or_else(|| anyhow::anyhow!("không thấy Chrome/Edge"))?;
            let work = std::env::temp_dir().join("sp-toon-test");
            std::fs::create_dir_all(&work)?;
            let spec = serde_json::json!({"fps": 30, "scenes": [{"idx": 0, "frames": 90}]});
            let t = std::time::Instant::now();
            shortpilot::toon::render_frames(&b, &spec, &work).await?;
            println!(
                "xong 90 khung trong {:.1}s → {}",
                t.elapsed().as_secs_f64(),
                work.display()
            );
        }
        Cmd::Check => {
            for (name, ok, detail) in eng.check().await {
                println!("{} {name}: {detail}", if ok { "✅" } else { "❌" });
            }
        }
        Cmd::Publish { id, to } => {
            let to = if to.is_empty() {
                eng.ready_targets()
            } else {
                to
            };
            let p = eng.publish(&id, &to).await?;
            for x in p.posts {
                match x.error {
                    None => println!("✅ {}: {}", x.platform, x.url),
                    Some(e) => println!("❌ {}: {e}", x.platform),
                }
            }
        }
        Cmd::Thumb { id, text } => {
            if let Some(t) = text {
                let mut p = Project::load(&dir, &id)?;
                p.thumb_text = Some(t);
                p.save(&dir)?;
            }
            println!("{}", eng.make_thumbnail(&id).await?.display());
        }
        Cmd::Asr { file, lang, text } => {
            let ff = shortpilot::ffmpeg::ensure(&eng.cfg.tools.ffmpeg, &dir, &eng.http).await?;
            let t = std::time::Instant::now();
            let ws = shortpilot::asr::transcribe(&eng.http, &dir, &ff, &file, &lang).await?;
            println!(
                "nghe xong {} từ trong {:.2}s",
                ws.len(),
                t.elapsed().as_secs_f64()
            );
            println!(
                "{}",
                ws.iter()
                    .map(|w| format!("{}@{:.2}", w.text, w.start))
                    .collect::<Vec<_>>()
                    .join(" ")
            );
            if let Some(text) = text {
                let dur = ws.last().map(|w| w.end).unwrap_or(0.0);
                match shortpilot::asr::align(&text, &ws, dur) {
                    Some(a) => println!(
                        "KHỚP: {}",
                        a.iter()
                            .map(|w| format!("{}@{:.2}", w.text, w.start))
                            .collect::<Vec<_>>()
                            .join(" ")
                    ),
                    None => println!("KHỚP: không đủ tin cậy"),
                }
            }
        }
        Cmd::SendTelegram { id } => eng.send_for_review(&id).await?,
        Cmd::Series {
            add,
            template,
            about,
            next,
            topic,
            render,
        } => {
            if let Some(name) = add {
                let s = eng.save_series(shortpilot::series::Series {
                    name,
                    template,
                    about,
                    ..Default::default()
                })?;
                println!("Đã thêm loạt {} (id {})", s.name, s.id);
            } else if let Some(id) = next {
                let lang = if eng.cfg.autopilot.language == "en" {
                    "en"
                } else {
                    "vi"
                };
                let secs = eng.cfg.video.target_seconds.max(30);
                let p = eng
                    .new_series_episode(&id, topic.as_deref(), secs, None, lang)
                    .await?;
                println!(
                    "{} — {}",
                    p.id,
                    p.script
                        .as_ref()
                        .map(|s| s.title.clone())
                        .unwrap_or_default()
                );
                if render {
                    let p = eng.render(&p.id).await?;
                    println!("{}", p.video.unwrap_or_default());
                }
            } else {
                for s in eng.series_list() {
                    println!(
                        "{}  {}  ({}) tập tới {}  mỗi lượt {}",
                        s.id,
                        s.name,
                        s.template,
                        s.next.max(1),
                        s.per_run
                    );
                }
            }
        }
        Cmd::Stats { refresh } => {
            if refresh {
                let (n, notes) = eng.refresh_stats(true).await?;
                println!("Cập nhật {n} bài đăng");
                for x in notes {
                    println!("⚠️ {x}");
                }
            }
            println!("{}", eng.stats_text());
        }
        Cmd::Bot => {
            use std::sync::Arc;
            let runner: Arc<dyn shortpilot::bot::Runner> =
                Arc::new(shortpilot::bot::Serial::default());
            let pause = Arc::new(std::sync::atomic::AtomicBool::new(false));
            tokio::spawn(shortpilot::bot::run(dir.clone(), runner.clone(), pause));
            println!("Đang chạy bot Telegram + lịch tự động/đăng. Ctrl+C để dừng.");
            loop {
                let eng = Engine::open(&dir)?;
                if eng.cfg.autopilot.enabled {
                    let mut st = shortpilot::autopilot::load_state(&dir);
                    if let Some(key) = shortpilot::autopilot::due(&eng.cfg.autopilot.times, &st) {
                        st.done.push(key);
                        shortpilot::autopilot::save_state(&dir, &st);
                        let d = dir.clone();
                        let _ = runner
                            .run(
                                "Tự động".into(),
                                Box::pin(async move {
                                    Engine::open(&d)?
                                        .autopilot_run()
                                        .await
                                        .map(|v| serde_json::json!(v.len()))
                                }),
                            )
                            .await
                            .map_err(|e| tracing::error!("Tự động lỗi: {e:#}"));
                    }
                }
                if let Some(key) = shortpilot::publish::post_due(&eng.cfg.publish, &dir) {
                    shortpilot::publish::mark_post_done(&dir, &key);
                    let d = dir.clone();
                    let r = runner
                        .run(
                            "Đăng theo lịch".into(),
                            Box::pin(async move {
                                Engine::open(&d)?
                                    .publish_next()
                                    .await
                                    .map(|p| serde_json::json!(p))
                            }),
                        )
                        .await;
                    if let (Some(tg), Ok(v)) = (eng.telegram(), &r) {
                        if let Ok(p) = serde_json::from_value::<Project>(v.clone()) {
                            let _ = tg
                                .send_text(&format!(
                                    "📣 Đã đăng theo lịch: {}",
                                    p.script.map(|s| s.title).unwrap_or_default()
                                ))
                                .await;
                        }
                    }
                }
                // số liệu video đã đăng: 6 giờ cập nhật 1 lần (để tự học)
                if shortpilot::stats::due(&dir) {
                    let e = Engine::open(&dir)?;
                    tokio::spawn(async move {
                        if let Err(err) = e.refresh_stats(false).await {
                            tracing::warn!("Số liệu: {err:#}");
                        }
                    });
                }
                tokio::time::sleep(std::time::Duration::from_secs(30)).await;
            }
        }
        Cmd::ConnectYoutube => {
            let c = &eng.cfg;
            let rt = shortpilot::youtube::connect(
                &eng.http,
                &c.youtube.client_id,
                &c.secrets.youtube_client_secret,
            )
            .await?;
            let tok = shortpilot::youtube::access_token(
                &eng.http,
                &c.youtube.client_id,
                &c.secrets.youtube_client_secret,
                &rt,
            )
            .await?;
            let ch = shortpilot::youtube::channel(&eng.http, &tok).await?;
            let title = ch["title"].as_str().unwrap_or("").to_string();
            eng.update_config(|c| {
                c.secrets.youtube_refresh_token = rt;
                c.youtube.channel_title = title.clone();
            })?;
            println!("✅ Đã kết nối kênh YouTube: {title}");
        }
        Cmd::ConnectTiktok => {
            let c = &eng.cfg;
            let tk = shortpilot::tiktok::connect(
                &eng.http,
                &c.tiktok.client_key,
                &c.secrets.tiktok_client_secret,
                &c.tiktok.mode,
            )
            .await?;
            let info = shortpilot::tiktok::user_info(&eng.http, &tk.access)
                .await
                .unwrap_or_default();
            let name = info["name"].as_str().unwrap_or("").to_string();
            eng.update_config(|c| {
                c.secrets.tiktok_refresh_token = tk.refresh;
                c.tiktok.user_name = name.clone();
            })?;
            println!("✅ Đã kết nối TikTok: {name}");
        }
    }
    Ok(())
}
