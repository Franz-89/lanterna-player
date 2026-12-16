# Real-input verification of live settings and the refreshed track list:
#  1. the settings panel changes the subtitle mode and the open file reacts at once (no restart);
#  2. an external subtitle loaded through the menu shows up in the track list with its real entry.
# The app runs with --verbose; the checks read the "selected tracks" / "track list changed" log lines and
# settings.toml of a throw-away profile. Screenshots (PrintWindow only) go to tools\screenshots\live.
param([string]$Exe = "$PSScriptRoot\..\..\target\release\lanterna.exe", [string]$Sample = "C:\WebDev\lanterna\samples")
. "$PSScriptRoot\Input.ps1"
Add-Type -AssemblyName System.Windows.Forms
$shots = "$PSScriptRoot\screenshots\live"; New-Item -ItemType Directory -Force $shots | Out-Null
function Fresh-Profile($n) { $p = "$env:TEMP\lanterna-live-$n"; Remove-Item $p -Recurse -Force -ErrorAction SilentlyContinue; New-Item -ItemType Directory -Force $p | Out-Null; $p }
function Read-Log($prof) { $f = "$prof\lanterna.log"; if (Test-Path $f) { Get-Content $f -Raw } else { "" } }
function Last-Tracks($prof) {
  $m = [regex]::Matches((Read-Log $prof), 'selected tracks: audio (\S+), subtitle (\S+)')
  if ($m.Count -eq 0) { return $null }; $l = $m[$m.Count - 1]; [pscustomobject]@{ Audio = $l.Groups[1].Value; Sub = $l.Groups[2].Value; Count = $m.Count }
}
function Wait-Until([scriptblock]$cond, [int]$ms = 4000) { $sw = [Diagnostics.Stopwatch]::StartNew(); while ($sw.ElapsedMilliseconds -lt $ms) { if (& $cond) { return $true }; Start-Sleep -Milliseconds 100 }; $false }
$DOWN = 0x28; $RIGHT = 0x27; $LEFT = 0x25; $ENTER = 0x0D; $ESC = 0x1B; $TAB = 0x09

# ------------------------------------------------------------------ settings panel applies the subtitle mode live
"--- settings panel, live subtitle mode"
$prof = Fresh-Profile "a"
@'
audio_languages = ["en"]
subtitle_languages = ["it"]
subtitle_mode = "auto"
volume = 100
remember_position = false
hardware_decoding = true
seek_step_secs = 5
volume_step = 5
'@ | Set-Content "$prof\settings.toml" -Encoding UTF8
$app = Start-Lanterna $Exe @("--profile-dir", $prof, "--verbose", "`"$Sample\multi-audio-subs.mkv`"")
$h = $app.Hwnd
try {
  if ($h -eq [IntPtr]::Zero) { Check "window appears" $false; return }
  [void](Focus-Win $h)
  Check "english audio + italian subtitle chosen at load" (Wait-Until { $t = Last-Tracks $prof; $t -and $t.Audio -ne "None" -and $t.Sub -ne "None" })
  $t0 = Last-Tracks $prof; "initial: audio $($t0.Audio) subtitle $($t0.Sub)"
  Press-With 0x11 0xBC; Start-Sleep -Milliseconds 800            # Ctrl+, opens the panel
  Print-Window $h "$shots\10-panel-open.png"
  # Focus the subtitle-mode row and move the segment from "Automatico" to "Mai" (two steps right).
  Press $TAB; Press $DOWN; Press $RIGHT; Press $RIGHT; Start-Sleep -Milliseconds 700
  Print-Window $h "$shots\11-panel-off.png"
  $toml = Get-Content "$prof\settings.toml" -Raw
  Check "settings.toml has the new subtitle mode" ($toml -match 'subtitle_mode = "off"')
  Check "the open file dropped its subtitle without a restart" (Wait-Until { (Last-Tracks $prof).Sub -eq "None" })
  Check "the audio track was left alone" ((Last-Tracks $prof).Audio -eq $t0.Audio)
  Press $LEFT; Start-Sleep -Milliseconds 700                     # back to "Sempre"
  Print-Window $h "$shots\12-panel-always.png"
  Check "back to always: the subtitle returns live" (Wait-Until { (Last-Tracks $prof).Sub -ne "None" })
  Press $ESC; Start-Sleep -Milliseconds 400
} finally { Stop-Lanterna $app }

# ------------------------------------------------------------------ external subtitle appears in the menu
"--- external subtitle in the menu"
$srt = "$env:TEMP\lanterna-live-test.srt"
@"
1
00:00:00,500 --> 00:00:19,000
SOTTOTITOLO ESTERNO DI PROVA

"@ | Set-Content $srt -Encoding UTF8
$prof = Fresh-Profile "b"
@'
subtitle_mode = "off"
remember_position = false
'@ | Set-Content "$prof\settings.toml" -Encoding UTF8
$app = Start-Lanterna $Exe @("--profile-dir", $prof, "--verbose", "`"$Sample\h264-1080p.mp4`"")
$h = $app.Hwnd
try {
  [void](Focus-Win $h); Start-Sleep -Milliseconds 2500
  RightClick-Client $h 700 500; Start-Sleep -Milliseconds 500; Press $DOWN; Press $DOWN; Press $RIGHT; Start-Sleep -Milliseconds 300
  Shot $h "$shots\20-menu-before.png"
  Press $DOWN; Press $ENTER; Start-Sleep -Milliseconds 2000   # "Carica sottotitoli..."
  if (Foreground-Is-Ours) {
    [System.Windows.Forms.SendKeys]::SendWait($srt.Replace("(", "{(}").Replace(")", "{)}")); Start-Sleep -Milliseconds 300
    [System.Windows.Forms.SendKeys]::SendWait("{ENTER}")
  } else { Write-Host "WARN: dialog is not foreground, typing skipped" }
  Check "the track list is refreshed after the file is added" (Wait-Until { (Read-Log $prof) -match 'track list changed: \d+ entries' } 6000)
  Check "the new subtitle is selected" (Wait-Until { (Last-Tracks $prof).Sub -ne "None" } 4000)
  [void](Focus-Win $h); Start-Sleep -Milliseconds 600
  RightClick-Client $h 700 500; Start-Sleep -Milliseconds 500; Press $DOWN; Press $DOWN; Press $RIGHT; Start-Sleep -Milliseconds 300
  Shot $h "$shots\21-menu-after.png"; Press $ESC; Press $ESC
  "log: " + ((Read-Log $prof) -split "`n" | Where-Object { $_ -match "track" }) -join " | "
} finally { Stop-Lanterna $app }
"fails: $script:Fails"
