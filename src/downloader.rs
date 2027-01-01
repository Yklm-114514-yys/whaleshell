//! 多线程分段下载器：先探测（是否支持 Range、文件总大小），再 4 段并发写入同一文件，每段失败重试 3 次。

use std::{
    fs::OpenOptions,
    io::{Read, Seek, SeekFrom, Write},
    path::{Path, PathBuf},
    sync::{
        atomic::{AtomicBool, AtomicI64, Ordering},
        Mutex,
    },
    thread,
    time::Duration,
};

use crate::app_info::USER_AGENT;

const SEGMENTS: i64 = 4;
const MAX_ATTEMPTS: u32 = 3;
const BUFFER_SIZE: usize = 64 * 1024;

// 供进度窗口读取
pub struct Stats {
    pub downloaded: AtomicI64,
    pub total: AtomicI64,
}

impl Stats {
    pub fn new() -> Self {
        Self { downloaded: AtomicI64::new(0), total: AtomicI64::new(0) }
    }
}

struct Probe {
    total: i64,
    range_supported: bool,
}

fn agent() -> ureq::Agent {
    ureq::Agent::config_builder()
        .user_agent(USER_AGENT)
        .max_redirects(7)
        .timeout_connect(Some(Duration::from_secs(15)))
        .timeout_recv_response(Some(Duration::from_secs(30)))
        .timeout_per_read(Some(Duration::from_secs(20)))
        .build()
        .into()
}

// 发起 GET；Accept-Encoding: identity 让服务器不做压缩，否则分段与大小都对不上
fn get(url: &str, range: Option<(i64, i64)>) -> Result<ureq::http::Response<ureq::Body>, String> {
    let mut request = agent().get(url).header("Accept-Encoding", "identity");
    if let Some((start, end)) = range {
        request = request.header("Range", format!("bytes={start}-{end}"));
    }
    request.call().map_err(|err| err.to_string())
}

// 解析 Content-Range: bytes 0-0/12345 的总大小；*/ 无总大小时为 None
pub fn content_range_total(value: &str) -> Option<i64> {
    value.trim().rsplit('/').next()?.trim().parse::<i64>().ok().filter(|total| *total > 0)
}

// 把 total 均分为 parts 段，返回每段的 [start, end]（闭区间）
pub fn segment_bounds(total: i64, parts: i64) -> Vec<(i64, i64)> {
    (0..parts)
        .map(|index| {
            let start = total * index / parts;
            let end = if index == parts - 1 { total - 1 } else { total * (index + 1) / parts - 1 };
            (start, end)
        })
        .collect()
}

fn probe(url: &str) -> Result<Probe, String> {
    let mut last = String::new();
    for attempt in 1..=MAX_ATTEMPTS {
        let outcome = get(url, Some((0, 0))).map_err(|err| format!("连接超时：{err}")).and_then(|response| {
            match response.status().as_u16() {
                206 => {
                    let total = response
                        .headers()
                        .get("content-range")
                        .and_then(|value| value.to_str().ok())
                        .and_then(content_range_total)
                        .ok_or_else(|| "服务器未返回文件大小。".to_owned())?;
                    Ok(Probe { total, range_supported: true })
                }
                200 => {
                    let total = response
                        .headers()
                        .get("content-length")
                        .and_then(|value| value.to_str().ok())
                        .and_then(|value| value.trim().parse::<i64>().ok())
                        .filter(|total| *total > 0)
                        .ok_or_else(|| "无法确定安装包大小。".to_owned())?;
                    Ok(Probe { total, range_supported: false })
                }
                code => Err(format!("服务器返回 HTTP {code}。")),
            }
        });
        match outcome {
            Ok(probe) => return Ok(probe),
            Err(err) => {
                last = err;
                if attempt < MAX_ATTEMPTS {
                    thread::sleep(Duration::from_millis(500 * u64::from(attempt)));
                }
            }
        }
    }
    Err(format!("连接下载服务器失败：{last}"))
}

// 下载到 %TEMP%\WhaleShell\downloads\<随机>\installer.exe；失败或取消时清理临时目录
pub fn download(url: &str, min_size: i64, stats: &Stats, cancel: &AtomicBool) -> Result<PathBuf, String> {
    let nanos = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|elapsed| elapsed.as_nanos())
        .unwrap_or_default();
    let dir = std::env::temp_dir().join("WhaleShell").join("downloads").join(format!("{}-{nanos}", std::process::id()));
    let path = dir.join("installer.exe");
    std::fs::create_dir_all(&dir).map_err(io_error)?;
    match download_to(url, min_size, stats, cancel, &path) {
        Ok(()) => Ok(path),
        Err(err) => {
            let _ = std::fs::remove_dir_all(&dir);
            Err(err)
        }
    }
}

// 下载失败或安装完成后清理临时文件及其目录
pub fn cleanup(path: &Path) {
    let _ = std::fs::remove_file(path);
    if let Some(dir) = path.parent() {
        let _ = std::fs::remove_dir(dir);
    }
}

