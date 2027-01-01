//! 把图标、manifest 和版本信息编进 WhaleShell.exe。版本号取自 Cargo.toml，升版本只改那一处。

use std::{
    env,
    io::Write as _,
    path::PathBuf,
    process::Command,
};

fn main() {
    let manifest_dir = PathBuf::from(env::var_os("CARGO_MANIFEST_DIR").unwrap());
    let out_dir = PathBuf::from(env::var_os("OUT_DIR").unwrap());
    let version = env::var("CARGO_PKG_VERSION").unwrap();
    println!("cargo:rerun-if-changed=build.rs");
    println!("cargo:rerun-if-changed=resources/app.manifest");
    println!("cargo:rerun-if-changed=icon.ico");

    // "1.2.0" -> "1.2.0.0"（与旧版程序集版本的四段写法一致）；预发布后缀不进版本资源
    let mut parts: Vec<u32> = version.split('-').next().unwrap_or(&version).split('.').map(|part| part.parse().unwrap_or(0)).collect();
    parts.resize(4, 0);
    let dotted = parts.iter().map(u32::to_string).collect::<Vec<_>>().join(".");

    let manifest_out = out_dir.join("app.manifest");
    let manifest_xml = std::fs::read_to_string(manifest_dir.join("resources").join("app.manifest"))
        .unwrap()
        .replace("__VERSION__", &dotted);
    std::fs::write(&manifest_out, manifest_xml).unwrap();

    let rc = out_dir.join("app.rc");
    write!(
        std::fs::File::create(&rc).unwrap(),
        r#"1 ICON "{icon}"
1 24 "{manifest}"
1 VERSIONINFO
FILEVERSION {file_version}
PRODUCTVERSION {file_version}
FILEOS 0x40004L
FILETYPE 0x1L
BEGIN
  BLOCK "StringFileInfo"
  BEGIN
    BLOCK "080404b0"
    BEGIN
      VALUE "CompanyName", "WhaleShell"
      VALUE "FileDescription", "WhaleShell - 单窗口网页容器"
      VALUE "FileVersion", "{version}"
      VALUE "InternalName", "WhaleShell"
      VALUE "OriginalFilename", "WhaleShell.exe"
      VALUE "ProductName", "WhaleShell"
      VALUE "ProductVersion", "{version}"
      VALUE "LegalCopyright", "© 2026 WhaleShell"
    END
  END
  BLOCK "VarFileInfo"
  BEGIN
    VALUE "Translation", 0x804, 1200
  END
END
"#,
        // .rc 字符串里的反斜杠是转义符，路径要写成双反斜杠
        icon = rc_path(manifest_dir.join("icon.ico")),
        manifest = rc_path(manifest_out),
        file_version = dotted.replace('.', ","),
    )
    .unwrap();

    // /c65001 让 rc.exe 按 UTF-8 读 .rc，中文才不会乱码
    let res = out_dir.join("app.res");
    let compiler = cc::windows_registry::find_tool(&env::var("TARGET").unwrap(), "rc.exe")
        .expect("未找到 rc.exe：需要带 Windows SDK 的 Visual Studio 构建工具");
    let output = Command::new(compiler.path())
        .args(["/nologo", "/c65001", "/fo"])
        .arg(&res)
        .arg(&rc)
        .output()
        .expect("无法运行 rc.exe");
    assert!(
        output.status.success(),
        "rc.exe 失败：\n{}",
        String::from_utf8_lossy(&output.stdout)
    );
    // 只链进主程序；测试与文档构建不需要资源
    println!("cargo:rustc-link-arg-bin=WhaleShell={}", res.display());
}

fn rc_path(path: PathBuf) -> String {
    path.display().to_string().replace('\\', "\\\\")
}
