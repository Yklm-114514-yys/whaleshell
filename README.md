# WhaleShell（鲸壳）

极简的单窗口网页容器：WinForms + WebView2，把一个网页装进一个干净的窗口里。没有标签页、没有地址栏、不能自己输网址，关掉再开还是同一个页面，登录状态留在本地。

## 特点

- **启动快**：原生 WinForms 外壳，轻量版 exe 约 2.5 MB，窗口 0.5 秒内出现
- **单实例**：再次启动不会重复打开窗口，而是激活已运行的主窗口
- **单窗口单页面**：无标签页、无地址栏、无菜单、无右键菜单、无开发者工具
- **登录持久**：cookie、localStorage 保存在 exe 同目录的 `data` 文件夹，关闭重开仍是登录状态
- **外链转交**：只有 `deepseek.com` 及其子域在窗口内打开，其余链接交给系统默认浏览器
- **第三方登录**：Apple、Google、Microsoft、GitHub、微信、微博、QQ 的登录页在程序内部弹窗完成，与主窗口共享同一份 Cookie
- **缺依赖自动安装**：轻量版缺 .NET 11 桌面运行时或 WebView2、自带 NET 版缺 WebView2 时，先弹确认写明要下载什么、多大、需要管理员权限，用户再点一次确认后才由内置多线程下载器（进度、超时重试、SHA512 与数字签名（含证书吊销状态）校验）下载微软官方安装包并静默安装；装完仍缺或失败会提示重试或给出手动下载地址
- **首次启动声明**：第一次运行先显示《免责声明与法律条款》，同意后才创建 `data`；拒绝则程序不运行、不写任何文件、不下载任何内容，下次仍会提示；同意记录写入 `data\agreement_accepted`（含条款文本的 SHA-256 哈希），条款文本更新后会重新显示并要求再次确认
- **断网兜底**：加载失败时显示提示与「重试」按钮，不白屏
- **窗口最大化**：启动即最大化

## 版本

| 版本 | 自带 .NET | 自带 WebView2 | 发布形式 | 解压后 | 适用 |
|---|---|---|---|---|---|
| 轻量版 | 否 | 否 | 单文件 exe，约 2.5 MB（原生引导 + 内嵌托管本体） | — | 缺 .NET 或 WebView2 时自动下载安装 |
| 自带 NET | 是 | 否 | 单文件 exe，56 MB | — | 系统缺 .NET；缺 WebView2 时自动下载安装 |
| 自带 WebView2 | 否 | 是 | 自解压 exe，约 401 MB（原生前置引导 + 追加托管引导） | 815 MB | 自带 WebView2 运行时；系统缺 .NET 时自动下载安装 |
| 全自带 | 是 | 是 | 自解压 exe，约 506 MB | 867 MB | 两个依赖都没有 |

