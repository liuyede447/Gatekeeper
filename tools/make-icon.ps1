# Builds every icon from assets\art\watcher.png ("小小科技守望者"):
#   assets\gatekeeper.ico   exe icon, 16-256 px
#   assets\gatekeeper.png   256 px preview
#   assets\icon64.rgba      raw RGBA for the window icon
#   assets\logo128.png      sidebar logo
# The source tile has a ragged fringe, so the tile is re-cut with a clean rounded mask.
# Sizes up to 48 px (and the sidebar logo) use a head-and-goggles crop; the full figure turns to mush that small.
Add-Type -AssemblyName System.Drawing
$root = Split-Path $PSScriptRoot -Parent
$src = [Drawing.Bitmap]::FromFile((Join-Path $root 'assets\art\watcher.png'))
$bg = [Drawing.Color]::FromArgb(255, 142, 149, 218)
$full = [Drawing.RectangleF]::new(46, 38, 1146, 1146)   # whole figure, inside the clean part of the tile
$head = [Drawing.RectangleF]::new(300, 40, 600, 600)    # antennae, goggles, face

function New-RoundedPath([float]$x, [float]$y, [float]$w, [float]$r) {
    $p = [Drawing.Drawing2D.GraphicsPath]::new(); $d = 2 * $r
    $p.AddArc($x, $y, $d, $d, 180, 90); $p.AddArc($x + $w - $d, $y, $d, $d, 270, 90)
    $p.AddArc($x + $w - $d, $y + $w - $d, $d, $d, 0, 90); $p.AddArc($x, $y + $w - $d, $d, $d, 90, 90)
    $p.CloseFigure(); $p
}

function New-Icon([int]$s, [Drawing.RectangleF]$crop) {
    # Scale the crop first at high quality, then mask it, so the edge stays anti-aliased.
    $scaled = [Drawing.Bitmap]::new($s, $s)
    $g = [Drawing.Graphics]::FromImage($scaled)
    $g.InterpolationMode = 'HighQualityBicubic'; $g.PixelOffsetMode = 'HighQuality'; $g.Clear($bg)
    $g.DrawImage($src, [Drawing.RectangleF]::new(0, 0, $s, $s), $crop, [Drawing.GraphicsUnit]::Pixel); $g.Dispose()
    $out = [Drawing.Bitmap]::new($s, $s, [Drawing.Imaging.PixelFormat]::Format32bppArgb)
    $g = [Drawing.Graphics]::FromImage($out)
    $g.SmoothingMode = 'AntiAlias'; $g.PixelOffsetMode = 'HighQuality'; $g.Clear([Drawing.Color]::Transparent)
    $inset = [Math]::Max(0.5, $s / 64.0)
    $g.FillPath([Drawing.TextureBrush]::new($scaled), (New-RoundedPath $inset $inset ($s - 2 * $inset) (($s - 2 * $inset) * 0.23)))
    $g.Dispose(); $scaled.Dispose(); $out
}
function Get-Crop([int]$s) { if ($s -le 48) { $head } else { $full } }

$sizes = 16, 20, 24, 32, 40, 48, 64, 128, 256
$pngs = foreach ($s in $sizes) {
    $b = New-Icon $s (Get-Crop $s)
    $ms = [IO.MemoryStream]::new(); $b.Save($ms, [Drawing.Imaging.ImageFormat]::Png)
    if ($s -eq 256) { $b.Save((Join-Path $root 'assets\gatekeeper.png'), [Drawing.Imaging.ImageFormat]::Png) }
    $b.Dispose(); , $ms.ToArray()
}
$ms = [IO.MemoryStream]::new(); $w = [IO.BinaryWriter]::new($ms)
$w.Write([uint16]0); $w.Write([uint16]1); $w.Write([uint16]$sizes.Count)
$offset = 6 + 16 * $sizes.Count
for ($i = 0; $i -lt $sizes.Count; $i++) {
    $s = $sizes[$i]; $len = $pngs[$i].Length
    $w.Write([byte]($s % 256)); $w.Write([byte]($s % 256)); $w.Write([byte]0); $w.Write([byte]0)
    $w.Write([uint16]1); $w.Write([uint16]32); $w.Write([uint32]$len); $w.Write([uint32]$offset); $offset += $len
}
foreach ($p in $pngs) { $w.Write($p) }
[IO.File]::WriteAllBytes((Join-Path $root 'assets\gatekeeper.ico'), $ms.ToArray())

$logo = New-Icon 128 $head
$logo.Save((Join-Path $root 'assets\logo128.png'), [Drawing.Imaging.ImageFormat]::Png); $logo.Dispose()

$b = New-Icon 64 $full
$raw = New-Object byte[] (64 * 64 * 4)
for ($y = 0; $y -lt 64; $y++) { for ($x = 0; $x -lt 64; $x++) {
    $px = $b.GetPixel($x, $y); $i = ($y * 64 + $x) * 4
    $raw[$i] = $px.R; $raw[$i + 1] = $px.G; $raw[$i + 2] = $px.B; $raw[$i + 3] = $px.A } }
[IO.File]::WriteAllBytes((Join-Path $root 'assets\icon64.rgba'), $raw); $b.Dispose()
$src.Dispose()
'OK'
