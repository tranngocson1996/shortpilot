# ShortPilot

App desktop (macOS + Windows) sản xuất video ngắn dọc 9:16 bằng AI cho TikTok, YouTube Shorts, Facebook Reels.

```
Chủ đề + thể loại
  → AI viết kịch bản theo cảnh (LM Studio / Ollama / Gemini / Groq / OpenRouter → Claude)
  → Bạn sửa kịch bản trong app
  → Giọng đọc Microsoft Edge TTS (miễn phí, có HoaiMy / NamMinh tiếng Việt)
  → Vẽ cảnh: mở đầu, gạch đầu dòng, code, terminal, video minh hoạ (Pexels), kết
  → Phụ đề karaoke tô màu từng chữ
  → Ghép bằng ffmpeg: 1080×1920, 30fps, âm lượng chuẩn -14 LUFS, nhạc nền tự giảm khi có giọng
  → video.mp4 + cover.jpg + post.txt (tiêu đề, caption, hashtag)
```

## Thể loại

| Nhóm | Thể loại | Trạng thái |
|---|---|---|
| IT | Giải thích khái niệm · Mẹo / lệnh hay · Lỗi hay gặp · Tin công nghệ nhanh · Công cụ AI mới (demo) | Dùng được |
| Bán hàng | Review sản phẩm affiliate | Giai đoạn 2 |
| Drama | Phim ngắn | Giai đoạn 3 |

Thêm thể loại mới: viết prompt trong `src/prompts/<id>.md` và khai báo trong `script::templates()`.

## Cài đặt cần có

- **ffmpeg**: macOS `brew install ffmpeg` · Windows `winget install Gyan.FFmpeg` (hoặc chọn đường dẫn trong Cài đặt).
- **Một nguồn AI**: LM Studio / Ollama chạy trên máy (miễn phí), hoặc key Gemini / Groq / OpenRouter (miễn phí), hoặc Claude API key.
- **Pexels API key** (tuỳ chọn, miễn phí tại pexels.com/api) để có video nền thật. Không có thì dùng nền tự tạo.

## Cài đặt và cập nhật (giống PagePilot)

- **Tải bản cài**: https://github.com/tranngocson1996/shortpilot-releases/releases/latest
  → Windows: file `ShortPilot_x.y.z_x64-setup.exe` · macOS: file `.dmg`.
  App chưa ký chứng chỉ: Windows bấm *More info → Run anyway*; macOS chuột phải → *Open* lần đầu.
- **Tự cập nhật**: mỗi lần mở, app kiểm tra bản mới (ký số bằng khoá `~/.tauri/shortpilot-updater.key`) và hiện
  nút “Cập nhật ngay”: tải, cài, tự mở lại.
- **Phát hành bản mới**: chỉ cần push code lên `main` (đổi `src/`, `desktop/`, `Cargo.*`) → workflow **Build & release** tự build
  macOS + Windows (~6 phút nhờ cache) và đăng lên shortpilot-releases; phiên bản tự tăng. Chỉnh build ở `desktop/ci/prepare.sh`.
- **Build thẳng trên máy Windows** (không cần GitHub): `powershell -ExecutionPolicy Bypass -File desktop\build-windows.ps1`
  — lần đầu tự cài Rust + Build Tools + tauri-cli, các lần sau chỉ build phần thay đổi rồi mở bộ cài.

## Chạy trên Windows với LM Studio

- **ffmpeg**: không cần cài, app tự tải bản cho Windows (~90 MB) vào `%APPDATA%\ShortPilot\bin` ở lần dựng đầu.
- **Hoạt hình 3D / review repo**: dùng Microsoft Edge có sẵn trên Windows (chạy ẩn).
- **LM Studio**: Cài đặt → AI → `+ LM Studio` (địa chỉ `http://localhost:1234/v1`, model `auto`). Trong LM Studio bật
  *Developer → Start Server*. App tự nạp model với ngữ cảnh 16K qua lệnh `lms` (có sau khi mở LM Studio lần đầu).
- **Chọn model**: càng lớn viết càng chuẩn. Máy 8 GB VRAM chạy được model ~8–12B (Q4); 16 GB chạy ~14–27B; 24 GB chạy ~32B.
  Model 12B trở xuống (như Gemma 4 12B) hay viết sai định dạng với dạng review repo / hook A/B/C — nên dùng model 14B+
  (Gemma, Qwen… bản mới nhất trong LM Studio) hoặc Claude cho các dạng này.