自带 WebView2 的两个版本是自解压安装程序：双击后先显示《免责声明与法律条款》，同意后再弹一次「确认安装」写明安装路径与解压后占用空间，确认后才出现「正在安装 WhaleShell…」进度条，把本体与 `WebView2Runtime\` 安装到 `%LOCALAPPDATA%\WhaleShell\`（同时生成 `data\` 保存登录状态），完成后自动启动本体；条款或安装确认任一步拒绝、取消即退出，不写任何文件。安装完成后在桌面创建指向 `%LOCALAPPDATA%\WhaleShell\WhaleShell.exe` 的 `WhaleShell.lnk` 快捷方式，安装用的 exe 自动删除（重新下载安装包再双击且已安装同版本时先弹「已安装」对话框：选「覆盖安装」重新解压安装（保留 `data`），选「直接启动」打开已安装的程序）。`WhaleShell.exe` 与 `WebView2Runtime\` 必须保持同目录，不要拆开或改名。

## 安装与卸载

不管哪个版本，安装后本体与依赖都放在 `%LOCALAPPDATA%\WhaleShell\`，桌面只留一个 `WhaleShell.lnk` 快捷方式指向安装目录里的本体，安装包 exe 在安装完成后自动删除：

- 自带 WebView2 / 全自带版：自解压到 `%LOCALAPPDATA%\WhaleShell\`（本体 + `WebView2Runtime\` + `data\`）。
- 轻量版：原生引导把内嵌的框架依赖本体释放到 `%LOCALAPPDATA%\WhaleShell\WhaleShell.exe`，建快捷方式后删掉安装包自身；缺 .NET / WebView2 时照旧自动下载安装。
- 自带 NET 版：单文件本体在安装目录外运行时当作安装包，复制到 `%LOCALAPPDATA%\WhaleShell\WhaleShell.exe`、建快捷方式、启动安装后的本体，再删掉原 exe。

四个版本首次运行（同意条款后）都会登记进「已安装的应用 / 控制面板」：在 `HKCU\Software\Microsoft\Windows\CurrentVersion\Uninstall\WhaleShell` 写入卸载项（DisplayName、DisplayVersion、Publisher、DisplayIcon、InstallLocation、UninstallString、Comments、EstimatedSize、InstallDate、NoModify、NoRepair），并把卸载器释放到 `%LOCALAPPDATA%\WhaleShell\uninstall.exe`。写入 HKCU，不需要管理员权限。

- 卸载器先关闭 WhaleShell 和它私有的 WebView2 进程，询问是否删除本地 `data`（登录状态、Cookie 与网页缓存），再清理安装目录（本体、`WebView2Runtime\`、卸载器等）、桌面与开始菜单的 `WhaleShell.lnk` 快捷方式、以及注册表卸载项。
- 卸载器先把自身复制到 `%TEMP%\WhaleShell-uninstall\` 再执行，结束后用隐藏 cmd 延迟清理自己与临时目录；删不掉的锁定文件先标记重启后删除（`MOVEFILE_DELAY_UNTIL_REBOOT`），无权限时改写入 `HKCU\Software\Microsoft\Windows\CurrentVersion\RunOnce` 下次登录清理，并在完成提示中告知用户。

## 环境要求

Windows 10 / 11 x64。

- 轻量版缺少 .NET 11 桌面运行时或 Microsoft Edge WebView2 运行时、自带 NET 版缺少 WebView2 运行时、自带 WebView2 版缺少 .NET 11 桌面运行时，会先弹《免责声明与法律条款》（首次启动），同意后再弹一次确认说明要下载安装的内容，确认后才打开安装窗口：多线程下载微软官方安装包，校验 SHA512 与 Microsoft 数字签名后静默安装（需要管理员权限，弹出「用户账户控制」时请点「是」）。安装完成后重新检测，仍缺失或失败会提示重新安装或给出手动下载地址；任一步取消即直接退出，不下载、不安装、不创建 `data`。
- 自带 WebView2 版外层是原生前置引导（静态 CRT，不依赖 .NET 与 VC++ 运行库）：缺 .NET 时先弹条款与确认并自动下载安装 .NET，装好后再进入自解压安装流程；已装好同版本时先弹「已安装」对话框（覆盖安装 / 直接启动）。引导程序会把追加在 exe 尾部的托管引导临时释放到 `%LOCALAPPDATA%\WhaleShell\cache\` 运行，结束后自动清理。
- 全自带版无额外依赖。

## 构建

```bash
# 轻量版（框架依赖单文件）
dotnet publish WhaleShell.csproj -c Release -r win-x64 --self-contained false \
  -p:PublishSingleFile=true -p:IncludeNativeLibrariesForSelfExtract=true -o out

# 自带 NET（自包含单文件）
dotnet publish WhaleShell.csproj -c Release -r win-x64 --self-contained true \
  -p:PublishSingleFile=true -p:IncludeNativeLibrariesForSelfExtract=true \
  -p:EnableCompressionInSingleFile=true -o out
