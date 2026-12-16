$root = "$env:LOCALAPPDATA\Lanterna\shader-cache"
$files = "C:\WebDev\lanterna\samples\h264-1080p.mp4", "C:\WebDev\lanterna\samples\hevc10-hdr10-2160p.mp4"
foreach ($f in $files) {
  & "$PSScriptRoot\bench.ps1" -File $f -Label "a baseline"
  Remove-Item -Recurse -Force "$root\next" -ErrorAction SilentlyContinue
  & "$PSScriptRoot\bench.ps1" -File $f -Label "b cache(next) cold->warm" -Opts "gpu-shader-cache-dir=$root\next"
  & "$PSScriptRoot\bench.ps1" -File $f -Label "b2 cache(next) warm" -Opts "gpu-shader-cache-dir=$root\next" -Runs 6
  & "$PSScriptRoot\bench.ps1" -File $f -Label "c vo=gpu" -Opts "vo=gpu"
  Remove-Item -Recurse -Force "$root\gpu" -ErrorAction SilentlyContinue
  & "$PSScriptRoot\bench.ps1" -File $f -Label "c2 vo=gpu +cache cold" -Opts "vo=gpu","gpu-shader-cache-dir=$root\gpu"
  & "$PSScriptRoot\bench.ps1" -File $f -Label "c3 vo=gpu +cache warm" -Opts "vo=gpu","gpu-shader-cache-dir=$root\gpu"
  & "$PSScriptRoot\bench.ps1" -File $f -Label "d1 hwdec=d3d11va" -Opts "hwdec=d3d11va"
  & "$PSScriptRoot\bench.ps1" -File $f -Label "d2 d3d11-flip=no" -Opts "d3d11-flip=no"
  & "$PSScriptRoot\bench.ps1" -File $f -Label "d3 hwdec=no" -Opts "hwdec=no"
  & "$PSScriptRoot\bench.ps1" -File $f -Label "d4 video-sync=display-resample" -Opts "video-sync=display-resample"
}
"files in cache:"; Get-ChildItem -Recurse $root -File | Measure-Object | % { $_.Count }; Get-ChildItem $root -Recurse -File | Select -First 3 FullName,Length | Format-Table -Auto | Out-String
