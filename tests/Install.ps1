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
$env:ZTM_TEST_UPDATE=$null
$exe="$base\.build\manager\Manager.test.exe"
$setup="$base\.build\manager\Setup.test.exe"
& "$base\builder\Build-Manager.ps1" -Test
$tag=(Get-Content "$files\BUILD.json" -Raw|ConvertFrom-Json).tag
$baseTag=$tag -replace '-r\d+$',''
function Set-Feed([string]$Tag,[switch]$Unprotected,[switch]$BadHash){
    $assets=foreach($f in Get-ChildItem -LiteralPath $files -File){
        $name=$f.Name
        if($name -like 'Zed-Typst-Update-x64-*.zip'){
            if(!$env:ZTM_TEST_UPDATE){continue}
            $f=Get-Item -LiteralPath $env:ZTM_TEST_UPDATE
        }
        if($name -eq 'Zed-Typst-Windows-x64.zip'){$f=Get-Item -LiteralPath $env:ZTM_TEST_ZIP}
        $sha=(Get-FileHash -LiteralPath $f.FullName).Hash.ToLowerInvariant()
        if($BadHash -and $name -eq 'Zed-Typst-Windows-x64.zip'){$sha='0'*64}
        @{name=$name;size=$f.Length;digest="sha256:$sha";browser_download_url="https://github.com/Nevaseme/zed-typst/releases/download/$Tag/$name"}
    }
    @{immutable=!$Unprotected;draft=$false;prerelease=$false;tag_name=$Tag;assets=$assets} |
        ConvertTo-Json -Depth 5|Set-Content $env:ZTM_TEST_JSON -Encoding utf8NoBOM
}
function Read-State { Get-Content "$env:ZTM_TEST_ROOT\state.json" -Raw |ConvertFrom-Json }
$env:ZTM_TEST_MANAGER="$files\Zed-Typst-Manager.exe"
function Assert-SingleManager {
    $state=Read-State
    if(!$state.installDir){$state.installDir=$env:ZTM_TEST_ROOT}
    $all=@(Get-ChildItem -LiteralPath $state.installDir -Filter 'Zed-Typst-Manager.exe' -File -Recurse)
    if($all.Count -ne 1 -or $all[0].FullName -ne "$($state.installDir)\Zed-Typst-Manager.exe" -or
       (Get-FileHash $all[0].FullName).Hash -ne $state.current.manager -or !$state.current.managerVersion){
        throw 'Expected exactly one verified Manager at the installation root'
    }
    if(Get-ChildItem -LiteralPath $state.installDir -Filter '.manager-*.retired' -File){throw 'Manager backup leaked'}
}
function Invoke-Client([string]$Mode,[int]$Expected=0,[string]$Destination="",[string]$Editor=""){
    $sw=[Diagnostics.Stopwatch]::StartNew()
    $program=if($Mode -in 'install','install-here','setup-repair'){$setup}else{$exe}
    $arguments="--$Mode"
    if($Destination){$arguments+=' "'+$Destination+'"'}
    if($Editor){$arguments+=' "'+$Editor+'"'}
    $process=Start-Process -FilePath $program -ArgumentList $arguments -WindowStyle Hidden -Wait -PassThru
    if($process.ExitCode -ne $Expected){
        Get-Content "$env:ZTM_TEST_ROOT\manager.log" -Tail 10 -ErrorAction SilentlyContinue
        throw "$Mode expected $Expected got $($process.ExitCode)"
    }
    "PASS $Mode (exit $Expected, $([math]::Round($sw.Elapsed.TotalSeconds,2)) s)"
}
Write-Output "Root=$env:ZTM_TEST_ROOT"
if((Get-FileHash "$files\Zed-Typst-Setup.exe").Hash -eq (Get-FileHash "$files\Zed-Typst-Manager.exe").Hash){throw 'Setup must be distinct'}
$occupied=New-Item -ItemType Directory -Path "$test\existing-folder"
'keep'|Set-Content -LiteralPath "$occupied\original.txt"
Invoke-Client install 1 $occupied.FullName
Invoke-Client install 1 '..\relative'
if((Get-Content -LiteralPath "$occupied\original.txt") -ne 'keep'){throw 'Modified occupied folder'}
Set-Feed $tag -Unprotected
Invoke-Client install 1
Set-Feed $tag -BadHash
Invoke-Client install 1
if(Test-Path "$env:ZTM_TEST_ROOT\state.json"){throw 'Selected rejected release'}
Set-Feed $tag
Invoke-Client install
Assert-SingleManager
# Legacy installs kept a launcher at the root and a verified copy per slot.
$legacy=Read-State
$legacy.current.PSObject.Properties.Remove("managerVersion")
$legacy|ConvertTo-Json -Depth 8|Set-Content "$env:ZTM_TEST_ROOT\state.json" -Encoding utf8NoBOM
$oldCopy="$env:ZTM_TEST_ROOT\versions\$($legacy.current.directory)\Zed-Typst-Manager.exe"
Copy-Item $env:ZTM_TEST_MANAGER $oldCopy
# Keep a real managed image mapped while replacing the old launcher.
$stub="$env:ZTM_TEST_ROOT\Zed-Typst-Manager.exe"
@'
using System.Reflection;
[assembly: AssemblyProduct("Zed Typst")]
[assembly: AssemblyVersion("2.4.0.0")]
class OldLauncher { static void Main(){ System.Threading.Thread.Sleep(3000); } }
'@ | Set-Content -LiteralPath "$test\OldLauncher.cs" -Encoding utf8NoBOM
& "$env:WINDIR\Microsoft.NET\Framework64\v4.0.30319\csc.exe" /nologo /platform:x64 /target:winexe "/out:$stub" "$test\OldLauncher.cs"
if($LASTEXITCODE){throw 'Legacy launcher fixture failed'}
$mapped=Start-Process -FilePath $stub -WindowStyle Hidden -PassThru
try{
    Invoke-Client auto
    if((Get-FileHash -LiteralPath $stub).Hash -ne $legacy.current.manager){throw 'Controller not replaced'}
}finally{[void]$mapped.WaitForExit(10000)}
Invoke-Client tidy
Assert-SingleManager
Write-Output 'PASS running legacy Manager consolidation'
$before=Read-State
if((Get-FileHash "$env:ZTM_TEST_ROOT\Zed-Typst-Manager.exe").Hash -ne (Get-FileHash "$files\Zed-Typst-Manager.exe").Hash -or
    (Test-Path "$env:ZTM_TEST_ROOT\Zed-Typst-Setup.exe")){throw 'Bootstrap copied itself instead of the verified Manager'}
