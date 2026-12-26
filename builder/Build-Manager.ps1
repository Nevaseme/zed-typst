# SPDX-License-Identifier: GPL-3.0-or-later
[CmdletBinding()]
param([switch]$Test)
$ErrorActionPreference='Stop'
$root=Split-Path $PSScriptRoot
$stage=New-Item -ItemType Directory -Force "$root\.build\manager"
$out=New-Item -ItemType Directory -Force "$root\out"
$exe=if($Test){"$stage\Manager.test.exe"}else{"$out\Zed-Typst-Manager.exe"}
& "$PSScriptRoot\DrawIcon.ps1" -IconPath "$stage\manager.ico" -PngPath "$stage\manager.png" -ManagerIcon
& "$PSScriptRoot\DrawIcon.ps1" -IconPath "$stage\editor.ico" -PngPath "$stage\editor.png"
$compiler="$env:WINDIR\Microsoft.NET\Framework64\v4.0.30319\csc.exe"
$opts=@('/nologo','/platform:x64','/target:winexe','/optimize+','/codepage:65001',"/out:$exe","/win32icon:$stage\manager.ico")
$opts+="/resource:$stage\editor.ico,editor.ico"
$opts+="/resource:$stage\manager.ico,manager.ico"
foreach($assembly in 'System.Windows.Forms','System.Drawing','System.Web.Extensions','Microsoft.CSharp','System.Net.Http','System.IO.Compression','System.IO.Compression.FileSystem'){
    $opts+="/reference:$assembly.dll"
}
if($Test){$opts+='/define:TEST'}
& $compiler @opts "$root\manager\Feed.cs" "$root\manager\Manager.cs" "$root\manager\MainForm.cs" "$root\manager\Integration.cs" "$root\manager\I18n.cs" "$root\manager\Versions.cs"
if($LASTEXITCODE){throw 'Manager build failed'}
if(!$Test -and [Text.Encoding]::Unicode.GetString([IO.File]::ReadAllBytes($exe)).Contains('ZTM_TEST_')){throw 'Test environment support leaked into release'}
Get-Item -LiteralPath $exe|Select-Object Name,Length
