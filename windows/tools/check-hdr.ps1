# HDR output check: turns Windows HDR (advanced color) on, plays an HDR10 and an SDR sample for a few seconds each with
# verbose mpv logging, then restores the INITIAL HDR state in a finally block and verifies it. Needs an HDR-capable display.
# Logs land in $LogDir (mpv's own log: swapchain format, color space, tone mapping). PASS/FAIL per check.
# Extra cases with target-colorspace-hint: -Hint yes,auto  (each value is run on both samples).
param(
  [string]$Exe = "$PSScriptRoot\..\..\target\release\lanterna.exe",
  [int]$PlaySeconds = 8,
  [string[]]$Hint = @(),
  [string]$LogDir = (Join-Path $env:TEMP "lanterna-hdr-logs")
)
$Exe = (Resolve-Path $Exe).Path
$samples = (Resolve-Path "$PSScriptRoot\..\..\samples").Path
$bin = "$PSScriptRoot\bin"; New-Item -ItemType Directory -Force $bin | Out-Null
$toggle = "$bin\HdrToggle.exe"
$src = "$PSScriptRoot\harness\HdrToggle.cs"
if (-not (Test-Path $toggle) -or (Get-Item $toggle).LastWriteTime -lt (Get-Item $src).LastWriteTime) {
  & C:\Windows\Microsoft.NET\Framework64\v4.0.30319\csc.exe -nologo -target:exe -out:$toggle $src
}
New-Item -ItemType Directory -Force $LogDir | Out-Null
$script:Fails = 0
function Check($name, $ok) { if ($ok) { "PASS $name" } else { "FAIL $name"; $script:Fails++ } }
function Hdr-State { $o = & $toggle status; ($o | Select-String '^HDR=(\w+)').Matches[0].Groups[1].Value }

$initial = Hdr-State
Write-Host "initial HDR state: $initial"
if ($initial -eq "unsupported") { Check "display supports advanced color" $false; exit 1 }

$cases = @()
foreach ($s in @("hevc10-hdr10-2160p.mp4", "h264-1080p.mp4")) { $cases += [pscustomobject]@{ Sample = $s; Hint = "" } }
foreach ($h in $Hint) { foreach ($s in @("hevc10-hdr10-2160p.mp4", "h264-1080p.mp4")) { $cases += [pscustomobject]@{ Sample = $s; Hint = $h } } }

$started = New-Object System.Collections.Generic.List[int]
try {
  & $toggle on | Out-Host
  Check "HDR turned on" ((Hdr-State) -eq "on")
  Start-Sleep 3
  $n = 0
  foreach ($c in $cases) {
    $n++
    $tag = "{0}-{1}-hint{2}" -f $n, ($c.Sample -replace '\..*$', ''), $(if ($c.Hint) { $c.Hint } else { "none" })
    $prof = Join-Path $env:TEMP "lanterna-hdr-profile-$PID-$n"
    $mpvLog = Join-Path $LogDir "$tag.mpv.log"
    Remove-Item $mpvLog -ErrorAction SilentlyContinue
    $a = @("--verbose", "--profile-dir", "`"$prof`"", "--mpv-opt", "log-file=`"$mpvLog`"", "--mpv-opt", "msg-level=all=v")
    if ($c.Hint) { $a += @("--mpv-opt", "target-colorspace-hint=$($c.Hint)") }
    $a += "`"$samples\$($c.Sample)`""
    $p = Start-Process $Exe -ArgumentList $a -PassThru
    $started.Add($p.Id)
    Start-Sleep -Seconds $PlaySeconds
    Check "$tag : still running after $PlaySeconds s" (-not $p.HasExited)
    if (-not $p.HasExited) { Stop-Process -Id $p.Id -Force }
    Start-Sleep -Milliseconds 500
    Copy-Item "$prof\lanterna.log" (Join-Path $LogDir "$tag.app.log") -ErrorAction SilentlyContinue
    Remove-Item $prof -Recurse -Force -ErrorAction SilentlyContinue
    Check "$tag : mpv log written" ((Test-Path $mpvLog) -and (Get-Item $mpvLog).Length -gt 0)
  }
} finally {
  foreach ($id in $started) { Stop-Process -Id $id -Force -ErrorAction SilentlyContinue }   # only PIDs this script started
  $want = if ($initial -eq "on") { "on" } else { "off" }
  & $toggle $want | Out-Host
  $final = Hdr-State
  Check "HDR restored to initial state ($initial)" ($final -eq $initial)
}
"logs: $LogDir"
"failures: $script:Fails"
