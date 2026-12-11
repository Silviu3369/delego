# The clean-machine workflow's hands (M7 T7.14): drives Delego's real window through UI
# Automation and the native dialogs through their own Win32 messages, as tests/integration does
# (the same approach and the same messages; see that file's `press`, `fill`, `select_tab`,
# `choose_in_file_dialog` and CONFIRMATION_SCRIPT for why each is done this way). Nothing here
# types into whatever window is in front: every action names the desktop's process and the
# window it acts in.
# Dot-source it: . "$PSScriptRoot\ui.ps1"

Add-Type -AssemblyName UIAutomationClient, UIAutomationTypes
if (-not ("CleanMachine.Win" -as [type])) {
    Add-Type -TypeDefinition @'
using System;
using System.Text;
using System.Runtime.InteropServices;
namespace CleanMachine {
public static class Win {
  public delegate bool EnumProc(IntPtr hwnd, IntPtr lParam);
  [DllImport("user32.dll")] public static extern bool EnumWindows(EnumProc proc, IntPtr lParam);
  [DllImport("user32.dll")] public static extern bool EnumChildWindows(IntPtr parent, EnumProc proc, IntPtr lParam);
  [DllImport("user32.dll")] public static extern uint GetWindowThreadProcessId(IntPtr hwnd, out uint pid);
  [DllImport("user32.dll", CharSet = CharSet.Unicode)] public static extern int GetWindowTextW(IntPtr hwnd, StringBuilder text, int max);
  [DllImport("user32.dll", CharSet = CharSet.Unicode)] public static extern int GetClassNameW(IntPtr hwnd, StringBuilder text, int max);
  [DllImport("user32.dll")] public static extern bool IsWindow(IntPtr hwnd);
  [DllImport("user32.dll")] public static extern bool IsWindowVisible(IntPtr hwnd);
  [DllImport("user32.dll")] public static extern IntPtr GetParent(IntPtr hwnd);
  [DllImport("user32.dll")] public static extern IntPtr GetAncestor(IntPtr hwnd, uint flags);
  [DllImport("user32.dll")] public static extern bool PostMessageW(IntPtr hwnd, uint msg, IntPtr w, IntPtr l);
  [DllImport("user32.dll", CharSet = CharSet.Unicode)] public static extern IntPtr SendMessageW(IntPtr hwnd, uint msg, IntPtr w, string l);
  static string ClassOf(IntPtr h) { var c = new StringBuilder(64); GetClassNameW(h, c, 64); return c.ToString(); }
  static string TitleOf(IntPtr h) { var t = new StringBuilder(512); GetWindowTextW(h, t, 512); return t.ToString(); }
  // The top-level window of process `pid` titled `title` (of class `cls` unless it is empty:
  // PowerShell passes $null to a string parameter as ""), or zero.
  public static IntPtr Find(uint pid, string title, string cls) {
    IntPtr found = IntPtr.Zero;
    EnumWindows((h, l) => {
      uint owner; GetWindowThreadProcessId(h, out owner);
      if (owner != pid) { return true; }
      if (TitleOf(h) != title) { return true; }
      if (!string.IsNullOrEmpty(cls) && ClassOf(h) != cls) { return true; }
      found = h; return false;
    }, IntPtr.Zero);
    return found;
  }
  // An open file dialog's file name box: the visible Edit inside a ComboBox.
  public static IntPtr FileNameEdit(IntPtr dialog) {
    IntPtr found = IntPtr.Zero;
    EnumChildWindows(dialog, (h, l) => {
      if (ClassOf(h) == "Edit" && IsWindowVisible(h) && ClassOf(GetParent(h)) == "ComboBox") { found = h; return false; }
      return true;
    }, IntPtr.Zero);
    return found;
  }
  // Every top-level window of `pid`: class, title and whether it is visible, for a failure's message.
  public static string Windows(uint pid) {
    var lines = new StringBuilder();
    EnumWindows((h, l) => {
      uint owner; GetWindowThreadProcessId(h, out owner);
      if (owner == pid) { lines.AppendLine("  window: " + ClassOf(h) + " \"" + TitleOf(h) + "\" visible=" + IsWindowVisible(h)); }
      return true;
    }, IntPtr.Zero);
    return lines.ToString();
  }
}
}
'@
}

$script:UiA = [System.Windows.Automation.AutomationElement]
$script:MainTitle = "Delego"
# The task dialog's button ids, as delego_win::dialog builds them: the approve button is
# CONFIRM_BUTTON (1000) whatever it is labelled, "Not now" is IDCANCEL (2).
$script:ApproveButtonId = 1000

# The desktop's main window: the visible top-level window of the process titled "Delego", found by
# title rather than by .NET's MainWindowHandle, which may take another of the process's windows.
function Get-MainWindow([int]$ProcessId) {
    $handle = [CleanMachine.Win]::Find([uint32]$ProcessId, $script:MainTitle, $null)
    if ($handle -eq [IntPtr]::Zero) { return $null }
    try { return $script:UiA::FromHandle($handle) } catch { return $null }
}