# Omit installDir to simulate upgrading an existing installation from before 2.4.
$before.PSObject.Properties.Remove("installDir")
$before |ConvertTo-Json -Depth 8|Set-Content -LiteralPath "$env:ZTM_TEST_ROOT\state.json" -Encoding utf8NoBOM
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
# Node is a test driver only. The installed preview talks to Tinymist in Rust.
if((Get-Command node -ErrorAction SilentlyContinue) -and (node -p 'typeof WebSocket') -eq 'function'){
    node "$PSScriptRoot\Live.cjs" "$env:ZTM_TEST_ROOT\versions\$first\runtime\tinymist.exe" $tool
    if($LASTEXITCODE){throw 'Live preview protocol failed'}
}else{Write-Output 'Live protocol test needs Node with WebSocket support'}
$nativeApp="$env:ZTM_TEST_ROOT\versions\$first\app"
if(!(Test-Path "$nativeApp\pdfium.dll") -or (Test-Path "$nativeApp\pdfjs") -or (Test-Path "$nativeApp\WebView2Loader.dll")){throw 'Invalid native PDF package'}
Write-Output 'PASS native PDF runtime'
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
$delta=Get-Item -Path "$files\Zed-Typst-Update-x64-*.zip"
if(@($delta).Count -ne 1 -or $delta.Length -ge (Get-Item $next).Length){throw 'Invalid delta package'}
$env:ZTM_TEST_UPDATE="$test\delta.zip"
Copy-Item -LiteralPath $delta.FullName -Destination $env:ZTM_TEST_UPDATE
$zip=[IO.Compression.ZipFile]::Open($env:ZTM_TEST_UPDATE,[IO.Compression.ZipArchiveMode]::Update)
try{
    if($zip.GetEntry('app/Zed.exe') -or $zip.GetEntry('runtime/tinymist.exe')){throw 'Delta contains unchanged editor/compiler'}
    $zip.GetEntry('package.json').Delete()
    $entry=$zip.CreateEntry('package.json')
    $writer=[IO.StreamWriter]::new($entry.Open())
    $writer.Write(($meta|ConvertTo-Json -Depth 8));$writer.Dispose()
}finally{$zip.Dispose()}
Set-Feed $newTag
Invoke-Client auto
if((Read-State).current.directory -ne $first){throw 'Automatic check ran before the six-hour interval'}
[IO.File]::SetLastWriteTimeUtc("$env:ZTM_TEST_ROOT\checked",[datetime]::UtcNow.AddDays(-1))
Invoke-Client auto
if((Read-State).current.tag -ne $newTag -or (Read-State).previous.directory -ne $first){throw 'Automatic update failed'}
$log="$env:ZTM_TEST_ROOT\manager.log"
if(!(Select-String -LiteralPath $log -SimpleMatch "Activated $newTag delta " -Quiet)){throw 'Did not use verified delta'}
Write-Output "PASS verified delta ($($delta.Length) bytes) and six-hour check interval"
Assert-SingleManager
Invoke-Client rollback
Assert-SingleManager
# A missing old file must recover from the verified full download.
$prior="$env:ZTM_TEST_ROOT\versions\$first\app\pdfium.dll"
Rename-Item -LiteralPath $prior -NewName 'pdfium.dll.old'
try{ Invoke-Client update }finally{ Rename-Item -LiteralPath "$prior.old" -NewName 'pdfium.dll' }
if(!(Select-String -LiteralPath $log -SimpleMatch "Activated $newTag full " -Quiet)){throw 'Full package fallback failed'}
Write-Output 'PASS full update fallback for missing local files'
Invoke-Client rollback
if((Read-State).current.directory -ne $first -or (Read-State).auto){throw 'Rollback failed'}
Invoke-Client auto
if((Read-State).current.directory -ne $first){throw 'Overrode automatic pause'}
if((Get-FileHash -LiteralPath $profile).Hash -ne $settings){throw 'User settings overwritten'}
if(Test-Path -LiteralPath "$env:ZTM_TEST_ROOT\Desktop\Zed Typst.lnk"){throw 'Restored deleted shortcut'}
# TEST builds resolve the destination and the backup under the disposable profile.
$official=(New-Item -ItemType Directory "$env:ZTM_TEST_ROOT.official\Programs\Zed").FullName+'\Zed.exe'
Copy-Item -LiteralPath $exe -Destination $official
$originalHash=(Get-FileHash -LiteralPath $official).Hash
if(Test-Path -LiteralPath $official){
    Invoke-Client official
    if((Read-State).tabs){throw 'Official mode failed'}
    Invoke-Client tabs
    if(!(Read-State).tabs){throw 'Return to tabs failed'}
}
Write-Output 'PASS immutable metadata, download validation, atomic activation, auto-update, settings, rollback'

