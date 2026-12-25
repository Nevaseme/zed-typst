[CmdletBinding()]
param()
$ErrorActionPreference='Stop'
$base=Split-Path $PSScriptRoot
$env:ZTM_TEST_ROOT=(New-Item -ItemType Directory -Path "$base\.build\tools-$([DateTime]::UtcNow.Ticks)").FullName
& "$base\builder\Build-Tools.ps1" -Test
& "$base\.build\editor-test\TypstTools.exe" test $env:ZTM_TEST_ROOT
if($LASTEXITCODE){throw 'Typst tool tests failed'}
