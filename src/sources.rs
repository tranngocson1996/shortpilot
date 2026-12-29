//! Gom tin hot: Google Trends (theo quốc gia), RSS báo công nghệ, Hacker News, GitHub Trending.
//! Phần RSS / HN / GitHub dùng lại từ PagePilot.
use crate::config::Sources;
use futures::future::join_all;
use serde_json::Value;

#[derive(Debug, Clone, PartialEq)]
pub struct Candidate {
    pub url: String,
    pub title: String,
    pub source: String,
    pub summary: String,
}

pub fn strip_html(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    let mut in_tag = false;
    for ch in s.chars() {
        match ch {
            '<' => in_tag = true,
            '>' => in_tag = false,
            c if !in_tag => out.push(c),
            _ => {}
        }
    }
    let out = out
        .replace("&amp;", "&")
        .replace("&quot;", "\"")
        .replace("&#39;", "'")
        .replace("&nbsp;", " ");
    out.split_whitespace().collect::<Vec<_>>().join(" ")
}

pub fn truncate(s: &str, n: usize) -> String {
    if s.chars().count() <= n {
        s.to_string()
    } else {
        s.chars().take(n).collect::<String>() + "…"
    }
}

async fn rss(http: &reqwest::Client, url: &str) -> Vec<Candidate> {
    let bytes = match http.get(url).send().await {
        Ok(r) => match r.bytes().await {
            Ok(b) => b,
            Err(_) => return vec![],
        },
        Err(e) => {
            tracing::warn!("RSS {url} lỗi: {e}");
            return vec![];
        }
    };
    let feed = match feed_rs::parser::parse(&bytes[..]) {
        Ok(f) => f,
        Err(e) => {
            tracing::warn!("RSS {url} không đọc được: {e}");
            return vec![];
        }
    };
    let src = feed
        .title
        .map(|t| t.content)
        .unwrap_or_else(|| url.to_string());
    feed.entries
        .into_iter()
        .take(15)
        .filter_map(|e| {
            let link = e.links.first()?.href.clone();
            let title = e.title.map(|t| t.content).unwrap_or_default();
            let summary = e
                .summary
                .map(|s| s.content)
                .or_else(|| e.content.and_then(|c| c.body))
                .unwrap_or_default();
            Some(Candidate {
                url: link,
                title: strip_html(&title),
                source: src.clone(),
                summary: truncate(&strip_html(&summary), 300),
            })
        })
        .collect()
}

async fn hackernews(http: &reqwest::Client, n: usize) -> Vec<Candidate> {
    if n == 0 {
        return vec![];
    }
    let ids: Vec<u64> = match http
        .get("https://hacker-news.firebaseio.com/v0/topstories.json")
        .send()
        .await
    {
        Ok(r) => r.json().await.unwrap_or_default(),
        Err(e) => {
            tracing::warn!("Hacker News lỗi: {e}");
            return vec![];
        }
    };
    let futs = ids.into_iter().take(n).map(|id| async move {
        let v: Value = http
            .get(format!(
                "https://hacker-news.firebaseio.com/v0/item/{id}.json"
            ))
            .send()
            .await
            .ok()?
            .json()
            .await
            .ok()?;
        let title = v["title"].as_str()?.to_string();
        let url = v["url"]
            .as_str()
            .map(String::from)
            .unwrap_or(format!("https://news.ycombinator.com/item?id={id}"));
        let score = v["score"].as_i64().unwrap_or(0);
        let comments = v["descendants"].as_i64().unwrap_or(0);
        Some(Candidate {
            url,
            title,
            source: "Hacker News".into(),
            summary: format!("{score} điểm, {comments} bình luận trên HN"),
        })
    });
    join_all(futs).await.into_iter().flatten().collect()
}

async fn github(http: &reqwest::Client, n: usize, days: i64, token: &str) -> Vec<Candidate> {
    if n == 0 {
        return vec![];
    }
    let since = (chrono::Local::now() - chrono::Duration::days(days)).format("%Y-%m-%d");
    let url = format!("https://api.github.com/search/repositories?q=created:%3E{since}&sort=stars&order=desc&per_page={n}");
    let mut rb = http
        .get(url)
        .header("Accept", "application/vnd.github+json");
    if !token.is_empty() {
        rb = rb.bearer_auth(token);
    }
    let v: Value = match rb.send().await {
        Ok(r) => r.json().await.unwrap_or(Value::Null),
        Err(e) => {
            tracing::warn!("GitHub lỗi: {e}");
            return vec![];
        }
    };
    v["items"]
        .as_array()
        .map(|items| {
            items
                .iter()
                .filter_map(|it| {
                    Some(Candidate {
                        url: it["html_url"].as_str()?.to_string(),
                        title: it["full_name"].as_str()?.to_string(),
                        source: "GitHub (repo mới)".into(),
                        summary: format!(
                            "{} — ⭐{} — {}",
                            it["description"].as_str().unwrap_or(""),
                            it["stargazers_count"].as_i64().unwrap_or(0),
                            it["language"].as_str().unwrap_or("?")
                        ),
                    })
                })
                .collect()
        })
        .unwrap_or_default()
}

