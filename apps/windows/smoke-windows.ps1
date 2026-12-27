param(
    [Parameter(Mandatory = $true)][string]$Exe,
    [string]$OutDir = "artifacts/smoke",
    [int]$StartupTimeoutSec = 60,
    [int]$StateTimeoutSec = 45
)

$ErrorActionPreference = "Stop"
$script:Proc = $null
$script:Root = $null
$script:LogPath = $null

function Write-Log([string]$message) {
    $line = "[{0:HH:mm:ss}] {1}" -f (Get-Date), $message
    Write-Host $line
    if ($script:LogPath) { Add-Content -Path $script:LogPath -Value $line -Encoding UTF8 }
}

Add-Type -AssemblyName System.Drawing
Add-Type -AssemblyName UIAutomationClient
Add-Type -AssemblyName UIAutomationTypes

Add-Type -TypeDefinition @"
using System;
using System.Runtime.InteropServices;
using System.Text;
public static class SmokeNative
{
    [StructLayout(LayoutKind.Sequential)]
    public struct RECT { public int Left; public int Top; public int Right; public int Bottom; }
    [DllImport("user32.dll")] public static extern bool SetForegroundWindow(IntPtr hWnd);
    [DllImport("user32.dll")] public static extern bool ShowWindow(IntPtr hWnd, int nCmdShow);
    [DllImport("user32.dll")] public static extern bool GetWindowRect(IntPtr hWnd, out RECT rect);
    [DllImport("user32.dll", CharSet = CharSet.Unicode)] public static extern int GetWindowText(IntPtr hWnd, StringBuilder text, int maxCount);
}
"@

function Get-WindowTitle([IntPtr]$hwnd) {
    $sb = New-Object System.Text.StringBuilder 512
    [void][SmokeNative]::GetWindowText($hwnd, $sb, $sb.Capacity)
    return $sb.ToString()
}

function Save-Screenshot([IntPtr]$hwnd, [string]$path) {
    $bmp = $null
    $g = $null
    try {
        [void][SmokeNative]::ShowWindow($hwnd, 3)
        [void][SmokeNative]::SetForegroundWindow($hwnd)
        Start-Sleep -Milliseconds 900
        $rect = New-Object SmokeNative+RECT
        [void][SmokeNative]::GetWindowRect($hwnd, [ref]$rect)
        $w = $rect.Right - $rect.Left
        $h = $rect.Bottom - $rect.Top
        if ($w -le 0 -or $h -le 0) { Write-Log "screenshot skipped: empty window rect"; return $false }
        $bmp = New-Object System.Drawing.Bitmap($w, $h)
        $g = [System.Drawing.Graphics]::FromImage($bmp)
        $g.CopyFromScreen($rect.Left, $rect.Top, 0, 0, (New-Object System.Drawing.Size($w, $h)), [System.Drawing.CopyPixelOperation]::SourceCopy)
        $bmp.Save($path, [System.Drawing.Imaging.ImageFormat]::Png)
        Write-Log ("screenshot saved: {0} ({1}x{2}, origin {3},{4})" -f (Split-Path $path -Leaf), $w, $h, $rect.Left, $rect.Top)
        return $true
    } catch {
        Write-Log ("screenshot failed: " + $_.Exception.Message)
        return $false
    } finally {
        if ($g -ne $null) { $g.Dispose() }
        if ($bmp -ne $null) { $bmp.Dispose() }
    }
}

function Wait-ForWindow([System.Diagnostics.Process]$proc, [int]$seconds) {
    $deadline = (Get-Date).AddSeconds($seconds)
    while ((Get-Date) -lt $deadline) {
        if ($proc.HasExited) { throw ("app exited early with code " + $proc.ExitCode) }
        $proc.Refresh()
        if ($proc.MainWindowHandle -ne [IntPtr]::Zero) { return $proc.MainWindowHandle }
        try {
            $cond = New-Object System.Windows.Automation.PropertyCondition([System.Windows.Automation.AutomationElement]::ProcessIdProperty, $proc.Id)
            $win = [System.Windows.Automation.AutomationElement]::RootElement.FindFirst([System.Windows.Automation.TreeScope]::Children, $cond)
            if ($win -ne $null) {
                $h = $win.Current.NativeWindowHandle
                if ($h -ne 0) { return [IntPtr]$h }
            }
        } catch { }
        Start-Sleep -Milliseconds 400
    }
    return [IntPtr]::Zero
}

