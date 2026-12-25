# Use only the test build, which supports a disposable data directory and a local test feed.
[CmdletBinding()]
param()
$ErrorActionPreference='Stop'
$base=Split-Path $PSScriptRoot
$files="$base\out\release"
$test=(New-Item -ItemType Directory -Path "$base\.build\check-$([DateTime]::UtcNow.Ticks)").FullName
$env:ZTM_TEST_ROOT="$test\profile"
$env:ZTM_TEST_JSON="$test\release.json"
$env:ZTM_TEST_ZIP="$files\Zed-Typst-Windows-x64.zip"
$exe="$base\.build\manager\Manager.test.exe"
& "$base\builder\Build-Manager.ps1" -Test
$tag=(Get-Content "$files\BUILD.json" -Raw|ConvertFrom-Json).tag
$baseTag=$tag -replace '-r\d+$',''
function Set-Feed([string]$Tag,[switch]$Unprotected,[switch]$BadHash){
    $assets=foreach($f in Get-ChildItem -LiteralPath $files -File){
        $name=$f.Name
        if($name -eq 'Zed-Typst-Windows-x64.zip'){$f=Get-Item -LiteralPath $env:ZTM_TEST_ZIP}
        $sha=(Get-FileHash -LiteralPath $f.FullName).Hash.ToLowerInvariant()
        if($BadHash -and $name -eq 'Zed-Typst-Windows-x64.zip'){$sha='0'*64}
        @{name=$name;size=$f.Length;digest="sha256:$sha";browser_download_url="https://github.com/Nevaseme/zed-typst/releases/download/$Tag/$name"}
    }
    @{immutable=!$Unprotected;draft=$false;prerelease=$false;tag_name=$Tag;assets=$assets} |
        ConvertTo-Json -Depth 5|Set-Content $env:ZTM_TEST_JSON -Encoding utf8NoBOM
}
function Read-State { Get-Content "$env:ZTM_TEST_ROOT\state.json" -Raw |ConvertFrom-Json }
function Invoke-Client([string]$Mode,[int]$Expected=0){
    $sw=[Diagnostics.Stopwatch]::StartNew()
    $process=Start-Process -FilePath $exe -ArgumentList "--$Mode" -WindowStyle Hidden -Wait -PassThru
    if($process.ExitCode -ne $Expected){
        Get-Content "$env:ZTM_TEST_ROOT\manager.log" -Tail 10 -ErrorAction SilentlyContinue
        throw "$Mode expected $Expected got $($process.ExitCode)"
    }
    "PASS $Mode (exit $Expected, $([math]::Round($sw.Elapsed.TotalSeconds,2)) s)"
}
Write-Output "Root=$env:ZTM_TEST_ROOT"
Set-Feed $tag -Unprotected
Invoke-Client install 1
Set-Feed $tag -BadHash
Invoke-Client install 1
if(Test-Path "$env:ZTM_TEST_ROOT\state.json"){throw 'Selected rejected release'}
Set-Feed $tag
Invoke-Client install
$before=Read-State
if(!$before.tabs -or !$before.auto -or $before.current.tag -ne $tag){throw 'Wrong installed version'}
$shell=New-Object -ComObject WScript.Shell
foreach($path in 'Desktop\Zed Typst.lnk','Programs\Zed Typst.lnk','Programs\Zed Typst Manager.lnk'){
    $shortcut="$env:ZTM_TEST_ROOT\$path"
    if(!(Test-Path -LiteralPath $shortcut)){throw "Missing $path"}
    $lnk=$shell.CreateShortcut($shortcut)
    $editor=$path -notlike '*Manager.lnk'
    $expected=if($editor){'--launch'}else{'--manager'}
    $icon=if($editor){'editor.ico'}else{'manager.ico'}
    if($lnk.TargetPath -ne "$env:ZTM_TEST_ROOT\Zed-Typst-Manager.exe" -or $lnk.Arguments -ne $expected -or
       $lnk.IconLocation -notlike "*$icon,*" -or !(Test-Path "$env:ZTM_TEST_ROOT\$icon")){throw "Broken $path"}
}
Rename-Item -LiteralPath "$env:ZTM_TEST_ROOT\Desktop\Zed Typst.lnk" -NewName 'Removed.lnk'
Write-Output 'PASS direct desktop launch and separate Start menu entries'
$first=$before.current.directory
$tool="$env:ZTM_TEST_ROOT\versions\$first\app\TypstTools.exe"
if((Get-FileHash -LiteralPath $tool).Hash -ne (Get-FileHash -LiteralPath "$base\out\TypstTools.exe").Hash){
    throw 'Installed Typst tools differ from packaged executable'
}
if(!(Test-Path -LiteralPath "$env:ZTM_TEST_ROOT\versions\$first\runtime\tinymist.exe")){throw 'Missing bundled compiler'}
Write-Output 'PASS installed preview tools and Tinymist'
foreach($file in 'pdf_edit.html','pdf_edit.js','zoom.js'){
    $installed="$env:ZTM_TEST_ROOT\versions\$first\app\preview-v1\$file"
    if((Get-FileHash -LiteralPath $installed).Hash -ne (Get-FileHash -LiteralPath "$base\preview\$file").Hash){
        throw "Preview asset mismatch: $file"
    }
}
Write-Output 'PASS installed PDF editor and zoom assets'
$keys="$env:ZTM_TEST_ROOT\data\config\keymap.json"
function Test-PreviewKeys {
    $map=Get-Content -LiteralPath $keys -Raw|ConvertFrom-Json
    foreach($binding in @(@('typ','typst'),@('md','markdown'),@('markdown','markdown'),@('mdx','markdown'))){
        $match=@($map|Where-Object {$_.context -match ('\bextension == '+$binding[0]+'\b') -and $_.context.StartsWith('Editor && ')})
        $action=$binding[1]+'::OpenPreviewToTheSide'
        if($match.Count -ne 1 -or $match[0].bindings.f8 -cne $action -or $match[0].bindings.'ctrl-k v' -cne $action){
            throw "Incorrect preview binding for $($binding[0])"
        }
    }
}
Test-PreviewKeys
Write-Output 'PASS Markdown and Typst keybindings on fresh install'
$profile="$env:ZTM_TEST_ROOT\data\config\settings.json"
Add-Content -LiteralPath $profile -Value ' '
$settings=(Get-FileHash -LiteralPath $profile).Hash
$held=[IO.File]::Open("$env:ZTM_TEST_ROOT\progress.json",'Open','Read','Read')
try{ Invoke-Client update }finally{ $held.Dispose() }
if(Get-ChildItem -LiteralPath $env:ZTM_TEST_ROOT -File | Where-Object Name -like 'progress.json.*'){throw 'Leaked temporary progress file'}
if((Read-State).current.directory -ne $first){throw 'Redundant install'}
$revision=[long]($tag.Split('-')[-1].Substring(1))
$newTag="$baseTag-r$($revision+1)"
$next="$test\new.zip"
Copy-Item -LiteralPath $env:ZTM_TEST_ZIP -Destination $next
$env:ZTM_TEST_ZIP=$next
$zip=[IO.Compression.ZipFile]::Open($next,[IO.Compression.ZipArchiveMode]::Update)
try{
    $entry=$zip.GetEntry('package.json')
    $stream=[IO.StreamReader]::new($entry.Open())
    $meta=$stream.ReadToEnd()|ConvertFrom-Json -AsHashtable
    $stream.Dispose()
    $entry.Delete()
    $meta.tag=$newTag
    $entry=$zip.CreateEntry('package.json')
    $writer=[IO.StreamWriter]::new($entry.Open())
    $writer.Write(($meta|ConvertTo-Json -Depth 8));$writer.Dispose()
}finally{$zip.Dispose()}
Set-Feed $newTag -BadHash
Invoke-Client update 1
if((Read-State).current.directory -ne $first){throw 'Replaced working build on failure'}
Set-Feed $newTag
[IO.File]::SetLastWriteTimeUtc("$env:ZTM_TEST_ROOT\checked",[datetime]::UtcNow.AddDays(-1))
Invoke-Client auto
if((Read-State).current.tag -ne $newTag -or (Read-State).previous.directory -ne $first){throw 'Automatic update failed'}
Invoke-Client rollback
if((Read-State).current.directory -ne $first -or (Read-State).auto){throw 'Rollback failed'}
Invoke-Client auto
if((Read-State).current.directory -ne $first){throw 'Overrode automatic pause'}
if((Get-FileHash -LiteralPath $profile).Hash -ne $settings){throw 'User settings overwritten'}
if(Test-Path -LiteralPath "$env:ZTM_TEST_ROOT\Desktop\Zed Typst.lnk"){throw 'Restored deleted shortcut'}
if(Test-Path -LiteralPath "$env:LOCALAPPDATA\Programs\Zed\Zed.exe"){
    Invoke-Client official
    if((Read-State).tabs){throw 'Official mode failed'}
    Invoke-Client tabs
    if(!(Read-State).tabs){throw 'Return to tabs failed'}
}
Write-Output 'PASS immutable metadata, download validation, atomic activation, auto-update, settings, rollback'

