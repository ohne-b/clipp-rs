# Regenerate the installer artwork with Windows PowerShell.
$ErrorActionPreference = 'Stop'
Add-Type -AssemblyName System.Drawing
$logo = [Drawing.Image]::FromFile((Join-Path $PSScriptRoot '../../../assets/clipp.png'))
try {
    function Write-BrandBitmap($Name, $Width, $Height, $LogoSize, $Background) {
        $bitmap = [Drawing.Bitmap]::new($Width, $Height, [Drawing.Imaging.PixelFormat]::Format24bppRgb)
        try {
            $graphics = [Drawing.Graphics]::FromImage($bitmap)
            try {
                $graphics.Clear([Drawing.ColorTranslator]::FromHtml($Background))
                $graphics.InterpolationMode = [Drawing.Drawing2D.InterpolationMode]::HighQualityBicubic
                $graphics.PixelOffsetMode = [Drawing.Drawing2D.PixelOffsetMode]::HighQuality
                $graphics.DrawImage($logo, [int](($Width - $LogoSize) / 2), [int](($Height - $LogoSize) / 2), $LogoSize, $LogoSize)
            } finally { $graphics.Dispose() }
            $bitmap.Save((Join-Path $PSScriptRoot $Name), [Drawing.Imaging.ImageFormat]::Bmp)
        } finally { $bitmap.Dispose() }
    }

    # Match the Crosshair RS desktop wizard artwork at twice its nominal size.
    Write-BrandBitmap 'sidebar.bmp' 328 628 192 '#f1f2f3'
    Write-BrandBitmap 'header.bmp' 300 114 68 '#ffffff'
} finally { $logo.Dispose() }