pub const TRENDING: &str = "GitHub Trending";

/// Đọc trang github.com/trending (không có API chính thức nên đọc HTML)
async fn github_trending(http: &reqwest::Client, since: &str, language: &str) -> Vec<Candidate> {
    let lang = language.trim().to_lowercase().replace(' ', "-");
    let url = if lang.is_empty() {
        format!("https://github.com/trending?since={since}")
    } else {
        format!("https://github.com/trending/{lang}?since={since}")
    };
    let html = match http
        .get(&url)
        .header("User-Agent", "Mozilla/5.0 (Macintosh) Chrome/131")
        .send()
        .await
    {
        Ok(r) => r.text().await.unwrap_or_default(),
        Err(e) => {
            tracing::warn!("GitHub Trending lỗi: {e}");
            return vec![];
        }
    };
    parse_trending(&html)
}

pub fn parse_trending(html: &str) -> Vec<Candidate> {
    use scraper::{Html, Selector};
    let sel = |q: &str| Selector::parse(q).unwrap();
    let doc = Html::parse_document(html);
    let text = |e: scraper::ElementRef| {
        e.text()
            .collect::<String>()
            .split_whitespace()
            .collect::<Vec<_>>()
            .join(" ")
    };
    let mut out = vec![];
    for row in doc.select(&sel("article.Box-row")) {
        let Some(a) = row.select(&sel("h2 a")).next() else {
            continue;
        };
        let Some(href) = a.value().attr("href") else {
            continue;
        };
        let repo = href.trim_matches('/').to_string();
        if repo.split('/').count() != 2 {
            continue;
        }
        let desc = row.select(&sel("p")).next().map(text).unwrap_or_default();
        let lang = row
            .select(&sel("[itemprop=programmingLanguage]"))
            .next()
            .map(text)
            .unwrap_or_default();
        let total = row
            .select(&sel("a[href$='/stargazers']"))
            .next()
            .map(text)
            .unwrap_or_default();
        // "1,234 stars today" / "5,678 stars this week"
        let gained = row
            .select(&sel("span"))
            .map(text)
            .find(|t| {
                t.contains("stars today")
                    || t.contains("stars this week")
                    || t.contains("stars this month")
            })
            .unwrap_or_default();
        let gained = gained
            .replace("stars today", "sao hôm nay")
            .replace("stars this week", "sao tuần này")
            .replace("stars this month", "sao tháng này");
        out.push(Candidate {
            url: format!("https://github.com/{repo}"),
            title: repo,
            source: TRENDING.into(),
            summary: format!(
                "{desc} — ⭐{total} tổng, +{gained}{}",
                if lang.is_empty() {
                    String::new()
                } else {
                    format!(" — {lang}")
                }
            ),
        });
    }
    out
}

/// Google Trends RSS: từ khoá đang được tìm nhiều + bài báo liên quan
async fn google_trends(http: &reqwest::Client, geo: &str) -> Vec<Candidate> {
    if geo.trim().is_empty() {
        return vec![];
    }
    let url = format!("https://trends.google.com/trending/rss?geo={}", geo.trim());
    let xml = match http.get(&url).send().await {
        Ok(r) => r.text().await.unwrap_or_default(),
        Err(e) => {
            tracing::warn!("Google Trends lỗi: {e}");
            return vec![];
        }
    };
    parse_trends(&xml, geo)
}

fn tag<'a>(s: &'a str, name: &str) -> Option<&'a str> {
    let open = format!("<{name}>");
    let close = format!("</{name}>");
    let i = s.find(&open)? + open.len();
    let j = s[i..].find(&close)? + i;
    Some(&s[i..j])
}

pub fn parse_trends(xml: &str, geo: &str) -> Vec<Candidate> {
    xml.split("<item>")
        .skip(1)
        .filter_map(|it| {
            let title = strip_html(tag(it, "title")?);
            let traffic = tag(it, "ht:approx_traffic").unwrap_or("").to_string();
            let news_title = tag(it, "ht:news_item_title")
                .map(strip_html)
                .unwrap_or_default();
            let news_url = tag(it, "ht:news_item_url")
                .map(|u| u.replace("&amp;", "&"))
                .unwrap_or_default();
            let src = tag(it, "ht:news_item_source")
                .map(strip_html)
                .unwrap_or_default();
            Some(Candidate {
                url: if news_url.is_empty() {
                    format!("https://trends.google.com/trending?geo={geo}#{title}")
                } else {
                    news_url
                },
                title,
                source: format!("Google Trends {geo}"),
                summary: format!(
                    "{traffic} lượt tìm. {news_title}{}",
                    if src.is_empty() {
                        String::new()
                    } else {
                        format!(" ({src})")
                    }
                ),
            })
        })
        .take(20)
        .collect()
}

