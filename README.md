# WhaleShell（鲸壳）

极简的单窗口网页容器：Rust + Win32 + WebView2，把一个网页装进一个干净的窗口里。没有标签页、没有地址栏、不能自己输网址，关掉再开还是同一个页面，登录状态留在本地。不依赖 .NET，也不需要 VC++ 运行库。

## 特点

- **启动快**：原生 Rust 外壳，轻量版 exe 约 4.2 MB，窗口 0.5 秒内出现
- **单实例**：再次启动不会重复打开窗口，而是激活已运行的主窗口
- **单窗口单页面**：无标签页、无地址栏、无菜单、无右键菜单、无开发者工具
- **登录持久**：cookie、localStorage 保存在 exe 同目录的 `data` 文件夹，关闭重开仍是登录状态
- **外链转交**：只有 `deepseek.com` 及其子域在窗口内打开，其余链接交给系统默认浏览器
- **第三方登录**：Apple、Google、Microsoft、GitHub、微信、微博、QQ 的登录页在程序内部弹窗完成，与主窗口共享同一份 Cookie
- **缺依赖自动安装**：轻量版缺 WebView2 时，先弹确认写明要下载什么、多大、需要管理员权限，用户再点一次确认后才由内置多线程下载器（进度、超时重试、SHA512 与数字签名（含证书吊销状态）校验）下载微软官方安装包并静默安装；装完仍缺或失败会提示重试或给出手动下载地址
- **首次启动声明**：第一次运行先显示《免责声明与法律条款》，同意后才创建 `data`；拒绝则程序不运行、不写任何文件、不下载任何内容，下次仍会提示；同意记录写入 `data\agreement_accepted`（含条款文本的 SHA-256 哈希），条款文本更新后会重新显示并要求再次确认
- **断网兜底**：加载失败时显示提示与「重试」按钮，不白屏
- **窗口最大化**：启动即最大化

## 版本

| 版本 | 自带 WebView2 | 发布形式 | 解压后 | 适用 |
|---|---|---|---|---|
| 轻量版 | 否 | 单文件 exe，约 4.2 MB | — | 缺 WebView2 时自动下载安装 |
| 自带 WebView2 | 是 | 自解压 exe，约 400 MB | 约 820 MB | 自带 WebView2 运行时，安装过程不联网 |

两个版本都不需要 .NET 或 VC++ 运行库。

自带 WebView2 版是自解压安装程序：双击后先显示《免责声明与法律条款》，同意后再弹一次「确认安装」写明安装路径与解压后占用空间，确认后才出现「正在安装 WhaleShell…」进度条，把本体与 `WebView2Runtime\` 安装到 `%LOCALAPPDATA%\WhaleShell\`（同时生成 `data\` 保存登录状态），完成后自动启动本体；条款或安装确认任一步拒绝、取消即退出，不写任何文件。安装完成后在桌面创建指向 `%LOCALAPPDATA%\WhaleShell\WhaleShell.exe` 的 `WhaleShell.lnk` 快捷方式，安装用的 exe 自动删除（重新下载安装包再双击且已安装同版本时先弹「已安装」对话框：选「覆盖安装」重新解压安装（保留 `data`），选「直接启动」打开已安装的程序）。`WhaleShell.exe` 与 `WebView2Runtime\` 必须保持同目录，不要拆开或改名。

## 安装与卸载

不管哪个版本，安装后本体与依赖都放在 `%LOCALAPPDATA%\WhaleShell\`，桌面只留一个 `WhaleShell.lnk` 快捷方式指向安装目录里的本体，安装包 exe 在安装完成后自动删除：

- 自带 WebView2 版：自解压到 `%LOCALAPPDATA%\WhaleShell\`（本体 + `WebView2Runtime\` + `data\`）。
- 轻量版：单文件本体在安装目录外运行时当作安装包，复制到 `%LOCALAPPDATA%\WhaleShell\WhaleShell.exe`、建快捷方式、启动安装后的本体，再删掉原 exe；缺 WebView2 时照旧自动下载安装。

两个版本首次运行（同意条款后）都会登记进「已安装的应用 / 控制面板」：在 `HKCU\Software\Microsoft\Windows\CurrentVersion\Uninstall\WhaleShell` 写入卸载项（DisplayName、DisplayVersion、Publisher、DisplayIcon、InstallLocation、UninstallString、Comments、EstimatedSize、InstallDate、NoModify、NoRepair），卸载命令是安装目录里的 `WhaleShell.exe --uninstall`，不再单独释放卸载器。写入 HKCU，不需要管理员权限。

- 卸载时先关闭 WhaleShell 和它私有的 WebView2 进程，询问是否删除本地 `data`（登录状态、Cookie 与网页缓存），再清理安装目录（本体、`WebView2Runtime\`）、桌面与开始菜单的 `WhaleShell.lnk` 快捷方式、以及注册表卸载项。
- 卸载程序先把自身复制到 `%TEMP%\WhaleShell-uninstall\` 再执行，结束后用隐藏 cmd 延迟清理自己与临时目录；删不掉的锁定文件先标记重启后删除（`MOVEFILE_DELAY_UNTIL_REBOOT`），无权限时改写入 `HKCU\Software\Microsoft\Windows\CurrentVersion\RunOnce` 下次登录清理，并在完成提示中告知用户。

## 环境要求

Windows 10 / 11 x64。

- 轻量版缺少 Microsoft Edge WebView2 运行时会先弹《免责声明与法律条款》（首次启动），同意后再弹一次确认说明要下载安装的内容，确认后才打开安装窗口：多线程下载微软官方安装包，校验 SHA512 与 Microsoft 数字签名后静默安装（需要管理员权限，弹出「用户账户控制」时请点「是」）。安装完成后重新检测，仍缺失或失败会提示重新安装或给出手动下载地址；任一步取消即直接退出，不下载、不安装、不创建 `data`。
- 自带 WebView2 版无额外依赖，安装过程不联网。

## 构建

需要 [Rust 工具链](https://rustup.rs/)（stable，msvc 工具链；自带 MSVC Build Tools 与 Windows SDK）。

```bash
# 轻量版本体，产出 target/release/WhaleShell.exe
cargo build --release

