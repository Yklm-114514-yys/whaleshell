# legacy/

1.1.x 及更早版本的 C#（WinForms）与 C++ 实现。自 1.2.0 起整个外壳改为 Rust 实现（见仓库根目录的 `src/`），这里的代码**不参与构建、测试与发布**，仅作行为对照与参考保留：

- `*.cs`、`WhaleShell.csproj`、`Directory.Build.props`：WinForms + WebView2 本体
- `tests/WhaleShell.Tests/`：旧单元测试
- `tools/bootstrap/`：自解压引导程序（C#）
- `tools/stub/`：原生引导（C++ Win32，静态 CRT）
- `tools/uninstaller/`：旧卸载器（C++）
- `tools/build.ps1`：旧构建脚本（产出四个产物）

自行编译这些代码需要 .NET 11 SDK 与带 C++ 工具链的 Visual Studio。
