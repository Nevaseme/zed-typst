# SPDX-License-Identifier: GPL-3.0-or-later
[CmdletBinding()]
param([switch]$Test)
$ErrorActionPreference='Stop'
$root=Split-Path $PSScriptRoot
$stage=New-Item -ItemType Directory -Force "$root\.build\manager"
$out=New-Item -ItemType Directory -Force "$root\out"
& "$PSScriptRoot\DrawIcon.ps1" -IconPath "$stage\manager.ico" -PngPath "$stage\manager.png" -ManagerIcon
& "$PSScriptRoot\DrawIcon.ps1" -IconPath "$stage\editor.ico" -PngPath "$stage\editor.png"
$compiler="$env:WINDIR\Microsoft.NET\Framework64\v4.0.30319\csc.exe"
$opts=@('/nologo','/platform:x64','/target:winexe','/optimize+','/codepage:65001',"/win32icon:$stage\manager.ico")
$opts+="/resource:$stage\editor.ico,editor.ico"
$opts+="/resource:$stage\manager.ico,manager.ico"
foreach($assembly in 'System.Windows.Forms','System.Drawing','System.Web.Extensions','Microsoft.CSharp','System.Net.Http','System.IO.Compression','System.IO.Compression.FileSystem'){
    $opts+="/reference:$assembly.dll"
}
if($Test){$opts+='/define:TEST'}
foreach($kind in 'Manager','Setup'){
    $exe=if($Test){"$stage\$kind.test.exe"}else{"$out\Zed-Typst-$kind.exe"}
    $extra=if($kind -eq 'Setup'){@('/define:SETUP',"$root\manager\SetupForm.cs")}else{
        @("/win32manifest:$root\manager\Manager.manifest","$root\manager\ManagerUi.cs","$root\manager\MainForm.cs","$root\manager\Versions.cs")
    }
    & $compiler @opts "/out:$exe" "$root\manager\Feed.cs" "$root\manager\Manager.cs" "$root\manager\Integration.cs" "$root\manager\Profiles.cs" "$root\manager\I18n.cs" @extra
    if($LASTEXITCODE){throw "$kind build failed"}
    if(!$Test -and [Text.Encoding]::Unicode.GetString([IO.File]::ReadAllBytes($exe)).Contains('ZTM_TEST_')){throw 'Test environment support leaked into release'}
    Get-Item -LiteralPath $exe|Select-Object Name,Length
}
