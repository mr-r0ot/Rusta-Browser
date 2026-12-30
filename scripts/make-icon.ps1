param(
  [string]$Root = (Split-Path -Parent $PSScriptRoot)
)
Add-Type -AssemblyName System.Drawing

function New-RoundedRectPath([float]$x, [float]$y, [float]$w, [float]$h, [float]$r) {
  $p = [System.Drawing.Drawing2D.GraphicsPath]::new()
  $d = $r * 2
  $p.AddArc($x, $y, $d, $d, 180, 90)
  $p.AddArc(($x + $w - $d), $y, $d, $d, 270, 90)
  $p.AddArc(($x + $w - $d), ($y + $h - $d), $d, $d, 0, 90)
  $p.AddArc($x, ($y + $h - $d), $d, $d, 90, 90)
  $p.CloseFigure()
  return $p
}

function Draw-Icon([int]$Size) {
  $bmp = [System.Drawing.Bitmap]::new($Size, $Size, [System.Drawing.Imaging.PixelFormat]::Format32bppArgb)
  $g = [System.Drawing.Graphics]::FromImage($bmp)
  $g.SmoothingMode = [System.Drawing.Drawing2D.SmoothingMode]::AntiAlias
  $g.InterpolationMode = [System.Drawing.Drawing2D.InterpolationMode]::HighQualityBicubic
  $g.PixelOffsetMode = [System.Drawing.Drawing2D.PixelOffsetMode]::HighQuality
  $g.TextRenderingHint = [System.Drawing.Text.TextRenderingHint]::AntiAliasGridFit
  $g.Clear([System.Drawing.Color]::Transparent)
  $k = [double]$Size / 1024.0
  $tile = New-RoundedRectPath ([float](64 * $k)) ([float](56 * $k)) ([float](896 * $k)) ([float](896 * $k)) ([float](218 * $k))
  $rect = [System.Drawing.RectangleF]::new([float](64 * $k), [float](56 * $k), [float](896 * $k), [float](896 * $k))
  $c1 = [System.Drawing.Color]::FromArgb(255, 246, 163, 124)
  $c2 = [System.Drawing.Color]::FromArgb(255, 168, 63, 37)
  $brush = [System.Drawing.Drawing2D.LinearGradientBrush]::new($rect, $c1, $c2, [float]45.0)
  $g.FillPath($brush, $tile)

  if ($Size -ge 32) {
    $pen = [System.Drawing.Pen]::new([System.Drawing.Color]::FromArgb(120, 255, 244, 232), [float][Math]::Max(1.2, 15 * $k))
    $g.DrawEllipse($pen, [float](640 * $k), [float](214 * $k), [float](240 * $k), [float](110 * $k))
    $dot = [System.Drawing.SolidBrush]::new([System.Drawing.Color]::FromArgb(255, 255, 244, 232))
    $g.FillEllipse($dot, [float](846 * $k), [float](198 * $k), [float](44 * $k), [float](44 * $k))
  }

  $fontSize = [float](590 * $k)
  $font = [System.Drawing.Font]::new('Segoe UI', $fontSize, [System.Drawing.FontStyle]::Bold, [System.Drawing.GraphicsUnit]::Pixel)
  $fmt = [System.Drawing.StringFormat]::new()
  $fmt.Alignment = [System.Drawing.StringAlignment]::Center
  $fmt.LineAlignment = [System.Drawing.StringAlignment]::Center
  $cream = [System.Drawing.SolidBrush]::new([System.Drawing.Color]::FromArgb(255, 255, 246, 236))
  $textRect = [System.Drawing.RectangleF]::new([float](-20 * $k), [float](-6 * $k), [float](1064 * $k), [float](1024 * $k))
  $g.DrawString('R', $font, $cream, $textRect, $fmt)

  if ($Size -ge 48) {
    $bar1 = [System.Drawing.SolidBrush]::new([System.Drawing.Color]::FromArgb(225, 255, 244, 232))
    $bar2 = [System.Drawing.SolidBrush]::new([System.Drawing.Color]::FromArgb(140, 255, 244, 232))
    $b1 = New-RoundedRectPath ([float](680 * $k)) ([float](700 * $k)) ([float](162 * $k)) ([float](32 * $k)) ([float](16 * $k))
    $b2 = New-RoundedRectPath ([float](680 * $k)) ([float](754 * $k)) ([float](110 * $k)) ([float](32 * $k)) ([float](16 * $k))
    $g.FillPath($bar1, $b1)
    $g.FillPath($bar2, $b2)
  }

  $g.Dispose()
  return $bmp
}

$assets = Join-Path $Root 'assets'
$icons = Join-Path $assets 'icons'
New-Item -ItemType Directory -Force -Path $icons | Out-Null

$sizes = @(16, 20, 24, 32, 40, 48, 64, 128, 256)
$frames = @{}
foreach ($s in $sizes) {
  $bmp = Draw-Icon $s
  $ms = [System.IO.MemoryStream]::new()
  $bmp.Save($ms, [System.Drawing.Imaging.ImageFormat]::Png)
  $frames[$s] = $ms.ToArray()
  $ms.Dispose()
  $bmp.Save((Join-Path $icons ("rusta-{0}.png" -f $s)), [System.Drawing.Imaging.ImageFormat]::Png)
  $bmp.Dispose()
}
$big = Draw-Icon 1024
$big.Save((Join-Path $assets 'logo.png'), [System.Drawing.Imaging.ImageFormat]::Png)
$big.Dispose()

$ms = [System.IO.MemoryStream]::new()
$bw = [System.IO.BinaryWriter]::new($ms)
$bw.Write([UInt16]0)
$bw.Write([UInt16]1)
$bw.Write([UInt16]$sizes.Count)
$offset = 6 + (16 * $sizes.Count)
foreach ($s in $sizes) {
  $data = $frames[$s]
  $dim = if ($s -ge 256) { 0 } else { $s }
  $bw.Write([byte]$dim)
  $bw.Write([byte]$dim)
  $bw.Write([byte]0)
  $bw.Write([byte]0)
  $bw.Write([UInt16]1)
  $bw.Write([UInt16]32)
  $bw.Write([UInt32]$data.Length)
  $bw.Write([UInt32]$offset)
  $offset += $data.Length
}
foreach ($s in $sizes) { $bw.Write($frames[$s]) }
$bw.Flush()
[System.IO.File]::WriteAllBytes((Join-Path $assets 'rusta.ico'), $ms.ToArray())
$bw.Dispose(); $ms.Dispose()
Write-Output ("logo.png + rusta.ico generated ({0} bytes)" -f (Get-Item (Join-Path $assets 'rusta.ico')).Length)
