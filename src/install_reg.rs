//! 「已安装的应用 / 控制面板」里的卸载项登记。写入 HKCU，不需要管理员权限。
//! 卸载入口是本体自带的 --uninstall 参数，不再单独释放 uninstall.exe。

use windows::{
    core::{w, PCWSTR},
    Win32::{
        Foundation::ERROR_SUCCESS,
        System::Registry::{
            RegCloseKey, RegCreateKeyExW, RegDeleteTreeW, RegQueryValueExW, RegSetValueExW, HKEY, HKEY_CURRENT_USER,
            KEY_QUERY_VALUE, KEY_SET_VALUE, REG_DWORD, REG_OPTION_NON_VOLATILE, REG_SZ,
        },
    },
};

use crate::{app_info, paths, shell, win};

const UNINSTALL_KEY: PCWSTR = w!("Software\\Microsoft\\Windows\\CurrentVersion\\Uninstall\\WhaleShell");

pub fn ensure() {
    let _ = try_ensure();
}

fn try_ensure() -> Result<(), String> {
    let root = paths::install_root();
    std::fs::create_dir_all(&root).map_err(|err| err.to_string())?;
    let app_exe = root.join("WhaleShell.exe");

    let mut key = HKEY::default();
    unsafe {
        RegCreateKeyExW(
            HKEY_CURRENT_USER,
            UNINSTALL_KEY,
            None,
            PCWSTR::null(),
            REG_OPTION_NON_VOLATILE,
            KEY_SET_VALUE | KEY_QUERY_VALUE,
            None,
            &mut key,
            None,
        )
    }
    .ok()
    .map_err(|err| err.to_string())?;

    let result = (|| {
        let new_version = query_string(key, w!("DisplayVersion"))? != app_info::VERSION;
        set_string(key, w!("DisplayName"), "WhaleShell")?;
        set_string(key, w!("DisplayVersion"), app_info::VERSION)?;
        set_string(key, w!("Publisher"), "WhaleShell")?;
        set_string(key, w!("DisplayIcon"), &format!("\"{}\",0", app_exe.display()))?;
        set_string(key, w!("InstallLocation"), &root.to_string_lossy())?;
        set_string(key, w!("UninstallString"), &format!("\"{}\" --uninstall", app_exe.display()))?;
        set_dword(key, w!("NoModify"), 1)?;
        set_dword(key, w!("NoRepair"), 1)?;
        set_string(key, w!("Comments"), "WhaleShell — 第三方网页窗口容器（DeepSeek 网页版）")?;
        set_string(key, w!("URLInfoAbout"), "https://github.com/Yklm-114514-yys/whaleshell")?;
        if new_version {
            set_string(key, w!("InstallDate"), &win::now_text()[..10].replace('-', ""))?;
        }
        // EstimatedSize 以 KB 计：换版本或首次登记时重算
        if new_version || !exists(key, w!("EstimatedSize")) {
            set_dword(key, w!("EstimatedSize"), (shell::dir_size(&root) / 1024).min(u32::MAX as u64) as u32)?;
        }
        Ok(())
    })();
    unsafe { let _ = RegCloseKey(key); }
    result
}

fn exists(key: HKEY, name: PCWSTR) -> bool {
    unsafe { RegQueryValueExW(key, name, None, None, None, None) == ERROR_SUCCESS }
}

fn query_string(key: HKEY, name: PCWSTR) -> Result<String, String> {
    let mut size = 0u32;
    if unsafe { RegQueryValueExW(key, name, None, None, None, Some(&mut size)) } != ERROR_SUCCESS {
        return Ok(String::new());
    }
    let mut buffer = vec![0u16; (size as usize / 2).max(1)];
    if unsafe { RegQueryValueExW(key, name, None, None, Some(buffer.as_mut_ptr() as *mut u8), Some(&mut size)) } != ERROR_SUCCESS {
        return Ok(String::new());
    }
    while buffer.last() == Some(&0) {
        buffer.pop();
    }
    Ok(String::from_utf16_lossy(&buffer))
}

fn set_string(key: HKEY, name: PCWSTR, value: &str) -> Result<(), String> {
    // 含结尾 NUL 的 UTF-16
    let wide = win::to_utf16(value);
    unsafe { RegSetValueExW(key, name, None, REG_SZ, Some(&wide.align_to::<u8>().1)) }
        .ok()
        .map_err(|err| err.to_string())
}

fn set_dword(key: HKEY, name: PCWSTR, value: u32) -> Result<(), String> {
    unsafe { RegSetValueExW(key, name, None, REG_DWORD, Some(&value.to_le_bytes())) }
        .ok()
        .map_err(|err| err.to_string())
}

// 卸载时移除卸载项
pub fn remove() {
    unsafe { let _ = RegDeleteTreeW(HKEY_CURRENT_USER, UNINSTALL_KEY).ok(); }
}