# 单元测试 + 标题栏像素测试
cargo test --release
```

PR 与 main 推送会运行 `.github/workflows/ci.yml`（构建、测试、CodeQL）。

## 一键构建与签名

两个版本可以一条命令全部产出（另需 7-Zip）：

```powershell
pwsh ./tools/build.ps1 -Version 1.2.0 -Runtime "C:\path\to\WebView2Runtime"
```

`-Version` 必须与 `Cargo.toml` 里的版本一致（exe 内嵌的版本就来自它，脚本会校验）。`-Runtime` 接受运行时目录（含 `msedgewebview2.exe`）、它的上级目录，或打包好的 zip；省略时从 `-RuntimeUrl` 或环境变量 `WEBVIEW2_RUNTIME_URL` 下载。脚本先用 `cargo build --release` 编译本体，再把本体与 `WebView2Runtime\` 打成 zip 追加到本体尾部，得到自解压的自带 WebView2 版。产物落在 `artifacts/`，并打印 SHA-256。未配置 `SIGNPATH_API_TOKEN` 时构建产物未签名，Windows 可能提示“未知发布者”，SmartScreen 可能拦截。

推送 `v*` 标签会触发 `.github/workflows/release.yml`：构建两个产物 → 提交 SignPath 签名（已配置时）→ 创建或更新 Release；标签名以 `-test` 结尾（如 `v1.2.0-test`）时发布为预发布。签名需要在仓库里配置：

| 名称 | 类型 | 内容 |
|---|---|---|
| `SIGNPATH_API_TOKEN` | secret | SignPath 生成的 API Token |
| `SIGNPATH_ORGANIZATION_ID` | variable | 组织 ID |
| `SIGNPATH_PROJECT_SLUG` | variable | 项目 slug |
| `SIGNPATH_SIGNING_POLICY_SLUG` | variable | 签名策略 slug |
| `WEBVIEW2_RUNTIME_URL` | variable（可选） | 运行时 zip 地址，默认取 `runtime-webview2` 预发布里的固定版运行时 |

Artifact Configuration 的参考模板在 `signpath/artifact-configuration.xml`。

## 数据位置

- 两个版本安装后，本体、依赖与 `data\` 都在 `%LOCALAPPDATA%\WhaleShell\` 下；升级或覆盖安装不会删除 `data`。

`data` 内含登录会话凭据，请勿分享或上传；共用设备用完请删除该文件夹并退出账号。删除 `data` 等于清除登录状态，下次启动会重新显示声明。

## 故障排查

运行日志位于 `%LOCALAPPDATA%\WhaleShell\logs\app.log`，超过 512 KB 自动轮换为 `app.old.log`。日志记录启动、导航失败、WebView2 进程异常与未处理异常，便于反馈问题；日志不含登录凭据。

## 声明

本项目是第三方网页窗口容器，与目标网页服务提供方无任何关联，不隶属于其官方。程序不修改、不注入、不拦截网页内容，不收集、不上传任何用户数据。请遵守目标网站的服务条款，不得批量账号共享、自动化抓取、逆向或绕过安全验证。

本程序为个人学习与兴趣作品，非商业用途，与任何同名公司、商标或项目无关，不主张商标权。

自带 WebView2 版本再分发了 Microsoft Edge WebView2 Runtime（版权归 Microsoft，按其许可条款使用与再分发）。本体静态链接的 Rust 依赖均为 MIT、Apache-2.0 等宽松许可，详见 [THIRD_PARTY_NOTICES.md](THIRD_PARTY_NOTICES.md)。

本软件在未来可能会小幅度更新。

## 许可

MIT

## 旧版本源码

1.1.x 及更早版本的 C# / C++ 实现保留在 [`legacy/`](legacy/)，不参与构建，仅供参考。
