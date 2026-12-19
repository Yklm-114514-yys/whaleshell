[CmdletBinding()]
param(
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

function New-PayloadZip([string]$stage, [string]$zipPath) {
    if (Test-Path $zipPath) { Remove-Item -Force $zipPath }
    Push-Location $stage
    try {
        & $sevenZip a -tzip $zipPath "*" -mx5 -bso0 -bsp0
        Assert-Exit "打包 $zipPath"
    }
    finally { Pop-Location }
}

function Build-Setup([string]$payload, [string]$outSub, [bool]$selfContained) {
    $out = Join-Path $work $outSub
    $dotnetArgs = @(
        (Join-Path $PSScriptRoot "bootstrap\Bootstrap.csproj"),
        "-c", "Release", "-r", "win-x64",
        "--self-contained", $(if ($selfContained) { "true" } else { "false" }),
        "-p:PublishSingleFile=true",
        "-p:IncludeNativeLibrariesForSelfExtract=true",
        ("-p:Payload={0}" -f $payload),
        "-o", $out
    )
    if ($selfContained) { $dotnetArgs += "-p:EnableCompressionInSingleFile=true" }
    dotnet publish @dotnetArgs | Out-Host
    Assert-Exit "引导程序构建（$outSub）"
    return (Join-Path $out "WhaleShellSetup.exe")
}

$sevenZip = Find-SevenZip
New-Item -ItemType Directory -Force $OutDir, $work | Out-Null

Write-Host "== 构建轻量版"
dotnet publish (Join-Path $repo "WhaleShell.csproj") -c Release -r win-x64 --self-contained false `
    -p:PublishSingleFile=true -p:IncludeNativeLibrariesForSelfExtract=true -o (Join-Path $work "light")
Assert-Exit "轻量版构建"

Write-Host "== 构建自带 NET 版"
dotnet publish (Join-Path $repo "WhaleShell.csproj") -c Release -r win-x64 --self-contained true `
    -p:PublishSingleFile=true -p:IncludeNativeLibrariesForSelfExtract=true `
    -p:EnableCompressionInSingleFile=true -o (Join-Path $work "full")
Assert-Exit "自带 NET 版构建"

$lightExe = Join-Path $work "light\WhaleShell.exe"
$fullExe = Join-Path $work "full\WhaleShell.exe"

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
    $zip = Join-Path $work "runtime.zip"
    Write-Host "   下载 $RuntimeUrl"
    Invoke-WebRequest -Uri $RuntimeUrl -OutFile $zip -UseBasicParsing
    & $sevenZip x -y $zip "-o$expanded" -bso0 -bsp0
    Assert-Exit "解压运行时包"
    $runtimeDir = Resolve-RuntimeDir $expanded
}

Write-Host "== 组装 payload"
$stageWebView = Join-Path $work "payload-webview"
$stageAllInOne = Join-Path $work "payload-allinone"
foreach ($stage in @($stageWebView, $stageAllInOne)) {
    if (Test-Path $stage) { Remove-Item -Recurse -Force $stage }
    New-Item -ItemType Directory -Force $stage | Out-Null
    Copy-Item -Recurse -Force $runtimeDir (Join-Path $stage "WebView2Runtime")
}
Copy-Item -Force $lightExe (Join-Path $stageWebView "WhaleShell.exe")
Copy-Item -Force $fullExe (Join-Path $stageAllInOne "WhaleShell.exe")
Copy-Item -Force $lightExe (Join-Path $stageAllInOne "WhaleShell-lite.exe")

$zipWebView = Join-Path $work "payload-webview.zip"
$zipAllInOne = Join-Path $work "payload-allinone.zip"
New-PayloadZip $stageWebView $zipWebView
New-PayloadZip $stageAllInOne $zipAllInOne

Write-Host "== 构建自解压包"
# 自带 WebView2 版假设系统已有 .NET，引导程序也用框架依赖版，省 55 MB
$setupWebView = Build-Setup $zipWebView "setup-webview" $false
$setupAllInOne = Build-Setup $zipAllInOne "setup-allinone" $true

$outputs = @{
    "WhaleShell-$Version-light.exe"         = $lightExe
    "WhaleShell-$Version-selfcontained.exe" = $fullExe
    "WhaleShell-$Version-webview.exe"       = $setupWebView
    "WhaleShell-$Version-allinone.exe"      = $setupAllInOne
}

Write-Host "== 输出"
foreach ($name in ($outputs.Keys | Sort-Object)) {
    $target = Join-Path $OutDir $name
    Copy-Item -Force $outputs[$name] $target
    $hash = (Get-FileHash $target -Algorithm SHA256).Hash.ToLower()
    Write-Host ("{0}  {1}  {2}" -f $name, (Get-Item $target).Length, $hash)
}
