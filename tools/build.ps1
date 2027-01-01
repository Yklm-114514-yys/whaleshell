[CmdletBinding()]
param(
    # 版本号，只用于产物命名；exe 内嵌的版本来自 Cargo.toml
    [Parameter(Mandatory = $true)]
    [string]$Version,

    # 输出目录，默认仓库下的 artifacts
    [string]$OutDir,

    # WebView2 固定版运行时来源：运行时目录、其上级目录，或打包好的 zip
    [string]$Runtime,

    # 没有 -Runtime 时从这个地址下载运行时 zip
    [string]$RuntimeUrl = $env:WEBVIEW2_RUNTIME_URL
)

$ErrorActionPreference = "Stop"

$repo = (Resolve-Path (Join-Path $PSScriptRoot "..")).Path
if (-not $OutDir) { $OutDir = Join-Path $repo "artifacts" }
$work = Join-Path $repo "build\work"

function Assert-Exit([string]$what) {
    if ($LASTEXITCODE -ne 0) { throw "$what 失败，退出码 $LASTEXITCODE" }
}

function Find-SevenZip {
    foreach ($c in @("$env:ProgramFiles\7-Zip\7z.exe", "${env:ProgramFiles(x86)}\7-Zip\7z.exe")) {
        if (Test-Path $c) { return $c }
    }
    $cmd = Get-Command 7z.exe -ErrorAction SilentlyContinue
    if ($cmd) { return $cmd.Source }
    throw "未找到 7-Zip，需要 7z.exe 打包 payload。"
}

function Resolve-RuntimeDir([string]$path) {
    if (Test-Path (Join-Path $path "msedgewebview2.exe")) { return (Resolve-Path $path).Path }
    $nested = Join-Path $path "WebView2Runtime"
    if (Test-Path (Join-Path $nested "msedgewebview2.exe")) { return (Resolve-Path $nested).Path }
    throw "目录里找不到 msedgewebview2.exe：$path"
}

# 自带 WebView2 版 = 本体 + payload.zip + "WSPAYLD1" + zip 长度（8 字节小端）。
# 本体启动时按尾部标记识别自己是安装包（见 src/payload.rs），PE 加载器会忽略附加数据。
function Join-Payload([string]$exe, [string]$zipPath, [string]$out) {
    $outStream = [IO.File]::Create($out)
    try {
        foreach ($part in @($exe, $zipPath)) {
            $in = [IO.File]::OpenRead($part)
            try { $in.CopyTo($outStream, 1MB) } finally { $in.Dispose() }
        }
        $outStream.Write([Text.Encoding]::ASCII.GetBytes("WSPAYLD1"), 0, 8)
        $outStream.Write([BitConverter]::GetBytes([uint64](Get-Item $zipPath).Length), 0, 8)
    }
    finally { $outStream.Dispose() }
}

$sevenZip = Find-SevenZip
New-Item -ItemType Directory -Force $OutDir, $work | Out-Null

Write-Host "== 校验版本号"
# 产物文件名里的版本必须与 exe 内嵌版本一致，而 exe 的版本就是 Cargo.toml 里的 package 版本
$cargoVersion = (Select-String -Path (Join-Path $repo "Cargo.toml") -Pattern '^version = "(.+)"$').Matches[0].Groups[1].Value
if ($cargoVersion -ne $Version) { throw "Cargo.toml 的版本是 $cargoVersion，与 -Version $Version 不一致，请先同步。" }

Write-Host "== 构建本体"
cargo build --release
Assert-Exit "cargo build"
$appExe = Join-Path $repo "target\release\WhaleShell.exe"
if (-not (Test-Path $appExe)) { throw "本体未产出：$appExe" }

Write-Host "== 轻量版"
$lightExe = Join-Path $OutDir "WhaleShell-$Version-light.exe"
Copy-Item -Force $appExe $lightExe

Write-Host "== 准备 WebView2 固定版运行时"
$expanded = Join-Path $work "runtime-expanded"
if (Test-Path $expanded) { Remove-Item -Recurse -Force $expanded }

if ($Runtime) {
    if (Test-Path $Runtime -PathType Container) {
        $runtimeDir = Resolve-RuntimeDir $Runtime
    }
    elseif (Test-Path $Runtime) {
        & $sevenZip x -y $Runtime "-o$expanded" -bso0 -bsp0
        Assert-Exit "解压运行时包"
        $runtimeDir = Resolve-RuntimeDir $expanded
    }
    else { throw "找不到运行时来源：$Runtime" }
}
else {
    if (-not $RuntimeUrl) { throw "缺少运行时来源：传 -Runtime，或设置 -RuntimeUrl / WEBVIEW2_RUNTIME_URL。" }
    $runtimeZip = Join-Path $work "runtime.zip"
    Write-Host "   下载 $RuntimeUrl"
    Invoke-WebRequest -Uri $RuntimeUrl -OutFile $runtimeZip -UseBasicParsing
    & $sevenZip x -y $runtimeZip "-o$expanded" -bso0 -bsp0
    Assert-Exit "解压运行时包"
    $runtimeDir = Resolve-RuntimeDir $expanded
}

Write-Host "== 组装自带 WebView2 版"
# payload 内容：WhaleShell.exe（本体）+ WebView2Runtime\（固定版运行时）
$stage = Join-Path $work "payload-webview"
if (Test-Path $stage) { Remove-Item -Recurse -Force $stage }
New-Item -ItemType Directory -Force $stage | Out-Null
Copy-Item -Recurse -Force $runtimeDir (Join-Path $stage "WebView2Runtime")
Copy-Item -Force $appExe (Join-Path $stage "WhaleShell.exe")

$zip = Join-Path $work "payload-webview.zip"
if (Test-Path $zip) { Remove-Item -Force $zip }
Push-Location $stage
try {
    & $sevenZip a -tzip $zip "*" -mx5 -bso0 -bsp0
    Assert-Exit "打包 payload"
}
finally { Pop-Location }

$webViewExe = Join-Path $OutDir "WhaleShell-$Version-webview.exe"
Join-Payload $appExe $zip $webViewExe

Write-Host "== 输出"
foreach ($file in @($lightExe, $webViewExe)) {
    $hash = (Get-FileHash $file -Algorithm SHA256).Hash.ToLower()
    Write-Host ("{0}  {1}  {2}" -f (Split-Path $file -Leaf), (Get-Item $file).Length, $hash)
}
