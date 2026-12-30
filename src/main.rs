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
        Cmd::Say { text, out } => {
            let v = &eng.cfg.voice;
            let sp = shortpilot::tts::speak_any(
                &eng.http,
                &shortpilot::tts::Keys::from(&eng.cfg),
                &text,
                &v.voice,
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
    }
    Ok(())
}
