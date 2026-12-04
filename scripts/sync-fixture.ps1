param([Parameter(Mandatory)][string]$MediaPath,[Parameter(Mandatory)][string]$WindowTitle)
$ErrorActionPreference = 'Stop'
Add-Type -AssemblyName PresentationFramework
$window = [Windows.Window]::new()
$window.Title = $WindowTitle
$window.WindowStyle = 'None'
$window.ResizeMode = 'NoResize'
$window.Width = 960
$window.Height = 540
$window.Background = [Windows.Media.Brushes]::Black
$player = [Windows.Controls.MediaElement]::new()
$player.LoadedBehavior = 'Manual'
$player.UnloadedBehavior = 'Close'
$player.Stretch = 'Fill'
$player.Volume = 0.6
$window.Content = $player
$player.Add_MediaEnded({ $player.Position = [TimeSpan]::Zero; $player.Play() })
$player.Add_MediaFailed({ $window.Close() })
$window.Add_ContentRendered({ $player.Source = [Uri]::new($MediaPath); $player.Play() })
$window.Add_Closed({ $player.Close() })
[void]$window.ShowDialog()
