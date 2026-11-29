[CmdletBinding()]
param([switch]$Offline)
$ErrorActionPreference = 'Stop'
Push-Location (Split-Path -Parent $PSScriptRoot)
try {
    $target = 'x86_64-pc-windows-msvc'
    $metadataArgs = @('metadata','--locked','--format-version','1','--filter-platform',$target)
    if ($Offline) { $metadataArgs += '--offline' }
    $raw = cargo @metadataArgs
    if ($LASTEXITCODE) { throw 'Impossible de lire les métadonnées Cargo.' }
    $metadata = $raw -join "`n" | ConvertFrom-Json
    $package = $metadata.packages | Where-Object { $_.id -eq $metadata.resolve.root }
    $exe = Join-Path $metadata.target_directory "$target/release/mandalens.exe"
    if (!(Test-Path -LiteralPath $exe -PathType Leaf)) { throw 'Exécutez scripts/build.ps1 avant le packaging.' }
    $stamp = Get-Date -Format 'yyyyMMdd-HHmmss-fff'
    $stage = New-Item -ItemType Directory -Path "dist/stage-$stamp"
    $portable = New-Item -ItemType Directory -Path (Join-Path $stage.FullName 'MandaLens')
    $licenses = New-Item -ItemType Directory -Path (Join-Path $portable.FullName 'licenses')
    Copy-Item -LiteralPath $exe -Destination (Join-Path $portable.FullName 'MandaLens.exe')
    Copy-Item -LiteralPath 'assets/mandalens-logo-sombre.png' -Destination (Join-Path $portable.FullName 'Logo-MandaLens.png')
    Copy-Item -LiteralPath 'README.md','CHANGELOG.md','LICENSE','docs' -Destination $portable.FullName -Recurse
    Copy-Item -LiteralPath 'assets/models/FSRCNN-LICENSE.txt','assets/models/ESPCN-LICENSE.txt','assets/models/TF-ESPCN-LICENSE.txt' -Destination $licenses.FullName
    Copy-Item -LiteralPath 'assets/android' -Destination $portable.FullName -Recurse
    $index = @("MandaLens $($package.version)",'Dépendances Cargo et expressions SPDX déclarées','')
    $active = @{}
    foreach ($node in $metadata.resolve.nodes) { $active[$node.id] = $true }
    foreach ($dep in ($metadata.packages | Sort-Object name,version)) {
        if ($dep.id -eq $package.id -or !$active.ContainsKey($dep.id)) { continue }
        $index += "$($dep.name) $($dep.version) | $($dep.license) | $($dep.repository)"
        $source = Split-Path -Parent $dep.manifest_path
        $files = Get-ChildItem -LiteralPath $source -File -Recurse | Where-Object {
            $_.Name -match '^(?:(?:LICEN[CS]E|COPYING|NOTICE|OFL|UFL)([._-].*)?|.*-license\.txt|Hack-Regular\.txt)$'
        }
        if ($files) {
            $destination = Join-Path $licenses.FullName "$($dep.name)-$($dep.version)"
            foreach ($file in $files) {
                $relative = $file.FullName.Substring($source.Length).TrimStart('\')
                $path = Join-Path $destination $relative
                New-Item -ItemType Directory -Path (Split-Path -Parent $path) -Force | Out-Null
                Copy-Item -LiteralPath $file.FullName -Destination $path
            }
        }
    }
    $index | Set-Content -Encoding UTF8 (Join-Path $licenses.FullName 'DEPENDANCES.txt')
    $required = @('uvdoc.onnx','doc-unet-bc16.onnx','span-x2.onnx','hurr-deblur.onnx','runtime/onnxruntime.dll')
    foreach ($name in $required) {
        if (!(Test-Path -LiteralPath "assets/neural/$name" -PathType Leaf)) {
            throw "Ressource de la palette d’image figée absente : assets/neural/$name"
        }
    }
    $archive = "dist/MandaLens-$($package.version)-windows-x64-$stamp.zip"
    Compress-Archive -LiteralPath $portable.FullName -DestinationPath $archive
    $zip = [IO.Compression.ZipFile]::Open((Resolve-Path -LiteralPath $archive).Path, [IO.Compression.ZipArchiveMode]::Update)
    try {
        $neural = (Resolve-Path -LiteralPath 'assets/neural').Path
        $modelNames = @('nafnet-sidd.onnx','nafnet-gopro.onnx','fastdvdnet.onnx','fsenet.onnx','text-gestalt.onnx','uvdoc.onnx','doc-unet-bc16.onnx','span-x2.onnx','hurr-deblur.onnx')
        $files = @(Get-ChildItem -LiteralPath $neural -File | Where-Object { $_.Name -in $modelNames -or $_.Extension -eq '.txt' })
        $files += @(Get-ChildItem -LiteralPath (Join-Path $neural 'runtime') -File)
        foreach ($file in $files) {
            $relative = $file.FullName.Substring($neural.Length + 1).Replace('\','/')
            $entry = if ($file.Name -eq 'DirectML.dll') { 'MandaLens/DirectML.dll' } else { "MandaLens/neural/$relative" }
            [void][IO.Compression.ZipFileExtensions]::CreateEntryFromFile($zip,$file.FullName,$entry,[IO.Compression.CompressionLevel]::Fastest)
        }
        $ocrNames = @('text-det.onnx','text-rec.onnx','latin-dictionary.txt','formula.onnx','formula-tokenizer.json','PaddleOCR-LICENSE.txt','PROVENANCE.txt')
        foreach ($name in $ocrNames) {
            $file = (Get-Item -LiteralPath "assets/ocr/$name").FullName
            [void][IO.Compression.ZipFileExtensions]::CreateEntryFromFile($zip,$file,"MandaLens/ocr/$name",[IO.Compression.CompressionLevel]::Fastest)
        }
    } finally {
        $zip.Dispose()
    }
    Get-FileHash -Algorithm SHA256 -LiteralPath $archive
} finally {
    Pop-Location
}




