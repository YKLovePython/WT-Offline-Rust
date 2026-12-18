<#
  Build wto_ws.dll (x64), the network hook library the patched aces.exe loads.

    powershell -NoProfile -ExecutionPolicy Bypass -File native\wto-net\build.ps1 [-Out <folder>]

  Output: <Out>\wto_ws.dll (default build\native).

  The library is the upstream native hook (AGPL-3.0-or-later) built with the C compiler
  available on the machine: Visual Studio (x64, static CRT /MT) when present, otherwise an
  x86_64-w64-mingw32 gcc from PATH or from the repository's .tools\mingw. MinHook comes from
  native\third_party\minhook (BSD-2).
#>
param([string]$Out = (Join-Path $PSScriptRoot '..\..\build\native'))

$ErrorActionPreference = 'Stop'

$src = Join-Path $PSScriptRoot 'src'
$mh = Join-Path $PSScriptRoot '..\third_party\minhook'
$repo = Join-Path $PSScriptRoot '..\..'
$Out = [IO.Path]::GetFullPath($Out)

$sources = @(
  "$src\dll_main.c", "$src\hook_config.c", "$src\redirect_rules.c", "$src\resolver_hooks.c", "$src\connection_hooks.c",
  "$src\local_mp_core.c", "$src\local_mp_values.c", "$src\local_mp_players.c", "$src\local_mp_loadout.c",
  "$src\local_mp_kills.c", "$src\local_mp_events.c", "$src\local_mp_awards.c", "$src\local_mp_actions.c",
  "$src\local_mp_scores.c", "$src\local_mp_nuke.c", "$src\local_mp_support.c", "$src\local_mp_damage_notifications.c",
  "$mh\src\buffer.c", "$mh\src\hook.c", "$mh\src\trampoline.c", "$mh\src\hde\hde32.c", "$mh\src\hde\hde64.c"
)
$msvcIncludes = @("/I$src", "/I$mh\include", "/I$mh\src", "/I$mh\src\hde")
$gccIncludes = @("-I$src", "-I$mh\include", "-I$mh\src", "-I$mh\src\hde")

New-Item -ItemType Directory -Force $Out | Out-Null
$obj = Join-Path $Out 'obj'
Remove-Item -Recurse -Force $obj -ErrorAction SilentlyContinue
New-Item -ItemType Directory -Force $obj | Out-Null
$dll = Join-Path $Out 'wto_ws.dll'

function Build-WithMsvc {
  $vswhere = Join-Path ${env:ProgramFiles(x86)} 'Microsoft Visual Studio\Installer\vswhere.exe'
  if (-not (Test-Path $vswhere)) { return $false }
  $vs = & $vswhere -latest -products * -requires Microsoft.VisualStudio.Component.VC.Tools.x86.x64 -property installationPath
  if (-not $vs) { return $false }
  $vcvars = Join-Path $vs 'VC\Auxiliary\Build\vcvars64.bat'
  if (-not (Test-Path $vcvars)) { return $false }
  $cmd = Join-Path $obj 'build.cmd'
  $lines = @('@echo off', "call `"$vcvars`" >nul") 
  $objs = @()
  foreach ($source in $sources) {
    $object = Join-Path $obj ([IO.Path]::GetFileNameWithoutExtension($source) + '.obj')
    $objs += $object
    $lines += "cl /nologo /O2 /MT /c $($msvcIncludes -join ' ') `"$source`" /Fo`"$object`" || exit /b 1"
  }
  $objArgs = ($objs | ForEach-Object { '"' + $_ + '"' }) -join ' '
  $lines += 'link /nologo /DLL /DEF:"' + "$src\wto_ws.def" + '" ' + $objArgs + ' ws2_32.lib /OUT:"' + $dll + '" /IMPLIB:"' + "$obj\wto_ws.lib" + '" || exit /b 1'
  Set-Content -Path $cmd -Value ($lines -join "`r`n") -Encoding ASCII
  & cmd.exe /c "`"$cmd`""
  return ($LASTEXITCODE -eq 0 -and (Test-Path $dll))
}

function Build-WithGcc {
  $candidates = @('gcc.exe')
  $local = Join-Path $repo '.tools\mingw\mingw64\bin'
  if (Test-Path (Join-Path $local 'gcc.exe')) { $candidates = @((Join-Path $local 'gcc.exe')) + $candidates }
  $gcc = $null
  foreach ($candidate in $candidates) {
    $found = Get-Command $candidate -ErrorAction SilentlyContinue
    if ($found) { $gcc = $found.Source; break }
  }
  if (-not $gcc) { return $false }
  $gccDir = Split-Path -Parent $gcc
  $env:PATH = "$gccDir;$env:PATH"
  $objs = @()
  $log = Join-Path $obj 'compile.log'
  foreach ($source in $sources) {
    $object = Join-Path $obj ([IO.Path]::GetFileNameWithoutExtension($source) + '.o')
    $objs += $object
    & $gcc -c -O2 -w @gccIncludes $source -o $object 2>> $log
    if ($LASTEXITCODE -ne 0) {
      Get-Content $log -ErrorAction SilentlyContinue | Write-Host
      return $false
    }
  }
  & $gcc -shared -static -static-libgcc -o $dll @objs (Join-Path $src 'wto_ws.def') -lws2_32 2>> $log
  if ($LASTEXITCODE -ne 0) {
    Get-Content $log -ErrorAction SilentlyContinue | Write-Host
    return $false
  }
  return ($true)
}

if (-not (Build-WithMsvc)) {
  Remove-Item -Force $dll -ErrorAction SilentlyContinue
  if (-not (Build-WithGcc)) {
    throw 'no x64 C compiler found (need Visual Studio C++ tools or MinGW-w64 gcc)'
  }
}

$info = Get-Item $dll
Write-Host "built $($info.FullName) ($($info.Length) bytes)"
