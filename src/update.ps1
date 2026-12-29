$ErrorActionPreference='Stop'
trap {
    if ($env:ML_PHASE -eq 'install') {
        Add-Type -AssemblyName System.Windows.Forms
        [void][Windows.Forms.MessageBox]::Show($_.Exception.Message,'MandaLens')
    }
    exit 1
}
$ProgressPreference='SilentlyContinue'
[Net.ServicePointManager]::SecurityProtocol=[Net.SecurityProtocolType]::Tls12
$repo='jossmair/MandaLens'
$asset='MandaLens-Windows-x64.zip'
if ($env:ML_PHASE -eq 'check') {
    $release=Invoke-RestMethod "https://api.github.com/repos/$repo/releases/latest" -UserAgent MandaLens -TimeoutSec 20
    if ($release.prerelease -or $release.draft) { throw 'unstable' }
    $file=$release.assets | Where-Object name -eq $asset
    Write-Output "$($release.tag_name)|$($file.digest)|$($file.size)"
    exit 0
}
$tag=$env:ML_TAG
$zip=$env:ML_FILE
$root=$env:ML_ROOT
if ($tag -cnotmatch '^v[0-9]+\.[0-9]+\.[0-9]+$' -or $env:ML_HASH -notmatch '^[a-f0-9]{64}$') { throw 'metadata' }
if ($env:ML_PHASE -eq 'download') {
    Invoke-WebRequest "https://github.com/$repo/releases/download/$tag/$asset" -UseBasicParsing -OutFile $zip -TimeoutSec 300
}
Add-Type -AssemblyName System.IO.Compression.FileSystem
$stream=[IO.File]::OpenRead($zip)
try {
    if ((Get-FileHash -InputStream $stream -Algorithm SHA256).Hash -ne $env:ML_HASH) {
        if ($env:ML_PHASE -eq 'install') {throw 'SHA-256 mismatch'}
        exit 12
    }
    $archive=[IO.Compression.ZipFile]::OpenRead($zip)
    try {
        $files=@($archive.Entries | Where-Object Name)
        if (!($files | Where-Object { $_.FullName.Replace('\','/') -eq 'MandaLens/MandaLens.exe' })) {throw 'package'}
        foreach($item in $files) {
            $name=$item.FullName.Replace('\','/')
            if ($name -notmatch '^MandaLens/[^/:]' -or $name.Contains(':') -or $name -match '/\.\.?(/|$)|[. ]/|/config/') {throw 'path'}
        }
        if ($env:ML_PHASE -eq 'download') {exit 0}
        if ($env:ML_PHASE -ne 'install') {throw 'phase'}
        if (!(Test-Path -LiteralPath (Join-Path $root 'MandaLens.exe') -PathType Leaf)) { throw 'MandaLens.exe not found' }
        $backup=Join-Path $root ('backup-'+[guid]::NewGuid().ToString('N'))
        $changes=[Collections.ArrayList]::new()
        $parent=Get-Process -Id ([int]$env:ML_PID) -ErrorAction SilentlyContinue
        if ($parent -and !$parent.WaitForExit(60000)) {throw 'timeout'}
        try {
            foreach($item in $files) {
                $rel=$item.FullName.Substring(10)
                $dest=Join-Path $root $rel
                $dir=[IO.Path]::GetDirectoryName($dest)
                while ($dir -ne $root) {
                    if (!$dir -or ([IO.Directory]::Exists($dir) -and ([IO.File]::GetAttributes($dir) -band [IO.FileAttributes]::ReparsePoint))) {throw 'Invalid destination'}
                    $dir=[IO.Path]::GetDirectoryName($dir)
                }
                $old=Join-Path $backup $rel
                [void][IO.Directory]::CreateDirectory([IO.Path]::GetDirectoryName($dest))
                if ([IO.File]::Exists($dest)) {
                    [void][IO.Directory]::CreateDirectory([IO.Path]::GetDirectoryName($old))
                    [IO.File]::Move($dest,$old)
                }
                [void]$changes.Add(@($dest,$old))
                [IO.Compression.ZipFileExtensions]::ExtractToFile($item,$dest)
            }
            Start-Process -FilePath (Join-Path $root 'MandaLens.exe') -WorkingDirectory $root
        } catch {
            $changes.Reverse()
            foreach($pair in $changes) {
                [IO.File]::Delete($pair[0])
                if ([IO.File]::Exists($pair[1])) {[IO.File]::Move($pair[1],$pair[0])}
            }
            throw
        }
    } finally {$archive.Dispose()}
} finally {$stream.Dispose()}
[IO.File]::Delete($zip)