# Selecting a named release must not depend on the order of the API listing.
Invoke-Client "select-$tag" 1 # feed deliberately still points to newTag
Invoke-Client "select-$newTag"
if((Read-State).auto -or !(Read-State).usePrevious){throw 'Explicit version was not selected'}
Invoke-Client update
if((Read-State).current.tag -ne $newTag -or (Read-State).usePrevious){throw 'Latest version not restored'}
$stock="$env:ZTM_TEST_ROOT.official\config"
$plugins="$env:ZTM_TEST_ROOT.official\extensions\installed"
New-Item -ItemType Directory "$stock\themes","$stock\snippets","$plugins\sample","$plugins\typst"|Out-Null
$initialSettings="// user settings with comments`r`n{ `"font_family`": `"日本語`", }"
[IO.File]::WriteAllText("$stock\settings.json",$initialSettings)
[IO.File]::WriteAllText("$stock\keymap.json",'[{"bindings":{"ctrl-j":"editor::MoveDown"}}]')
[IO.File]::WriteAllText("$stock\themes\色.json",'{"name":"blue"}')
[IO.File]::WriteAllText("$stock\snippets\rust.json",'{}')
[IO.File]::WriteAllText("$stock\private.log",'not configuration')
[IO.File]::WriteAllText("$plugins\sample\extension.toml",'id="sample"')
[IO.File]::WriteAllText("$plugins\typst\extension.toml",'custom original')
[IO.File]::WriteAllText("$stock\..\extensions\index.json",'{"extensions":{"sample":{"dev":false},"orphan":{"dev":true}},"themes":{"Blue":{"extension":"sample"}}}')
Invoke-Client integrate
$marker="$env:ZTM_TEST_ROOT\integration.json"
# Simulate an in-place install from before 2.6.1, then opt in to importing
# the original Zed preferences. Never rewrite its existing working data.
$recoveryMarker="$($env:ZTM_TEST_ROOT)Recovery\integration.json"
$prior=Get-Content $marker -Raw|ConvertFrom-Json
if($prior.profile -cnotmatch '^[a-f0-9]{32}$'){throw 'Fresh replacement did not import a profile'}
$fresh="$env:ZTM_TEST_ROOT\profiles\$($prior.profile)"
if([IO.File]::ReadAllText("$fresh\config\settings.json") -cne $initialSettings -or
   !(Test-Path "$fresh\extensions\installed\sample\extension.toml")){throw 'Fresh replacement did not copy preferences'}
