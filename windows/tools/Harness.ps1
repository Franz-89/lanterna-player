# Helpers for the check scripts that drive the compiled C# harnesses in tools\harness.
# Dot-source this file:  . "$PSScriptRoot\Harness.ps1"

$HarnessCsc = "C:\Windows\Microsoft.NET\Framework64\v4.0.30319\csc.exe"

# Compiles $Source to $Output with the .NET Framework compiler unless $Output is newer than the source.
# $Target is exe or library; $References are assembly names such as System.Drawing.dll.
function Build-CSharpHarness([string]$Source, [string]$Output, [string]$Target = "exe", [string[]]$References = @()) {
  if (-not (Test-Path $Output) -or (Get-Item $Output).LastWriteTime -lt (Get-Item $Source).LastWriteTime) {
    $refs = $References | ForEach-Object { "-r:$_" }
    & $HarnessCsc -nologo "-target:$Target" "-out:$Output" @refs $Source
  }
}

# The HDR state ("on", "off", "mixed" or "unsupported") reported by HdrToggle.exe.
function Get-HdrState([string]$ToggleExe) {
  $o = & $ToggleExe status
  ($o | Select-String '^HDR=(\w+)').Matches[0].Groups[1].Value
}

# Puts HDR back to $Initial ("mixed" counts as off) and returns the state it ends in.
function Restore-HdrState([string]$ToggleExe, [string]$Initial) {
  $want = if ($Initial -eq "on") { "on" } else { "off" }
  & $ToggleExe $want | Out-Host
  Get-HdrState $ToggleExe
}
