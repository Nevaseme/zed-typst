# SPDX-License-Identifier: GPL-3.0-or-later
[CmdletBinding()]
param([Parameter(Mandatory)][string]$Tag,[Parameter(Mandatory)][string]$Builder)
$ErrorActionPreference='Stop'
$ProgressPreference='SilentlyContinue'
$root=Split-Path $PSScriptRoot
$tools=New-Item -ItemType Directory -Force "$root\.build\runtime"
function Get-Pinned([string]$url,[string]$path,[string]$sha){
    if(!(Test-Path -LiteralPath $path)){
        Invoke-WebRequest -Uri $url -OutFile $path -TimeoutSec 240 -MaximumRetryCount 2
    }
    if((Get-FileHash -LiteralPath $path).Hash -ne $sha){throw "Unexpected checksum: $url"}
}
Get-Pinned 'https://api.zed.dev/extensions/typst/0.2.2/download' "$tools\typst.tar.gz" '39C313EA23B3BF32E9C2222837DBD65845A14423E6DFCC79D37BB460787A3031'
Get-Pinned 'https://github.com/Myriad-Dreamin/tinymist/releases/download/v0.15.14/tinymist-x86_64-pc-windows-msvc.zip' "$tools\tinymist.zip" 'BE57E4A5776EBEBC231E9562F67454BF65F77633F5C29951E9C4DBA9A83A99D1'
Get-Pinned 'https://registry.npmjs.org/pdfjs-dist/-/pdfjs-dist-6.5.438.tgz' "$tools\pdfjs.tgz" '7461AEFCD27C4EF0DD76F9CA5760F09466EB6B3F934432670C12132E7B3D6FAA'
$zip=[IO.Compression.ZipFile]::OpenRead("$tools\tinymist.zip")
try{[IO.Compression.ZipFileExtensions]::ExtractToFile($zip.GetEntry('tinymist.exe'),"$tools\tinymist.exe",$true)}finally{$zip.Dispose()}
& "$PSScriptRoot\Build-Manager.ps1"
& "$PSScriptRoot\Build-Tools.ps1"
$managerVersion=([version](Get-Item -LiteralPath "$root\out\Zed-Typst-Manager.exe").VersionInfo.FileVersion).ToString(3)
python "$PSScriptRoot\Package.py" --tag $Tag --builder $Builder --manager-version $managerVersion
if($LASTEXITCODE){throw 'Cannot prepare release'}
