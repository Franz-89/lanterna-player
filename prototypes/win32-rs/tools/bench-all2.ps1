$root = "$env:LOCALAPPDATA\Lanterna\shader-cache"
foreach ($f in "C:\WebDev\lanterna\samples\h264-1080p.mp4", "C:\WebDev\lanterna\samples\hevc10-hdr10-2160p.mp4") {
  Remove-Item -Recurse -Force $root -ErrorAction SilentlyContinue
  & "$PSScriptRoot\bench.ps1" -File $f -Label "b default cache (cold 1st)"
  "  cache files: $(@(Get-ChildItem $root -File).Count)"
  & "$PSScriptRoot\bench.ps1" -File $f -Label "a no cache" -Opts "gpu-shader-cache=no"
  & "$PSScriptRoot\bench.ps1" -File $f -Label "c vo=gpu (no cache)" -Opts "vo=gpu"
  & "$PSScriptRoot\bench.ps1" -File $f -Label "c vo=gpu + cache" -Opts "vo=gpu","gpu-shader-cache-dir=$root\gpu"
  & "$PSScriptRoot\bench.ps1" -File $f -Label "d hwdec=d3d11va +cache" -Opts "hwdec=d3d11va"
  & "$PSScriptRoot\bench.ps1" -File $f -Label "d d3d11-flip=no +cache" -Opts "d3d11-flip=no"
}
