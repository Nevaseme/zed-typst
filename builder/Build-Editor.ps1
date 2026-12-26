# SPDX-License-Identifier: GPL-3.0-or-later
[CmdletBinding()]
param(
  [Parameter(Mandatory)][ValidatePattern('^\d+\.\d+\.\d+$')][string]$Version,
  [Parameter(Mandatory)][ValidatePattern('^[a-f0-9]{40}$')][string]$Commit,
  [ValidateRange(1,8)][int]$Jobs=3,
  [switch]$Resume,
  [switch]$MeasureOnly
)
$ErrorActionPreference='Stop'
$root=Split-Path $PSScriptRoot
$build=New-Item -ItemType Directory -Force "$root\.build"
$src="$build\zed"
$repo='https://github.com/zed-industries/zed.git'
$env:GIT_TERMINAL_PROMPT='0'
$env:CARGO_TARGET_DIR="$build\target"
$env:CARGO_NET_GIT_FETCH_WITH_CLI='true'
$env:CARGO_HTTP_MULTIPLEXING='false'
$env:CARGO_NET_RETRY='5'
$env:CARGO_TERM_COLOR='never'
$env:CARGO_INCREMENTAL='0'
$env:CARGO_PROFILE_RELEASE_LTO='off'
$env:CARGO_PROFILE_RELEASE_OPT_LEVEL='1'
# Keep the fast editor build. Optimize the SVG parser and the CPU rasterizer
# that run after each edit, including the non-cached fallback for figures.
$renderOptions=foreach($crate in 'usvg','svgtypes','tiny-skia-path','tiny-skia','resvg'){
    '--config'
    "profile.release.package.$crate.opt-level=3"
}
$env:CARGO_PROFILE_RELEASE_BUILD_OVERRIDE_OPT_LEVEL='0'
$env:CARGO_PROFILE_RELEASE_CODEGEN_UNITS='16'
$env:CARGO_PROFILE_RELEASE_DEBUG='0'
$env:CARGO_PROFILE_RELEASE_BUILD_OVERRIDE_DEBUG='0'
$env:ZED_COMMIT_SHA=$Commit
if(!$env:CARGO_HOME){$env:CARGO_HOME="$HOME\.cargo"}
if(!$Resume){
    git -c core.autocrlf=false -c core.symlinks=false -c core.longpaths=true clone --quiet --branch "v$Version" --depth 1 --single-branch $repo $src
    if($LASTEXITCODE){throw 'Cannot clone stable Zed'}
}
if((git -C $src remote get-url origin) -cne $repo -or (git -C $src rev-parse HEAD) -cne $Commit -or
   (git -C $src rev-parse "refs/tags/v$Version^{commit}") -cne $Commit){throw 'Upstream revision mismatch'}
if(!(Select-String -LiteralPath "$src\crates\zed\Cargo.toml" -SimpleMatch "version = ""$Version""" -Quiet)){throw 'Unexpected manifest version'}
if(!$Resume){& "$root\Apply.ps1" -Source $src}
if((Get-Content "$src\rust-toolchain.toml" -Raw) -notmatch '(?m)^channel\s*=\s*"(\d+\.\d+\.\d+)"'){throw 'Unsupported toolchain'}
$env:RUSTUP_TOOLCHAIN="$($Matches[1])-x86_64-pc-windows-msvc"
rustup toolchain install $env:RUSTUP_TOOLCHAIN --profile minimal --no-self-update
if($LASTEXITCODE){throw 'Toolchain installation failed'}
Push-Location $src
try{
    $elapsed=[Diagnostics.Stopwatch]::StartNew()
    cargo build --release --timings -j $Jobs -p zed --bin zed -p cli --bin cli @renderOptions
    if($LASTEXITCODE -and !$MeasureOnly -and $env:RUSTC_WRAPPER -eq 'sccache'){
        Write-Warning 'Cached build failed. Retrying Cargo once without sccache.'
        Remove-Item Env:RUSTC_WRAPPER
        cargo build --release --timings -j $Jobs -p zed --bin zed -p cli --bin cli @renderOptions
    }
    if($LASTEXITCODE){throw 'Zed build failed'}
    $seconds=[Math]::Round($elapsed.Elapsed.TotalSeconds,1)
    Write-Host "Cargo build took $seconds seconds"
    if($env:GITHUB_OUTPUT){"seconds=$seconds" | Add-Content -LiteralPath $env:GITHUB_OUTPUT -Encoding utf8NoBOM}
    if($env:GITHUB_STEP_SUMMARY){
        "Zed $Version ($Commit), Cargo -j $Jobs, $seconds s" | Add-Content -LiteralPath $env:GITHUB_STEP_SUMMARY
    }
    if($MeasureOnly){return}
    $elapsed.Restart()
    cargo tree --locked -p zed -p cli --prefix none --format '{p}|{l}|{r}' --edges normal,build | Set-Content "$build\dependencies.txt" -Encoding utf8NoBOM
    if($LASTEXITCODE){throw 'Dependency graph unavailable'}
}finally{Pop-Location}
$target="$build\target\release"
$stage="$root\out\core"
New-Item -ItemType Directory -Force "$stage\app\bin","$stage\app\x64","$stage\licenses" |Out-Null
Copy-Item "$target\zed.exe" "$stage\app\Zed.exe"
Copy-Item "$target\cli.exe" "$stage\app\bin\zed.exe"
Copy-Item "$target\conpty.dll" "$stage\app"
Copy-Item "$target\x64\OpenConsole.exe" "$stage\app\x64"
if(Test-Path "$target\WebView2Loader.dll"){Copy-Item "$target\WebView2Loader.dll" "$stage\app"}
Copy-Item "$src\LICENSE-APACHE","$src\LICENSE-GPL" "$stage\licenses"
$env:ZED_STATELESS='1'
$pr=Start-Process -FilePath "$stage\app\Zed.exe" -ArgumentList '--foreground','--dump-all-actions' -WindowStyle Hidden -RedirectStandardOutput "$build\actions.json" -PassThru
if(!$pr.WaitForExit(90000)){throw 'Action validation timed out'}
$pr.WaitForExit()
if($pr.ExitCode){throw 'Cannot launch editor'}
$actions=Get-Content "$build\actions.json" -Raw
foreach($a in 'OpenPreviewToTheSide','TogglePreviewSync','RefreshPreview','TogglePreviewWindow','TogglePreviewRenderer','PreviewPdf','EditPdf','PreviewDraft','ToggleLowMemory','InsertTable','OptimizeImage','DocumentOutline'){
    if(!$actions.Contains("typst::$a")){throw "Missing preview action $a"}
}
& "$root\tests\Preview.ps1"
Write-Host "Verification took $([Math]::Round($elapsed.Elapsed.TotalSeconds,1)) seconds"
$elapsed.Restart()
python "$PSScriptRoot\sources.py" --version $Version
if($LASTEXITCODE){throw 'Source and license collection failed'}
foreach($file in 'editor-sources.zip','dependency-sources.zip','BUILD.json'){Copy-Item "$build\source-bundle\$file" $stage}
Copy-Item "$build\source-bundle\dependency-notices.zip","$build\source-bundle\RUST-PACKAGES.tsv" "$stage\licenses"
python "$PSScriptRoot\core.py" seal
if($LASTEXITCODE){throw 'Editor manifest failed'}
Write-Host "Source and license collection took $([Math]::Round($elapsed.Elapsed.TotalSeconds,1)) seconds"
Write-Output "Validated editor $Commit"