$prior.PSObject.Properties.Remove('profile')
$prior|ConvertTo-Json|Set-Content $marker -Encoding utf8NoBOM
Copy-Item -LiteralPath $marker -Destination $recoveryMarker -Force
$legacySettings="$env:ZTM_TEST_ROOT\data\config\settings.json"
$legacyHash=(Get-FileHash $legacySettings).Hash
$held=[IO.File]::Open($official,'Open','Read','Read')
try{Invoke-Client import-profile 1}finally{$held.Dispose()}
if((Get-Content $marker -Raw|ConvertFrom-Json).profile){throw 'Imported while Zed was open'}
Invoke-Client import-profile
$id=(Get-Content $marker -Raw|ConvertFrom-Json).profile
Invoke-Client import-profile 1
if((Get-Content $recoveryMarker -Raw|ConvertFrom-Json).profile -cne $id -or
   (Get-Content $marker -Raw|ConvertFrom-Json).profile -cne $id -or
   (Get-FileHash $legacySettings).Hash -ne $legacyHash){throw 'Legacy import replaced current settings or recovery record'}
Write-Output 'PASS legacy import after upgrade, locked editor and repeated import'
if($id -cnotmatch '^[a-f0-9]{32}$'){throw 'No isolated settings profile on replacement'}
$working="$env:ZTM_TEST_ROOT\profiles\$id"
foreach($file in 'settings.json','keymap.json','themes\色.json','snippets\rust.json'){
    if((Get-FileHash "$stock\$file").Hash -ne (Get-FileHash "$working\config\$file").Hash){throw "Not imported: $file"}
}
if((Test-Path "$working\config\private.log") -or !(Test-Path "$working\extensions\installed\sample\extension.toml") -or
    !(Test-Path "$working\extensions\installed\typst\extension.wasm")){throw 'Incorrect extension or settings selection'}
$index=Get-Content "$working\extensions\index.json" -Raw|ConvertFrom-Json
if(!$index.languages.Typst -or !$index.extensions.sample -or !$index.themes.Blue -or $index.extensions.orphan -or
    (Get-Item "$working\extensions\index.json").LastWriteTimeUtc -le (Get-Item "$working\extensions\installed").LastWriteTimeUtc){throw 'Extension index mismatch'}