```

运行单元测试：

```bash
dotnet test tests/WhaleShell.Tests/WhaleShell.Tests.csproj -c Release
```

PR 与 main 推送会运行 `.github/workflows/ci.yml`（构建、单元测试、CodeQL）。

自带 WebView2 的版本在上面的输出旁边放入固定版运行时目录 `WebView2Runtime`（内含 `msedgewebview2.exe`）即可。

`tools/stub/` 是原生引导（C++ Win32，静态 CRT）：轻量版用它缺 .NET 时自动安装并释放内嵌的托管本体；自带 WebView2 版用它作前置引导，缺 .NET 时自动安装，已安装则直接启动本体，否则释放追加在 exe 尾部的托管引导并运行。需要 MSVC 与 Windows SDK 编译。

## 一键构建与签名

四个版本可以一条命令全部产出：

```powershell
pwsh ./tools/build.ps1 -Version 1.0.0 -Runtime "C:\path\to\WebView2Runtime"
```

`-Runtime` 接受运行时目录（含 `msedgewebview2.exe`）、它的上级目录，或打包好的 zip；省略时从 `-RuntimeUrl` 或环境变量 `WEBVIEW2_RUNTIME_URL` 下载。脚本会用 MSVC 编译 `tools/stub/` 生成轻量版原生引导、编译 `tools/uninstaller/` 生成卸载器（需要带 C++ 工具链的 Visual Studio 与 Windows SDK），卸载器会被嵌入 WhaleShell 本体并在首次运行时释放。产物落在 `artifacts/`，并打印 SHA-256。未配置 `SIGNPATH_API_TOKEN` 时构建产物未签名，Windows 可能提示“未知发布者”，SmartScreen 可能拦截。

`tools/bootstrap/` 是自解压引导程序源码，本地与 CI 共用。

推送 `v*` 标签会触发 `.github/workflows/release.yml`：构建四个产物 → 提交 SignPath 签名（已配置时）→ 创建或更新 Release。签名需要在仓库里配置：

| 名称 | 类型 | 内容 |
|---|---|---|
| `SIGNPATH_API_TOKEN` | secret | SignPath 生成的 API Token |
| `SIGNPATH_ORGANIZATION_ID` | variable | 组织 ID |
| `SIGNPATH_PROJECT_SLUG` | variable | 项目 slug |
| `SIGNPATH_SIGNING_POLICY_SLUG` | variable | 签名策略 slug |
| `WEBVIEW2_RUNTIME_URL` | variable（可选） | 运行时 zip 地址，默认取 `runtime-webview2` 预发布里的固定版运行时 |

Artifact Configuration 的参考模板在 `signpath/artifact-configuration.xml`。

## 数据位置

- 四个版本安装后，本体、依赖与 `data\` 都在 `%LOCALAPPDATA%\WhaleShell\` 下；升级或覆盖安装不会删除 `data`。

`data` 内含登录会话凭据，请勿分享或上传；共用设备用完请删除该文件夹并退出账号。删除 `data` 等于清除登录状态，下次启动会重新显示声明。

## 故障排查

运行日志位于 `%LOCALAPPDATA%\WhaleShell\logs\app.log`，超过 512 KB 自动轮换为 `app.old.log`。日志记录启动、导航失败、WebView2 进程异常与未处理异常，便于反馈问题；日志不含登录凭据。

## 声明

本项目是第三方网页窗口容器，与目标网页服务提供方无任何关联，不隶属于其官方。程序不修改、不注入、不拦截网页内容，不收集、不上传任何用户数据。请遵守目标网站的服务条款，不得批量账号共享、自动化抓取、逆向或绕过安全验证。

本程序为个人学习与兴趣作品，非商业用途，与任何同名公司、商标或项目无关，不主张商标权。

自带 WebView2 / 全自带版本再分发了 Microsoft Edge WebView2 Runtime（版权归 Microsoft，按其许可条款使用与再分发）；自带 NET / 全自带版本包含 .NET Runtime（MIT）。详见 [THIRD_PARTY_NOTICES.md](THIRD_PARTY_NOTICES.md)。

本软件在未来可能会小幅度更新。

## 许可

MIT
