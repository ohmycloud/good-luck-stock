pub use makepad_widgets;

mod app;
mod cli;
mod kline;
mod state;

fn main() {
    // CLI 模式：`hws import …` / `hws fetch …`，不启动 GUI
    let args: Vec<String> = std::env::args().collect();
    match args.get(1).map(String::as_str) {
        Some("import") => {
            if let Err(e) = cli::run_import(&args[2..]) {
                eprintln!("导入失败: {e:#}");
                std::process::exit(1);
            }
        }
        Some("daily") => {
            if let Err(e) = cli::run_daily(&args[2..]) {
                eprintln!("盘前分析失败: {e:#}");
                std::process::exit(1);
            }
        }
        Some("postmarket") => {
            if let Err(e) = cli::run_postmarket(&args[2..]) {
                eprintln!("盘后分析失败: {e:#}");
                std::process::exit(1);
            }
        }
        Some("compare") => {
            if let Err(e) = cli::run_compare(&args[2..]) {
                eprintln!("对照失败: {e:#}");
                std::process::exit(1);
            }
        }
        Some("analyze") => {
            if let Err(e) = cli::run_analyze(&args[2..]) {
                eprintln!("分析失败: {e:#}");
                std::process::exit(1);
            }
        }
        Some("fetch") => {
            if let Err(e) = cli::run_fetch(&args[2..]) {
                eprintln!("拉取失败: {e:#}");
                std::process::exit(1);
            }
        }
        _ => app::app_main(),
    }
}
