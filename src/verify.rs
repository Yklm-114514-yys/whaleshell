//! 安装包校验：SHA-512、Authenticode 数字签名（含证书吊销状态）以及签名者是否为 Microsoft Corporation。

use std::{ffi::c_void, io::Read, path::Path};

use sha2::{Digest, Sha512};
use windows::{
    core::PCWSTR,
    Win32::{
        Foundation::{HANDLE, HWND},
        Security::{
            Cryptography::{CertNameToStrW, CERT_CONTEXT, CERT_NAME_STR_NO_PLUS_FLAG, CERT_STRING_TYPE, CERT_X500_NAME_STR, X509_ASN_ENCODING},
            WinTrust::{
                WinVerifyTrust, WTD_CHOICE_FILE, WTD_REVOKE_WHOLECHAIN, WTD_STATEACTION_CLOSE, WTD_STATEACTION_VERIFY,
                WTD_UI_NONE, WINTRUST_ACTION_GENERIC_VERIFY_V2, WINTRUST_DATA, WINTRUST_FILE_INFO,
                WTHelperGetProvCertFromChain, WTHelperGetProvSignerFromChain, WTHelperProvDataFromStateData,
            },
        },
    },
};

// 文件 SHA-512，小写十六进制
pub fn sha512_hex(path: &Path) -> Result<String, String> {
    let mut file = std::fs::File::open(path).map_err(|err| format!("无法读取文件：{err}"))?;
    let mut hasher = Sha512::new();
    let mut buffer = [0u8; 256 * 1024];
    loop {
        let got = file.read(&mut buffer).map_err(|err| format!("无法读取文件：{err}"))?;
        if got == 0 {
            break;
        }
        hasher.update(&buffer[..got]);
    }
    let mut hex = String::with_capacity(128);
    for byte in hasher.finalize() {
        use std::fmt::Write;
        let _ = write!(hex, "{byte:02x}");
    }
    Ok(hex)
}

// 校验下载的安装包：体积、可选 SHA512、可选 Microsoft 数字签名
pub fn verify(path: &Path, expected_sha512: Option<&str>, min_size: i64, require_microsoft_signature: bool) -> Result<(), String> {
    let length = std::fs::metadata(path).map_err(|_| "下载文件不存在。".to_owned())?.len() as i64;
    if min_size > 0 && length < min_size {
        return Err("安装包体积异常。".to_owned());
    }
    if let Some(expected) = expected_sha512.filter(|value| !value.is_empty()) {
        let actual = sha512_hex(path)?;
        if !actual.eq_ignore_ascii_case(expected) {
            return Err("安装包 SHA512 校验失败。".to_owned());
        }
    }
    if require_microsoft_signature {
        verify_microsoft_signature(path).map_err(|reason| {
            crate::logging::write(&format!("安装包数字签名校验失败：{reason}"));
            format!("安装包数字签名校验失败：{reason}")
        })?;
    }
    Ok(())
}

// 先做信任链与吊销校验（WinVerifyTrust），再确认签名者主体是 Microsoft Corporation
fn verify_microsoft_signature(path: &Path) -> Result<(), String> {
    let wide = crate::win::to_utf16(&path.to_string_lossy());
    let mut file_info: WINTRUST_FILE_INFO = unsafe { std::mem::zeroed() };
    file_info.cbStruct = size_of::<WINTRUST_FILE_INFO>() as u32;
    file_info.pcwszFilePath = PCWSTR::from_raw(wide.as_ptr());

    let mut action = WINTRUST_ACTION_GENERIC_VERIFY_V2;
    let mut data: WINTRUST_DATA = unsafe { std::mem::zeroed() };
    data.cbStruct = size_of::<WINTRUST_DATA>() as u32;
    data.dwUIChoice = WTD_UI_NONE;
    data.fdwRevocationChecks = WTD_REVOKE_WHOLECHAIN;
    data.dwUnionChoice = WTD_CHOICE_FILE;
    data.dwStateAction = WTD_STATEACTION_VERIFY;
    data.Anonymous.pFile = &mut file_info;

    // 状态数据只在 VERIFY 之后、CLOSE 之前有效，签名者信息要趁这时取
    let result = unsafe { WinVerifyTrust(HWND::default(), &mut action, &mut data as *mut WINTRUST_DATA as *mut c_void) };
    let subject = if result == 0 { unsafe { signer_subject(data.hWVTStateData) } } else { None };
    data.dwStateAction = WTD_STATEACTION_CLOSE;
    unsafe { WinVerifyTrust(HWND::default(), &mut action, &mut data as *mut WINTRUST_DATA as *mut c_void) };

    if result != 0 {
        return Err(describe_trust_error(result));
    }
    match subject {
        Some(subject) if subject.contains("Microsoft Corporation") => Ok(()),
        _ => Err("数字签名不是 Microsoft Corporation".to_owned()),
    }
}

