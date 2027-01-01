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
Add-Type -AssemblyName System.Windows.Forms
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
        Write-Log ("screenshot saved: {0} ({1}x{2})" -f (Split-Path $path -Leaf), $w, $h)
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

function Find-ByName([System.Windows.Automation.AutomationElement]$root, [string]$name) {
    if ($root -eq $null) { return $null }
    $cond = New-Object System.Windows.Automation.PropertyCondition([System.Windows.Automation.AutomationElement]::NameProperty, $name)
    return $root.FindFirst([System.Windows.Automation.TreeScope]::Descendants, $cond)
}

function Find-Anywhere([string]$id) {
    $cond = Find-ById $script:Root $id
    if ($cond -ne $null) { return $cond }
    $procCond = New-Object System.Windows.Automation.PropertyCondition([System.Windows.Automation.AutomationElement]::ProcessIdProperty, $script:Proc.Id)
    $tops = [System.Windows.Automation.AutomationElement]::RootElement.FindAll([System.Windows.Automation.TreeScope]::Children, $procCond)
    foreach ($top in $tops) {
        $hit = Find-ById $top $id
        if ($hit -ne $null) { return $hit }
    }
    return $null
}

function Find-Name-Anywhere([string]$name) {
    $cond = Find-ByName $script:Root $name
    if ($cond -ne $null) { return $cond }
    $procCond = New-Object System.Windows.Automation.PropertyCondition([System.Windows.Automation.AutomationElement]::ProcessIdProperty, $script:Proc.Id)
    $tops = [System.Windows.Automation.AutomationElement]::RootElement.FindAll([System.Windows.Automation.TreeScope]::Children, $procCond)
    foreach ($top in $tops) {
        $hit = Find-ByName $top $name
        if ($hit -ne $null) { return $hit }
    }
    return $null
}

function Find-ButtonByName-Anywhere([string]$name) {
    $nameCond = New-Object System.Windows.Automation.PropertyCondition([System.Windows.Automation.AutomationElement]::NameProperty, $name)
    $typeCond = New-Object System.Windows.Automation.PropertyCondition([System.Windows.Automation.AutomationElement]::ControlTypeProperty, [System.Windows.Automation.ControlType]::Button)
    $cond = New-Object System.Windows.Automation.AndCondition($nameCond, $typeCond)
    $procCond = New-Object System.Windows.Automation.PropertyCondition([System.Windows.Automation.AutomationElement]::ProcessIdProperty, $script:Proc.Id)
    $tops = [System.Windows.Automation.AutomationElement]::RootElement.FindAll([System.Windows.Automation.TreeScope]::Children, $procCond)
    foreach ($top in $tops) {
        $hit = $top.FindFirst([System.Windows.Automation.TreeScope]::Descendants, $cond)
        if ($hit -ne $null) { return $hit }
    }
    return $null
}

