# Builds dist/Controlify-<version>-windows-x64.msix for the Microsoft Store (the Store signs it).
# Identity comes from the repo variables MSIX_IDENTITY_NAME, MSIX_PUBLISHER and
# MSIX_PUBLISHER_DISPLAY_NAME (Partner Center > App identity). If any is empty, a placeholder
# identity is used: a dry run only, the Store rejects it.
param([string]$Version)

$ErrorActionPreference = 'Stop'

# Fills AppxManifest.xml. Values are XML-escaped because they come from repo variables.
function New-Manifest([string]$Template, [string]$Version) {
    $name = $env:MSIX_IDENTITY_NAME
    $publisher = $env:MSIX_PUBLISHER
    $display = $env:MSIX_PUBLISHER_DISPLAY_NAME
    if (-not $name -or -not $publisher -or -not $display) {
        Write-Host 'PLACEHOLDER IDENTITY: MSIX_IDENTITY_NAME, MSIX_PUBLISHER or MSIX_PUBLISHER_DISPLAY_NAME is empty; the Store rejects this package.'
        $name = 'Controlify.Dev'
        $publisher = 'CN=Controlify Dev'
        $display = 'Controlify'
    }
    $esc = [System.Security.SecurityElement]
    $xml = (Get-Content -Raw $Template).Replace('@NAME@', $esc::Escape($name))
    $xml = $xml.Replace('@PUBLISHER_DISPLAY_NAME@', $esc::Escape($display))
    $xml = $xml.Replace('@PUBLISHER@', $esc::Escape($publisher))
    $xml.Replace('@VERSION@', $Version)
}

# Newest Windows SDK tool; never hard-code the SDK build.
function Find-SdkTool([string]$Name) {
    $tool = Get-ChildItem "${env:ProgramFiles(x86)}\Windows Kits\10\bin\*\x64\$Name" |
        Sort-Object FullName -Descending | Select-Object -First 1
    if (-not $tool) { throw "$Name not found in the Windows SDK" }
    $tool.FullName
}

# Dot-sourcing loads the functions only (local manifest check).
if ($MyInvocation.InvocationName -eq '.') { return }

if ($Version -notmatch '^\d+\.\d+\.\d+$') { throw "usage: msix.ps1 -Version <major.minor.patch>, got '$Version'" }

$root = Resolve-Path "$PSScriptRoot\..\.."
Set-Location $root

cargo build --release -p controlify-app
if ($LASTEXITCODE -ne 0) { throw "cargo build failed ($LASTEXITCODE)" }
$exe = Join-Path $root 'target\release\controlify.exe'

# Smoke test. The GUI subsystem has no console, so read stdout through a file.
$out = Join-Path $env:TEMP 'controlify-version.txt'
$p = Start-Process -FilePath $exe -ArgumentList '--version' -RedirectStandardOutput $out -Wait -PassThru -NoNewWindow
$got = "$(Get-Content -Raw $out)".Trim()
if ($p.ExitCode -ne 0 -or $got -ne "Controlify $Version") { throw "--version printed '$got' (exit $($p.ExitCode)), expected 'Controlify $Version'" }

$info = (Get-Item $exe).VersionInfo
if (-not $info.FileVersion -or -not $info.FileVersion.StartsWith($Version)) { throw "FileVersion is '$($info.FileVersion)', expected $Version" }
if ($info.ProductName -ne 'Controlify') { throw "ProductName is '$($info.ProductName)', expected Controlify" }

# The CRT is linked statically (.cargo/config.toml): the MSIX ships no VC++ runtime.
# dumpbin is in the MSVC toolset that cargo just linked with; vswhere finds it.
$vswhere = "${env:ProgramFiles(x86)}\Microsoft Visual Studio\Installer\vswhere.exe"
$found = @(& $vswhere -latest -products * -find 'VC\Tools\MSVC\**\bin\Hostx64\x64\dumpbin.exe')
if ($LASTEXITCODE -ne 0 -or -not $found) { throw 'dumpbin.exe not found' }
$dumpbin = $found[0]
$deps = & $dumpbin /nologo /dependents $exe | Out-String
if ($LASTEXITCODE -ne 0) { throw "dumpbin failed ($LASTEXITCODE)" }
if ($deps -match '(?i)vcruntime\d*(_\d+)?\.dll') { throw "exe imports the VC++ runtime ($($Matches[0])); the static CRT is missing" }

# Manifest from gpui-pre's `windows-manifest` feature (resource ID 1).
$mt = Find-SdkTool 'mt.exe'
$exeManifest = Join-Path $env:TEMP 'controlify.manifest'
& $mt -nologo "-inputresource:$exe;#1" "-out:$exeManifest"
if ($LASTEXITCODE -ne 0) { throw "mt.exe found no embedded manifest ($LASTEXITCODE)" }
$text = Get-Content -Raw $exeManifest
foreach ($want in 'PerMonitorV2', 'asInvoker') {
    if (-not $text.Contains($want)) { throw "embedded manifest lacks $want" }
}

# Icon: winresource writes the .ico as RT_GROUP_ICON (14) with ID 1.
Add-Type -Namespace Native -Name Res -MemberDefinition @'
[DllImport("kernel32.dll", SetLastError = true, CharSet = CharSet.Unicode)]
public static extern IntPtr LoadLibraryEx(string path, IntPtr file, uint flags);
[DllImport("kernel32.dll")]
public static extern IntPtr FindResource(IntPtr module, IntPtr name, IntPtr type);
[DllImport("kernel32.dll")]
public static extern bool FreeLibrary(IntPtr module);
'@
$module = [Native.Res]::LoadLibraryEx($exe, [IntPtr]::Zero, 2) # LOAD_LIBRARY_AS_DATAFILE
if ($module -eq [IntPtr]::Zero) { throw 'cannot load the exe as a data file' }
$group = [Native.Res]::FindResource($module, [IntPtr]1, [IntPtr]14)
[void][Native.Res]::FreeLibrary($module)
if ($group -eq [IntPtr]::Zero) { throw 'exe has no RT_GROUP_ICON 1' }
Add-Type -AssemblyName System.Drawing
if (-not [System.Drawing.Icon]::ExtractAssociatedIcon($exe)) { throw 'exe has no icon' }

$stage = Join-Path $root 'dist\msix'
if (Test-Path $stage) { Remove-Item -Recurse -Force $stage }
New-Item -ItemType Directory $stage | Out-Null
Copy-Item $exe $stage
Copy-Item -Recurse "$PSScriptRoot\Assets" $stage
New-Manifest "$PSScriptRoot\AppxManifest.xml" $Version | Set-Content -NoNewline -Encoding utf8 (Join-Path $stage 'AppxManifest.xml')

$msix = Join-Path $root "dist\Controlify-$Version-windows-x64.msix"
$makeappx = Find-SdkTool 'makeappx.exe'
& $makeappx pack /o /d $stage /p $msix
if ($LASTEXITCODE -ne 0) { throw "makeappx failed ($LASTEXITCODE)" }
Write-Host "Wrote $msix"