fn download_to(url: &str, min_size: i64, stats: &Stats, cancel: &AtomicBool, path: &Path) -> Result<(), String> {
    let probe = probe(url)?;
    stats.total.store(probe.total, Ordering::Release);

    // 预分配到目标大小，各段按偏移写入
    let file = OpenOptions::new().write(true).create_new(true).open(path).map_err(io_error)?;
    file.set_len(probe.total as u64).map_err(|err| format!("无法分配临时文件（磁盘空间不足？）：{}", io_error(err)))?;
    drop(file);

    let parts = if probe.range_supported && probe.total >= 1024 * 1024 { SEGMENTS } else { 1 };
    let failed = AtomicBool::new(false);
    let first_error: Mutex<Option<String>> = Mutex::new(None);
    thread::scope(|scope| {
        for (start, end) in segment_bounds(probe.total, parts) {
            let (failed, first_error) = (&failed, &first_error);
            scope.spawn(move || {
                if let Err(err) = download_segment(url, start, end, parts > 1, path, stats, cancel, failed) {
                    let mut first = first_error.lock().unwrap_or_else(|poisoned| poisoned.into_inner());
                    if first.is_none() {
                        *first = Some(err);
                    }
                    failed.store(true, Ordering::Release);
                }
            });
        }
    });
    if cancel.load(Ordering::Acquire) {
        return Err("已取消".to_owned());
    }
    if let Some(err) = first_error.into_inner().unwrap_or_else(|poisoned| poisoned.into_inner()) {
        return Err(err);
    }

    let length = std::fs::metadata(path).map(|meta| meta.len() as i64).unwrap_or(-1);
    if length != probe.total {
        return Err(format!("下载文件大小不符（{length} / {}）。", probe.total));
    }
    if min_size > 0 && length < min_size {
        return Err("下载文件大小异常。".to_owned());
    }
    Ok(())
}

// 下载一段；失败时回退已计入的字节数并重试，其他段已失败则不再重试
fn download_segment(
    url: &str,
    start: i64,
    end: i64,
    use_range: bool,
    path: &Path,
    stats: &Stats,
    cancel: &AtomicBool,
    failed: &AtomicBool,
) -> Result<(), String> {
    let mut last_error = String::new();
    for attempt in 1..=MAX_ATTEMPTS {
        if cancel.load(Ordering::Acquire) || failed.load(Ordering::Acquire) {
            return Ok(());
        }
        let mut written = 0i64;
        match fetch_segment(url, start, end, use_range, path, stats, cancel, &mut written) {
            Ok(()) => return Ok(()),
            Err(err) => {
                stats.downloaded.fetch_sub(written, Ordering::Release);
                last_error = err;
                if attempt < MAX_ATTEMPTS {
                    thread::sleep(Duration::from_millis(500 * u64::from(attempt)));
                }
            }
        }
    }
    Err(format!("下载失败（重试 {MAX_ATTEMPTS} 次后）：{last_error}"))
}

fn fetch_segment(
    url: &str,
    start: i64,
    end: i64,
    use_range: bool,
    path: &Path,
    stats: &Stats,
    cancel: &AtomicBool,
    written: &mut i64,
) -> Result<(), String> {
    let response = get(url, use_range.then_some((start, end)))?;
    let status = response.status().as_u16();
    if use_range && status != 206 {
        return Err(format!("分段请求返回 HTTP {status}。"));
    }
    if !use_range && status != 200 && status != 206 {
        return Err(format!("下载返回 HTTP {status}。"));
    }

    let mut file = OpenOptions::new().write(true).open(path).map_err(io_error)?;
    file.seek(SeekFrom::Start(start as u64)).map_err(io_error)?;
    let mut reader = response.into_body().into_reader();
    let mut buffer = [0u8; BUFFER_SIZE];
    let mut remaining = end - start + 1;
    while remaining > 0 {
        if cancel.load(Ordering::Acquire) {
            return Err("已取消".to_owned());
        }
        let want = remaining.min(BUFFER_SIZE as i64) as usize;
        let got = reader.read(&mut buffer[..want]).map_err(|err| format!("下载中断：{}", io_error(err)))?;
        if got == 0 {
            return Err("连接提前结束".to_owned());
        }
        file.write_all(&buffer[..got]).map_err(|err| format!("写入临时文件失败：{}", io_error(err)))?;
        *written += got as i64;
        remaining -= got as i64;
        stats.downloaded.fetch_add(got as i64, Ordering::Release);
    }
    Ok(())
}

fn io_error(err: std::io::Error) -> String {
    err.to_string()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn content_range_total_parses_size() {
        assert_eq!(Some(12345), content_range_total("bytes 0-0/12345"));
        assert_eq!(None, content_range_total("bytes 0-0/*"));
        assert_eq!(None, content_range_total("bytes 0-0/0"));
        assert_eq!(None, content_range_total("garbage"));
    }

    #[test]
    fn segment_bounds_cover_whole_file() {
        let parts = segment_bounds(10_000_007, SEGMENTS);
        assert_eq!(SEGMENTS as usize, parts.len());
        // 10_000_007 / 4 = 2_500_001，前三段各 2_500_001 字节，末段补齐余数
        assert_eq!((0, 2_500_000), parts[0]);
        assert_eq!((7_500_005, 10_000_006), parts[SEGMENTS as usize - 1]);
        // 首尾相接、无缝无叠
        for pair in parts.windows(2) {
            assert_eq!(pair[0].1 + 1, pair[1].0);
        }
        assert_eq!(10_000_007, parts.iter().map(|(start, end)| end - start + 1).sum::<i64>());
    }

    #[test]
    fn segment_bounds_single_part() {
        assert_eq!(vec![(0, 999)], segment_bounds(1000, 1));
    }
}
