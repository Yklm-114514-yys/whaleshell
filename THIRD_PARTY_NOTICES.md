# 第三方声明

- **WhaleShell 本体**：MIT 许可，见 [LICENSE](LICENSE)。
- **Microsoft Edge WebView2 Runtime**（仅“自带 WebView2”版本）：© Microsoft Corporation；按 Microsoft 的 WebView2 Runtime 许可条款使用与再分发，未做修改。参考 [WebView2](https://developer.microsoft.com/microsoft-edge/webview2/) 与 [WebView2 分发文档](https://learn.microsoft.com/microsoft-edge/webview2/concepts/distribution)。
- **Rust 依赖**（静态链接进本体）：`windows`、`webview2-com`、`sha2`、`ureq`、`url`、`zip` 及其传递依赖，共 120 余个 crate，许可证均为 MIT、Apache-2.0、ISC、BSD、Zlib、Unicode-3.0 等宽松许可。完整清单与各自许可证见 [Cargo.lock](Cargo.lock) 对应的 crate 页面。

本文件为概要，完整条款以各组件随附或官方发布的文本为准。