[IO.File]::WriteAllText("$working\config\settings.json",'{"theme":"edited"}')
if([IO.File]::ReadAllText("$stock\settings.json") -cne $initialSettings){throw 'Edited official settings before restore'}
$env:ZTM_TEST_RESTORE="cancel"
Invoke-Client official
if(!(Read-State).tabs -or !(Test-Path $marker)){throw 'Cancel switched the editor'}
$env:ZTM_TEST_RESTORE=$null
$backup="$($env:ZTM_TEST_ROOT)Recovery\Zed.original.exe"
$editor="$env:ZTM_TEST_ROOT\versions\$((Read-State).current.directory)\app\Zed.exe"
if((Get-FileHash $official).Hash -ne (Get-FileHash $editor).Hash -or (Get-FileHash $backup).Hash -ne $originalHash){throw 'In-place install mismatch'}
if((Get-Content $marker -Raw|ConvertFrom-Json).slot -ne (Read-State).current.directory){throw 'Wrong integration slot'}
$held=[IO.File]::Open($official,'Open','Read','Read')
try {
    Invoke-Client rollback
    if(!(Test-Path "$env:ZTM_TEST_ROOT\pending")){throw 'Did not defer while editor was locked'}
}finally{$held.Dispose()}
Invoke-Client finish
if((Get-Content $marker -Raw|ConvertFrom-Json).profile -ne $id){throw 'Update lost the active profile'}
if((Test-Path "$env:ZTM_TEST_ROOT\pending") -or (Get-Content $marker -Raw|ConvertFrom-Json).slot -ne (Read-State).previous.directory){throw 'Failed to finish pending update'}
Copy-Item -LiteralPath $official -Destination "$official.save"
Copy-Item -LiteralPath "$files\Zed-Typst-Manager.exe" -Destination $official -Force
$unknown=(Get-FileHash $official).Hash
Invoke-Client official 1
if((Get-FileHash $official).Hash -ne $unknown){throw 'Unexpected overwrite of independently updated Zed'}
Copy-Item -LiteralPath "$official.save" -Destination $official -Force
Invoke-Client official
if((Get-FileHash $official).Hash -ne $originalHash -or (Test-Path $marker) -or (Read-State).tabs){throw 'Original program not restored'}
if([IO.File]::ReadAllText("$stock\settings.json") -cne $initialSettings){throw 'Original settings not restored'}
Invoke-Client integrate
$id=(Get-Content $marker -Raw|ConvertFrom-Json).profile
$working="$env:ZTM_TEST_ROOT\profiles\$id"
$replacement='{"theme":"my new theme"}'
[IO.File]::WriteAllText("$working\config\settings.json",$replacement)
[IO.File]::WriteAllText("$working\config\tasks.json",'[]')
[IO.File]::WriteAllText("$stock\settings.json",'{"theme":"external"}')
Rename-Item -LiteralPath "$working\extensions\installed\sample" -NewName 'renamed'
$env:ZTM_TEST_RESTORE="keep"
Invoke-Client official 1
if(!(Test-Path $marker) -or (Test-Path "$stock\tasks.json") -or (Test-Path "$plugins\renamed") -or
    [IO.File]::ReadAllText("$stock\settings.json") -cne '{"theme":"external"}'){throw 'Conflicting import was not atomic'}
[IO.File]::WriteAllText("$stock\settings.json",$initialSettings)
$editedKeys='[{"bindings":{"ctrl-y":"editor::Redo"}}]'
[IO.File]::WriteAllText("$working\config\keymap.json",$editedKeys)
# A locked second target must roll back the first, including any changes to settings.json.
$locked=[IO.File]::Open("$stock\keymap.json",'Open','Read','Read')
try{Invoke-Client official 1}finally{$locked.Dispose()}
if(!(Test-Path $marker) -or [IO.File]::ReadAllText("$stock\settings.json") -cne $initialSettings){
    throw 'Failed transfer did not roll back settings'
}
Invoke-Client official
$env:ZTM_TEST_RESTORE=$null
if([IO.File]::ReadAllText("$stock\settings.json") -cne $replacement -or
    !(Test-Path "$stock\tasks.json") -or !(Test-Path "$plugins\renamed\extension.toml") -or
    (Test-Path "$plugins\sample") -or [IO.File]::ReadAllText("$plugins\typst\extension.toml") -cne 'custom original' -or
    [IO.File]::ReadAllText("$stock\keymap.json") -cne $editedKeys){throw 'Keep did not transfer just the user changes'}