# Upgrading an older installation creates missing links only once. Opening
# Manager directly or via its Start menu entry must show the management UI.
$env:ZTM_CAPTURE='1'
$editorLink="$env:ZTM_TEST_ROOT\Programs\Zed Typst.lnk"
$linkHash=(Get-FileHash -LiteralPath $editorLink).Hash
Rename-Item -LiteralPath "$env:ZTM_TEST_ROOT\shortcuts-v1" -NewName 'initial-links'
$legacy='[{"context":"Editor && extension == typ","bindings":{"ctrl-k v":"typst::OpenPreviewToTheSide","f8":"typst::OpenPreviewToTheSide"}}]'
$custom='[{"context":"Editor","bindings":{"f8":"editor::GoToDiagnostic"}}]'
[IO.File]::WriteAllText($keys,$legacy)
foreach($mode in 'default','manager'){
    $params=@{FilePath=$exe;WindowStyle='Hidden';PassThru=$true}
    if($mode -eq 'manager'){$params.ArgumentList='--manager'}
    $ui=Start-Process @params
    if(!$ui.WaitForExit(20000)){$ui.Kill();throw "Manager test timed out: $mode"}
    if($ui.ExitCode -ne 0 -or !(Test-Path -LiteralPath "$env:ZTM_TEST_ROOT\ui.png")){throw "Manager did not open: $mode"}
    Rename-Item -LiteralPath "$env:ZTM_TEST_ROOT\ui.png" -NewName "$mode.png"
    $desktop="$env:ZTM_TEST_ROOT\Desktop\Zed Typst.lnk"
    if($mode -eq 'default'){
        Test-PreviewKeys
        [IO.File]::WriteAllText($keys,$custom)
        Rename-Item -LiteralPath "$env:ZTM_TEST_ROOT\preview-keys-v2" -NewName 'migrated-keys'
        Rename-Item -LiteralPath $desktop -NewName 'removed-again.lnk'
    }elseif(Test-Path -LiteralPath $desktop){throw 'Recreated deleted desktop link'}
}
if([IO.File]::ReadAllText($keys) -cne $custom){throw 'Custom keybindings overwritten on migration'}
Write-Output 'PASS upgrade from Typst-only shortcuts and preservation of custom keybindings'
if($linkHash -ne (Get-FileHash -LiteralPath $editorLink).Hash){throw 'Changed existing shortcut'}
Write-Output 'PASS both Manager entries and one-time migration'

# Exercise a real window, with a separate empty profile and no network access.
$env:ZTM_LAYOUT_STATE="$env:ZTM_TEST_ROOT\state.json"
$env:ZTM_TEST_ROOT=(New-Item -ItemType Directory -Path "$test\layout").FullName
$env:ZTM_CAPTURE=$null
$window=Start-Process -FilePath $exe -WindowStyle Hidden -PassThru
if(!$window.WaitForExit(30000)){ $window.Kill(); throw 'Manager layout test timed out' }
Get-Content "$env:ZTM_TEST_ROOT\layout*.txt"
if($window.ExitCode -ne 0 -or !(Test-Path -LiteralPath "$env:ZTM_TEST_ROOT\layout.ok")){
    throw 'Manager clipped controls after restore'
}
Write-Output 'PASS install while minimized and restore'