# Every name in the main window's accessibility tree, one per line.
function Get-WindowText([int]$ProcessId) {
    $root = Get-MainWindow $ProcessId
    if (-not $root) { return "" }
    $names = foreach ($element in $root.FindAll([System.Windows.Automation.TreeScope]::Descendants, [System.Windows.Automation.Condition]::TrueCondition)) {
        $name = $element.Current.Name
        if ($name) { $name }
    }
    return ($names -join "`n")
}

# What a failure says: the process, its windows and the main window's text.
function Get-Diagnosis([int]$ProcessId) {
    $process = Get-Process -Id $ProcessId -ErrorAction SilentlyContinue
    if (-not $process) { return "desktop: not running" }
    return "desktop: running, responding=$($process.Responding)`n" + [CleanMachine.Win]::Windows([uint32]$ProcessId) +
        "--- the main window's text ---`n" + (Get-WindowText $ProcessId)
}

# Runs $Act until it returns $true, every half second, for at most $Seconds; then fails with
# the window's state.
function Wait-Until([int]$ProcessId, [string]$What, [scriptblock]$Act, [int]$Seconds = 60) {
    $deadline = (Get-Date).AddSeconds($Seconds)
    while (-not (& $Act)) {
        if ((Get-Date) -gt $deadline) {
            throw "clean-machine: never shown: $What`n$(Get-Diagnosis $ProcessId)"
        }
        Start-Sleep -Milliseconds 500
    }
}

# Waits until every line of $Lines is a name in the main window.
function Wait-Text([int]$ProcessId, [string[]]$Lines, [int]$Seconds = 60) {
    Wait-Until $ProcessId ($Lines -join " | ") {
        $shown = (Get-WindowText $ProcessId) -split "`n"
        foreach ($line in $Lines) { if ($shown -notcontains $line) { return $false } }
        return $true
    } $Seconds
}

# Presses the button named $Button in the window titled $Window: the main window or a native
# confirmation it owns. Page buttons are invoked through UI Automation (Invoke, or
# ExpandCollapse for one that opens a part of the page); a task dialog's buttons offer neither and
# are pressed with TDM_CLICK_BUTTON posted to the dialog. False when the button is not there (yet).
function Invoke-Button([int]$ProcessId, [string]$Window, [string]$Button, [int]$TaskButtonId = 0) {
    $byProcess = New-Object System.Windows.Automation.PropertyCondition($script:UiA::ProcessIdProperty, $ProcessId)
    $named = New-Object System.Windows.Automation.PropertyCondition($script:UiA::NameProperty, $Button)
    $windowNamed = New-Object System.Windows.Automation.AndCondition(
        (New-Object System.Windows.Automation.PropertyCondition($script:UiA::ControlTypeProperty, [System.Windows.Automation.ControlType]::Window)),
        (New-Object System.Windows.Automation.PropertyCondition($script:UiA::NameProperty, $Window)))
    $candidates = @()
    foreach ($top in @($script:UiA::RootElement.FindAll([System.Windows.Automation.TreeScope]::Children, $byProcess))) {
        if ($top.Current.Name -eq $Window) { $candidates += $top }
        $candidates += @($top.FindAll([System.Windows.Automation.TreeScope]::Descendants, $windowNamed))
    }
    foreach ($candidate in $candidates) {
        foreach ($found in @($candidate.FindAll([System.Windows.Automation.TreeScope]::Descendants, $named))) {
            # Only the candidate's own controls: the main window also contains the confirmation.
            $owner = [System.Windows.Automation.TreeWalker]::ControlViewWalker.GetParent($found)
            while ($owner -and $owner.Current.ControlType -ne [System.Windows.Automation.ControlType]::Window) {
                $owner = [System.Windows.Automation.TreeWalker]::ControlViewWalker.GetParent($owner)
            }
            if (-not $owner -or $owner.Current.Name -ne $Window) { continue }
            $invoke = $null
            if ($found.TryGetCurrentPattern([System.Windows.Automation.InvokePattern]::Pattern, [ref]$invoke)) { $invoke.Invoke(); return $true }
            $expand = $null
            if ($found.TryGetCurrentPattern([System.Windows.Automation.ExpandCollapsePattern]::Pattern, [ref]$expand)) {
                if ($expand.Current.ExpandCollapseState -eq [System.Windows.Automation.ExpandCollapseState]::Collapsed) { $expand.Expand() } else { $expand.Collapse() }
                return $true
            }
            $handle = [IntPtr]$found.Current.NativeWindowHandle
            if ($handle -eq [IntPtr]::Zero -or $TaskButtonId -eq 0) { continue }
            $dialog = [CleanMachine.Win]::GetAncestor($handle, 2)
            if ($dialog -eq [IntPtr]::Zero) { continue }
            [void][CleanMachine.Win]::PostMessageW($dialog, 0x0466, [IntPtr]$TaskButtonId, [IntPtr]::Zero)
            return $true
        }
    }
    return $false
}

