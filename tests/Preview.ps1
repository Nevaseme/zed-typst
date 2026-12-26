# SPDX-License-Identifier: GPL-3.0-or-later
# Run the same rendering and source-matching code without linking a second Zed.
[CmdletBinding()]
param()
$ErrorActionPreference='Stop'
$root=Split-Path $PSScriptRoot
$dir=New-Item -ItemType Directory -Force "$root/.build/preview-tests"
$deps=(Get-Content "$root/src/markdown.patch" | Where-Object {$_ -match '^\+ratex-'} | ForEach-Object {$_.Substring(1)}) -join "`n"
$syntax=(Get-Content "$root/Apply.ps1" | Where-Object {$_ -match '^typst-syntax = '})
@"
[package]
name = "preview-tests"
version = "0.0.0"
edition = "2024"
publish = false
[lib]
path = "preview.rs"
[dependencies]
anyhow = "1"
base64 = "0.22"
resvg = { version = "=0.49.0", default-features = false, features = ["raster-images"] }
pulldown-cmark = { version = "0.13", default-features = false }
$syntax
$deps
"@ | Set-Content "$dir/Cargo.toml" -Encoding utf8NoBOM
@'
#[path = "../../src/live_pages.rs"] mod live_pages;
#[path = "../../src/math_raster.rs"] mod raster;
#[path = "../../src/math_delimiters.rs"] mod delimiters;
#[path = "../../src/pdf_source.rs"] mod pdf_source;
'@ | Set-Content "$dir/preview.rs" -Encoding utf8NoBOM
cargo test --lib --release --manifest-path "$dir/Cargo.toml"
if($LASTEXITCODE){throw 'Preview regression tests failed'}
