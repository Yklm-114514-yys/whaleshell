# WhaleShell（鲸壳）

极简的单窗口网页容器：WinForms + WebView2，把一个网页装进一个干净的窗口里。没有标签页、没有地址栏、不能自己输网址，关掉再开还是同一个页面，登录状态留在本地。

## 特点

- **启动快**：原生 WinForms 外壳，exe 约 1.7 MB，窗口 0.5 秒内出现
- **单窗口单页面**：无标签页、无地址栏、无菜单、无右键菜单、无开发者工具
- **登录持久**：cookie、localStorage 保存在 exe 同目录的 `data` 文件夹，关闭重开仍是登录状态
- **外链转交**：只有 `deepseek.com` 及其子域在窗口内打开，其余链接交给系统默认浏览器
- **第三方登录**：Apple、Google、Microsoft、GitHub、微信、微博、QQ 的登录页在程序内部弹窗完成，与主窗口共享同一份 Cookie
- **首次启动声明**：第一次运行显示《免责声明与法律条款》，同意后才创建 `data`；拒绝则程序不运行、不写任何文件，下次仍会提示
- **断网兜底**：加载失败时显示提示与「重试」按钮，不白屏
- **窗口最大化**：启动即最大化

## 版本

| 版本 | 自带 .NET | 自带 WebView2 | 发布形式 | 解压后 | 适用 |
|---|---|---|---|---|---|
| 轻量版 | 否 | 否 | 单文件 exe，1.7 MB | — | 系统已有 .NET 11 桌面运行时 + WebView2 运行时 |
| 自带 NET | 是 | 否 | 单文件 exe，56 MB | — | 系统缺 .NET |
| 自带 WebView2 | 否 | 是 | 自解压 exe，约 398 MB | 815 MB | 系统缺 WebView2 运行时 |
| 全自带 | 是 | 是 | 自解压 exe，约 497 MB | 867 MB | 两个依赖都没有 |

自带 WebView2 的两个版本是自解压程序：双击后显示「正在解压运行环境…」进度条，把 `WhaleShell.exe` 与 `WebView2Runtime\` 解压到 exe 所在目录，完成后自动启动本体，引导程序自身删除。

解压出的 `WhaleShell.exe` 必须与 `WebView2Runtime` 文件夹保持同目录，不要拆开或改名。

## 环境要求

Windows 10 / 11 x64。轻量版需要 .NET 11 桌面运行时与 Microsoft Edge WebView2 运行时（主流系统均已自带）。缺少 WebView2 运行时时会弹窗给出两个链接：官方运行时下载页，以及自带运行时的 WhaleShell 版本。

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

自带 WebView2 的版本在上面的输出旁边放入固定版运行时目录 `WebView2Runtime`（内含 `msedgewebview2.exe`）即可。

## 一键构建与签名

四个版本可以一条命令全部产出：

```powershell
pwsh ./tools/build.ps1 -Version 1.0.0 -Runtime "C:\path\to\WebView2Runtime"
```

`-Runtime` 接受运行时目录（含 `msedgewebview2.exe`）、它的上级目录，或打包好的 zip；省略时从 `-RuntimeUrl` 或环境变量 `WEBVIEW2_RUNTIME_URL` 下载。产物落在 `artifacts/`，并打印 SHA-256。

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

默认：exe 同目录的 `data` 文件夹。目录不可写时回退到 `%LOCALAPPDATA%\WhaleShell\data`。

`data` 内含登录会话凭据，请勿分享或上传；共用设备用完请删除该文件夹并退出账号。删除 `data` 等于清除登录状态，下次启动会重新显示声明。

## 声明

本项目是第三方网页窗口容器，与目标网页服务提供方无任何关联，不隶属于其官方。程序不修改、不注入、不拦截网页内容，不收集、不上传任何用户数据。请遵守目标网站的服务条款，不得批量账号共享、自动化抓取、逆向或绕过安全验证。

自带 WebView2 运行时的版权归 Microsoft 所有，按其再分发许可使用。

本软件在未来可能会小幅度更新。

## 许可

MIT
