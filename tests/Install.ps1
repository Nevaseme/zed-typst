# Use only the test build, which supports a disposable data directory and a local test feed.
[CmdletBinding()]
param()
$ErrorActionPreference='Stop'
$base=Split-Path $PSScriptRoot
$files="$base\out\release"
$test=(New-Item -ItemType Directory -Path "$base\.build\check-$([DateTime]::UtcNow.Ticks)").FullName
$env:ZTM_TEST_ROOT="$test\profile"
$env:ZTM_TEST_UNINSTALL=$null
$env:ZTM_TEST_REGISTRY=[guid]::NewGuid().ToString('N')
$appKey="HKCU:\Software\ZedTypst.Tests-$env:ZTM_TEST_REGISTRY"
$classes="Software\ZedTypst.Tests-$env:ZTM_TEST_REGISTRY.Explorer"
$env:ZTM_TEST_JSON="$test\release.json"
$env:ZTM_TEST_ZIP="$files\Zed-Typst-Windows-x64.zip"
$env:ZTM_TEST_UPDATE=$null
$exe="$base\.build\manager\Manager.test.exe"
$setup="$base\.build\manager\Setup.test.exe"
& "$base\builder\Build-Manager.ps1" -Test
$build=Get-Content "$files\BUILD.json" -Raw|ConvertFrom-Json
$tag=$build.tag
$versionText=$build.productVersion
if(!$versionText -or $build.managerVersion -cne "3.$versionText"){throw 'Inconsistent Vez version'}
if((Get-FileHash "$files\Vez-Setup.exe").Hash -ne (Get-FileHash "$files\Zed-Typst-Setup.exe").Hash){throw 'Broken recovery link'}
foreach($file in 'Vez-Setup.exe','Zed-Typst-Manager.exe'){
    $info=(Get-Item "$files\$file").VersionInfo
    if($info.ProductName -cne 'Vez' -or $info.ProductVersion -cne $versionText){throw "Wrong product version for $file"}
}
$baseTag=$tag -replace '-r\d+$',''
function Set-Feed([string]$Tag,[switch]$Unprotected,[switch]$BadHash,[string]$Repository='Nevaseme/Vez'){
    $assets=foreach($f in Get-ChildItem -LiteralPath $files -File){
        $name=$f.Name
        if($name -like 'Zed-Typst-Update-x64-*.zip'){
            if(!$env:ZTM_TEST_UPDATE){continue}
            $f=Get-Item -LiteralPath $env:ZTM_TEST_UPDATE
        }
        if($name -eq 'Zed-Typst-Windows-x64.zip'){$f=Get-Item -LiteralPath $env:ZTM_TEST_ZIP}
        $sha=(Get-FileHash -LiteralPath $f.FullName).Hash.ToLowerInvariant()
        if($BadHash -and $name -eq 'Zed-Typst-Windows-x64.zip'){$sha='0'*64}
        @{name=$name;size=$f.Length;digest="sha256:$sha";browser_download_url="https://github.com/$Repository/releases/download/$Tag/$name"}
    }
    @{url="https://api.github.com/repos/$Repository/releases/1357";html_url="https://github.com/$Repository/releases/tag/$Tag";
      name="Vez $versionText";immutable=!$Unprotected;draft=$false;prerelease=$false;tag_name=$Tag;assets=$assets} |
        ConvertTo-Json -Depth 5|Set-Content $env:ZTM_TEST_JSON -Encoding utf8NoBOM
}
function Read-State { Get-Content "$env:ZTM_TEST_ROOT\state.json" -Raw |ConvertFrom-Json }
function Assert-Registration([string]$Folder){
    $entry=Get-ItemProperty -LiteralPath $appKey
    $version=[Version](Read-State).current.managerVersion
    $controller='"'+$Folder+'\Zed-Typst-Manager.exe"'
    if($entry.DisplayName -ne 'Vez' -or "$version" -cne "3.$versionText" -or $entry.DisplayVersion -cne $versionText -or
       $entry.InstallLocation -ne $Folder -or $entry.UninstallString -ne "$controller --uninstall" -or
       $entry.ModifyPath -ne "$controller --modify"){
        throw "Incorrect Installed apps entry: $($entry|ConvertTo-Json -Compress)"
    }
}
$env:ZTM_TEST_MANAGER="$files\Zed-Typst-Manager.exe"
function Assert-ExplorerMenu([bool]$Enabled,[string]$Label='Open with Vez'){
    $hkcu=[Microsoft.Win32.Registry]::CurrentUser
    $verb=$hkcu.OpenSubKey("$classes\*\shell\Nevaseme.ZedTypst")
    $app=$hkcu.OpenSubKey("$classes\Applications\Zed-Typst-Manager.exe")
    $types=$null
    try{
        if(!$Enabled){
            if($verb -or $app){throw 'Unexpected File Explorer entry'}
            return
        }
        $dir=(Read-State).installDir
        if(!$dir){$dir=$env:ZTM_TEST_ROOT}
        $command='"'+$dir+'\Zed-Typst-Manager.exe" --launch "%1"'
        if(!$verb -or !$app -or $verb.GetValue('') -cne $Label -or $app.GetValue('FriendlyAppName') -cne 'Vez'){
            throw 'Wrong File Explorer labels'
        }
        foreach($key in $verb.OpenSubKey('command'),$app.OpenSubKey('shell\open\command')){
            try{if(!$key -or $key.GetValue('') -ne $command){throw 'Incorrect File Explorer command'}}
            finally{if($key){$key.Dispose()}}
        }
        $types=$app.OpenSubKey('SupportedTypes')
        if(!$types -or (Compare-Object @('.typ','.md','.markdown') $types.GetValueNames())){throw 'Unexpected Open with types'}
    }finally{
        foreach($key in $verb,$app,$types){if($key){$key.Dispose()}}
    }
}
function Assert-SingleManager {
    $state=Read-State
    $root=if($state.installDir){$state.installDir}else{$env:ZTM_TEST_ROOT}
    $all=@(Get-ChildItem -LiteralPath $root -Filter 'Zed-Typst-Manager.exe' -File -Recurse)
    $controller="$root\Zed-Typst-Manager.exe"
    if((Get-FileHash -LiteralPath $controller).Hash -ne $state.current.manager -or !$state.current.managerVersion){
        throw 'Expected verified Manager at the installation root'
    }
    if((Get-Item "$root\Vez.exe").LinkType -ne 'HardLink' -or (fsutil file queryfileid "$root\Vez.exe") -ne (fsutil file queryfileid $controller)){
        throw 'Vez launcher must reference the installed controller'
    }
    if(!$state.installDir){
        $aliasPath="$root\versions\$($state.current.directory)\Zed-Typst-Manager.exe"
        if($all.Count -ne 2 -or $all.FullName -notcontains $aliasPath -or
           (Get-Item -LiteralPath $aliasPath).LinkType -ne 'HardLink'){
            throw 'Expected the legacy launcher path only in the current slot'
        }
        $id=fsutil file queryfileid $controller
        if($LASTEXITCODE -or !$id -or (fsutil file queryfileid $aliasPath) -ne $id -or $LASTEXITCODE){
            throw 'Legacy launcher points to a second file'
        }
    }elseif($all.Count -ne 1 -or $all[0].FullName -ne $controller){
        throw 'Setup installations must have only one Manager path'
    }
    if(Get-ChildItem -LiteralPath $root -Filter '.manager-*.retired' -File){throw 'Manager backup leaked'}
}
function Invoke-Client([string]$Mode,[int]$Expected=0,[string]$Destination="",[string]$Editor=""){
    $sw=[Diagnostics.Stopwatch]::StartNew()
    $program=if($Mode -in 'install','install-here','setup-update','setup-repair','setup-current'){$setup}else{$exe}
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
# The release and assets must agree on a single repository from the pinned feed.
Set-Feed $tag -Repository 'Nevaseme/zed-typst'
$env:ZTM_TEST_LEGACY_JSON="$test\bridge.json"
Copy-Item -LiteralPath $env:ZTM_TEST_JSON -Destination $env:ZTM_TEST_LEGACY_JSON
$env:ZTM_TEST_EMPTY_FEED='1'
try { Invoke-Client check-feed } finally { $env:ZTM_TEST_EMPTY_FEED=$null }
Set-Feed $tag -Repository 'Nevaseme/renamed-editor'
Invoke-Client check-feed
$release=Get-Content $env:ZTM_TEST_JSON -Raw | ConvertFrom-Json
($release.assets | Where-Object name -eq 'Zed-Typst-Manager.exe').browser_download_url="https://github.com/Nevaseme/Vez/releases/download/$tag/Zed-Typst-Manager.exe"
$release | ConvertTo-Json -Depth 5 | Set-Content $env:ZTM_TEST_JSON -Encoding utf8NoBOM
Invoke-Client check-feed 1
Set-Feed $tag -Repository 'unrelated/Vez'
Invoke-Client check-feed 1
Set-Feed $tag
$release=Get-Content $env:ZTM_TEST_JSON -Raw | ConvertFrom-Json
$release.html_url="https://github.com/Nevaseme/Vez/releases/tag/$tag-other"
$release | ConvertTo-Json -Depth 5 | Set-Content $env:ZTM_TEST_JSON -Encoding utf8NoBOM
Invoke-Client check-feed 1
$env:ZTM_TEST_LEGACY_JSON=$null
Write-Output 'PASS repository rename, mismatched assets, foreign owner and mismatched tag'
Set-Feed $tag -Unprotected
Invoke-Client install 1
Set-Feed $tag -BadHash
Invoke-Client install 1
if(Test-Path "$env:ZTM_TEST_ROOT\state.json"){throw 'Selected rejected release'}
Set-Feed $tag
Invoke-Client install
Assert-SingleManager
Assert-Registration $env:ZTM_TEST_ROOT
$sample="$env:ZTM_TEST_ROOT\sample\main.typ"
if((Test-Path -LiteralPath "$env:ZTM_TEST_ROOT\sample") -or
   (Test-Path -LiteralPath "$env:ZTM_TEST_ROOT\versions\$((Read-State).current.directory)\example.typ")){
    throw 'New installs must not create a sample'
}
Write-Output 'PASS clean install without sample documents'
$extensions="$env:ZTM_TEST_ROOT\data\extensions"
if((Get-Item -LiteralPath "$extensions\index.json").LastWriteTimeUtc -le
   (Get-Item -LiteralPath "$extensions\installed").LastWriteTimeUtc){
    throw 'The bundled Typst index would be rebuilt on first launch'
}
# Simulate a pre-migration controller version without changing the signed-off files.
$statePath="$env:ZTM_TEST_ROOT\state.json"
$originalState=[IO.File]::ReadAllText($statePath)
$beforeUpgrade=Read-State
$beforeUpgrade.current.managerVersion='3.0.1.0'
$beforeUpgrade | ConvertTo-Json -Depth 8 | Set-Content $statePath -Encoding utf8NoBOM
$env:ZTM_TEST_FEED_UPGRADE=$env:ZTM_CAPTURE='1'
try{
    $window=Start-Process -FilePath $setup -WindowStyle Hidden -Wait -PassThru
    if($window.ExitCode -or !(Test-Path "$env:ZTM_TEST_ROOT\layout.ok")){throw 'Existing Vez did not offer an in-place update'}
    Invoke-Client setup-update
    if((Read-State).current.directory -ne $beforeUpgrade.current.directory){throw 'Setup replaced an identical release'}
}finally{
    $env:ZTM_TEST_FEED_UPGRADE=$env:ZTM_CAPTURE=$null
    [IO.File]::WriteAllText($statePath,$originalState)
}
# A user may have turned an old sample into a real document.
[void](New-Item -ItemType Directory -Path "$env:ZTM_TEST_ROOT\sample")
Set-Content -LiteralPath $sample -Value 'my sample'
$sampleHash=(Get-FileHash -LiteralPath $sample).Hash
# An older updater doesn't write the new entry. The installed Manager must
# create it even if the next scheduled check is still hours away.
[Microsoft.Win32.Registry]::CurrentUser.DeleteSubKey("Software\ZedTypst.Tests-$env:ZTM_TEST_REGISTRY")
Invoke-Client auto
Assert-Registration $env:ZTM_TEST_ROOT
Write-Output 'PASS Installed apps registration and migration'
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
$legacyLink="$env:ZTM_TEST_ROOT\Programs\Zed Typst Manager.lnk"
if(Test-Path -LiteralPath $legacyLink){throw 'Unexpected Manager entry'}
foreach($path in 'Desktop\Vez.lnk','Programs\Vez.lnk'){
    $shortcut="$env:ZTM_TEST_ROOT\$path"
    if(!(Test-Path -LiteralPath $shortcut)){throw "Missing $path"}
    $lnk=$shell.CreateShortcut($shortcut)
    $expected='--launch'
    $icon='editor.ico'
    if($lnk.TargetPath -ne "$env:ZTM_TEST_ROOT\Zed-Typst-Manager.exe" -or $lnk.Arguments -ne $expected -or
       $lnk.IconLocation -notlike "*$icon,*" -or !(Test-Path "$env:ZTM_TEST_ROOT\$icon")){throw "Broken $path"}
}
Rename-Item -LiteralPath "$env:ZTM_TEST_ROOT\Desktop\Vez.lnk" -NewName 'Removed.lnk'
Write-Output 'PASS only editor shortcuts'
$oldLink=$shell.CreateShortcut($legacyLink)
$oldLink.TargetPath="$env:ZTM_TEST_ROOT\Zed-Typst-Manager.exe"
$oldLink.Arguments='--manager'
$oldLink.Save()
Invoke-Client auto
if(Test-Path -LiteralPath $legacyLink){throw 'Owned legacy shortcut survived migration'}
$oldLink=$shell.CreateShortcut($legacyLink)
$oldLink.TargetPath=$setup
$oldLink.Arguments='--manager'
$oldLink.Save()
Invoke-Client auto
if(!(Test-Path -LiteralPath $legacyLink)){throw 'Unrelated shortcut removed'}
Rename-Item -LiteralPath $legacyLink -NewName 'Unrelated.lnk'
$env:ZTM_TEST_LIST="$test\list.json"
[IO.File]::WriteAllText($env:ZTM_TEST_LIST,('['+[IO.File]::ReadAllText($env:ZTM_TEST_JSON)+']'))
$list=Start-Process -FilePath $exe -ArgumentList '--versions','1' -RedirectStandardOutput "$test\versions.json" -WindowStyle Hidden -PassThru -Wait
if($list.ExitCode -or (Get-Content -Raw "$test\versions.json"|ConvertFrom-Json).items[0].tag -ne $tag){throw 'Editor version list failed'}
if((Get-Content -Raw "$test\versions.json"|ConvertFrom-Json).items[0].label -notlike "Vez $versionText *"){throw 'Wrong release label'}
Write-Output 'PASS version history and targeted migration'
Assert-ExplorerMenu $false
Invoke-Client explorer-on
Assert-ExplorerMenu $true
# Simulate shell entries left by the last 2.x updater after replacing itself.
Rename-Item "$env:ZTM_TEST_ROOT\Programs\Vez.lnk" -NewName 'Zed Typst.lnk'
Rename-Item "$env:ZTM_TEST_ROOT\shortcuts-vez" -NewName 'shortcuts-v2'
Set-ItemProperty $appKey DisplayName 'Zed Typst'
Set-ItemProperty $appKey DisplayVersion '2.9.13'
foreach($part in @(@('*\shell\Nevaseme.ZedTypst','','Open with Zed Typst'),@('Applications\Zed-Typst-Manager.exe','FriendlyAppName','Zed Typst'))){
    $k=[Microsoft.Win32.Registry]::CurrentUser.OpenSubKey("$classes\$($part[0])",$true)
    try{$k.SetValue($part[1],$part[2])}finally{$k.Dispose()}
}
Invoke-Client auto
Assert-Registration $env:ZTM_TEST_ROOT
Assert-ExplorerMenu $true
if((Test-Path "$env:ZTM_TEST_ROOT\Programs\Zed Typst.lnk") -or
   !(Test-Path "$env:ZTM_TEST_ROOT\Programs\Vez.lnk") -or (Test-Path "$env:ZTM_TEST_ROOT\Desktop\Vez.lnk")){throw 'Vez shell migration failed'}
Write-Output 'PASS Vez migration without recreating removed desktop link'
Invoke-Client language
if([IO.File]::ReadAllText("$env:ZTM_TEST_ROOT\language") -ne 'ja'){throw 'Language did not switch'}
Assert-ExplorerMenu $true 'Vez で開く'
Invoke-Client language
Assert-ExplorerMenu $true
Invoke-Client explorer-off
Assert-ExplorerMenu $false
$otherApp="$classes\Applications\Zed-Typst-Manager.exe"
$otherKey=[Microsoft.Win32.Registry]::CurrentUser.CreateSubKey($otherApp)
try{
    $otherKey.SetValue('FriendlyAppName','Other')
    Invoke-Client explorer-on 1
    Invoke-Client explorer-off
    if($otherKey.GetValue('FriendlyAppName') -cne 'Other'){throw 'Modified a foreign registration'}
}finally{
    $otherKey.Dispose()
    [Microsoft.Win32.Registry]::CurrentUser.DeleteSubKey($otherApp)
}
Assert-ExplorerMenu $false
Invoke-Client explorer-on
Invoke-Client after-exit 0 $list.Id 'restart'
if((Get-Content "$env:ZTM_TEST_ROOT\launch.txt" -First 1) -ne "$env:ZTM_TEST_ROOT\versions\$($before.current.directory)\app\Zed.exe"){throw 'Restart selected the wrong executable'}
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
}elseif($env:GITHUB_ACTIONS -eq 'true'){
    throw 'The release must pass the Live protocol test. Use Node with WebSocket support.'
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
Assert-SingleManager
Invoke-Client tidy
Assert-SingleManager
Write-Output 'PASS pre-Setup launcher migration without reinstalling or duplicating Manager'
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
$checked="$env:ZTM_TEST_ROOT\checked"
$retry="$env:ZTM_TEST_ROOT\retry"
[IO.File]::SetLastWriteTimeUtc($checked,[datetime]::UtcNow.AddDays(-1))
$lastSuccess=[IO.File]::GetLastWriteTimeUtc($checked)
$env:ZTM_TEST_OFFLINE='1'
try{
    Invoke-Client auto 1
    if([IO.File]::GetLastWriteTimeUtc($checked) -ne $lastSuccess -or (Get-Item $retry).Length -ne 1){throw 'Failed check recorded as successful'}
    Invoke-Client auto
    if((Read-State).current.directory -ne $first){throw 'Retry bypassed cooldown'}
    [IO.File]::SetLastWriteTimeUtc($retry,[datetime]::UtcNow.AddMinutes(-16))
    Invoke-Client auto 1
    if((Get-Item $retry).Length -ne 2){throw 'Second failure must back off'}
    [IO.File]::SetLastWriteTimeUtc($retry,[datetime]::UtcNow.AddMinutes(-16))
    Invoke-Client auto
    Invoke-Client update 1
    if((Get-Item $retry).Length -ne 2){throw 'Manual retry changed automatic cooldown'}
}finally{$env:ZTM_TEST_OFFLINE=$null}
[IO.File]::SetLastWriteTimeUtc($retry,[datetime]::UtcNow.AddMinutes(-61))
Invoke-Client auto
if((Test-Path $retry) -or [IO.File]::GetLastWriteTimeUtc($checked) -le $lastSuccess){throw 'Successful update did not reset backoff'}
Write-Output 'PASS offline recovery, manual retry and bounded automatic backoff'
if((Read-State).current.tag -ne $newTag -or (Read-State).previous.directory -ne $first){throw 'Automatic update failed'}
if((Get-FileHash -LiteralPath $sample).Hash -ne $sampleHash -or
   (Test-Path -LiteralPath "$env:ZTM_TEST_ROOT\versions\$((Read-State).current.directory)\example.typ")){
    throw 'Update changed the user sample or extracted the compatibility entry'
}
Write-Output 'PASS existing sample preserved on update'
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
if(Test-Path -LiteralPath "$env:ZTM_TEST_ROOT\Desktop\Vez.lnk"){throw 'Restored deleted shortcut'}
# TEST builds resolve the destination and the backup under the disposable profile.
$official=(New-Item -ItemType Directory "$env:ZTM_TEST_ROOT.official\Programs\Zed").FullName+'\Zed.exe'
Copy-Item -LiteralPath $exe -Destination $official
$originalHash=(Get-FileHash -LiteralPath $official).Hash
if(Test-Path -LiteralPath $official){
    Assert-ExplorerMenu $true
    Invoke-Client official
    Assert-ExplorerMenu $false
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
Invoke-Client explorer-on
Invoke-Client integrate
Assert-ExplorerMenu $false
Invoke-Client explorer-on 1
Assert-ExplorerMenu $false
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

# Legacy entry points and Windows Modify share Setup recovery.
$env:ZTM_CAPTURE='1'
$editorLink="$env:ZTM_TEST_ROOT\Programs\Vez.lnk"
$linkHash=(Get-FileHash -LiteralPath $editorLink).Hash
Rename-Item -LiteralPath "$env:ZTM_TEST_ROOT\shortcuts-v1" -NewName 'initial-links'
$legacy='[{"context":"Editor && extension == typ","bindings":{"ctrl-k v":"typst::OpenPreviewToTheSide","f8":"typst::OpenPreviewToTheSide"}}]'
$custom='[{"context":"Editor","bindings":{"f8":"editor::GoToDiagnostic"}}]'
[IO.File]::WriteAllText($keys,$legacy)
$features=New-Item -ItemType Directory -Force -Path "$env:ZTM_TEST_ROOT\features"
foreach($name in 'edit-pdf','low-ram'){
    [IO.File]::WriteAllText((Join-Path $features.FullName "$name.off"),'preserve')
}
foreach($mode in 'default','manager','modify'){
    if($mode -eq 'default'){[IO.File]::WriteAllText("$env:ZTM_TEST_ROOT\language","ja")}
    else{[IO.File]::WriteAllText("$env:ZTM_TEST_ROOT\language","en")}
    $params=@{FilePath=$exe;WindowStyle='Hidden';PassThru=$true}
    if($mode -ne 'default'){$params.ArgumentList="--$mode"}
    $ui=Start-Process @params
    if(!$ui.WaitForExit(20000)){$ui.Kill();throw "Setup test timed out: $mode"}
    if($ui.ExitCode -ne 0 -or !(Test-Path -LiteralPath "$env:ZTM_TEST_ROOT\setup.png")){throw "Setup did not open: $mode"}
    if(Test-Path -LiteralPath "$env:ZTM_TEST_ROOT\layout-error.txt"){throw (Get-Content "$env:ZTM_TEST_ROOT\layout-error.txt" -Raw)}
    Rename-Item -LiteralPath "$env:ZTM_TEST_ROOT\setup.png" -NewName "$mode.png"
    foreach($name in 'edit-pdf','low-ram'){
        if([IO.File]::ReadAllText((Join-Path $features.FullName "$name.off")) -cne 'preserve'){
            throw "Manager changed the editor's $name preference"
        }
    }
    if(Test-Path -LiteralPath (Join-Path $features.FullName 'draft.off')){throw 'Manager disabled Draft'}
    $desktop="$env:ZTM_TEST_ROOT\Desktop\Vez.lnk"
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
Write-Output 'PASS shared Setup recovery and one-time migration'

# Custom replacement also needs a stable way to launch after restoration.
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
Assert-Registration $destination
$selected=Read-State
$record="$($env:ZTM_TEST_ROOT)Recovery\integration.json"
if((Get-Content $record -Raw|ConvertFrom-Json).executable -ne $fixture){throw 'Lost original editor path'}
if(!(Test-Path $record) -or (Test-Path "$env:ZTM_TEST_ROOT\Zed.original.exe")){throw 'Missing independent recovery record'}
if($selected.installDir -ne $destination -or !(Test-Path "$destination\versions\$($selected.current.directory)\app\Zed.exe") -or
    !(Test-Path "$destination\runtime\0.15.14\tinymist.exe") -or (Test-Path "$env:ZTM_TEST_ROOT\versions") -or
    !(Test-Path "$env:ZTM_TEST_ROOT\data\config\settings.json")){throw 'Custom install path not honored'}
function Assert-EditorLink {
    $folder="$env:ZTM_TEST_ROOT\Programs"
    $name='Vez.lnk'
    if(!(Test-Path -LiteralPath "$folder\$name" -PathType Leaf)){
        Get-Content "$env:ZTM_TEST_ROOT\manager.log" -Tail 8 -ErrorAction SilentlyContinue
        throw 'Missing custom editor shortcut'
    }
    # Inspect the saved file through the Windows Shell, including Unicode paths.
    $desktop=New-Object -ComObject Shell.Application
    $namespace=$item=$managed=$null
    try{
        $namespace=$desktop.Namespace($folder)
        $item=$namespace.ParseName($name)
        $managed=$item.GetLink
        $expected="$destination\Zed-Typst-Manager.exe"
        if($managed.Path -ne $expected -or $managed.Arguments -cne '--launch' -or
           $managed.WorkingDirectory -ne $destination -or !(Test-Path -LiteralPath $managed.Path -PathType Leaf)){
            throw "Wrong custom editor shortcut. Expected '$expected' --launch in '$destination'. Got '$($managed.Path)' '$($managed.Arguments)' in '$($managed.WorkingDirectory)'."
        }
    }finally{
        foreach($obj in $managed,$item,$namespace,$desktop){
            if($null -ne $obj){[void][Runtime.InteropServices.Marshal]::ReleaseComObject($obj)}
        }
    }
    Write-Output 'PASS Unicode editor target, --launch and working directory'
}
Assert-EditorLink
Invoke-Client install 1
if((Read-State).installDir -ne $destination){throw 'Reopening Setup relocated the installation'}
if(!(Test-Path "$env:ZTM_TEST_ROOT\integration.json") -or (Test-Path "$env:ZTM_TEST_ROOT\Desktop\Vez.lnk") -or
    (Test-Path "$env:ZTM_TEST_ROOT\Programs\Zed Typst Manager.lnk")){throw 'Unexpected first-install shortcuts'}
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
Assert-EditorLink
# Restoring the original editor must work offline with no Manager.
Rename-Item -LiteralPath "$destination\Zed-Typst-Manager.exe" -NewName 'Launcher.hidden'
$process=Start-Process -FilePath $setup -ArgumentList '--test-restore' -WindowStyle Hidden -Wait -PassThru
if($process.ExitCode){throw 'Setup failed to restore without Manager'}
if((Get-FileHash $fixture).Hash -ne $originalHash){throw 'First-install restoration mismatch'}
Invoke-Client setup-repair
Assert-SingleManager
Assert-EditorLink
$env:ZTM_TEST_ZIP="$files\Zed-Typst-Windows-x64.zip"
$env:ZTM_TEST_UPDATE=$null
Set-Feed $tag
Invoke-Client "select-$tag"
Assert-SingleManager
$picked=Read-State
if($picked.installDir -ne $destination -or !$picked.usePrevious -or $picked.previous.tag -ne $tag -or $picked.current.tag -ne $newTag -or $picked.auto){throw 'Newly downloaded old release replaced the controller'}
Invoke-Client setup-current
if((Read-State).usePrevious -or (Read-State).auto){throw 'Setup could not return to the newer release with updates paused'}
Invoke-Client setup-current 1
if((Read-State).usePrevious){throw 'Setup selected the older release again'}
Write-Output 'PASS first-install restore and download of a previously uninstalled version'
# Simulate loss by renaming only disposable test directories. The original
# program and the recovery files must be outside both renamed directories.
Invoke-Client explorer-on
Assert-ExplorerMenu $true
$document="$test\日本語 & spaces.typ"
Set-Content -LiteralPath $document -Value 'Test'
Invoke-Client launch 0 $document
$launch=Get-Content -LiteralPath "$env:ZTM_TEST_ROOT\launch.txt"
if($launch[0] -ne "$destination\versions\$((Read-State).current.directory)\app\Zed.exe" -or
   $launch[1] -ne ('--user-data-dir "'+$env:ZTM_TEST_ROOT+'\data" "'+$document+'"')){throw 'Explorer launch lost the file or profile'}
Invoke-Client integrate
Assert-ExplorerMenu $false
$parent=[IO.Path]::GetFullPath($test).TrimEnd('\')+'\'
foreach($entry in @($destination,$env:ZTM_TEST_ROOT)){
    $full=(Resolve-Path -LiteralPath $entry).Path
    if(!$full.StartsWith($parent,[StringComparison]::OrdinalIgnoreCase) -or [IO.Path]::GetDirectoryName($full) -ne $test){throw 'Unsafe test path'}
    # Shell link resolution and on-access scans can briefly hold a directory
    # handle on Windows. Still require the complete loss of BOTH directories.
    $offline=$full+'.offline'
    for($attempt=0;;$attempt++){
        try{[IO.Directory]::Move($full,$offline);break}
        catch [IO.IOException],[UnauthorizedAccessException]{
            if($attempt -ge 20 -or (Test-Path -LiteralPath $offline)){throw}
            Start-Sleep -Milliseconds 250
        }
    }
    if((Test-Path -LiteralPath $full) -or !(Test-Path -LiteralPath $offline -PathType Container)){throw "Incomplete loss simulation: $full"}
}
if(!(Test-Path $record) -or !(Test-Path $fixture)){throw 'Recovery depended on a removed installation'}
$env:ZTM_TEST_ZIP=$next
Set-Feed $newTag
Invoke-Client setup-repair
Assert-SingleManager
if((Read-State).installDir -ne $destination -or !(Test-Path "$destination\Zed-Typst-Manager.exe") -or
    !(Test-Path "$env:ZTM_TEST_ROOT\integration.json")){throw 'Recovery lost program folder or integration'}
Invoke-Client after-exit 0 $list.Id 'official'
if((Get-FileHash $fixture).Hash -ne $originalHash -or (Test-Path $record)){throw 'Post-reinstall restore mismatch'}
if((Get-Content "$env:ZTM_TEST_ROOT\launch.txt" -First 1) -ne $fixture){throw 'Restore did not launch the original editor'}
Write-Output 'PASS reinstall after complete loss of program and profile, exact official restore'

# Use only the synthetic official editor, the TEST Manager and the private
# registry key. Do not execute the release binary's uninstall command.
Invoke-Client integrate
Assert-Registration $destination
$env:ZTM_CAPTURE='1'
Invoke-Client manager
if(!(Test-Path "$env:ZTM_TEST_ROOT\layout.ok") -or (Test-Path "$env:ZTM_TEST_ROOT\layout-error.txt")){
    throw 'Missing integrated recovery actions'
}
$env:ZTM_CAPTURE=$null
Invoke-Client uninstall
if(!(Test-Path -LiteralPath $record)){throw 'Uninstall without confirmation'}
$env:ZTM_TEST_UNINSTALL='confirm'
$env:ZTM_TEST_RESTORE='cancel'
Invoke-Client uninstall
Assert-Registration $destination
if(!(Test-Path -LiteralPath $record)){throw 'Cancelled restore removed installation'}
$env:ZTM_TEST_RESTORE=$null
$saved="$($env:ZTM_TEST_ROOT)Recovery\Zed.original.exe"
$held=[IO.File]::Open($saved,'Open','Read','None')
try{Invoke-Client uninstall 1}finally{$held.Dispose()}
Assert-SingleManager
Assert-Registration $destination
if(!(Test-Path -LiteralPath $record)){throw 'Failed restore removed recovery record'}
$held=[IO.File]::Open("$destination\versions\$((Read-State).current.directory)\app\Zed.exe",'Open','Read','Read')
try{Invoke-Client uninstall 1}finally{$held.Dispose()}
if(!(Test-Path -LiteralPath $record)){throw 'Busy uninstall unexpectedly restored Zed'}
Assert-Registration $destination
$originalSettings=(Get-FileHash "$env:ZTM_TEST_ROOT\data\config\settings.json").Hash
'keep'|Set-Content -LiteralPath "$destination\my paper.typ"
Invoke-Client uninstall
if((Get-FileHash $fixture).Hash -ne $originalHash -or (Test-Path $record) -or (Test-Path $appKey) -or
   (Get-FileHash "$env:ZTM_TEST_ROOT\data\config\settings.json").Hash -ne $originalSettings -or
   (Get-Content -LiteralPath "$destination\my paper.typ") -ne 'keep' -or
   (Test-Path "$env:ZTM_TEST_ROOT\Programs\Zed Typst Manager.lnk") -or
   (Test-Path "$env:ZTM_TEST_ROOT\state.json") -or (Test-Path "$destination\Zed-Typst-Manager.exe") -or
   (Test-Path "$destination\versions") -or (Test-Path "$destination\runtime")){
    throw 'Custom uninstall failed to restore original, preserve documents or remove owned files'
}
Write-Output 'PASS uninstall with custom path, cancellation, locked backup, busy editor and official restoration'
$settingsFile="$env:ZTM_TEST_ROOT\data\config\settings.json"
Add-Content -LiteralPath $settingsFile -Value "`r`n// my settings"
$priorText=[IO.File]::ReadAllText($settingsFile)
Invoke-Client install
$expectedText=$priorText.Replace($destination.Replace('\','\\'),$env:ZTM_TEST_ROOT.Replace('\','\\'))
if($expectedText -ceq $priorText -or [IO.File]::ReadAllText($settingsFile) -cne $expectedText){
    throw 'Relocation must reconnect bundled Tinymist without rewriting user preferences'
}
Invoke-Client uninstall
Write-Output 'PASS moved reinstall keeps JSONC and reconnects Tinymist'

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

$env:ZTM_TEST_ROOT=Split-Path $installed
$env:ZTM_LAYOUT_STATE=$null
Invoke-Client pause
Assert-Registration $env:ZTM_TEST_ROOT
$state=Read-State
$other=$shell.CreateShortcut("$env:ZTM_TEST_ROOT\Desktop\Vez.lnk")
$other.TargetPath=$exe
$other.Arguments='--launch'
$other.Save()
$paper="$env:ZTM_TEST_ROOT\versions\$($state.current.directory)\app\paper.typ"
Set-Content -LiteralPath $paper -Value 'document'
if((Get-FileHash -LiteralPath $sample).Hash -ne $sampleHash){throw 'Changed edited sample during version switching'}
Invoke-Client explorer-on
Assert-ExplorerMenu $true
Invoke-Client uninstall
Assert-ExplorerMenu $false
[Microsoft.Win32.Registry]::CurrentUser.DeleteSubKeyTree($classes,$false)
Write-Output 'PASS optional Explorer menu, launcher, updates, integration and removal'
if((Test-Path $appKey) -or (Test-Path "$env:ZTM_TEST_ROOT\Programs\Vez.lnk") -or
   (Test-Path "$env:ZTM_TEST_ROOT\Programs\Zed Typst Manager.lnk") -or
   !(Test-Path "$env:ZTM_TEST_ROOT\Desktop\Vez.lnk") -or
   (Get-Content -LiteralPath $paper) -ne 'document' -or (Get-Content -LiteralPath $sample) -ne 'my sample' -or
   (Get-FileHash $official).Hash -ne $originalHash -or (Test-Path "$env:ZTM_TEST_ROOT\state.json") -or
   (Get-ChildItem -LiteralPath "$env:ZTM_TEST_ROOT\versions" -File -Recurse -Filter 'Zed.exe')){
    throw 'Separate uninstall disturbed user files, shortcuts or original Zed, or left a managed editor'
}
Write-Output 'PASS separate uninstall preserves unrelated shortcuts and documents'
Invoke-Client install
Assert-SingleManager
Assert-Registration $env:ZTM_TEST_ROOT
if((Get-Content -LiteralPath $sample) -ne 'my sample' -or (Get-FileHash $profile).Hash -ne $settings -or
    (Test-Path "$env:ZTM_TEST_ROOT\Programs\Zed Typst Manager.lnk") -or
    !(Test-Path "$env:ZTM_TEST_ROOT\Programs\Vez.lnk")){throw 'Reinstall did not preserve settings and sample'}

# Exercise self-removal with an actual mapped image under the disposable root.
$controller="$env:ZTM_TEST_ROOT\Zed-Typst-Manager.exe"
$state=Read-State
$manifest="$env:ZTM_TEST_ROOT\versions\$($state.current.directory)\package.json"
Copy-Item -LiteralPath $exe -Destination $controller -Force
$state.current.manager=(Get-FileHash $exe).Hash.ToLowerInvariant()
$index=Get-Content -Raw -LiteralPath $manifest|ConvertFrom-Json
$index.files.'Zed-Typst-Manager.exe'=$state.current.manager
$index|ConvertTo-Json -Depth 8|Set-Content -LiteralPath $manifest -Encoding utf8NoBOM
$state.current.index=(Get-FileHash $manifest).Hash.ToLowerInvariant()
$state.installDir=$null
$aliasPath="$env:ZTM_TEST_ROOT\versions\$($state.current.directory)\Zed-Typst-Manager.exe"
[void](New-Item -ItemType HardLink -Path $aliasPath -Target $controller)
$state|ConvertTo-Json -Depth 8|Set-Content -LiteralPath $installed -Encoding utf8NoBOM
if((Get-FileHash $controller).Hash -ne (Get-FileHash $exe).Hash){throw 'Unverified test controller'}
$self=Start-Process -FilePath $controller -ArgumentList '--uninstall' -WindowStyle Hidden -Wait -PassThru
for($i=0;$i -lt 40 -and (Get-ChildItem -LiteralPath $env:ZTM_TEST_ROOT -Filter '.manager-*.retired');$i++){
    Start-Sleep -Milliseconds 250
}
if($self.ExitCode -ne 0 -or (Test-Path "$env:ZTM_TEST_ROOT\Vez.exe") -or (Test-Path $appKey) -or (Test-Path $controller) -or (Test-Path $aliasPath) -or
   (Get-ChildItem -LiteralPath $env:ZTM_TEST_ROOT -Filter '.manager-*.retired') -or (Test-Path $installed)){
    Get-Content "$env:ZTM_TEST_ROOT\manager.log" -Tail 3
    throw "Self-removal failed. Exit=$($self.ExitCode), registered=$(Test-Path $appKey), controller=$(Test-Path $controller), state=$(Test-Path $installed)"
}
Write-Output 'PASS reinstall and uninstall from the running TEST controller'

# With the old release gone, Setup must still verify the replacement package.
$env:ZTM_TEST_ROOT="$test\retired"
$env:ZTM_TEST_ZIP="$files\Zed-Typst-Windows-x64.zip"
$env:ZTM_TEST_UPDATE=$null
Set-Feed $tag
Invoke-Client install
$prior=Read-State
Rename-Item -LiteralPath "$env:ZTM_TEST_ROOT\Zed-Typst-Manager.exe" -NewName 'missing.exe'
$env:ZTM_TEST_MISSING_TAG=$tag
try {
    $env:ZTM_TEST_ZIP=$next
    Set-Feed $newTag -BadHash
    Invoke-Client setup-repair 1
    if((Read-State).current.directory -ne $prior.current.directory){throw 'Accepted unverified repair'}
    Set-Feed $newTag
    Invoke-Client setup-repair
    Assert-SingleManager
    $repaired=Read-State
    if($repaired.current.tag -ne $newTag -or $repaired.previous.tag -ne $tag){throw 'Retired release recovery failed'}
}finally{
    $env:ZTM_TEST_MISSING_TAG=$null
}
$env:ZTM_TEST_UNINSTALL='confirm'
Invoke-Client uninstall
Write-Output 'PASS recovery after removal of the installed release'

# A pre-Setup 2.0.0 installation cannot fetch the feed itself. Setup should
# update it even if the user deleted the copy at the installation root.
$env:ZTM_TEST_ROOT="$test\first"
$slot='0123456789abcdef'
$versionDir="$env:ZTM_TEST_ROOT\versions\$slot"
[void](New-Item -ItemType Directory -Path "$versionDir\app" -Force)
$name='Zed-Typst-Manager.exe'
(Get-Content "$test\OldLauncher.cs" -Raw).Replace('2.4.0.0','2.0.0.0') |
    Set-Content "$test\FirstLauncher.cs" -Encoding utf8NoBOM
& "$env:WINDIR\Microsoft.NET\Framework64\v4.0.30319\csc.exe" /nologo /platform:x64 /target:winexe "/out:$versionDir\$name" "$test\FirstLauncher.cs"
if($LASTEXITCODE){throw 'First Manager fixture failed'}
Copy-Item -LiteralPath "$versionDir\$name" -Destination "$versionDir\app\Zed.exe"
Copy-Item -LiteralPath "$versionDir\$name" -Destination $env:ZTM_TEST_ROOT
$sha=(Get-FileHash "$versionDir\$name").Hash.ToLowerInvariant()
$firstTag='v1.33.0-r1'
@{tag=$firstTag;files=@{$name=$sha}} | ConvertTo-Json | Set-Content "$versionDir\package.json" -Encoding utf8NoBOM
$index=(Get-FileHash "$versionDir\package.json").Hash.ToLowerInvariant()
@{schema=1;tabs=$true;auto=$true;current=@{tag=$firstTag;directory=$slot;manager=$sha;index=$index}} |
    ConvertTo-Json | Set-Content "$env:ZTM_TEST_ROOT\state.json" -Encoding utf8NoBOM
$env:ZTM_TEST_LEGACY=$env:ZTM_CAPTURE='1'
try{
    $window=Start-Process -FilePath $setup -WindowStyle Hidden -PassThru -Wait
    if($window.ExitCode -or !(Test-Path "$env:ZTM_TEST_ROOT\layout.ok")){throw 'Missing Update in Setup'}
}finally{$env:ZTM_TEST_LEGACY=$env:ZTM_CAPTURE=$null}
Rename-Item -LiteralPath "$env:ZTM_TEST_ROOT\$name" -NewName 'missing.exe'
$env:ZTM_TEST_ZIP="$files\Zed-Typst-Windows-x64.zip"
Set-Feed $tag
Invoke-Client setup-repair
Assert-SingleManager
if((Read-State).current.tag -ne $tag -or (Read-State).previous.tag -ne $firstTag){throw 'Old Manager restored'}
Invoke-Client uninstall
Write-Output 'PASS upgrade from the first Manager through Setup'
