# SPDX-License-Identifier: GPL-3.0-or-later
[CmdletBinding()]
param([switch]$Test)
$ErrorActionPreference='Stop'
$root=Split-Path $PSScriptRoot
$dir=if($Test){"$root\.build\editor-test"}else{"$root\out"}
New-Item -ItemType Directory -Force $dir |Out-Null
$exe="$dir\TypstTools.exe"
$compiler="$env:WINDIR\Microsoft.NET\Framework64\v4.0.30319\csc.exe"
$opts=@('/nologo','/platform:x64','/target:exe','/optimize+','/codepage:65001',"/out:$exe",
    '/reference:System.Windows.Forms.dll','/reference:System.Drawing.dll','/reference:System.Web.Extensions.dll')
if($Test){$opts+='/define:TEST';$opts+="$root\tests\ToolTests.cs"}
& $compiler @opts "$root\tools\Program.cs" "$root\tools\Forms.cs" "$root\tools\Manuscript.cs" "$root\tools\NativePdf.cs"
if($LASTEXITCODE){throw 'Typst tools build failed'}
if(!$Test -and [Text.Encoding]::Unicode.GetString([IO.File]::ReadAllBytes($exe)).Contains('ZTM_TEST_')){throw 'Test environment support leaked into release'}
Get-Item -LiteralPath $exe|Select-Object Name,Length
