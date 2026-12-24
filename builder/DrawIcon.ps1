param([Parameter(Mandatory)][string]$IconPath,[Parameter(Mandatory)][string]$PngPath)
$ErrorActionPreference='Stop'
Add-Type -AssemblyName System.Drawing
$stream=[IO.MemoryStream]::new()
$writer=[IO.BinaryWriter]::new($stream)
$sizes=@(16,24,32,48,64,128,256)
$writer.Write([uint16]0)
$writer.Write([uint16]1)
$writer.Write([uint16]$sizes.Count)
$offset=6+16*$sizes.Count
foreach($size in $sizes){
    $img=[Drawing.Bitmap]::new($size,$size)
    $g=[Drawing.Graphics]::FromImage($img)
    $g.ScaleTransform($size/256.0,$size/256.0)
    $g.SmoothingMode=[Drawing.Drawing2D.SmoothingMode]::AntiAlias
    $ink=[Drawing.SolidBrush]::new([Drawing.Color]::FromArgb(15,45,57))
    $mint=[Drawing.SolidBrush]::new([Drawing.Color]::FromArgb(82,229,190))
    $g.FillEllipse($ink,2,2,252,252)
    $g.FillRectangle($mint,53,64,63,128)
    $g.FillRectangle([Drawing.Brushes]::White,133,64,70,128)
    foreach ($y in 90,116,142) { $g.FillRectangle($ink,65,$y,39,10) }
    $g.Dispose()
    $ink.Dispose()
    $mint.Dispose()
    $buffer=[IO.MemoryStream]::new()
    $img.Save($buffer,[Drawing.Imaging.ImageFormat]::Png)
    $img.Dispose()
    $bytes=$buffer.ToArray()
    $buffer.Dispose()
    if ($size -eq 256) { [IO.File]::WriteAllBytes($pngPath,$bytes) }
    $writer.Write([byte]($size%256))
    $writer.Write([byte]($size%256))
    $writer.Write([uint16]0)
    $writer.Write([uint16]1)
    $writer.Write([uint16]32)
    $writer.Write([int]$bytes.Length)
    $writer.Write([int]$offset)
    $pos=$stream.Position
    $stream.Position=$offset
    $writer.Write($bytes)
    $offset+=$bytes.Length
    $stream.Position=$pos
}
[IO.File]::WriteAllBytes($iconPath,$stream.ToArray())
$writer.Dispose()
$stream.Dispose()