- **Tự động mỗi ngày**: bật trong app (Cài đặt → Tự động, tick “Mở app khi bật máy”), hoặc dùng Task Scheduler gọi
  `shortpilot.exe autopilot`.
- **Build bản Windows trên máy Windows**: cài Rust (rustup) + `cargo install tauri-cli --version '^2'`, rồi
  `cd desktop\src-tauri && cargo tauri build` → file `.msi` / `.exe` trong `target\release\bundle`.

## Tự động (như PagePilot)

Đến giờ hẹn, app quét GitHub Trending (theo ngôn ngữ), repo mới nhiều sao trong tuần, Hacker News, báo công nghệ,
Google Trends; bỏ các tin đã làm (`seen.json`); AI chọn chủ đề, trộn repo GitHub (dạng review repo) với tin công nghệ;
viết kịch bản (3 hook) và dựng video vào mục Dự án với nhãn “🤖 Tự động · mới”. Đóng cửa sổ thì app vẫn chạy ở khay hệ thống.

## Dạng biên tập “Top N repo” và cảnh kiểu Manim

Học từ video viral “7 repo GitHub làm video” (trang dựng `src/list/list.html`):

- **Thể loại Top N repo GitHub**: nhập chủ đề (“5 repo AI agent miễn phí”) hoặc dán nhiều link repo. App tìm repo
  (GitHub Search + Trending), AI chọn đúng chủ đề, lấy số sao, tuổi đời, giấy phép, lệnh cài, ảnh thẻ repo; mở đầu
  bằng lưới logo, bộ đếm “01 / 07” ở góc, mỗi repo 3–4 nhịp (thẻ repo → số sao đếm tăng → terminal tự gõ lệnh cài
  → hợp với ai + giấy phép), cuối là bảng tổng hợp + “Lưu lại lúc cần mở ra”. Tiêu đề to thay phụ đề.
- **Giao diện sáng/tối** (Cài đặt → Video): nền kem kiểu biên tập cho mọi thể loại (trừ hoạt hình 3D);
  **Phụ đề chạy**: tự động / hiện / tắt.
