mod crawler;

use crawler::{CrawlOptions, CrawlReport};

#[tauri::command]
async fn start_crawl(app: tauri::AppHandle, options: CrawlOptions) -> Result<CrawlReport, String> {
    crawler::crawl(app, options).await
}

fn main() {
    tauri::Builder::default()
        .invoke_handler(tauri::generate_handler![start_crawl])
        .run(tauri::generate_context!())
        .expect("error while running SpiderCrawl");
}
