# UI Automation helpers for the check scripts.
# Dot-source this file:  . "$PSScriptRoot\Uia.ps1"
# It loads the UI Automation assemblies and defines $UIA and $Scope as shorthands for the two classes the scripts use.
Add-Type -AssemblyName UIAutomationClient, UIAutomationTypes
$UIA = [System.Windows.Automation.AutomationElement]; $Scope = [System.Windows.Automation.TreeScope]

# The first descendant of $Root whose AutomationId is $AutomationId, or $null.
function Find-UiaDescendant($Root, [string]$AutomationId) {
  $c = New-Object System.Windows.Automation.PropertyCondition ($UIA::AutomationIdProperty), $AutomationId
  $Root.FindFirst($Scope::Descendants, $c)
}

# The scripts' short name for it.
function Child($root, [string]$id) { Find-UiaDescendant $root $id }
