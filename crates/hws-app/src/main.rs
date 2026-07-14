pub use makepad_widgets;

mod app;
mod cli;

fn main() {
    // `hws import <老目录> [db路径]` → CLI 模式，不启动 GUI
    let args: Vec<String> = std::env::args().collect();
    if args.get(1).map(String::as_str) == Some("import") {
        if let Err(e) = cli::run_import(&args[2..]) {
            eprintln!("导入失败: {e:#}");
            std::process::exit(1);
        }
        return;
    }
    app::app_main();
}
