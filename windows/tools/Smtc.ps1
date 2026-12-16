# Helpers to read the system media sessions (GSMTC) from Windows PowerShell 5.1. Dot-source this file.
Add-Type -AssemblyName System.Runtime.WindowsRuntime
[void][Windows.Media.Control.GlobalSystemMediaTransportControlsSessionManager, Windows.Media.Control, ContentType = WindowsRuntime]
$script:AsTask = ([System.WindowsRuntimeSystemExtensions].GetMethods() | Where-Object {
  $_.Name -eq 'AsTask' -and $_.GetParameters().Count -eq 1 -and $_.GetParameters()[0].ParameterType.Name -eq 'IAsyncOperation`1' })[0]
function Await($op, [Type]$type) {
  $t = $script:AsTask.MakeGenericMethod($type).Invoke($null, @($op)); [void]$t.Wait(5000); $t.Result
}
function Get-Sessions {
  $mgr = Await ([Windows.Media.Control.GlobalSystemMediaTransportControlsSessionManager]::RequestAsync()) ([Windows.Media.Control.GlobalSystemMediaTransportControlsSessionManager])
  $mgr.GetSessions()
}
# Snapshot of one session: app id, title, playback status and the enabled controls.
function Describe-Session($s) {
  $props = Await ($s.TryGetMediaPropertiesAsync()) ([Windows.Media.Control.GlobalSystemMediaTransportControlsSessionMediaProperties])
  $pb = $s.GetPlaybackInfo(); $tl = $s.GetTimelineProperties()
  [pscustomobject]@{
    App = $s.SourceAppUserModelId; Title = $props.Title; Status = [string]$pb.PlaybackStatus
    Play = $pb.Controls.IsPlayEnabled; Pause = $pb.Controls.IsPauseEnabled
    Next = $pb.Controls.IsNextEnabled; Previous = $pb.Controls.IsPreviousEnabled
    Position = $tl.Position.TotalSeconds; End = $tl.EndTime.TotalSeconds; Session = $s
  }
}
function Find-Session([string]$title) {
  foreach ($s in Get-Sessions) { $d = Describe-Session $s; if ($d.Title -eq $title) { return $d } }
  $null
}
