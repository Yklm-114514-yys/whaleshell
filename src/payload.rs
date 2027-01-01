//! 自带 WebView2 版的安装包形态：本体 exe 尾部追加 payload.zip 和 16 字节标记，
//! 由构建脚本追加：
//!
//! ```text
//! [WhaleShell.exe][payload.zip]["WSPAYLD1" 8 字节][zip 长度 8 字节小端]
//! ```
//!
//! 本体启动时据此判断自己是安装包还是已安装的本体。

use std::{
    fs::File,
    io::{self, Read, Seek, SeekFrom},
    path::Path,
};

const MAGIC: &[u8; 8] = b"WSPAYLD1";
const TRAILER_LEN: u64 = MAGIC.len() as u64 + 8;

// 自身带 payload 时，返回 zip 在文件中的（起始偏移，长度）
pub fn locate(self_path: &Path) -> Option<(u64, u64)> {
    let mut file = File::open(self_path).ok()?;
    let size = file.metadata().ok()?.len();
    if size < TRAILER_LEN {
        return None;
    }
    file.seek(SeekFrom::Start(size - TRAILER_LEN)).ok()?;
    let mut trailer = [0u8; 16];
    file.read_exact(&mut trailer).ok()?;
    if trailer[..8] != *MAGIC {
        return None;
    }
    let zip_len = u64::from_le_bytes(trailer[8..].try_into().ok()?);
    let body_len = size - TRAILER_LEN;
    if zip_len == 0 || zip_len > body_len {
        return None;
    }
    Some((body_len - zip_len, zip_len))
}

// 只暴露文件中 [start, start + len) 区间的只读视图，交给 zip 解析
pub struct ByteRange {
    file: File,
    start: u64,
    len: u64,
    pos: u64,
    // 文件句柄当前的真实位置，避免每次 read 都 seek
    file_pos: u64,
}

impl ByteRange {
    pub fn open(path: &Path, start: u64, len: u64) -> io::Result<Self> {
        Ok(Self { file: File::open(path)?, start, len, pos: 0, file_pos: 0 })
    }
}

impl Read for ByteRange {
    fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
        let remaining = (self.len - self.pos) as usize;
        if remaining == 0 {
            return Ok(0);
        }
        let want = buf.len().min(remaining);
        let absolute = self.start + self.pos;
        if self.file_pos != absolute {
            self.file.seek(SeekFrom::Start(absolute))?;
        }
        let got = self.file.read(&mut buf[..want])?;
        self.pos += got as u64;
        self.file_pos = absolute + got as u64;
        Ok(got)
    }
}

impl Seek for ByteRange {
    fn seek(&mut self, pos: SeekFrom) -> io::Result<u64> {
        let target = match pos {
            SeekFrom::Start(offset) => offset as i64,
            SeekFrom::Current(delta) => self.pos as i64 + delta,
            SeekFrom::End(delta) => self.len as i64 + delta,
        };
        if target < 0 || target > self.len as i64 {
            return Err(io::Error::new(io::ErrorKind::InvalidInput, "seek 超出 payload 范围"));
        }
        self.pos = target as u64;
        Ok(self.pos)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::test_support::TempDir;

    fn write_package(path: &Path, exe: &[u8], zip: &[u8], with_trailer: bool) {
        let mut bytes = exe.to_vec();
        bytes.extend_from_slice(zip);
        if with_trailer {
            bytes.extend_from_slice(MAGIC);
            bytes.extend_from_slice(&(zip.len() as u64).to_le_bytes());
        }
        std::fs::write(path, bytes).unwrap();
    }

    #[test]
    fn locate_finds_zip_after_exe() {
        let temp = TempDir::new("payload-locate");
        let path = temp.0.join("WhaleShell-1.2.0-webview.exe");
        write_package(&path, b"MZ<exe bytes>", b"PK-zip-content", true);
        // "MZ<exe bytes>" 共 13 字节
        assert_eq!(Some((13, 14)), locate(&path));
    }

    #[test]
    fn locate_rejects_plain_or_truncated_files() {
        let temp = TempDir::new("payload-reject");
        let plain = temp.0.join("WhaleShell.exe");
        write_package(&plain, b"MZ<exe bytes>", b"PK-zip-content", false);
        assert_eq!(None, locate(&plain));

        // 标记里的长度超过文件实际内容：已损坏
        let mut broken = std::fs::read(&plain).unwrap();
        broken.extend_from_slice(MAGIC);
        broken.extend_from_slice(&999u64.to_le_bytes());
        std::fs::write(temp.0.join("broken.exe"), &broken).unwrap();
        assert_eq!(None, locate(&temp.0.join("broken.exe")));

        std::fs::write(temp.0.join("tiny.exe"), b"MZ").unwrap();
        assert_eq!(None, locate(&temp.0.join("tiny.exe")));
    }

    #[test]
    fn byte_range_exposes_only_zip_section() {
        let temp = TempDir::new("payload-range");
        let path = temp.0.join("package.exe");
        write_package(&path, b"MZ<exe bytes>", b"PK-zip-content", true);
        let (start, len) = locate(&path).unwrap();

        let mut range = ByteRange::open(&path, start, len).unwrap();
        assert_eq!(len, range.seek(SeekFrom::End(0)).unwrap());
        range.seek(SeekFrom::Start(3)).unwrap();
        let mut buffer = Vec::new();
        range.read_to_end(&mut buffer).unwrap();
        assert_eq!(b"zip-content", buffer.as_slice());

        let mut range = ByteRange::open(&path, start, len).unwrap();
        assert!(range.seek(SeekFrom::Start(len + 1)).is_err());
        assert!(range.seek(SeekFrom::Current(-1)).is_err());
        assert_eq!(4, range.seek(SeekFrom::Current(4)).unwrap());
    }
}
