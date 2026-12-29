# Writes the licences of everything inside the released program into a folder:
#   ./scripts/licences.ps1 target/licences
#
# THIRD-PARTY-LICENSES.txt holds the libraries, from the very sources that Cargo.lock names. Rust's own
# notices for its standard library are copied as they are. Fails if a library brings no licence text.
param([Parameter(Mandatory)][string]$Folder)
$ErrorActionPreference = 'Stop'

$target = 'x86_64-pc-windows-msvc'
$metadata = cargo metadata --format-version 1 --locked --filter-platform $target | ConvertFrom-Json
if ($LASTEXITCODE) { throw 'cargo metadata failed' }
$tree = cargo tree --locked -p fitgirl-sync -e normal --target $target --prefix none -f '{p}'
if ($LASTEXITCODE) { throw 'cargo tree failed' }

$inside = @{}
foreach ($line in $tree) {
    if ($line -match '^(\S+) v(\S+)') { $inside["$($Matches[1]) $($Matches[2])"] = $true }
}
# Without a source it is our own.
$packages = @($metadata.packages | Where-Object { $_.source -and $inside["$($_.name) $($_.version)"] } |
        Sort-Object name, version)
if ($packages.Count -lt 10) { throw "Only $($packages.Count) libraries found" }

# Not -match: in Turkish, LICENSE is not the capital form of license.
$isLicence = [regex]::new('^(licen[sc]e|copying|copyright|notice|unlicense)', 'IgnoreCase, CultureInvariant')
# The same text is given once, with everybody it belongs to.
$texts = [ordered]@{}
function Add-Text($Owner, $Text) {
    $text = $Text.Replace("`r`n", "`n").Trim("`n", ' ')
    $key = $text -replace '\s+', ' '
    if (-not $texts.Contains($key)) {
        $texts[$key] = @{ Text = $text; Owners = [Collections.Generic.List[string]]::new() }
    }
    if (-not $texts[$key].Owners.Contains($Owner)) { $texts[$key].Owners.Add($Owner) }
}
foreach ($package in $packages) {
    $root = Split-Path $package.manifest_path
    $files = @(Get-ChildItem $root -Recurse -File | Where-Object {
            $isLicence.IsMatch($_.Name) -and $_.Extension -ne '.rs'
        } | Sort-Object FullName)
    if (-not $files -and $package.name -eq 'selectors' -and $package.license -eq 'MPL-2.0') {
        # It only names its licence. cssparser, of the same authors, brings the text.
        $files = @(Get-Item "$(Split-Path ($packages | Where-Object name -eq 'cssparser').manifest_path)/LICENSE")
    }
    if (-not $files) { throw "$($package.name) $($package.version) brings no licence text" }
    $owner = "$($package.name) $($package.version)"
    foreach ($file in $files) { Add-Text $owner ([IO.File]::ReadAllText($file.FullName)) }
}

$rule = '=' * 80
$out = [Collections.Generic.List[string]]::new()
$out.Add("fitgirl-sync contains the libraries below. Where a licence offers a choice, all its texts are given.`n")
$out.Add("Rust's standard library is inside as well: see RUST-STANDARD-LIBRARY-LICENSES.html.`n`n")
foreach ($package in $packages) {
    $out.Add("$($package.name) $($package.version)  ($($package.license))  $($package.repository)`n")
}
foreach ($entry in $texts.Values) {
    $out.Add("`n$rule`n$($entry.Owners -join ', ')`n$rule`n`n$($entry.Text)`n")
}

$Folder = (New-Item -ItemType Directory -Force $Folder).FullName
[IO.File]::WriteAllText("$Folder/THIRD-PARTY-LICENSES.txt", -join $out)
Copy-Item "$(rustc --print sysroot)/share/doc/rust/COPYRIGHT-library.html" "$Folder/RUST-STANDARD-LIBRARY-LICENSES.html"
"$($packages.Count) libraries, $($texts.Count) texts"
