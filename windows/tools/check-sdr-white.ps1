# SDR white check: compares the brightness of an SDR BT.709 test video (four gray bars) played by Lanterna with an ordinary
# SDR window (DWM-composed) painted with the same gray levels, using DXGI Desktop Duplication in linear scRGB (1.0 = 80 nits).
# -Hdr on|off  sets Windows HDR for the run (initial state restored in finally and verified). Needs an HDR-capable display for "on".
# -MpvOpt "key=value",...  extra mpv options passed to Lanterna. -Video  path to the test video (4 bars 100/75/50/25 percent
# gray, H.264 8-bit limited range, bt709 tags; default %TEMP%\sdr-patches.mp4).
param(
  [ValidateSet("on", "off")][string]$Hdr = "on",
  [string]$Video = "",
  [string[]]$MpvOpt = @(),
  [string]$Exe = "$PSScriptRoot\..\..\target\release\lanterna.exe",
  [string]$OutPng = (Join-Path $env:TEMP "sdr-white.png")
)
$ErrorActionPreference = "Stop"
$Exe = (Resolve-Path $Exe).Path
if (-not $Video) {
  $Video = Join-Path $env:TEMP "sdr-patches.mp4"
  if (-not (Test-Path $Video)) {   # four 480x1080 bars, RGB 255/191/128/64 -> limited-range BT.709 YUV
    $bars = "color=c=0xFFFFFF:s=480x1080:r=30:d=10[a];color=c=0xBFBFBF:s=480x1080:r=30:d=10[b];" +
            "color=c=0x808080:s=480x1080:r=30:d=10[c];color=c=0x404040:s=480x1080:r=30:d=10[d];" +
            "[a][b][c][d]hstack=inputs=4,scale=out_color_matrix=bt709:out_range=tv,format=yuv420p," +
            "setparams=range=tv:color_primaries=bt709:color_trc=bt709:colorspace=bt709"
    & ffmpeg -hide_banner -loglevel error -y -f lavfi -i $bars -c:v libx264 -crf 1 $Video
    if ($LASTEXITCODE -ne 0) { throw "ffmpeg could not create $Video" }
  }
}
$Video = (Resolve-Path $Video).Path
$bin = "$PSScriptRoot\bin"; New-Item -ItemType Directory -Force $bin | Out-Null
$csc = "C:\Windows\Microsoft.NET\Framework64\v4.0.30319\csc.exe"
$toggle = "$bin\HdrToggle.exe"; $cap = "$bin\HdrCapture.exe"
if (-not (Test-Path $toggle) -or (Get-Item $toggle).LastWriteTime -lt (Get-Item "$PSScriptRoot\harness\HdrToggle.cs").LastWriteTime) {
  & $csc -nologo -target:exe -out:$toggle "$PSScriptRoot\harness\HdrToggle.cs"
}
if (-not (Test-Path $cap) -or (Get-Item $cap).LastWriteTime -lt (Get-Item "$PSScriptRoot\harness\HdrCapture.cs").LastWriteTime) {
  & $csc -nologo -target:exe -r:System.Windows.Forms.dll -r:System.Drawing.dll -out:$cap "$PSScriptRoot\harness\HdrCapture.cs"
}
function Hdr-State { $o = & $toggle status; ($o | Select-String '^HDR=(\w+)').Matches[0].Groups[1].Value }

$initial = Hdr-State
Write-Host "initial HDR state: $initial"
if ($initial -eq "unsupported") { Write-Host "display does not support HDR"; exit 1 }

$started = New-Object System.Collections.Generic.List[int]
$prof = $null
try {
  & $toggle $Hdr | Out-Host
  Start-Sleep 3
  Write-Host "HDR now: $(Hdr-State)"
  $prof = Join-Path $env:TEMP "lanterna-sdrwhite-profile-$PID"
  $a = @("--profile-dir", "`"$prof`"", "--mpv-opt", "loop-file=inf")
  foreach ($o in $MpvOpt) { $a += @("--mpv-opt", "`"$o`"") }
  $a += "`"$Video`""
  $p = Start-Process $Exe -ArgumentList $a -PassThru
  $started.Add($p.Id)
  Start-Sleep 3
  $null = & $cap place $p.Id 20 20 960 540
  $c = (& $cap client $p.Id).Trim().Split(' ') | ForEach-Object { [int]$_ }
  Write-Host "Lanterna client rect: $($c -join " ")"
  $refW = 640; $refH = 360; $rx = $c[0] + $c[2] + 40; $ry = $c[1]
  $r = Start-Process $cap -ArgumentList @("ref", $rx, $ry, $refW, $refH, 25) -WindowStyle Hidden -PassThru
  $started.Add($r.Id)
  Start-Sleep 1
  & $cap hidecursor
  Start-Sleep 5   # let the control bar fade and the video settle
  # Video area: 16:9 fitted into the client rect; patch = 60x60 around each bar center at 40% height
  $vw = [math]::Min($c[2], [int]($c[3] * 16 / 9)); $vh = [int]($vw * 9 / 16)
  $vx = $c[0] + [int](($c[2] - $vw) / 2); $vy = $c[1] + [int](($c[3] - $vh) / 2)
  $rects = @()
  foreach ($i in 0..3) { $rects += "{0},{1},60,60" -f ($vx + [int]($vw * (2 * $i + 1) / 8) - 30), ($vy + [int]($vh * 0.4) - 30) }
  foreach ($i in 0..3) { $rects += "{0},{1},60,60" -f ($rx + [int]($refW * (2 * $i + 1) / 8) - 30), ($ry + [int]($refH * 0.4) - 30) }
  $sx = $c[0]; $sy = $c[1]; $sw = ($rx + $refW) - $sx; $sh = [math]::Max($c[3], $refH)
  $out = & $cap capture $OutPng "$sx,$sy,$sw,$sh" @rects
  $out | Out-Host
  $nits = @{}
  foreach ($l in $out) { if ($l -match '^RECT (\d) R=\S+ G=\S+ B=\S+ Y=([\d.,-]+)') { $nits[[int]$Matches[1]] = [double]($Matches[2] -replace ',', '.') } }
  $white = ($out | Select-String 'SDRWHITE_NITS=([\d.,]+)').Matches[0].Groups[1].Value
  Write-Host ""
  Write-Host "HDR=$Hdr  Windows SDR white level = $white nits   mpv opts: $($MpvOpt -join ' ')"
  Write-Host "patch   Lanterna(nits)  reference(nits)  diff%"
  $names = "100%", "75%", "50%", "25%"
  foreach ($i in 0..3) {
    $l = $nits[$i]; $rf = $nits[$i + 4]
    Write-Host ("{0,-6} {1,14:F1} {2,16:F1} {3,7:F1}" -f $names[$i], $l, $rf, (100 * ($l - $rf) / [math]::Max($rf, 0.001)))
  }
  Write-Host "preview: $OutPng"
} finally {
  foreach ($id in $started) { Stop-Process -Id $id -Force -ErrorAction SilentlyContinue }   # only PIDs this script started
  Start-Sleep -Milliseconds 500
  if ($prof) { Remove-Item $prof -Recurse -Force -ErrorAction SilentlyContinue }
  $want = if ($initial -eq "on") { "on" } else { "off" }
  & $toggle $want | Out-Host
  $final = Hdr-State
  Write-Host "HDR restored to initial state ($initial): $(if ($final -eq $initial) { 'PASS' } else { 'FAIL' })"
}
