//! WhaleShell（鲸壳）：单窗口网页容器。

pub mod app;
pub mod app_info;
pub mod auth_window;
pub mod consent;
pub mod deps;
pub mod dialogs;
pub mod downloader;
pub mod install_reg;
pub mod logging;
pub mod navigation;
pub mod paths;
pub mod self_install;
pub mod shell;
pub mod uninstall;
pub mod payload;
pub mod progress;
pub mod setup;
pub mod verify;
pub mod window;
pub mod win;

#[cfg(test)]
pub(crate) mod test_support {
    use std::path::PathBuf;

    // 每个测试独占的临时目录，离开作用域时删除
    pub struct TempDir(pub PathBuf);

    impl TempDir {
        pub fn new(tag: &str) -> Self {
            use std::time::{SystemTime, UNIX_EPOCH};
            let nanos = SystemTime::now().duration_since(UNIX_EPOCH).map(|d| d.as_nanos()).unwrap_or_default();
            let dir = std::env::temp_dir().join(format!("whaleshell-test-{tag}-{}-{nanos}", std::process::id()));
            std::fs::create_dir_all(&dir).unwrap();
            Self(dir)
        }
    }

    impl Drop for TempDir {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.0);
        }
    }
}