function Find-TextByPrefix-Anywhere([string]$prefix) {
    $procCond = New-Object System.Windows.Automation.PropertyCondition([System.Windows.Automation.AutomationElement]::ProcessIdProperty, $script:Proc.Id)
    $tops = [System.Windows.Automation.AutomationElement]::RootElement.FindAll([System.Windows.Automation.TreeScope]::Children, $procCond)
    foreach ($top in $tops) {
        try {
            $all = $top.FindAll([System.Windows.Automation.TreeScope]::Descendants, [System.Windows.Automation.Condition]::TrueCondition)
            foreach ($item in $all) {
                $nm = $item.Current.Name
                if ($nm -like ($prefix + '*')) { return $nm }
            }
        } catch { }
    }
    return $null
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

function Get-ListenAddresses {
    try {
        return ((Get-NetTCPConnection -LocalPort 8789 -State Listen -ErrorAction Stop | Select-Object -ExpandProperty LocalAddress -Unique) -join ',')
    } catch {
        return ""
    }
}

function Send-Escape {
    try { [System.Windows.Forms.SendKeys]::SendWait("{ESC}") } catch { }
}

function Dump-UiTree([System.Windows.Automation.AutomationElement]$root) {
    try {
        $all = $root.FindAll([System.Windows.Automation.TreeScope]::Descendants, [System.Windows.Automation.Condition]::TrueCondition)
        $lines = @()
        foreach ($item in $all) {
            $id = $item.Current.AutomationId
            $name = $item.Current.Name
            $type = $item.Current.ControlType.ProgrammaticName
            if ($id -or $name) { $lines += ("{0} | id={1} | name={2} | enabled={3}" -f $type, $id, $name, $item.Current.IsEnabled) }
        }
        $lines | Set-Content -Path (Join-Path $OutDir "uia-tree.txt") -Encoding UTF8
        Write-Log ("UIA tree dumped: " + $all.Count + " elements")
    } catch { Write-Log ("UIA dump failed: " + $_.Exception.Message) }
}

function Set-ElementValue([System.Windows.Automation.AutomationElement]$el, [string]$value) {
    $pattern = $el.GetCurrentPattern([System.Windows.Automation.ValuePattern]::Pattern)
    $pattern.SetValue($value)
}

function Start-App([string]$exePath, [string]$exeDir) {
    $psi = New-Object System.Diagnostics.ProcessStartInfo
    $psi.FileName = $exePath
    $psi.WorkingDirectory = $exeDir
    $psi.UseShellExecute = $false
    $script:Proc = [System.Diagnostics.Process]::Start($psi)
    Write-Log ("started pid=" + $script:Proc.Id)
    $hwnd = Wait-ForWindow $script:Proc $StartupTimeoutSec
    if ($hwnd -eq [IntPtr]::Zero) { throw ("main window did not appear within " + $StartupTimeoutSec + "s") }
    $script:Root = [System.Windows.Automation.AutomationElement]::FromHandle($hwnd)
    Write-Log ("main window hwnd=" + $hwnd + " title='" + (Get-WindowTitle $hwnd) + "'")
    return $hwnd
}

function Stop-App {
    if ($script:Proc -ne $null -and -not $script:Proc.HasExited) {
        try { $script:Proc.Kill() } catch { }
        Start-Sleep -Milliseconds 600
    }
}

function Test-GatewayAuth([string]$prefix) {
    $keysFile = Join-Path $env:LOCALAPPDATA 'yike2api\sk-keys.json'
    if (-not (Test-Path $keysFile)) { throw "sk-keys.json was not created: $keysFile" }
    $keys = Get-Content $keysFile -Raw | ConvertFrom-Json
    $testKey = ($keys.keys | Where-Object { $_.enabled } | Select-Object -First 1).key
    if (-not $testKey) { throw "no enabled api key found in $keysFile" }
    $noKeyFile = Join-Path $OutDir ("$prefix-v1-models-no-key.json")
    $withKeyFile = Join-Path $OutDir ("$prefix-v1-models-with-key.json")
    $code1 = & curl.exe -s -o $noKeyFile -w '%{http_code}' 'http://127.0.0.1:8789/v1/models'
    $code2 = & curl.exe -s -o $withKeyFile -w '%{http_code}' -H "Authorization: Bearer $testKey" 'http://127.0.0.1:8789/v1/models'
    $body1 = Get-Content $noKeyFile -Raw -Encoding UTF8
    $body2 = Get-Content $withKeyFile -Raw -Encoding UTF8
    Write-Log ("auth without key: HTTP $code1 body=$body1")
    Write-Log ("auth with generated sk key: HTTP $code2 body=$body2")
    if ($body1 -notmatch 'invalid_api_key') { throw "request without api key was not rejected with invalid_api_key: $body1" }
    if ($body2 -match 'invalid_api_key') { throw "generated sk key was rejected by the gateway: $body2" }
    return $testKey
}

function Test-GatewayKey([string]$key) {
    $file = Join-Path $OutDir "extra-key-models.json"
    $code = & curl.exe -s -o $file -w '%{http_code}' -H "Authorization: Bearer $key" 'http://127.0.0.1:8789/v1/models'
    $body = Get-Content $file -Raw -Encoding UTF8
    Write-Log ("auth with newly created key: HTTP $code body=$body")
    if ($body -match 'invalid_api_key') { throw "newly created sk key was rejected by the gateway: $body" }
}

$exitCode = 1
$exePath = $null
try {
    $exePath = (Resolve-Path -LiteralPath $Exe).Path
    $exeDir = Split-Path $exePath
    New-Item -ItemType Directory -Force -Path $OutDir | Out-Null
    $OutDir = (Resolve-Path $OutDir).Path
    $script:LogPath = Join-Path $OutDir "smoke.log"
    if (Test-Path $script:LogPath) { Remove-Item $script:LogPath -Force }
    Write-Log ("exe: " + $exePath)
    Write-Log ("DOTNET_ROOT: " + $env:DOTNET_ROOT)
    if (-not (Test-Path (Join-Path $exeDir "yike2api.dll"))) { Write-Log "WARN: yike2api.dll is not next to the exe" }
    $env:YIKE2API_SMOKE = "1"
    $env:YIKE2API_LOG_DIR = $OutDir
    $appData = Join-Path $env:LOCALAPPDATA 'yike2api'
    $uiSettings = Join-Path $appData 'ui-settings.json'
    $keysFile = Join-Path $appData 'sk-keys.json'
    if (Test-Path $uiSettings) { Remove-Item -Force $uiSettings }
    if (Test-Path $keysFile) { Remove-Item -Force $keysFile }

    # ---------- run 1: default 127.0.0.1, start/stop, auth, sync, pages ----------
    $hwnd = Start-App $exePath $exeDir
    Start-Sleep -Seconds 2
    [void](Save-Screenshot $hwnd (Join-Path $OutDir "01-home.png"))
    $button = Wait-ForId $script:Root "PrimaryActionButton" 20
    if ($button -eq $null) { throw "PrimaryActionButton not found in UIA tree" }
    if ($button.Current.Name -ne "启动网关") { throw ("unexpected initial button name: " + $button.Current.Name) }
    Invoke-Element $button
    Write-Log "invoked start gateway"
    if (-not (Wait-ForStatus $script:Root "运行中" $StateTimeoutSec)) { throw "gateway did not reach 运行中 after clicking start" }
    Write-Log "gateway state = 运行中"
    Start-Sleep -Milliseconds 600
    [void](Save-Screenshot $hwnd (Join-Path $OutDir "02-running.png"))

    # QR login dialog regression: clicking 获取登录二维码 must not deadlock the UI thread
    $qrTile = Find-ButtonByName-Anywhere "扫码登录"
    if ($qrTile -eq $null) { throw "扫码登录 tile button not found" }
    Invoke-Element $qrTile
    $qrButton = $null
    $deadline = (Get-Date).AddSeconds(20)
    while ((Get-Date) -lt $deadline -and $qrButton -eq $null) {
        $qrButton = Find-ButtonByName-Anywhere "获取登录二维码"
        if ($qrButton -eq $null) { Start-Sleep -Milliseconds 300 }
    }
    if ($qrButton -eq $null) { throw "QR login dialog did not open" }
    Invoke-Element $qrButton
    $qrReady = $false
    $qrFailed = $null
    $deadline = (Get-Date).AddSeconds(45)
    while ((Get-Date) -lt $deadline) {
        $openBtn = Find-Anywhere "OpenWeChatLoginButton"
        if ($openBtn -ne $null -and $openBtn.Current.IsEnabled) { $qrReady = $true; break }
        $qrFailed = Find-TextByPrefix-Anywhere "获取二维码失败"
        if (-not $qrFailed) { $qrFailed = Find-TextByPrefix-Anywhere "二维码生成失败" }
        if (-not $qrFailed) { $qrFailed = Find-TextByPrefix-Anywhere "创建登录会话失败" }
        if ($qrFailed) { break }
        Start-Sleep -Milliseconds 400
    }
    [void](Save-Screenshot $hwnd (Join-Path $OutDir "02b-qr-login.png"))
    if ($qrReady) {
        Write-Log "QR login: QR ready and login link buttons enabled"
    } elseif ($qrFailed) {
        Write-Log ("WARN: QR login upstream failed but UI stayed responsive: " + $qrFailed)
    } else {
        throw "QR login dialog hung after clicking 获取登录二维码"
    }
    $closeQr = Find-ButtonByName-Anywhere "关闭"
    if ($closeQr -ne $null) { Invoke-Element $closeQr } else { Send-Escape }
    Start-Sleep -Milliseconds 900
    Test-GatewayAuth "run1"
    $listen1 = Get-ListenAddresses
    Write-Log "listen addresses (default, expect 127.0.0.1): $listen1"
    if ($listen1 -notmatch '127\.0\.0\.1') { throw "expected 127.0.0.1 listener, got '$listen1'" }

    # Models page + sync button while running
    if (Select-NavItem $script:Root "NavModels") {
        Start-Sleep -Milliseconds 1400
        [void](Save-Screenshot $hwnd (Join-Path $OutDir "03-models.png"))
        $sync = Wait-ForId $script:Root "SyncModelsButton" 10
        if ($sync -eq $null) { Write-Log "WARN: SyncModelsButton not found" }
        elseif (-not $sync.Current.IsEnabled) { Write-Log "WARN: SyncModelsButton is disabled while gateway is running" }
        else {
            Invoke-Element $sync
            Start-Sleep -Seconds 3
            $bar = Find-ById $script:Root "SyncBar"
            if ($bar -ne $null) { Write-Log ("model sync bar: " + $bar.Current.Name) } else { Write-Log "WARN: SyncBar not found after clicking sync" }
            [void](Save-Screenshot $hwnd (Join-Path $OutDir "04-models-sync.png"))
        }
    } else { Write-Log "WARN: could not navigate to NavModels" }

    # API Key page
    if (Select-NavItem $script:Root "NavKeys") {
        Start-Sleep -Milliseconds 1400
        $keyCard = Find-ByName $script:Root "默认密钥"
        Write-Log ("api key page: default key card found=" + ($keyCard -ne $null) + " newKeyButton=" + ((Find-ById $script:Root "NewKeyButton") -ne $null))
        if ($keyCard -eq $null) { throw "default API key card not shown on Keys page" }
        [void](Save-Screenshot $hwnd (Join-Path $OutDir "05-keys.png"))
        $newBtn = Wait-ForId $script:Root "NewKeyButton" 10
        if ($newBtn -eq $null) { throw "NewKeyButton not found" }
        Invoke-Element $newBtn
        Start-Sleep -Milliseconds 1200
        $nameBox = $null
        $deadline = (Get-Date).AddSeconds(10)
        while ((Get-Date) -lt $deadline -and $nameBox -eq $null) { $nameBox = Find-Anywhere "NewKeyNameBox"; if ($nameBox -eq $null) { Start-Sleep -Milliseconds 300 } }
        if ($nameBox -eq $null) { throw "NewKey dialog did not open" }
        Set-ElementValue $nameBox "smoke-key"
        $createBtn = $null
        $deadline = (Get-Date).AddSeconds(10)
        while ((Get-Date) -lt $deadline -and $createBtn -eq $null) { $createBtn = Find-Name-Anywhere "创建"; if ($createBtn -eq $null) { Start-Sleep -Milliseconds 300 } }
        if ($createBtn -eq $null) { throw "Create button in NewKey dialog not found" }
        Invoke-Element $createBtn
        Start-Sleep -Seconds 4
        $newCard = Find-ByName $script:Root "smoke-key"
        Write-Log ("new api key card created=" + ($newCard -ne $null))
        if ($newCard -eq $null) { throw "newly created API key card was not shown" }
        $keysNow = Get-Content $keysFile -Raw | ConvertFrom-Json
        $newKey = ($keysNow.keys | Where-Object { $_.name -eq 'smoke-key' } | Select-Object -First 1).key
        if (-not $newKey) { throw "new key was not persisted to sk-keys.json" }
        Test-GatewayKey $newKey
        [void](Save-Screenshot $hwnd (Join-Path $OutDir "05b-keys-created.png"))
    } else { throw "could not navigate to NavKeys" }

    # About + privacy dialog
    if (Select-NavItem $script:Root "NavAbout") {
        Start-Sleep -Milliseconds 1400
        [void](Save-Screenshot $hwnd (Join-Path $OutDir "06-about.png"))
        $privacyBtn = Wait-ForId $script:Root "OpenPrivacyButton" 10
        if ($privacyBtn -eq $null) { throw "OpenPrivacyButton not found" }
        Invoke-Element $privacyBtn
        Start-Sleep -Milliseconds 1400
        $privacyText = Find-Anywhere "PrivacyIntroText"
        Write-Log ("privacy dialog opened=" + ($privacyText -ne $null))
        if ($privacyText -eq $null) { throw "privacy dialog did not open" }
        [void](Save-Screenshot $hwnd (Join-Path $OutDir "07-privacy.png"))
        $closePrivacy = Find-Name-Anywhere "我已阅读"
        if ($closePrivacy -ne $null) { try { Invoke-Element $closePrivacy } catch { Send-Escape } } else { Send-Escape }
        Start-Sleep -Milliseconds 900
    } else { throw "could not navigate to NavAbout" }

    # Settings & accounts pages
    if (Select-NavItem $script:Root "NavSettings") {
        Start-Sleep -Milliseconds 1400
        Write-Log ("settings: BindAllBox=" + ((Find-ById $script:Root "BindAllBox") -ne $null) + " ModerationBox=" + ((Find-ById $script:Root "ModerationBox") -ne $null))
        [void](Save-Screenshot $hwnd (Join-Path $OutDir "08-settings.png"))
    } else { Write-Log "WARN: could not navigate to NavSettings" }
    if (Select-NavItem $script:Root "NavAccounts") {
        Start-Sleep -Milliseconds 1400
        Write-Log ("accounts: qrButton=" + ((Find-ById $script:Root "AddQrAccountButton") -ne $null) + " importButton=" + ((Find-ById $script:Root "ImportTokenButton") -ne $null))
        [void](Save-Screenshot $hwnd (Join-Path $OutDir "09-accounts.png"))
    } else { Write-Log "WARN: could not navigate to NavAccounts" }

    # Stop gateway from home page
    if (Select-NavItem $script:Root "NavOverview") { Start-Sleep -Milliseconds 1200 }
    $stopButton = Wait-ForButton $script:Root "PrimaryActionButton" "停止网关" 15
    if ($stopButton -eq $null) { throw "button did not switch to 停止网关" }
    Invoke-Element $stopButton
    Write-Log "invoked stop gateway"
    if (-not (Wait-ForStatus $script:Root "未运行" $StateTimeoutSec)) { throw "gateway did not return to 未运行 after clicking stop" }
    $startButton = Wait-ForButton $script:Root "PrimaryActionButton" "启动网关" 15
    if ($startButton -eq $null) { throw "button did not switch back to 启动网关" }
    Start-Sleep -Milliseconds 600
    [void](Save-Screenshot $hwnd (Join-Path $OutDir "10-stopped.png"))
    Write-Log "run1 (127.0.0.1) passed"
    Stop-App

    # ---------- run 2: persisted 0.0.0.0 binding ----------
    New-Item -ItemType Directory -Force -Path $appData | Out-Null
    # v2 Rust core refuses non-loopback binding without an API key; ensure a key exists
    # before switching to 0.0.0.0 so the smoke test matches the new safety baseline.
    $keysPath2 = Join-Path $appData 'sk-keys.json'
    if (-not (Test-Path $keysPath2)) {
        Set-Content -Path $keysPath2 -Encoding UTF8 -Value '{"keys":[{"name":"lan-smoke","key":"sk-yike-lan-smoke","enabled":true}]}'
    } else {
        $keysObj2 = Get-Content $keysPath2 -Raw | ConvertFrom-Json
        $enabled2 = @($keysObj2.keys | Where-Object { $_.enabled -and $_.key })
        if ($enabled2.Count -eq 0) {
            $keysObj2.keys += [pscustomobject]@{ name = 'lan-smoke'; key = 'sk-yike-lan-smoke'; enabled = $true }
            $keysObj2 | ConvertTo-Json -Depth 5 | Set-Content -Path $keysPath2 -Encoding UTF8
        }
    }
    Set-Content -Path $uiSettings -Encoding UTF8 -Value '{"theme":"System","navigationStyle":"Left","bindAll":true,"moderationRetry":0}'
    $hwnd2 = Start-App $exePath $exeDir
    Start-Sleep -Seconds 2
    $button2 = Wait-ForId $script:Root "PrimaryActionButton" 20
    if ($button2 -eq $null) { throw "PrimaryActionButton not found on second launch" }
    Invoke-Element $button2
    if (-not (Wait-ForStatus $script:Root "运行中" $StateTimeoutSec)) {
        $errTexts = @(Find-TextByPrefix-Anywhere "拒绝启动") + @(Find-TextByPrefix-Anywhere "启动失败")
        Write-Log ("second launch error: " + ($errTexts -join " | "))
        throw "gateway did not reach 运行中 on second launch"
    }
    Start-Sleep -Milliseconds 800
    $listen2 = Get-ListenAddresses
    Write-Log "listen addresses (bindAll, expect 0.0.0.0): $listen2"
    if ($listen2 -notmatch '0\.0\.0\.0') { throw "expected 0.0.0.0 listener, got '$listen2'" }
    [void](Save-Screenshot $hwnd2 (Join-Path $OutDir "11-lan-running.png"))
    Test-GatewayAuth "run2"
    if (Select-NavItem $script:Root "NavSettings") { Start-Sleep -Milliseconds 1400; [void](Save-Screenshot $hwnd2 (Join-Path $OutDir "12-lan-settings.png")) }
    if (Select-NavItem $script:Root "NavOverview") { Start-Sleep -Milliseconds 1200 }
    $stop2 = Wait-ForButton $script:Root "PrimaryActionButton" "停止网关" 15
    if ($stop2 -ne $null) { Invoke-Element $stop2; [void](Wait-ForStatus $script:Root "未运行" $StateTimeoutSec) }
    Write-Log "run2 (0.0.0.0) passed"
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
        if ($script:Proc.MainWindowHandle -ne [IntPtr]::Zero) { [void](Save-Screenshot $script:Proc.MainWindowHandle (Join-Path $OutDir "99-failure.png")) }
    }
} finally {
    Stop-App
}
exit $exitCode