function Find-ById([System.Windows.Automation.AutomationElement]$root, [string]$id) {
    if ($root -eq $null) { return $null }
    $cond = New-Object System.Windows.Automation.PropertyCondition([System.Windows.Automation.AutomationElement]::AutomationIdProperty, $id)
    return $root.FindFirst([System.Windows.Automation.TreeScope]::Descendants, $cond)
}

function Wait-ForId([System.Windows.Automation.AutomationElement]$root, [string]$id, [int]$seconds) {
    $deadline = (Get-Date).AddSeconds($seconds)
    while ((Get-Date) -lt $deadline) {
        $el = Find-ById $root $id
        if ($el -ne $null) { return $el }
        Start-Sleep -Milliseconds 300
    }
    return $null
}

function Wait-ForButton([System.Windows.Automation.AutomationElement]$root, [string]$id, [string]$expectedName, [int]$seconds) {
    $deadline = (Get-Date).AddSeconds($seconds)
    while ((Get-Date) -lt $deadline) {
        $el = Find-ById $root $id
        if ($el -ne $null -and $el.Current.IsEnabled -and $el.Current.Name -eq $expectedName) { return $el }
        Start-Sleep -Milliseconds 300
    }
    return $null
}

function Wait-ForStatus([System.Windows.Automation.AutomationElement]$root, [string]$expected, [int]$seconds) {
    $deadline = (Get-Date).AddSeconds($seconds)
    $last = "<not found>"
    while ((Get-Date) -lt $deadline) {
        $el = Find-ById $root "StatusBadge"
        if ($el -ne $null) {
            $last = $el.Current.Name
            if ($last -eq $expected) { return $true }
        }
        Start-Sleep -Milliseconds 300
    }
    Write-Log ("status wait timed out; expected '{0}', last '{1}'" -f $expected, $last)
    return $false
}

function Invoke-Element([System.Windows.Automation.AutomationElement]$el) {
    $pattern = $el.GetCurrentPattern([System.Windows.Automation.InvokePattern]::Pattern)
    $pattern.Invoke()
}

function Select-NavItem([System.Windows.Automation.AutomationElement]$root, [string]$id) {
    $el = Find-ById $root $id
    if ($el -eq $null) { return $false }
    try {
        $pattern = $el.GetCurrentPattern([System.Windows.Automation.SelectionItemPattern]::Pattern)
        $pattern.Select()
        return $true
    } catch { }
    try {
        $pattern = $el.GetCurrentPattern([System.Windows.Automation.InvokePattern]::Pattern)
        $pattern.Invoke()
        return $true
    } catch { }
    return $false
}

function Dump-UiTree([System.Windows.Automation.AutomationElement]$root) {
    try {
        $all = $root.FindAll([System.Windows.Automation.TreeScope]::Descendants, [System.Windows.Automation.Condition]::TrueCondition)
        $lines = @()
        foreach ($item in $all) {
            $id = $item.Current.AutomationId
            $name = $item.Current.Name
            $type = $item.Current.ControlType.ProgrammaticName
            if ($id -or $name) {
                $lines += ("{0} | id={1} | name={2} | enabled={3}" -f $type, $id, $name, $item.Current.IsEnabled)
            }
        }
        $lines | Set-Content -Path (Join-Path $OutDir "uia-tree.txt") -Encoding UTF8
        Write-Log ("UIA tree dumped: {0} elements" -f $all.Count)
    } catch {
        Write-Log ("UIA dump failed: " + $_.Exception.Message)
    }
}