pub async fn collect(http: &reqwest::Client, s: &Sources) -> Vec<Candidate> {
    let mut all = google_trends(http, &s.google_trends_geo).await;
    if s.github_trending {
        let langs: Vec<String> = if s.github_languages.is_empty() {
            vec![String::new()]
        } else {
            s.github_languages.clone()
        };
        for l in langs {
            all.extend(github_trending(http, "daily", &l).await);
        }
    }
    all.extend(
        github(
            http,
            s.github_new_repos,
            7,
            &std::env::var("GITHUB_TOKEN").unwrap_or_default(),
        )
        .await,
    );
    let rss_futs = join_all(s.rss.iter().map(|u| rss(http, u)));
    let (rss_all, hn) = tokio::join!(rss_futs, hackernews(http, s.hackernews_top));
    all.extend(rss_all.into_iter().flatten());
    all.extend(hn);
    let mut seen = std::collections::HashSet::new();
    all.retain(|c| !c.title.is_empty() && seen.insert(c.url.clone()));
    all
}

/// Lấy chữ chính của bài báo (các đoạn <p>) để AI có thông tin thật, không bịa
pub async fn article_text(http: &reqwest::Client, url: &str, max_chars: usize) -> String {
    if !url.starts_with("http") || url.contains("trends.google.com") {
        return String::new();
    }
    let html = match http
        .get(url)
        .header("User-Agent", "Mozilla/5.0 (Macintosh) Chrome/131")
        .timeout(std::time::Duration::from_secs(20))
        .send()
        .await
    {
        Ok(r) => r.text().await.unwrap_or_default(),
        Err(_) => return String::new(),
    };
    use scraper::{Html, Selector};
    let doc = Html::parse_document(&html);
    // ưu tiên phần thân bài; chỉ lấy toàn trang khi không có thẻ article/main
    let primary = Selector::parse(
        "article p, main p, [itemprop=articleBody] p, .detail-content p, .fck_detail p",
    )
    .unwrap();
    let all = Selector::parse("p").unwrap();
    let mut paras: Vec<String> = doc
        .select(&primary)
        .map(|p| p.text().collect::<String>())
        .collect();
    if paras.iter().map(|p| p.len()).sum::<usize>() < 400 {
        paras = doc
            .select(&all)
            .map(|p| p.text().collect::<String>())
            .collect();
    }
    // bỏ chân trang: địa chỉ toà soạn, giấy phép, liên hệ…
    const JUNK: [&str; 12] = [
        "giấy phép",
        "tầng ",
        "email",
        "hotline",
        "©",
        "copyright",
        "chịu trách nhiệm",
        "liên hệ quảng cáo",
        "địa chỉ",
        "all rights reserved",
        "cookie",
        "đăng ký nhận tin",
    ];
    let mut out = String::new();
    for p in paras {
        let t = p.split_whitespace().collect::<Vec<_>>().join(" ");
        let low = t.to_lowercase();
        if t.chars().count() < 40 || JUNK.iter().any(|j| low.contains(j)) {
            continue;
        }
        out += &t;
        out += "\n";
        if out.chars().count() > max_chars {
            break;
        }
    }
    truncate(&out, max_chars)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_google_trends() {
        let xml = "<rss><channel><item><title>bão số 3</title><ht:approx_traffic>2000+</ht:approx_traffic><ht:news_item><ht:news_item_title>Bão số 3 đổ bộ</ht:news_item_title><ht:news_item_url>https://vnexpress.net/a?b=1&amp;c=2</ht:news_item_url><ht:news_item_source>VnExpress</ht:news_item_source></ht:news_item></item></channel></rss>";
        let v = parse_trends(xml, "VN");
        assert_eq!(v.len(), 1);
        assert_eq!(v[0].title, "bão số 3");
        assert_eq!(v[0].url, "https://vnexpress.net/a?b=1&c=2");
        assert!(v[0].summary.contains("2000+") && v[0].summary.contains("VnExpress"));
    }

    #[test]
    fn parses_trending_row() {
        let html = r#"<article class="Box-row"><h2 class="h3"><a href="/opendatalab/MinerU"> opendatalab / MinerU </a></h2>
<p class="col-9"> Turn PDFs into Markdown </p><span itemprop="programmingLanguage">Python</span>
<a href="/opendatalab/MinerU/stargazers"> 86,612 </a><span class="d-inline-block float-sm-right"> 1,234 stars today </span></article>"#;
        let v = parse_trending(html);
        assert_eq!(v.len(), 1);
        assert_eq!(v[0].url, "https://github.com/opendatalab/MinerU");
        assert_eq!(v[0].source, TRENDING);
        assert!(
            v[0].summary.contains("86,612")
                && v[0].summary.contains("1,234 sao hôm nay")
                && v[0].summary.contains("Python"),
            "{}",
            v[0].summary
        );
    }
}
