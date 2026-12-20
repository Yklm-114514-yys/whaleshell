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
        ("-p:Version={0}" -f $Version),
        ("-p:Payload={0}" -f $payload),
        "-o", $out
    )
    if ($selfContained) { $dotnetArgs += "-p:EnableCompressionInSingleFile=true" }
    dotnet publish @dotnetArgs | Out-Host
    Assert-Exit "引导程序构建（$outSub）"
    return (Join-Path $out "WhaleShellSetup.exe")
}

function Find-VcVars {
    $vswhere = Join-Path ${env:ProgramFiles(x86)} "Microsoft Visual Studio\Installer\vswhere.exe"
    if (-not (Test-Path $vswhere)) { throw "未找到 vswhere.exe，无法定位 Visual Studio 的 MSVC 工具链。" }
    $install = & $vswhere -latest -products * -requires Microsoft.VisualStudio.Component.VC.Tools.x86.x64 -property installationPath
    if (-not $install) { throw "未找到带 C++ 工具链的 Visual Studio（需要 MSVC 与 Windows SDK）。" }
    $vcvars = Join-Path $install "VC\Auxiliary\Build\vcvars64.bat"
    if (-not (Test-Path $vcvars)) { throw "找不到 vcvars64.bat：$vcvars" }
    return $vcvars
}