Write-Output 'PASS settings and extension import, cancel, update, conflict handling, original and keep'
Invoke-Client tabs
if((Get-FileHash $profile).Hash -ne $settings){throw 'Changed settings during mode switch'}
Write-Output 'PASS specific releases, deferred activation, external-change protection, exact restoration'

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
    if($mode -eq 'default'){[IO.File]::WriteAllText("$env:ZTM_TEST_ROOT\language","ja")}
    else{[IO.File]::WriteAllText("$env:ZTM_TEST_ROOT\language","en")}
    $params=@{FilePath=$exe;WindowStyle='Hidden';PassThru=$true}
    if($mode -eq 'manager'){$params.ArgumentList='--manager'}
    $ui=Start-Process @params
    if(!$ui.WaitForExit(20000)){$ui.Kill();throw "Manager test timed out: $mode"}
    if($ui.ExitCode -ne 0 -or !(Test-Path -LiteralPath "$env:ZTM_TEST_ROOT\ui.png")){throw "Manager did not open: $mode"}
    if(Test-Path "$env:ZTM_TEST_ROOT\layout-error.txt"){throw (Get-Content "$env:ZTM_TEST_ROOT\layout-error.txt" -Raw)}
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

# Check the opt-in fresh install, with only a Manager link and an existing editor.
$installed="$env:ZTM_TEST_ROOT\state.json"
$env:ZTM_TEST_ROOT="$test\first-install"
$fixture=(New-Item -ItemType Directory "$test\既存のエディタ Zed").FullName+'\Zed.exe'
Copy-Item -LiteralPath $exe -Destination $fixture
$destination="$test\日本語のテスト 🔬 Zed"
Invoke-Client install-here 1 $destination "$test\other.exe"
$held=[IO.File]::Open($fixture,'Open','Read','Read')
try{ Invoke-Client install-here 1 $destination $fixture }finally{ $held.Dispose() }
if((Test-Path "$env:ZTM_TEST_ROOT\state.json") -or (Get-FileHash $fixture).Hash -ne $originalHash){
    throw 'An in-use editor caused a partial installation'
}
Invoke-Client install-here 0 $destination $fixture
$selected=Read-State
$record="$($env:ZTM_TEST_ROOT)Recovery\integration.json"
if((Get-Content $record -Raw|ConvertFrom-Json).executable -ne $fixture){throw 'Lost original editor path'}
if(!(Test-Path $record) -or (Test-Path "$env:ZTM_TEST_ROOT\Zed.original.exe")){throw 'Missing independent recovery record'}
if($selected.installDir -ne $destination -or !(Test-Path "$destination\versions\$($selected.current.directory)\app\Zed.exe") -or
    !(Test-Path "$destination\runtime\0.15.14\tinymist.exe") -or (Test-Path "$env:ZTM_TEST_ROOT\versions") -or
    !(Test-Path "$env:ZTM_TEST_ROOT\data\config\settings.json")){throw 'Custom install path not honored'}
function Assert-ManagerLink {
    $folder="$env:ZTM_TEST_ROOT\Programs"
    $name='Zed Typst Manager.lnk'
    if(!(Test-Path -LiteralPath "$folder\$name" -PathType Leaf)){
        Get-Content "$env:ZTM_TEST_ROOT\manager.log" -Tail 8 -ErrorAction SilentlyContinue
        throw 'Missing custom Manager shortcut'
    }
    # Inspect the saved file through the Windows Shell, including Unicode paths.
    $desktop=New-Object -ComObject Shell.Application
    $managed=$desktop.Namespace($folder).ParseName($name).GetLink
    $expected="$destination\Zed-Typst-Manager.exe"
    if($managed.Path -ne $expected -or $managed.Arguments -cne '--manager' -or
       $managed.WorkingDirectory -ne $destination -or !(Test-Path -LiteralPath $managed.Path -PathType Leaf)){
        throw "Wrong custom Manager shortcut. Expected '$expected' --manager in '$destination'. Got '$($managed.Path)' '$($managed.Arguments)' in '$($managed.WorkingDirectory)'."
    }
    Write-Output 'PASS Unicode Manager target, --manager and working directory'
}
Assert-ManagerLink
Invoke-Client install 1
if((Read-State).installDir -ne $destination){throw 'Reopening Setup relocated the installation'}
if(!(Test-Path "$env:ZTM_TEST_ROOT\integration.json") -or (Test-Path "$env:ZTM_TEST_ROOT\Desktop\Zed Typst.lnk") -or
    !(Test-Path "$env:ZTM_TEST_ROOT\Programs\Zed Typst Manager.lnk")){throw 'Unexpected first-install shortcuts'}