$exitCode = 1
try {
    $exePath = (Resolve-Path -LiteralPath $Exe).Path
    $exeDir = Split-Path $exePath
    New-Item -ItemType Directory -Force -Path $OutDir | Out-Null
    $OutDir = (Resolve-Path $OutDir).Path
    $script:LogPath = Join-Path $OutDir "smoke.log"
    if (Test-Path $script:LogPath) { Remove-Item $script:LogPath -Force }
    Write-Log ("exe: " + $exePath)
    Write-Log ("working dir: " + $exeDir)
    Write-Log ("DOTNET_ROOT: " + $env:DOTNET_ROOT)
    if (-not (Test-Path (Join-Path $exeDir "yike2api.dll"))) { Write-Log "WARN: yike2api.dll is not next to the exe" }
    $env:YIKE2API_SMOKE = "1"
    $env:YIKE2API_LOG_DIR = $OutDir
    $psi = New-Object System.Diagnostics.ProcessStartInfo
    $psi.FileName = $exePath
    $psi.WorkingDirectory = $exeDir
    $psi.UseShellExecute = $false
    $script:Proc = [System.Diagnostics.Process]::Start($psi)
    Write-Log ("started pid=" + $script:Proc.Id)
    $hwnd = Wait-ForWindow $script:Proc $StartupTimeoutSec
    if ($hwnd -eq [IntPtr]::Zero) { throw ("main window did not appear within " + $StartupTimeoutSec + "s") }
    Write-Log ("main window hwnd=" + $hwnd + " title='" + (Get-WindowTitle $hwnd) + "'")
    Start-Sleep -Seconds 2
    [void](Save-Screenshot $hwnd (Join-Path $OutDir "01-home.png"))
    $win = [System.Windows.Automation.AutomationElement]::FromHandle($hwnd)
    $script:Root = $win
    $button = Wait-ForId $win "PrimaryActionButton" 20
    if ($button -eq $null) { throw "PrimaryActionButton not found in UIA tree" }
    $buttonName = $button.Current.Name
    Write-Log ("primary button initial name='" + $buttonName + "' enabled=" + $button.Current.IsEnabled)
    if ($buttonName -ne "启动网关") { throw ("unexpected initial button name: " + $buttonName) }
    Invoke-Element $button
    Write-Log "invoked start gateway"
    if (-not (Wait-ForStatus $win "运行中" $StateTimeoutSec)) { throw "gateway did not reach 运行中 after clicking start" }
    Write-Log "gateway state = 运行中"
    $stopButton = Wait-ForButton $win "PrimaryActionButton" "停止网关" 15
    if ($stopButton -eq $null) { throw "button did not switch to 停止网关" }
    Start-Sleep -Milliseconds 600
    [void](Save-Screenshot $hwnd (Join-Path $OutDir "02-running.png"))
    Invoke-Element $stopButton
    Write-Log "invoked stop gateway"
    if (-not (Wait-ForStatus $win "未运行" $StateTimeoutSec)) { throw "gateway did not return to 未运行 after clicking stop" }
    $startButton = Wait-ForButton $win "PrimaryActionButton" "启动网关" 15
    if ($startButton -eq $null) { throw "button did not switch back to 启动网关" }
    Start-Sleep -Milliseconds 600
    [void](Save-Screenshot $hwnd (Join-Path $OutDir "03-stopped.png"))
    Write-Log "start/stop smoke passed"
    $pages = @(
        @{ Id = "NavModels"; Name = "04-models.png" },
        @{ Id = "NavAccounts"; Name = "05-accounts.png" },
        @{ Id = "NavSettings"; Name = "06-settings.png" },
        @{ Id = "NavOverview"; Name = "07-home-again.png" }
    )
    foreach ($page in $pages) {
        if (Select-NavItem $win $page.Id) {
            Start-Sleep -Milliseconds 1400
            [void](Save-Screenshot $hwnd (Join-Path $OutDir $page.Name))
            Write-Log ("navigated " + $page.Id)
        } else {
            Write-Log ("WARN: could not navigate via " + $page.Id)
        }
    }
    Write-Log "SMOKE PASSED"
    $exitCode = 0
} catch {
    Write-Log ("SMOKE FAILED: " + $_.Exception.Message)
    $exitCode = 1
    try {
        $since = (Get-Date).AddMinutes(-5)
        $ev = Get-WinEvent -FilterHashtable @{ LogName = 'Application'; StartTime = $since } -ErrorAction Stop | Where-Object { $_.ProviderName -match 'Application Error|\.NET Runtime|Windows Error Reporting' } | Select-Object -First 8
        $ev | ForEach-Object { ("[{0}] {1} ({2})`n{3}`n" -f $_.TimeCreated, $_.ProviderName, $_.Id, $_.Message) } | Set-Content -Path (Join-Path $OutDir "eventlog.txt") -Encoding UTF8
        Write-Log ("event log entries saved: " + @($ev).Count)
    } catch { Write-Log ("event log dump failed: " + $_.Exception.Message) }
    if ($script:Root -ne $null) { Dump-UiTree $script:Root }
    if ($script:Proc -ne $null -and -not $script:Proc.HasExited) {
        $script:Proc.Refresh()
        if ($script:Proc.MainWindowHandle -ne [IntPtr]::Zero) {
            [void](Save-Screenshot $script:Proc.MainWindowHandle (Join-Path $OutDir "99-failure.png"))
        }
    }
} finally {
    if ($script:Proc -ne $null -and -not $script:Proc.HasExited) {
        try { $script:Proc.Kill() } catch { }
    }
}
exit $exitCode