# 条款正文单一来源：托管端内嵌 terms.txt，原生引导从同一文件生成 terms.h
function Write-TermsHeader([string]$dir) {
    $terms = New-Object System.Text.StringBuilder
    [void]$terms.AppendLine("// 由 build.ps1 从 terms.txt 生成，请勿手工编辑")
    [void]$terms.AppendLine("static const wchar_t* kTerms =")
    foreach ($line in (Get-Content (Join-Path $repo "terms.txt") -Encoding UTF8)) {
        $escaped = $line.Replace("\", "\\").Replace('"', '\"')
        [void]$terms.AppendLine("L`"$escaped\r\n`"")
    }
    [void]$terms.AppendLine("L`"`";")
    Set-Content -Path (Join-Path $dir "terms.h") -Value $terms.ToString() -Encoding UTF8
}

# 原生引导：静态链接 CRT（/MT），不依赖 VC++ 运行库；缺 .NET 时自动下载安装，然后释放并启动内嵌的托管鲸壳
function Build-LightStub([string]$appExe, [string]$version, [string]$outExe) {
    $vcvars = Find-VcVars
    $stubWork = Join-Path ([IO.Path]::GetTempPath()) ("whaleshell-stub-" + [guid]::NewGuid().ToString("N"))
    New-Item -ItemType Directory -Force $stubWork | Out-Null
    try {
        Copy-Item (Join-Path $PSScriptRoot "stub\*") $stubWork -Force
        Copy-Item (Join-Path $repo "icon.ico") (Join-Path $stubWork "icon.ico") -Force
        Copy-Item $appExe (Join-Path $stubWork "app_embed.exe") -Force
        Write-TermsHeader $stubWork

        $parts = @($version.Split(".") | ForEach-Object { [int]$_ })
        while ($parts.Count -lt 4) { $parts += 0 }
        $v4 = ($parts[0..3] -join ",")
        $fullVersion = ($parts[0..3] -join ".")
        Set-Content -Path (Join-Path $stubWork "version.h") -Value "#define APP_VERSION L`"$version`"`r`n#define APP_VERSION_FULL L`"$fullVersion`"" -Encoding Ascii
        $rc = @"
1 ICON "icon.ico"
102 RCDATA "app_embed.exe"
1 24 "stub.manifest"
1 VERSIONINFO
FILEVERSION $v4
PRODUCTVERSION $v4
FILEOS 0x40004L
FILETYPE 0x1L
BEGIN
  BLOCK "StringFileInfo"
  BEGIN
    BLOCK "080404b0"
    BEGIN
      VALUE "CompanyName", "WhaleShell"
      VALUE "FileDescription", "WhaleShell Launcher"
      VALUE "FileVersion", "$version"
      VALUE "InternalName", "WhaleShell"
      VALUE "OriginalFilename", "WhaleShell.exe"
      VALUE "ProductName", "WhaleShell"
      VALUE "ProductVersion", "$version"
    END
  END
  BLOCK "VarFileInfo"
  BEGIN
    VALUE "Translation", 0x804, 1200
  END
END
"@
        Set-Content -Path (Join-Path $stubWork "stub.rc") -Value $rc -Encoding Ascii
        $bat = @"
@echo off
cd /d "%~dp0"
call "$vcvars" >nul
if errorlevel 1 exit /b 1
rc.exe /nologo /fo stub.res stub.rc
if errorlevel 1 exit /b 2
cl.exe /nologo /utf-8 /O2 /MT /std:c++17 /DUNICODE /D_UNICODE /EHsc /W3 stub.cpp core.cpp /Fe:WhaleShellStub.exe /link /SUBSYSTEM:WINDOWS /MANIFEST:NO stub.res winhttp.lib wintrust.lib crypt32.lib bcrypt.lib comctl32.lib shell32.lib ole32.lib advapi32.lib user32.lib gdi32.lib uuid.lib
if errorlevel 1 exit /b 3
dumpbin.exe /nologo /dependents WhaleShellStub.exe > dependents.txt
exit /b 0
"@
        Set-Content -Path (Join-Path $stubWork "build.bat") -Value $bat -Encoding Ascii
        Push-Location $stubWork
        try {
            & cmd.exe /c build.bat *> build.log
            $code = $LASTEXITCODE
        }
        finally { Pop-Location }
        $log = if (Test-Path (Join-Path $stubWork "build.log")) { Get-Content (Join-Path $stubWork "build.log") -Raw } else { "" }
        if ($code -ne 0) { throw "原生引导编译失败（退出码 $code）：`n$log" }
        $stubExe = Join-Path $stubWork "WhaleShellStub.exe"
        if (-not (Test-Path $stubExe)) { throw "原生引导未产出：`n$log" }
        $depsFile = Join-Path $stubWork "dependents.txt"
        if (Test-Path $depsFile) {
            $deps = Get-Content $depsFile -Raw
            if ($deps -match "(?i)VCRUNTIME|MSVCP|ucrtbase") { throw "原生引导仍然依赖 VC++ 运行库：`n$deps" }
        }
        New-Item -ItemType Directory -Force (Split-Path $outExe) | Out-Null
        Copy-Item -Force $stubExe $outExe
    }
    finally {
        Remove-Item -Recurse -Force $stubWork -ErrorAction SilentlyContinue
    }
}

# 卸载器：C++ Win32 静态 CRT，不依赖 .NET；嵌进 WhaleShell 本体，首次运行释放到 %LOCALAPPDATA%\WhaleShell\uninstall.exe
function Build-Uninstaller([string]$version) {
    $vcvars = Find-VcVars
    $uwork = Join-Path ([IO.Path]::GetTempPath()) ("whaleshell-uninst-" + [guid]::NewGuid().ToString("N"))
    New-Item -ItemType Directory -Force $uwork | Out-Null
    try {
        Copy-Item (Join-Path $PSScriptRoot "uninstaller\*") $uwork -Force
        Copy-Item (Join-Path $repo "icon.ico") (Join-Path $uwork "icon.ico") -Force
        $parts = @($version.Split(".") | ForEach-Object { [int]$_ })
        while ($parts.Count -lt 4) { $parts += 0 }
        $v4 = ($parts[0..3] -join ",")
        $rc = @"
1 ICON "icon.ico"
1 VERSIONINFO
FILEVERSION $v4
PRODUCTVERSION $v4
FILEOS 0x40004L
FILETYPE 0x1L
BEGIN
  BLOCK "StringFileInfo"
  BEGIN
    BLOCK "080404b0"
    BEGIN
      VALUE "CompanyName", "WhaleShell"
      VALUE "FileDescription", "WhaleShell Uninstaller"
      VALUE "FileVersion", "$version"
      VALUE "InternalName", "WhaleShellUninstaller"
      VALUE "OriginalFilename", "uninstall.exe"
      VALUE "ProductName", "WhaleShell"
      VALUE "ProductVersion", "$version"
    END
  END
  BLOCK "VarFileInfo"
  BEGIN
    VALUE "Translation", 0x804, 1200
  END
END
"@
        Set-Content -Path (Join-Path $uwork "uninst.rc") -Value $rc -Encoding Ascii
        $bat = @"
@echo off
cd /d "%~dp0"
call "$vcvars" >nul
if errorlevel 1 exit /b 1
rc.exe /nologo /fo uninst.res uninst.rc
if errorlevel 1 exit /b 2
cl.exe /nologo /utf-8 /O2 /MT /std:c++17 /DUNICODE /D_UNICODE /EHsc /W3 uninstaller.cpp /Fe:WhaleShellUninstaller.exe /link /SUBSYSTEM:WINDOWS /MANIFEST:NO uninst.res advapi32.lib shell32.lib user32.lib gdi32.lib ole32.lib
if errorlevel 1 exit /b 3
exit /b 0
"@
        Set-Content -Path (Join-Path $uwork "build.bat") -Value $bat -Encoding Ascii
        Push-Location $uwork
        try {
            & cmd.exe /c build.bat *> build.log
            $code = $LASTEXITCODE
        }
        finally { Pop-Location }
        $log = if (Test-Path (Join-Path $uwork "build.log")) { Get-Content (Join-Path $uwork "build.log") -Raw } else { "" }
        if ($code -ne 0) { throw "卸载器编译失败（退出码 $code）：`n$log" }
        $exe = Join-Path $uwork "WhaleShellUninstaller.exe"
        if (-not (Test-Path $exe)) { throw "卸载器未产出：`n$log" }
        $outDir = Join-Path $work "uninstaller"
        New-Item -ItemType Directory -Force $outDir | Out-Null
        $outExe = Join-Path $outDir "uninstall.exe"
        Copy-Item -Force $exe $outExe
        return $outExe
    }
    finally {
        Remove-Item -Recurse -Force $uwork -ErrorAction SilentlyContinue
    }
}

# 自带 WebView2 版的原生前置引导（静态 CRT，/DOVERLAY_PAYLOAD）：缺 .NET 时自动下载安装；
# 已安装时直接启动本体；否则把追加在自身尾部的框架依赖托管引导（WhaleShellSetup.exe）释放到缓存并启动
function Build-WebViewStub([string]$payloadExe, [string]$version, [string]$outExe) {
    $vcvars = Find-VcVars
    $stubWork = Join-Path ([IO.Path]::GetTempPath()) ("whaleshell-wvstub-" + [guid]::NewGuid().ToString("N"))
    New-Item -ItemType Directory -Force $stubWork | Out-Null
    try {
        Copy-Item (Join-Path $PSScriptRoot "stub\*") $stubWork -Force
        Copy-Item (Join-Path $repo "icon.ico") (Join-Path $stubWork "icon.ico") -Force
        Write-TermsHeader $stubWork

        $parts = @($version.Split(".") | ForEach-Object { [int]$_ })
        while ($parts.Count -lt 4) { $parts += 0 }
        $v4 = ($parts[0..3] -join ",")
        $fullVersion = ($parts[0..3] -join ".")
        Set-Content -Path (Join-Path $stubWork "version.h") -Value "#define APP_VERSION L`"$version`"`r`n#define APP_VERSION_FULL L`"$fullVersion`"" -Encoding Ascii
        $payloadSize = (Get-Item $payloadExe).Length
        Set-Content -Path (Join-Path $stubWork "payload.h") -Value "#define PAYLOAD_SIZE $($payloadSize)ULL" -Encoding Ascii
        $rc = @"
1 ICON "icon.ico"
1 24 "stub.manifest"
1 VERSIONINFO
FILEVERSION $v4
PRODUCTVERSION $v4
FILEOS 0x40004L
FILETYPE 0x1L
BEGIN
  BLOCK "StringFileInfo"
  BEGIN
    BLOCK "080404b0"
    BEGIN
      VALUE "CompanyName", "WhaleShell"
      VALUE "FileDescription", "WhaleShell Setup"
      VALUE "FileVersion", "$version"
      VALUE "InternalName", "WhaleShell"
      VALUE "OriginalFilename", "WhaleShell-$version-webview.exe"
      VALUE "ProductName", "WhaleShell"
      VALUE "ProductVersion", "$version"
    END
  END
  BLOCK "VarFileInfo"
  BEGIN
    VALUE "Translation", 0x804, 1200
  END
END
"@
        Set-Content -Path (Join-Path $stubWork "stub.rc") -Value $rc -Encoding Ascii
        $bat = @"
@echo off
cd /d "%~dp0"
call "$vcvars" >nul
if errorlevel 1 exit /b 1
rc.exe /nologo /fo stub.res stub.rc
if errorlevel 1 exit /b 2
cl.exe /nologo /utf-8 /O2 /MT /std:c++17 /DUNICODE /D_UNICODE /EHsc /W3 /DOVERLAY_PAYLOAD stub.cpp core.cpp /Fe:WhaleShellStub.exe /link /SUBSYSTEM:WINDOWS /MANIFEST:NO stub.res winhttp.lib wintrust.lib crypt32.lib bcrypt.lib comctl32.lib shell32.lib ole32.lib advapi32.lib user32.lib gdi32.lib uuid.lib
if errorlevel 1 exit /b 3
dumpbin.exe /nologo /dependents WhaleShellStub.exe > dependents.txt
exit /b 0
"@
        Set-Content -Path (Join-Path $stubWork "build.bat") -Value $bat -Encoding Ascii
        Push-Location $stubWork
        try {
            & cmd.exe /c build.bat *> build.log
            $code = $LASTEXITCODE
        }
        finally { Pop-Location }
        $log = if (Test-Path (Join-Path $stubWork "build.log")) { Get-Content (Join-Path $stubWork "build.log") -Raw } else { "" }
        if ($code -ne 0) { throw "原生前置引导编译失败（退出码 $code）：`n$log" }
        $stubExe = Join-Path $stubWork "WhaleShellStub.exe"
        if (-not (Test-Path $stubExe)) { throw "原生前置引导未产出：`n$log" }
        $depsFile = Join-Path $stubWork "dependents.txt"
        if (Test-Path $depsFile) {
            $deps = Get-Content $depsFile -Raw
            if ($deps -match "(?i)VCRUNTIME|MSVCP|ucrtbase") { throw "原生前置引导仍然依赖 VC++ 运行库：`n$deps" }
        }
        # 输出 = stub + 托管引导（追加数据放在 PE 之外，加载器自动忽略）
        New-Item -ItemType Directory -Force (Split-Path $outExe) | Out-Null
        $out = [IO.File]::Create($outExe)
        try {
            foreach ($part in @($stubExe, $payloadExe)) {
                $in = [IO.File]::OpenRead($part)
                try { $in.CopyTo($out, 1MB) } finally { $in.Dispose() }
            }
        }
        finally { $out.Dispose() }
    }
    finally {
        Remove-Item -Recurse -Force $stubWork -ErrorAction SilentlyContinue
    }
}

$sevenZip = Find-SevenZip
New-Item -ItemType Directory -Force $OutDir, $work | Out-Null

Write-Host "== 构建卸载器"
$uninstallerExe = Build-Uninstaller $Version

Write-Host "== 构建轻量版"
dotnet publish (Join-Path $repo "WhaleShell.csproj") -c Release -r win-x64 --self-contained false `
    -p:PublishSingleFile=true -p:IncludeNativeLibrariesForSelfExtract=true `
    ("-p:Version={0}" -f $Version) ("-p:UninstallerExe={0}" -f $uninstallerExe) -o (Join-Path $work "light")
Assert-Exit "轻量版构建"

Write-Host "== 构建自带 NET 版"
dotnet publish (Join-Path $repo "WhaleShell.csproj") -c Release -r win-x64 --self-contained true `
    -p:PublishSingleFile=true -p:IncludeNativeLibrariesForSelfExtract=true `
    -p:EnableCompressionInSingleFile=true ("-p:Version={0}" -f $Version) ("-p:UninstallerExe={0}" -f $uninstallerExe) -o (Join-Path $work "full")
Assert-Exit "自带 NET 版构建"

$lightExe = Join-Path $work "light\WhaleShell.exe"
$fullExe = Join-Path $work "full\WhaleShell.exe"

Write-Host "== 构建轻量版原生引导"
$lightStubExe = Join-Path $work "light-stub\WhaleShell.exe"
Build-LightStub $lightExe $Version $lightStubExe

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
# 自带 WebView2 版：框架依赖的托管引导 + 外层原生前置引导（缺 .NET 时自动下载安装，已安装则直接启动本体）
$setupWebViewInner = Build-Setup $zipWebView "setup-webview" $false
$setupWebView = Join-Path $work "webview-stub\WhaleShell-$Version-webview.exe"
Build-WebViewStub $setupWebViewInner $Version $setupWebView
# 全自带版：引导程序自带 .NET，payload 里带 self-contained 本体，无需再下载 .NET
$setupAllInOne = Build-Setup $zipAllInOne "setup-allinone" $true

$outputs = @{
    "WhaleShell-$Version-light.exe"         = $lightStubExe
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
