# Which files of the installer carry a code signature, shared by build.ps1 and sign-release.ps1.
# Dot-source this file:  . "$PSScriptRoot\Signing.ps1"

# Full paths of every Windows program and library (PE file) under $Folder. They are recognised by
# their first two bytes ("MZ"), not by name, so a new file of any extension is signed too.
function Get-PeFile([string]$Folder) {
    foreach ($file in Get-ChildItem -LiteralPath $Folder -Recurse -File -Force) {
        $stream = [System.IO.File]::OpenRead($file.FullName)
        try { $isPe = $stream.ReadByte() -eq 0x4D -and $stream.ReadByte() -eq 0x5A } finally { $stream.Dispose() }
        if ($isPe) { $file.FullName }
    }
}