- **Cảnh kiểu Manim** cho video giải thích / tin: `graph` (đồ thị tự vẽ, chấm chạy theo) và `morph` (hình biến hình).
- **Block HyperFrames thật** (cảnh `hf`): khung chat AI, bảng trả lời ChatGPT, thông báo dồn dập, ghi chú viết tay lấy
  nguyên từ kho block của [HyperFrames](https://github.com/heygen-com/hyperframes) (HeyGen, Apache-2.0), chỉ thay chữ.
  Lần đầu app tự tải Node.js + `hyperframes` vào thư mục dữ liệu, dựng bằng Chrome/Edge + ffmpeg sẵn có, **tắt thống kê**
  gửi về HeyGen (`HYPERFRAMES_NO_TELEMETRY=1`).
- **Manim thật** cho cảnh `graph` / `morph`: lần đầu app tự tải [uv](https://github.com/astral-sh/uv) rồi cài Python +
  [Manim Community](https://github.com/ManimCommunity/manim) (MIT) vào thư mục dữ liệu. Windows chạy ngay; macOS cần
  `brew install cairo pkg-config`. Không cài được thì dùng bản mô phỏng trong `list.html`.
- Tắt / bật 2 phần trên trong Cài đặt → Video.

## Hình ảnh thật

- Mỗi cảnh mở đầu / minh hoạ / gạch đầu dòng / sơ đồ / so sánh có ảnh thật theo `keywords` AI viết (tên riêng như
  "Tesla Cybertruck", "Sam Altman" hoặc từ khoá tiếng Anh). Không cần key: ảnh chính bài Wikipedia → Wikimedia Commons →
  Openverse (chỉ ảnh tự do, cho phép dùng thương mại), lọc ảnh lạc đề theo tên / nhãn ảnh. Có Pexels key thì dùng video
  quay thật trước.
- Ảnh ngang hiện trọn trên nền mờ của chính nó; cảnh có chữ thì ảnh đặt nửa dưới. Tên tác giả + giấy phép tự thêm vào
  mô tả bài đăng (`credits`).

## Âm thanh và ảnh bìa

- **Bộ âm thanh**: 5 bộ tự tổng hợp bằng ffmpeg (công nghệ, hoạt hình, điện ảnh, nhẹ nhàng, game 8-bit). Mỗi video
  dùng trọn một bộ cho liền mạch; chế độ Tự động chọn bộ hợp thể loại và đổi bộ giữa các video. Âm thanh riêng: thả
  file vào `<dữ liệu>/sfx/<tên bộ>/` (vd `sfx/cine/boom.wav`).
- **Ảnh bìa**: AI đang dùng (LM Studio, Claude…) làm designer: viết tít 2 dòng, nhãn vàng, chọn logo hãng, biểu
  tượng 3D và bảng màu (lưu ở `thumb.json`). Hình 3D là Fluent Emoji (Microsoft), logo từ bộ SVG Logos, tải qua
  Iconify rồi lưu đệm. Hoạt hình 3D / người que lấy nhân vật từ khung hình trong video. LM Studio hiện chỉ chạy mô
  hình chữ và đọc ảnh, chưa vẽ ảnh, nên hình được ghép từ các bộ biểu tượng này.

## Hiệu quả video và tự học

- 6 giờ một lần (và trước mỗi lượt tự động) app lấy số liệu các video đã đăng: lượt xem, like, bình luận, chia sẻ,
  **tỉ lệ xem hết** và **follow / sub có được** (YouTube Analytics, Facebook Reels insights, TikTok `video.list`).
- Mỗi video được chấm điểm so với mặt bằng kênh (video trung vị = 1.0). Trang Đăng bài → **Hiệu quả video** cho xem
  điểm theo thể loại và video tốt nhất; Telegram gõ `/thongke`; dòng lệnh `shortpilot stats --refresh`.
- **Tự học** (bật sẵn): thể loại có ≥ 3 video có số liệu được chia lại số video trong lô tự động theo điểm (giữ tổng,
  mỗi thể loại vẫn còn ít nhất 1 để thử), và AI chọn ý tưởng được cho biết video nào của kênh ăn khách / kém.
- Cần cấp thêm quyền: **kết nối lại YouTube** (thêm quyền Analytics + danh sách phát; bật "YouTube Analytics API" trong
  Google Cloud cùng project với Client ID) và **kết nối lại TikTok** (thêm `video.list`, cần bật trong app TikTok
  Developer). Facebook dùng token Page hiện có (`read_insights` nếu Facebook đòi).

## Loạt video

- Tạo ở trang Đăng bài → **Loạt video** (tên, thể loại, nói về gì). Mỗi tập: tiêu đề "Tên loạt #N: …", câu mở đầu nhắc
  tập mấy, outro hẹn tập sau + kêu gọi follow, ảnh bìa ghi "TÊN LOẠT · TẬP N", YouTube tự gom vào một danh sách phát.
- AI tự chọn chủ đề từng tập bám đúng loạt, không trùng tập trước (loạt review repo lấy repo hot trên GitHub).
- Đặt "Mỗi lượt tự động N tập" để lượt tự động làm thêm tập mới; Telegram `/loat`, `/loat 1`;
  dòng lệnh `shortpilot series --add "Tên" --template it_tips --about "…"`, `shortpilot series --next <id> --render`.

## Đăng bài & bot Telegram (giống PagePilot)

Kết nối trong **Cài đặt → Kênh đăng**:

| Kênh | Cách kết nối | Ghi chú |
|---|---|---|
| Facebook Page (Reels) | Bấm “Lấy Page đã kết nối trong PagePilot”, hoặc Meta app (App ID + Secret + User token) giống PagePilot | Reels 3–90 giây, tối đa 30 Reels/ngày qua API |
| YouTube Shorts | Tạo OAuth client loại **Desktop app** trên Google Cloud (bật YouTube Data API v3), dán Client ID + secret, bấm “Kết nối YouTube” | Bấm **Publish app** ở OAuth consent screen, để Testing thì 7 ngày phải kết nối lại |
| TikTok | App riêng trên developers.tiktok.com (Login Kit nền Desktop + Content Posting API), Redirect URI `http://127.0.0.1:53682/callback/` | Mặc định gửi vào **hộp nháp** để bấm đăng trong app TikTok (thêm nhạc hot). Đăng thẳng công khai cần TikTok kiểm duyệt app |

**Telegram**: tạo bot riêng qua @BotFather (đừng dùng chung bot với PagePilot), dán token, bấm “Tự lấy chat ID”.
Bot gửi mỗi video tự động làm xong kèm nút 🚀 Đăng ngay · 🗓 Xếp lịch · 🔁 Làm lại · ❌ Bỏ; reply vào video để yêu cầu
sửa (AI viết lại + dựng lại); nhắn chủ đề hoặc link GitHub để làm video mới; lệnh `/ideas` `/auto` `/queue` `/status`
`/auto_on` `/auto_off`.

**Ảnh bìa**: dựng xong video app tự tạo `thumb.jpg` (khung hình trong video làm nền, chữ to 2 màu, nhãn sao GitHub /
thể loại, @handle). Khi đăng: Facebook Reels và YouTube Shorts đặt ảnh bìa qua API (YouTube cần kênh đã xác minh số
điện thoại); TikTok không nhận ảnh bìa riêng nên app gắn ảnh bìa vào 3 khung cuối video (đăng thẳng thì tự chọn
khung đó, đăng từ hộp nháp thì bạn chọn khung cuối làm ảnh bìa). Sửa chữ và tạo lại trong khung **Đăng lên**.

**Trang Đăng bài** (giống PagePilot): lịch hôm nay, tab *Chờ duyệt* / *Hàng chờ đăng* (kèm giờ sẽ đăng) / *Đã đăng*;
mỗi video bấm 🚀 Đăng ngay hoặc 🗓 Xếp lịch. **Tạo lô N video** (1–10): quét tin hot → viết → dựng, xong thì xếp lịch
luôn / gửi Telegram duyệt / để duyệt trong app. **Số video mỗi ngày**: app tự bốc giờ ngẫu nhiên trong khung giờ (lẻ phút,
cách nhau ≥ N phút), hoặc chọn giờ cố định. Telegram: `/batch 5`.

**Đăng bài**: chọn kênh mặc định, giờ đăng (video “Xếp lịch” được đăng lần lượt vào các giờ này), và “Tự đăng video
tự động” (bỏ qua bước duyệt). Mỗi dự án có khung **Đăng lên** để đăng ngay / xếp lịch / gửi Telegram, kèm link bài đã đăng.

## App desktop (Tauri)

- `desktop/src-tauri`: app Tauri 2, gọi thẳng thư viện lõi `shortpilot`.
- `desktop/ui`: giao diện HTML/CSS/JS thuần (không cần Node).
- Dữ liệu: macOS `~/Library/Application Support/ShortPilot`, Windows `%APPDATA%\ShortPilot`. Mỗi video là một thư mục trong `projects/`.

```
cargo install tauri-cli --version '^2'
desktop/dev.sh               # chế độ phát triển, sửa UI là tự tải lại
desktop/install-local.sh     # build và cài vào /Applications (macOS)
cd desktop/src-tauri && cargo tauri build   # macOS → .app + .dmg ; Windows → .msi + .exe
```

Build tự động: mỗi lần push code, hoặc GitHub → Actions → **Build & release** → Run workflow.

Kiểm thử nhanh một màn hình: `SHORTPILOT_SCREEN=settings|projects|log|project:<id> ./target/debug/shortpilot-desktop`.

## Bản dòng lệnh

```
shortpilot templates                         # danh sách thể loại
shortpilot new "Docker là gì?" --template it_explain --seconds 45 --render
shortpilot from-json kichban.json --render   # dựng từ kịch bản viết tay, không cần AI
shortpilot render <id>                       # dựng lại sau khi sửa
shortpilot voices vi                         # giọng Edge TTS
shortpilot say "Xin chào" --out thu.mp3      # nghe thử giọng
shortpilot check                             # kiểm tra AI, giọng đọc, ffmpeg, Pexels
shortpilot ideas                             # gợi ý chủ đề từ tin hot
shortpilot autopilot                         # 1 lượt tự động (dùng với Task Scheduler / cron)
shortpilot render <id> --ab                  # dựng 3 bản hook A/B/C
shortpilot connect-youtube                   # kết nối kênh YouTube (mở trình duyệt)
shortpilot connect-tiktok                    # kết nối TikTok
shortpilot publish <id> --to facebook,youtube   # đăng video (mặc định theo Cài đặt)
shortpilot thumb <id> --text "Dòng trắng|dòng vàng"   # tạo lại ảnh bìa
shortpilot send-telegram <id>                # gửi video qua Telegram để duyệt
shortpilot bot                               # chạy liên tục: bot Telegram + giờ tự động + giờ đăng
```

## Ghi chú kỹ thuật

- **Edge TTS** viết lại bằng Rust (token `Sec-MS-GEC` v2, port thuật toán từ edge-tts 7.4). Máy chủ chỉ cho khoảng
  4 lần đọc liên tiếp mỗi IP rồi ngắt kết nối, nên app **đọc cả kịch bản trong 1 lần gọi** rồi dùng mốc thời gian
  từng câu để cắt cảnh và chia mốc từng chữ cho phụ đề. Giọng đọc được cache theo nội dung, sửa hình không phải đọc lại.
- Hình cảnh và phụ đề vẽ bằng SVG → PNG (resvg), ghép bằng concat demuxer của ffmpeg, nên **không cần ffmpeg có libass**
  (bản Homebrew mới đã bỏ libass). Font: thả font riêng (ví dụ Be Vietnam Pro) vào `<thư mục dữ liệu>/fonts`.
- Vùng an toàn 9:16: nội dung chính ở y 260–1130, phụ đề ở y 1170–1530, tránh thanh tab phía trên và caption/nút phía dưới.
- Nhạc nền: AI đọc kịch bản, đánh giá không khí rồi chọn 1 trong 39 bài CC0 (`src/music.json`, tải khi dùng, kiểm tra SHA-256),
  tránh 5 bài các video gần nhất đã dùng. Có thể đổi bài cho từng video, dùng thư mục nhạc riêng (AI chọn theo tên file) hoặc tắt.
- Mã hoá: VideoToolbox (Mac) / NVENC (Windows có GPU NVIDIA) nếu có, không thì libx264.

## Lưu ý khi đăng

- YouTube, Facebook, TikTok đều hạn chế kiếm tiền với nội dung làm hàng loạt, lặp lại. Luôn đọc lại và sửa kịch bản,
  thêm góc nhìn riêng.
- Bật nhãn "Nội dung do AI tạo" khi dùng hình người hoặc cảnh trông như thật.
- Chỉ dùng nhạc miễn phí bản quyền. Kho có sẵn là nhạc CC0, không cần ghi nguồn; nếu vẫn bị nền tảng nhận nhầm bản quyền
  thì khiếu nại với tên bài và nguồn FreePD. YouTube Audio Library và Pixabay Music không cho app tự tải: tải về rồi chọn
  thư mục đó trong Cài đặt. Không reup phim có bản quyền.

## Lộ trình

1. **MVP (xong)**: thể loại IT, kịch bản AI, Edge TTS, cảnh code/terminal/bullets, Pexels, phụ đề karaoke, app desktop.
2. Affiliate: ảnh/video sản phẩm, link tiếp thị, nhãn quảng cáo; thư viện template.
3. Ảnh/video AI (ComfyUI, Veo/Kling), drama nhiều cảnh giữ khuôn mặt nhân vật.
4. Đăng tự động (xong): Facebook Reels, YouTube Shorts, TikTok, bot Telegram duyệt video, xếp lịch đăng. Còn lại: kéo số liệu về.

## Giấy phép

Copyright © 2026 tranngocson1996. ShortPilot phát hành theo **GNU LGPL v3** (giống Odoo Community), xem
[COPYING.LESSER](COPYING.LESSER), [COPYING](COPYING) và [NOTICE](NOTICE). Được dùng, học và chia sẻ; ai phân phối bản đã sửa phải giữ thông báo
bản quyền, ghi rõ thay đổi và công bố mã nguồn phần sửa theo cùng giấy phép. Tên “ShortPilot” và icon không được
dùng cho sản phẩm phái sinh.

## Giấy phép bên thứ ba

- HyperFrames blocks (`src/hf/blocks`): © HeyGen, Apache-2.0 (`src/hf/LICENSE-hyperframes`); font Inter (OFL), Courier
  Prime, Permanent Marker (OFL) đi kèm block.
- GSAP (`src/hf/gsap.min.js`): © GreenSock / Webflow, giấy phép GSAP Standard “no charge”.
- Manim Community (MIT), uv (Apache-2.0 / MIT), Node.js (MIT): tải khi cần, không nằm trong app.
- Be Vietnam Pro (`src/thumb/`, font ảnh bìa): SIL Open Font License 1.1, xem `src/thumb/OFL-BeVietnamPro.txt`.
- Fluent Emoji (Microsoft, MIT) và SVG Logos (CC0): tải qua Iconify khi tạo ảnh bìa, không nằm trong app.


- three.js (MIT) — `src/toon/three.*.min.js`
- Simple Icons (CC0), Lucide (ISC) — tải khi dùng
- Nhạc nền: FreePD.com (CC0), bản lưu tại archive.org/details/freepd — tải khi dùng
