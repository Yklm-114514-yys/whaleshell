#![windows_subsystem = "windows"]

use std::sync::atomic::{AtomicBool, Ordering};

use whaleshell::{dialogs, logging, paths, payload, uninstall, win};

// 防止错误提示框递归弹出
static ERROR_SHOWING: AtomicBool = AtomicBool::new(false);

fn main() {
    // 崩溃兜底：记录日志并提示，不让程序静默消失
    std::panic::set_hook(Box::new(|info| {
        logging::write(&format!("未处理异常：\n{info}"));
        if ERROR_SHOWING.swap(true, Ordering::SeqCst) {
            return;
        }
        win::init();
        dialogs::ok(
            "WhaleShell",
            &format!("程序发生错误：\n{}\n\n详细信息已记录：\n{}", panic_message(info), logging::file_path().display()),
        );
        ERROR_SHOWING.store(false, Ordering::SeqCst);
    }));

    win::init();
    let args: Vec<String> = std::env::args().skip(1).collect();

    if args.iter().any(|arg| arg == "--uninstall") {
        uninstall::run(&args);
        return;
    }
    // 自带 WebView2 版：尾部追加了 payload，自己是安装包
    if let Some((start, len)) = payload::locate(&paths::exe_path()) {
        whaleshell::setup::run(start, len);
        return;
    }
    whaleshell::app::run();
}

fn panic_message(info: &std::panic::PanicHookInfo) -> String {
    if let Some(text) = info.payload().downcast_ref::<&str>() {
        (*text).to_owned()
    } else if let Some(text) = info.payload().downcast_ref::<String>() {
        text.clone()
    } else {
        "未知异常。".to_owned()
    }
}