# Presses $Button in the main window as soon as it is there.
function Press([int]$ProcessId, [string]$Button, [int]$Seconds = 60) {
    Wait-Until $ProcessId "the button `"$Button`"" { Invoke-Button $ProcessId $script:MainTitle $Button } $Seconds
}

# Puts $Text into the main window's field named $Field (UI Automation's Value pattern, which the
# page receives as input). False when the field is not there (yet).
function Set-Field([int]$ProcessId, [string]$Field, [string]$Text) {
    $root = Get-MainWindow $ProcessId
    if (-not $root) { return $false }
    $named = New-Object System.Windows.Automation.PropertyCondition($script:UiA::NameProperty, $Field)
    foreach ($found in @($root.FindAll([System.Windows.Automation.TreeScope]::Descendants, $named))) {
        $value = $null
        if ($found.TryGetCurrentPattern([System.Windows.Automation.ValuePattern]::Pattern, [ref]$value)) {
            $value.SetValue($Text)
            return $true
        }
    }
    return $false
}

function Fill([int]$ProcessId, [string]$Field, [string]$Text) {
    Wait-Until $ProcessId "the field `"$Field`"" { Set-Field $ProcessId $Field $Text }
}

# Selects the tab or radio button named $Name in the main window (SelectionItem pattern).
function Select-Item([int]$ProcessId, [string]$Name) {
    $root = Get-MainWindow $ProcessId
    if (-not $root) { return $false }
    $named = New-Object System.Windows.Automation.PropertyCondition($script:UiA::NameProperty, $Name)
    foreach ($found in @($root.FindAll([System.Windows.Automation.TreeScope]::Descendants, $named))) {
        $item = $null
        if ($found.TryGetCurrentPattern([System.Windows.Automation.SelectionItemPattern]::Pattern, [ref]$item)) {
            $item.Select()
            return $true
        }
    }
    return $false
}

# Opens a place from the rail: presses its button, and again when the place has not opened within
# 5 s (a press made while the window starts can be lost), for at most 60 s. $Opened is the first
# step in the place and must succeed.
function Open-Place([int]$ProcessId, [string]$Button, [scriptblock]$Opened) {
    $deadline = (Get-Date).AddSeconds(60)
    while ($true) {
        Press $ProcessId $Button
        $again = (Get-Date).AddSeconds(5)
        while ((Get-Date) -lt $again) {
            if (& $Opened) { return }
            Start-Sleep -Milliseconds 500
        }
        if ((Get-Date) -gt $deadline) { throw "clean-machine: the place $Button did not open`n$(Get-Diagnosis $ProcessId)" }
    }
}

# In this process's open file dialog titled $Title, puts $Path in its file name box and sends
# the command of its Open button (IDOK); true once the dialog has closed.
function Select-File([int]$ProcessId, [string]$Title, [string]$Path) {
    $dialog = [CleanMachine.Win]::Find([uint32]$ProcessId, $Title, "#32770")
    if ($dialog -eq [IntPtr]::Zero) { return $false }
    $edit = [CleanMachine.Win]::FileNameEdit($dialog)
    if ($edit -eq [IntPtr]::Zero) { return $false }
    [void][CleanMachine.Win]::SendMessageW($edit, 0x000C, [IntPtr]::Zero, $Path)
    [void][CleanMachine.Win]::PostMessageW($dialog, 0x0111, [IntPtr]1, [IntPtr]::Zero)
    $deadline = (Get-Date).AddSeconds(5)
    while ([CleanMachine.Win]::IsWindow($dialog)) {
        if ((Get-Date) -gt $deadline) { return $false }
        Start-Sleep -Milliseconds 100
    }
    return $true
}

# Approves in the native confirmation titled $Title as a person does: ticks its box
# (TDM_CLICK_VERIFICATION), waits until the button $Label is enabled (a second later,
# delego_win::dialog) and presses it.
function Confirm-Natively([int]$ProcessId, [string]$Title, [string]$Label) {
    $script:dialog = [IntPtr]::Zero
    Wait-Until $ProcessId "the native confirmation `"$Title`"" {
        $script:dialog = [CleanMachine.Win]::Find([uint32]$ProcessId, $Title, $null)
        $script:dialog -ne [IntPtr]::Zero
    }
    [void][CleanMachine.Win]::PostMessageW($script:dialog, 0x0471, [IntPtr]1, [IntPtr]::Zero)
    $named = New-Object System.Windows.Automation.PropertyCondition($script:UiA::NameProperty, $Label)
    Wait-Until $ProcessId "the button `"$Label`" enabled" {
        $button = $script:UiA::FromHandle($script:dialog).FindFirst([System.Windows.Automation.TreeScope]::Descendants, $named)
        $button -and $button.Current.IsEnabled
    } 15
    Wait-Until $ProcessId "the button `"$Label`" pressed" { Invoke-Button $ProcessId $Title $Label $script:ApproveButtonId }
}
