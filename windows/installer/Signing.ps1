# Checks on the programs of the installer (which carry a code signature, which need a library that
# Windows does not have), shared by build.ps1 and sign-release.ps1.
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

# Stops when one of $Paths needs the Visual C++ runtime. It is not part of Windows: on a PC without it
# the program shows a system error and never starts, so a silent installation waits for ever.
# The names are looked for in the whole file, which also finds libraries loaded on demand.
function Assert-NoVisualCppRuntime([string[]]$Paths) {
    foreach ($path in $Paths) {
        $text = [System.Text.Encoding]::GetEncoding(28591).GetString([System.IO.File]::ReadAllBytes($path))
        $found = [regex]::Match($text, '(?i)(vcruntime|msvcp|concrt|vcomp)\d+\w*\.dll')
        if ($found.Success) { throw "$path needs $($found.Value), which is not part of Windows (see .cargo\config.toml)" }
    }
}
