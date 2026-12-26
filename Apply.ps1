# Only operate on a private checkout created by builder/Build-Editor.ps1.
[CmdletBinding()]
param([Parameter(Mandatory)][string]$Source)
$ErrorActionPreference = 'Stop'
$Source = (Resolve-Path -LiteralPath $Source).Path
$basePath = $PSScriptRoot
$build = (Resolve-Path -LiteralPath (Join-Path $basePath '.build')).Path
if (-not $Source.StartsWith($build + '\', [StringComparison]::OrdinalIgnoreCase)) {
    throw "Expected a checkout under $build"
}
function Read-Original([string]$Name) {
    $lines = git -C $Source show "HEAD:$Name"
    if ($LASTEXITCODE -ne 0) { throw "Missing upstream file $Name" }
    return ($lines -join [char]10) + [char]10
}
function Add-At([string]$Body, [string]$Anchor, [string]$Addition, [switch]$Before) {
    $where = $Body.IndexOf($Anchor, [StringComparison]::Ordinal)
    if ($where -lt 0 -or $where -ne $Body.LastIndexOf($Anchor, [StringComparison]::Ordinal)) {
        throw "Upstream changed: expected exactly one occurrence of $Anchor"
    }
    if (!$Before) { $where += $Anchor.Length }
    return $Body.Insert($where, $Addition)
}
function Write-IfDifferent([string]$Name, [string]$Body) {
    $path = Join-Path $Source $Name
    if ((Test-Path -LiteralPath $path) -and [IO.File]::ReadAllText($path).Replace([string][char]13,'') -ceq $Body) { return }
    [IO.File]::WriteAllText($path,$Body,[Text.UTF8Encoding]::new($false))
}
$lf = [string][char]10
$manifest = Read-Original 'crates/zed/Cargo.toml'
$deps = @'
lsp.workspace = true
async-tungstenite.workspace = true
base64.workspace = true
image.workspace = true
resvg = { version = "=0.49.0", default-features = false, features = ["raster-images"] }
raw-window-handle = "0.6"
typst-syntax = "=0.15.1"
'@
$manifest = Add-At $manifest "[target.'cfg(target_os = ""windows"")'.dependencies]" ($lf + $deps)
$main = Read-Original 'crates/zed/src/main.rs'
$main = Add-At $main '    let args = Args::parse();' ($lf+'    #[cfg(target_os = "windows")]'+$lf+'    let args = { let mut args = args; if args.user_data_dir.is_none() { args.user_data_dir = typst_preview::managed_profile(); } args };')
$main = Add-At $main 'mod zed;' ($lf + '#[cfg(target_os = "windows")]' + $lf + 'mod typst_preview;')
$main = Add-At $main '        settings::init(cx);' ('        #[cfg(target_os = "windows")]' + $lf + '        typst_preview::init_settings(cx);' + $lf + '        #[cfg(not(target_os = "windows"))]' + $lf) -Before
$main = Add-At $main '        svg_preview::init(cx);' ($lf + '        #[cfg(target_os = "windows")]' + $lf + '        typst_preview::init(cx);')
$toolbarName = 'crates/zed/src/zed/quick_action_bar/preview.rs'
$toolbar = Add-At (Read-Original $toolbarName) '        let preview_target = if let Some(editor) = &editor' ((Get-Content -LiteralPath "$PSScriptRoot/src/toolbar.rs.inc" -Raw) + $lf) -Before
# Load preview shortcuts before the user's keymap. A copied keymap must
# remain byte-for-byte portable back to official Zed.
$keys = 'assets/keymaps/default-windows.json'
$stock = (Read-Original $keys).TrimEnd()
if (!$stock.EndsWith(']') -or !$stock.Substring(0,$stock.Length-1).TrimEnd().EndsWith(',')) { throw 'Unexpected Windows keymap' }
$previewKeys = @'
  {"context":"Editor && extension == typ","bindings":{"ctrl-k v":"typst::OpenPreviewToTheSide","f8":"typst::OpenPreviewToTheSide"}},
  {"context":"Editor && (extension == md || extension == markdown || extension == mdwn || extension == mdc || extension == mdx)","bindings":{"ctrl-k v":"markdown::OpenPreviewToTheSide","f8":"markdown::OpenPreviewToTheSide"}}
]
'@
Write-IfDifferent $keys ($stock.Substring(0,$stock.Length-1) + $previewKeys + $lf)
if (([regex]::Matches((Read-Original 'assets/settings/default.json'), '"lsp": \{')).Count -ne 1) { throw 'Unexpected language server defaults' }
foreach ($entry in @(
    @('crates/release_channel/src/lib.rs','ReleaseChannel::Dev => "Zed Dev"','ReleaseChannel::Dev => "Zed Typst"'),
    @('crates/windows_resources/src/windows_resources.rs','"app-icon-dev.ico", "Zed Dev"','"app-icon-dev.ico", "Zed Typst"')
)) {
    $body=Read-Original $entry[0]
    $body=$body.Replace($entry[1],$entry[2]).Replace('VALUE "CompanyName", "Zed Industries, Inc.\0"','VALUE "CompanyName", "Local build\0"')
    Write-IfDifferent $entry[0] $body
}
# Never replace a new upstream Typst module.
foreach ($newFile in 'typst_preview.rs','typst_tools.rs') {
    if (Test-Path -LiteralPath "$Source\crates\zed\src\$newFile") { throw "Upstream already has $newFile" }
}
Write-IfDifferent 'crates/zed/Cargo.toml' $manifest
Write-IfDifferent 'crates/zed/RELEASE_CHANNEL' ("dev" + $lf)
Write-IfDifferent 'crates/zed/src/main.rs' $main
Write-IfDifferent $toolbarName $toolbar
Write-IfDifferent 'crates/zed/src/typst_preview.rs' (Get-Content -LiteralPath "$PSScriptRoot/src/typst_preview.rs" -Raw)
Write-IfDifferent 'crates/zed/src/typst_tools.rs' (Get-Content -LiteralPath "$PSScriptRoot/src/typst_tools.rs" -Raw)
$mathPatch = Join-Path $PSScriptRoot 'src\markdown.patch'
git -C $Source apply --check $mathPatch
if ($LASTEXITCODE) { throw 'Upstream Markdown changed. Review src/markdown.patch before publishing.' }
git -C $Source apply $mathPatch
if ($LASTEXITCODE) { throw 'Could not apply Markdown preview patch' }
foreach ($module in @('zed','markdown')) {
    $names = if ($module -eq 'zed') {
        'pdf_edit.rs','pdf_source.rs','live_preview.rs','live_pages.rs','native_pdf.rs'
    } else {
        'markdown_math.rs','math_raster.rs','math_delimiters.rs'
    }
    foreach ($name in $names) {
        $rel = "crates/$module/src/$name"
        if (Test-Path -LiteralPath "$Source/$rel") { throw "Upstream already has $rel" }
        Write-IfDifferent $rel (Get-Content -LiteralPath "$PSScriptRoot/src/$name" -Raw)
    }
}
$settings='crates/settings_ui/src'
if(Test-Path -LiteralPath "$Source/$settings/typst_features.rs"){throw 'Unexpected settings module'}
Write-IfDifferent "$settings/typst_features.rs" (Get-Content -LiteralPath "$PSScriptRoot/src/typst_features.rs" -Raw)
Write-IfDifferent "$settings/settings_ui.rs" (Add-At (Read-Original "$settings/settings_ui.rs") 'mod page_data;' ($lf+'pub mod typst_features;'))
$link=@'
            SettingsPageItem::SubPageLink(SubPageLink {
                title: "Zed Typst".into(),
                r#type: Default::default(),
                description: Some("Edit PDF, Draft and Low RAM".into()),
                search_aliases: &["Typst", "Live preview", "PDF", "GPUI", "Edit PDF", "Draft", "Low RAM"],
                json_path: None, in_json: false, files: USER,
                render: crate::typst_features::render,
            }),
'@
Write-IfDifferent "$settings/page_data.rs" (Add-At (Read-Original "$settings/page_data.rs") '            SettingsPageItem::SectionHeader("General Settings"),' ($lf+$link))
Write-Host "Applied Typst and Markdown previews to $Source"
& "$PSScriptRoot\builder\DrawIcon.ps1" -IconPath "$Source\crates\zed\resources\windows\app-icon-dev.ico" -PngPath "$Source\crates\zed\resources\app-icon-dev.png"