Assert-SingleManager
# Setup retrieves only the exact Manager, including when the ZIP is unavailable.
$savedZip=$env:ZTM_TEST_ZIP
$env:ZTM_TEST_ZIP="$test\no-package.zip"
Rename-Item -LiteralPath "$destination\Zed-Typst-Manager.exe" -NewName 'Launcher.only'
$env:ZTM_TEST_MANAGER=$setup
Invoke-Client setup-repair 1
if(Test-Path "$destination\Zed-Typst-Manager.exe"){throw 'Accepted mismatched Manager'}
$env:ZTM_TEST_MANAGER="$files\Zed-Typst-Manager.exe"
Invoke-Client setup-repair
Assert-SingleManager
$env:ZTM_TEST_ZIP=$savedZip
if(!(Test-Path "$destination\Zed-Typst-Manager.exe") -or (Read-State).current.directory -ne $selected.current.directory){throw 'Manager-only recovery failed'}
Assert-ManagerLink
# Restoring the original editor must work offline with no Manager.
Rename-Item -LiteralPath "$destination\Zed-Typst-Manager.exe" -NewName 'Launcher.hidden'
$process=Start-Process -FilePath $setup -ArgumentList '--test-restore' -WindowStyle Hidden -Wait -PassThru
if($process.ExitCode){throw 'Setup failed to restore without Manager'}
if((Get-FileHash $fixture).Hash -ne $originalHash){throw 'First-install restoration mismatch'}
Invoke-Client setup-repair
Assert-SingleManager
Assert-ManagerLink
$env:ZTM_TEST_ZIP="$files\Zed-Typst-Windows-x64.zip"
$env:ZTM_TEST_UPDATE=$null
Set-Feed $tag
Invoke-Client "select-$tag"
Assert-SingleManager
$picked=Read-State
if($picked.installDir -ne $destination -or !$picked.usePrevious -or $picked.previous.tag -ne $tag -or $picked.current.tag -ne $newTag -or $picked.auto){throw 'Newly downloaded old release replaced the controller'}
Invoke-Client rollback
if((Read-State).usePrevious){throw 'Could not return to latest controller'}
Write-Output 'PASS first-install restore and download of a previously uninstalled version'
# Simulate loss by renaming only disposable test directories. The original
# program and the recovery files must be outside both renamed directories.
Invoke-Client integrate
$parent=[IO.Path]::GetFullPath($test).TrimEnd('\')+'\'
foreach($entry in @($destination,$env:ZTM_TEST_ROOT)){
    $full=(Resolve-Path -LiteralPath $entry).Path
    if(!$full.StartsWith($parent,[StringComparison]::OrdinalIgnoreCase) -or [IO.Path]::GetDirectoryName($full) -ne $test){throw 'Unsafe test path'}
    Rename-Item -LiteralPath $full -NewName ((Split-Path $entry -Leaf)+'.offline')
}
if(!(Test-Path $record) -or !(Test-Path $fixture)){throw 'Recovery depended on a removed installation'}
$env:ZTM_TEST_ZIP=$next
Set-Feed $newTag
Invoke-Client setup-repair
Assert-SingleManager
if((Read-State).installDir -ne $destination -or !(Test-Path "$destination\Zed-Typst-Manager.exe") -or
    !(Test-Path "$env:ZTM_TEST_ROOT\integration.json")){throw 'Recovery lost program folder or integration'}
Invoke-Client official
if((Get-FileHash $fixture).Hash -ne $originalHash -or (Test-Path $record)){throw 'Post-reinstall restore mismatch'}
Write-Output 'PASS reinstall after complete loss of program and profile, exact official restore'

# Exercise a real window, with a separate empty profile and no network access.
$env:ZTM_LAYOUT_STATE=$installed
$env:ZTM_TEST_ROOT=(New-Item -ItemType Directory -Path "$test\layout").FullName
$env:ZTM_CAPTURE=$null
$window=Start-Process -FilePath $setup -WindowStyle Hidden -PassThru
if(!$window.WaitForExit(30000)){ $window.Kill(); throw 'Manager layout test timed out' }
Get-Content "$env:ZTM_TEST_ROOT\layout*.txt"
if($window.ExitCode -ne 0 -or !(Test-Path -LiteralPath "$env:ZTM_TEST_ROOT\layout.ok")){
    throw 'Setup clipped controls after restore'
}
Write-Output 'PASS install while minimized and restore'
