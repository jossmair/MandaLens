[CmdletBinding()]
param(
    [Parameter(Mandatory)] [string] $SourceZip,
    [Parameter(Mandatory)] [string] $JavaHome,
    [Parameter(Mandatory)] [string] $Platform,
    [Parameter(Mandatory)] [string] $BuildTools
)
$ErrorActionPreference = 'Stop'
$root = (Resolve-Path (Join-Path $PSScriptRoot '..')).Path
$sourceArchive = (Resolve-Path -LiteralPath $SourceZip).Path
$work = New-Item -ItemType Directory -Path (Join-Path $root ('target/scrcpy-' + (Get-Date -Format 'yyyyMMdd-HHmmss-fff')))
$classes = New-Item -ItemType Directory -Path (Join-Path $work.FullName 'classes')
$generated = New-Item -ItemType Directory -Path (Join-Path $work.FullName 'generated/com/genymobile/scrcpy')
$generatedRoot = Join-Path $work.FullName 'generated'
$javac = Join-Path (Resolve-Path -LiteralPath $JavaHome).Path 'bin/javac.exe'
$java = Join-Path (Resolve-Path -LiteralPath $JavaHome).Path 'bin/java.exe'
$androidJar = Join-Path (Resolve-Path -LiteralPath $Platform).Path 'android.jar'
$frameworkAidl = Join-Path (Resolve-Path -LiteralPath $Platform).Path 'framework.aidl'
$aidl = Join-Path (Resolve-Path -LiteralPath $BuildTools).Path 'aidl.exe'
$d8 = Join-Path (Resolve-Path -LiteralPath $BuildTools).Path 'lib/d8.jar'
$lambdaStubs = Join-Path (Resolve-Path -LiteralPath $BuildTools).Path 'core-lambda-stubs.jar'
$patch = Join-Path $root 'assets/android/focus-scrcpy-5.0.1.patch'

[IO.Compression.ZipFile]::ExtractToDirectory($sourceArchive, $work.FullName)
$source = Join-Path $work.FullName 'scrcpy-5.0.1'
Push-Location $source
try {
    git apply --whitespace=error-all $patch
    if ($LASTEXITCODE) { throw 'Le correctif de mise au point ne correspond pas au serveur scrcpy 5.0.1.' }
} finally {
    Pop-Location
}

@'
package com.genymobile.scrcpy;
public final class BuildConfig {
    public static final boolean DEBUG = false;
    public static final String VERSION_NAME = "5.0.1";
}
'@ | Set-Content -Encoding utf8NoBOM (Join-Path $generated.FullName 'BuildConfig.java')

Copy-Item -LiteralPath (Join-Path $root 'assets/android/MandaLensPhoto.java') -Destination $generated.FullName

$aidlRoot = (Resolve-Path (Join-Path $source 'server/src/main/aidl')).Path
Push-Location $aidlRoot
try {
    & $aidl "-o$generatedRoot" "-I$aidlRoot" (Join-Path $aidlRoot 'android\content\IOnPrimaryClipChangedListener.aidl')
    if ($LASTEXITCODE) { throw 'Generation AIDL du presse-papiers impossible.' }
    & $aidl "-o$generatedRoot" "-I$aidlRoot" '-p' $frameworkAidl (Join-Path $aidlRoot 'android\view\IDisplayWindowListener.aidl')
    if ($LASTEXITCODE) { throw 'Generation AIDL de la capture impossible.' }
} finally {
    Pop-Location
}

$sources = @(Get-ChildItem -LiteralPath (Join-Path $source 'server/src/main/java'),$generatedRoot -Recurse -File -Filter '*.java')
$sourceList = Join-Path $work.FullName 'sources.txt'
$sources.ForEach({ '"' + $_.FullName.Replace('\','/') + '"' }) | Set-Content -Encoding utf8NoBOM $sourceList
& $javac '-encoding' 'UTF-8' '-bootclasspath' $androidJar '-classpath' $lambdaStubs '-d' $classes.FullName '-source' '8' '-target' '8' "@$sourceList"
if ($LASTEXITCODE) { throw 'Compilation Java du serveur impossible.' }

$bytecode = Join-Path $work.FullName 'bytecode.jar'
$server = Join-Path $work.FullName 'scrcpy-server.zip'
[IO.Compression.ZipFile]::CreateFromDirectory($classes.FullName, $bytecode)
& $java '-cp' $d8 'com.android.tools.r8.D8' '--lib' $androidJar '--min-api' '23' '--output' $server $bytecode
if ($LASTEXITCODE) { throw 'Creation du DEX du serveur impossible.' }

Copy-Item -LiteralPath $server -Destination (Join-Path $root 'assets/android/scrcpy-server') -Force
Get-FileHash -Algorithm SHA256 -LiteralPath (Join-Path $root 'assets/android/scrcpy-server')