// 签名者证书的 Subject，形如 CN=Microsoft Corporation, O=Microsoft Corporation, ...
unsafe fn signer_subject(state: HANDLE) -> Option<String> {
    let provider = unsafe { WTHelperProvDataFromStateData(state) };
    if provider.is_null() {
        return None;
    }
    let signer = unsafe { WTHelperGetProvSignerFromChain(provider, 0, false, 0) };
    if signer.is_null() {
        return None;
    }
    let cert = unsafe { WTHelperGetProvCertFromChain(signer, 0) };
    if cert.is_null() || unsafe { (*cert).pCert.is_null() } {
        return None;
    }
    let context: *const CERT_CONTEXT = unsafe { (*cert).pCert };
    let name = unsafe { &(*(*context).pCertInfo).Subject };
    let mut buffer = vec![0u16; 512];
    let flags = CERT_STRING_TYPE(CERT_X500_NAME_STR.0 | CERT_NAME_STR_NO_PLUS_FLAG);
    // 返回字符数含结尾 NUL
    let length = unsafe { CertNameToStrW(X509_ASN_ENCODING, name, flags, Some(&mut buffer)) } as usize;
    if length == 0 {
        return None;
    }
    let length = (length - 1).min(buffer.len() - 1);
    Some(String::from_utf16_lossy(&buffer[..length]))
}

pub fn describe_trust_error(result: i32) -> String {
    let code = result as u32;
    let text = match code {
        0x800B0100 => "数字签名缺少有效签名",
        0x800B0101 => "数字签名证书已过期",
        0x800B0004 => "数字签名主体不受信任",
        0x800B0109 => "数字签名证书根不受信任",
        0x800B010A => "数字签名证书链无效",
        0x800B010C => "数字签名证书已吊销",
        0x800B010D => "数字签名证书来自测试根",
        0x800B010E | 0x80092012 | 0x80092013 => "无法校验证书吊销状态（可能因无法连接证书吊销服务器，请检查网络后重试）",
        0x800B0111 => "数字签名证书被明确拒绝",
        0x80096010 => "数字签名内容已损坏",
        _ => return format!("数字签名无效或不受信任（错误码 0x{code:08X}）"),
    };
    text.to_owned()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sha512_hex_matches_fips_vector() {
        let temp = crate::test_support::TempDir::new("sha512");
        let path = temp.0.join("data.bin");
        std::fs::write(&path, b"abc").unwrap();
        // FIPS 180-2 标准向量：SHA-512("abc")
        assert_eq!(
            "ddaf35a193617abacc417349ae20413112e6fa4e89a97ea20a9eeee64b55d39a\
             2192992a274fc1a836ba3c23a3feebbd454d4423643ce80e2a9ac94fa54ca49f"
                .replace(char::is_whitespace, ""),
            sha512_hex(&path).unwrap()
        );
    }

    #[test]
    fn describe_trust_error_known_codes() {
        assert_eq!("数字签名证书已吊销", describe_trust_error(0x800B010C_u32 as i32));
        assert!(describe_trust_error(0x800B0111_u32 as i32).contains("明确拒绝"));
        assert!(describe_trust_error(0x12345678_u32 as i32).contains("0x12345678"));
    }
}
