use scraper::{Html, Selector};
use serde::{Deserialize, Serialize};
use std::collections::{HashSet, VecDeque};
use std::time::Duration;
use tauri::{AppHandle, Emitter};
use url::Url;

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CrawlOptions {
    pub start_url: String,
    pub max_pages: usize,
    pub delay_ms: u64,
    pub same_domain_only: bool,
    pub extract_text: bool,
    pub extract_images: bool,
    pub extract_videos: bool,
    pub extract_links: bool,
}

#[derive(Serialize, Default, Clone)]
pub struct PageResult {
    pub url: String,
    pub title: Option<String>,
    pub text: Option<String>,
    pub images: Vec<String>,
    pub videos: Vec<String>,
    pub links: Vec<String>,
}

#[derive(Serialize, Default)]
pub struct CrawlReport {
    pub pages: Vec<PageResult>,
    pub errors: Vec<String>,
}

fn sel(s: &str) -> Selector {
    Selector::parse(s).expect("valid CSS selector")
}

fn push_unique(list: &mut Vec<String>, value: String) {
    if !list.contains(&value) {
        list.push(value);
    }
}

fn resolve(base: &Url, raw: &str) -> Option<Url> {
    let raw = raw.trim();
    if raw.is_empty() || raw.starts_with("data:") || raw.starts_with("javascript:") {
        return None;
    }
    base.join(raw)
        .ok()
        .filter(|u| matches!(u.scheme(), "http" | "https"))
}

fn is_embedded_video(url: &str) -> bool {
    [
        "youtube.com/embed",
        "youtube-nocookie.com/embed",
        "player.vimeo.com",
        "dailymotion.com/embed",
    ]
    .iter()
    .any(|h| url.contains(h))
}

fn is_video_file(url: &Url) -> bool {
    let path = url.path().to_ascii_lowercase();
    [".mp4", ".webm", ".ogg", ".mov", ".m3u8"]
        .iter()
        .any(|ext| path.ends_with(ext))
}

/// Parses robots.txt and returns the Disallow paths that apply to all user agents.
async fn fetch_robots_disallows(client: &reqwest::Client, base: &Url) -> Vec<String> {
    let robots_url = match base.join("/robots.txt") {
        Ok(u) => u,
        Err(_) => return vec![],
    };
    let body = match client.get(robots_url).send().await {
        Ok(r) if r.status().is_success() => r.text().await.unwrap_or_default(),
        _ => return vec![],
    };

    let mut applies = false;
    let mut disallows = Vec::new();
    for line in body.lines() {
        let line = line.split('#').next().unwrap_or("").trim();
        if let Some((key, val)) = line.split_once(':') {
            let key = key.trim().to_ascii_lowercase();
            let val = val.trim();
            match key.as_str() {
                "user-agent" => applies = val == "*",
                "disallow" if applies && !val.is_empty() => disallows.push(val.to_string()),
                _ => {}
            }
        }
    }
    disallows
}

/// Extracts the selected content from one page and returns every link found on it.
fn extract_page(base: &Url, body: &str, opts: &CrawlOptions) -> (PageResult, Vec<Url>) {
    let doc = Html::parse_document(body);
    let mut page = PageResult {
        url: base.to_string(),
        ..Default::default()
    };

    page.title = doc
        .select(&sel("title"))
        .next()
        .map(|t| t.text().collect::<String>().trim().to_string());

    if opts.extract_text {
        let mut parts = Vec::new();
        for el in doc.select(&sel("h1,h2,h3,h4,h5,h6,p,li,blockquote,pre,td,figcaption")) {
            let text = el
                .text()
                .collect::<String>()
                .split_whitespace()
                .collect::<Vec<_>>()
                .join(" ");
            if !text.is_empty() {
                parts.push(text);
            }
        }
        page.text = Some(parts.join("\n"));
    }

    // Links are always collected, because the crawler needs them to find more pages.
    let mut found = Vec::new();
    for el in doc.select(&sel("a[href]")) {
        if let Some(u) = el.value().attr("href").and_then(|h| resolve(base, h)) {
            found.push(u);
        }
    }
    if opts.extract_links {
        for u in &found {
            push_unique(&mut page.links, u.to_string());
        }
    }

    if opts.extract_images {
        for el in doc.select(&sel("img")) {
            for attr in ["src", "data-src"] {
                if let Some(u) = el.value().attr(attr).and_then(|v| resolve(base, v)) {
                    push_unique(&mut page.images, u.to_string());
                }
            }
        }
    }

    if opts.extract_videos {
        for el in doc.select(&sel("video, video source")) {
            if let Some(u) = el.value().attr("src").and_then(|v| resolve(base, v)) {
                push_unique(&mut page.videos, u.to_string());
            }
        }
        for el in doc.select(&sel("iframe")) {
            if let Some(u) = el.value().attr("src").and_then(|v| resolve(base, v)) {
                if is_embedded_video(u.as_str()) {
                    push_unique(&mut page.videos, u.to_string());
                }
            }
        }
        for u in &found {
            if is_video_file(u) {
                push_unique(&mut page.videos, u.to_string());
            }
        }
    }

    (page, found)
}

pub async fn crawl(app: AppHandle, opts: CrawlOptions) -> Result<CrawlReport, String> {
    let start = Url::parse(&opts.start_url).map_err(|e| format!("Invalid URL: {e}"))?;
    if !matches!(start.scheme(), "http" | "https") {
        return Err("Only http and https URLs are supported".into());
    }
    let host = start.host_str().unwrap_or_default().to_string();

    let client = reqwest::Client::builder()
        .user_agent("SpiderCrawl/0.1 (open-source crawler)")
        .timeout(Duration::from_secs(15))
        .build()
        .map_err(|e| e.to_string())?;

    let disallows = fetch_robots_disallows(&client, &start).await;
    let max = opts.max_pages.clamp(1, 500);

    let mut queue = VecDeque::from([start]);
    let mut visited: HashSet<String> = HashSet::new();
    let mut report = CrawlReport::default();

    while let Some(url) = queue.pop_front() {
        if report.pages.len() >= max {
            break;
        }
        if !visited.insert(url.to_string()) {
            continue;
        }
        if disallows.iter().any(|d| url.path().starts_with(d)) {
            report.errors.push(format!("Skipped by robots.txt: {url}"));
            continue;
        }

        let _ = app.emit(
            "crawl-progress",
            serde_json::json!({
                "done": report.pages.len(),
                "max": max,
                "current": url.as_str(),
            }),
        );

        let resp = match client.get(url.clone()).send().await {
            Ok(r) => r,
            Err(e) => {
                report.errors.push(format!("{url}: {e}"));
                continue;
            }
        };

        let is_html = resp
            .headers()
            .get(reqwest::header::CONTENT_TYPE)
            .and_then(|v| v.to_str().ok())
            .map(|v| v.contains("text/html"))
            .unwrap_or(false);
        if !is_html {
            continue;
        }

        let body = match resp.text().await {
            Ok(b) => b,
            Err(e) => {
                report.errors.push(format!("{url}: {e}"));
                continue;
            }
        };

        let (page, found) = extract_page(&url, &body, &opts);
        report.pages.push(page);

        for next in found {
            let same_host = next.host_str() == Some(host.as_str());
            if (!opts.same_domain_only || same_host) && !visited.contains(next.as_str()) {
                queue.push_back(next);
            }
        }

        tokio::time::sleep(Duration::from_millis(opts.delay_ms)).await;
    }

    Ok(report)
}
