# Generates the placeholder application icon (windows\assets\lanterna.ico): a small lantern glowing on a dark tile.
# The icon will be replaced by the final artwork later; run this script only to regenerate the placeholder.
param([string]$Out = "$PSScriptRoot\..\assets\lanterna.ico")
Add-Type -AssemblyName System.Drawing
$sizes = 16, 24, 32, 48, 64, 128, 256

function New-LanternBitmap([int]$n) {
  # Draw once at 512 px and downscale: gives clean small sizes without hand-tuning.
  $big = 512
  $bmp = New-Object System.Drawing.Bitmap $big, $big, ([System.Drawing.Imaging.PixelFormat]::Format32bppArgb)
  $g = [System.Drawing.Graphics]::FromImage($bmp)
  $g.SmoothingMode = 'AntiAlias'; $g.Clear([System.Drawing.Color]::Transparent)
  # dark rounded tile
  $tile = New-Object System.Drawing.Drawing2D.GraphicsPath
  $r = 110; $m = 12; $d = 2 * $r
  $tile.AddArc($m, $m, $d, $d, 180, 90); $tile.AddArc($big - $m - $d, $m, $d, $d, 270, 90)
  $tile.AddArc($big - $m - $d, $big - $m - $d, $d, $d, 0, 90); $tile.AddArc($m, $big - $m - $d, $d, $d, 90, 90); $tile.CloseFigure()
  $bg = New-Object System.Drawing.Drawing2D.LinearGradientBrush ([System.Drawing.Point]::new(0, 0)), ([System.Drawing.Point]::new(0, $big)), ([System.Drawing.Color]::FromArgb(255, 30, 25, 22)), ([System.Drawing.Color]::FromArgb(255, 12, 10, 9))
  $g.FillPath($bg, $tile)
  # warm glow
  $glow = New-Object System.Drawing.Drawing2D.GraphicsPath; $glow.AddEllipse(46, 70, 420, 420)
  $pg = New-Object System.Drawing.Drawing2D.PathGradientBrush $glow
  $pg.CenterColor = [System.Drawing.Color]::FromArgb(235, 255, 190, 90)
  $pg.SurroundColors = @([System.Drawing.Color]::FromArgb(0, 255, 140, 40))
  $pg.CenterPoint = [System.Drawing.PointF]::new(256, 290)
  $g.SetClip($tile); $g.FillPath($pg, $glow); $g.ResetClip()
  # lantern: handle, caps, glass body, flame
  $warm = New-Object System.Drawing.Pen ([System.Drawing.Color]::FromArgb(255, 255, 214, 140)), 14
  $warm.StartCap = 'Round'; $warm.EndCap = 'Round'
  $g.DrawArc($warm, 206, 96, 100, 90, 180, 180)
  $cap = New-Object System.Drawing.SolidBrush ([System.Drawing.Color]::FromArgb(255, 255, 226, 170))
  $g.FillRectangle($cap, 186, 168, 140, 28); $g.FillRectangle($cap, 186, 392, 140, 28)
  $body = New-Object System.Drawing.Drawing2D.GraphicsPath
  $body.AddPolygon(@([System.Drawing.Point]::new(198, 196), [System.Drawing.Point]::new(314, 196), [System.Drawing.Point]::new(334, 392), [System.Drawing.Point]::new(178, 392)))
  $glass = New-Object System.Drawing.Drawing2D.LinearGradientBrush ([System.Drawing.Point]::new(0, 196)), ([System.Drawing.Point]::new(0, 392)), ([System.Drawing.Color]::FromArgb(255, 255, 233, 170)), ([System.Drawing.Color]::FromArgb(255, 255, 160, 60))
  $g.FillPath($glass, $body)
  $flame = New-Object System.Drawing.SolidBrush ([System.Drawing.Color]::FromArgb(255, 255, 252, 235))
  $g.FillEllipse($flame, 226, 262, 60, 96)
  $g.Dispose()
  $out = New-Object System.Drawing.Bitmap $n, $n, ([System.Drawing.Imaging.PixelFormat]::Format32bppArgb)
  $g2 = [System.Drawing.Graphics]::FromImage($out)
  $g2.InterpolationMode = 'HighQualityBicubic'; $g2.PixelOffsetMode = 'HighQuality'; $g2.SmoothingMode = 'HighQuality'
  $g2.DrawImage($bmp, 0, 0, $n, $n); $g2.Dispose(); $bmp.Dispose()
  $out
}

$pngs = foreach ($n in $sizes) {
  $b = New-LanternBitmap $n
  $ms = New-Object System.IO.MemoryStream; $b.Save($ms, [System.Drawing.Imaging.ImageFormat]::Png); $b.Dispose()
  , @{ Size = $n; Bytes = $ms.ToArray() }
}
New-Item -ItemType Directory -Force (Split-Path $Out) | Out-Null
$fs = [System.IO.File]::Create($Out); $bw = New-Object System.IO.BinaryWriter $fs
$bw.Write([uint16]0); $bw.Write([uint16]1); $bw.Write([uint16]$sizes.Count)
$offset = 6 + 16 * $sizes.Count
foreach ($p in $pngs) {
  $dim = if ($p.Size -ge 256) { 0 } else { $p.Size }
  $bw.Write([byte]$dim); $bw.Write([byte]$dim); $bw.Write([byte]0); $bw.Write([byte]0)
  $bw.Write([uint16]1); $bw.Write([uint16]32); $bw.Write([uint32]$p.Bytes.Length); $bw.Write([uint32]$offset)
  $offset += $p.Bytes.Length
}
foreach ($p in $pngs) { $bw.Write($p.Bytes) }
$bw.Close(); $fs.Close()
"wrote $Out ($((Get-Item $Out).Length) bytes)"
