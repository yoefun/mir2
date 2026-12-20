#requires -Version 7.4
<#
.SYNOPSIS
从仓库根目录执行经典版双端验收。仅使用本机回环地址和独立临时账号库。
#>
[CmdletBinding()]
param(
    [string]$ServerRoot = 'Build/Server/Debug',
    [string]$ClientRoot = 'Build/Client/Debug',
    [ValidateSet('vulkan','dx12')][string]$Backend = 'vulkan',
    [ValidateRange(1,128)][int]$Jobs = 8
)

$ErrorActionPreference = 'Stop'
$PSNativeCommandUseErrorActionPreference = $false
Set-StrictMode -Version Latest

function Invoke-ClassicCargo {
    param([string]$Name, [string]$Command, [string[]]$Arguments)
    $log = Join-Path $report "$Name.log"
    Write-Host "正在运行 $Name"
    & cargo $Command --manifest-path RustServer/Cargo.toml --target-dir $target --locked -j $Jobs @Arguments *> $log
    if ($LASTEXITCODE -ne 0) {
        Get-Content -LiteralPath $log -Tail 35 | Write-Host
        throw "Cargo 步骤 $Name 失败，完整日志在 $log"
    }
    if ($Command -eq 'run') {
        Get-Content -LiteralPath $log -Tail 5 | Where-Object { $_ -notmatch '^\s|^warning:' } | Write-Host
    }
}

function Test-ClassicList {
    $log = Get-Content -LiteralPath (Join-Path $report 'workspace.log')
    $passed = [Collections.Generic.HashSet[string]]::new([StringComparer]::Ordinal)
    $total = 0
    foreach ($line in $log) {
        if ($line -match '^test (.+) \.\.\. ok$') {
            [void]$passed.Add($Matches[1])
        }
        if ($line -match '^test result: ok\. (\d+) passed; (\d+) failed; (\d+) ignored; (\d+) measured; (\d+) filtered out') {
            $total += [int]$Matches[1]
            if ([int]$Matches[2] + [int]$Matches[3] + [int]$Matches[5] -ne 0) {
                throw "不能跳过或过滤用例 $line"
            }
        }
    }
    $seen = [Collections.Generic.HashSet[string]]::new([StringComparer]::Ordinal)
    $rows = @(foreach ($entry in Import-Csv -LiteralPath (Join-Path $PSScriptRoot 'Classic176.tsv') -Delimiter ([char]9)) {
        if (-not $seen.Add($entry.Test)) { throw "重复用例 $($entry.Test)" }
        [pscustomobject]@{
            分类 = $entry.Group
            功能 = $entry.Name
            结果 = if ($passed.Contains($entry.Test)) { '通过' } else { '缺少' }
            测试 = $entry.Test
        }
    })
    $rows | Export-Csv -LiteralPath (Join-Path $report 'features.csv') -Encoding utf8BOM -NoTypeInformation
    $missing = @($rows | Where-Object { $_.结果 -ne '通过' })
    if ($total -eq 0 -or $rows.Count -eq 0 -or $missing.Count -gt 0) {
        throw "功能清单未通过 $($missing.功能 -join '、')"
    }
    $summary = "工作区 $total 项通过，功能清单 $($rows.Count) 项通过，未忽略或过滤测试"
    Write-Host $summary
    return $summary
}

function Invoke-ClassicWindow {
    $tmp = Join-Path $report 'window'
    New-Item -ItemType Directory -Path $tmp | Out-Null
    $listener = [Net.Sockets.TcpListener]::new([Net.IPAddress]::Loopback,0)
    $listener.Start()
    try { $port = $listener.LocalEndpoint.Port } finally { $listener.Stop() }
    $root = $serverDir.Replace('\','/')
    @"
listen_addr = "127.0.0.1:$port"
accounts_db_path = "accounts.sqlite3"
server_mirdb_path = "$root/Server.MirDB"
maps_path = "$root/Maps"
routes_path = "$root/Envir/Routes"
drops_path = "$root/Envir/Drops"
recipes_path = "$root/Envir/Recipe"
log_filter = "info"
"@ | Set-Content -LiteralPath (Join-Path $tmp 'server.toml') -Encoding utf8
    $server = $null
    $client = $null
    try {
        $process = @{ WorkingDirectory=$tmp; WindowStyle='Hidden'; PassThru=$true }
        $serverLog = Join-Path $tmp 'server.log'
        $server = Start-Process @process -FilePath (Join-Path $target 'debug/crystal-server-bin.exe') -ArgumentList '--config','server.toml' -RedirectStandardOutput $serverLog -RedirectStandardError (Join-Path $tmp 'server.err')
        $timer = [Diagnostics.Stopwatch]::StartNew()
        do {
            if ($server.HasExited) { throw "本地服务端退出 $($server.ExitCode)" }
            if ($timer.Elapsed.TotalSeconds -gt 45) { throw '等待本地服务器超时' }
            Start-Sleep -Milliseconds 200
        } while (-not (Select-String -LiteralPath $serverLog -SimpleMatch -Pattern "127.0.0.1:$port" -Quiet))
        $variables = @{
            MIR2_TEST_PORT = "$port"
            MIR2_TEST_OUT = $tmp
            MIR2_TEST_CLIENT = $clientDir
            RUST_LOG = 'warn'
            WGPU_BACKEND = $Backend
        }
        $client = Start-Process @process -FilePath (Join-Path $target 'debug/examples/classic_smoke.exe') -Environment $variables -RedirectStandardOutput (Join-Path $tmp 'client.log') -RedirectStandardError (Join-Path $tmp 'client.err')
        if (-not $client.WaitForExit(130000)) { throw '图形联调超时' }
        $result = Join-Path $tmp 'passed.txt'
        if ($client.ExitCode -ne 0 -or $server.HasExited -or -not (Test-Path -LiteralPath $result)) {
            throw "联调失败，客户端退出码 $($client.ExitCode)"
        }
        $gpuError = Select-String -LiteralPath (Join-Path $tmp 'client.err') -Pattern '\bERROR\b.*\b(wgpu\w*|bevy_render)\b' | Select-Object -First 1
        if ($gpuError) { throw "图形后端报告错误 $($gpuError.Line)" }
        foreach ($name in 'login','create','select','cover','game','walk-early','walk-late','bag','equipment','quests','party') {
            if ((Get-Item -LiteralPath (Join-Path $tmp "$name.png")).Length -eq 0) { throw "未生成 $name 截图" }
        }
        foreach ($name in 'frames.tsv','render.txt') {
            if ((Get-Item -LiteralPath (Join-Path $tmp $name)).Length -eq 0) { throw "缺少渲染采样 $name" }
        }
        Get-Content -LiteralPath (Join-Path $tmp 'render.txt') | Write-Host
        Get-Content -LiteralPath $result | Write-Host
    } catch {
        foreach ($name in 'server.log','server.err','client.log','client.err') {
            $path = Join-Path $tmp $name
            if (Test-Path -LiteralPath $path) { Get-Content -LiteralPath $path -Tail 8 | Write-Host }
        }
        throw
    } finally {
        foreach ($child in $client,$server) {
            if ($null -ne $child) {
                if (-not $child.HasExited) { $child.Kill(); $child.WaitForExit() }
                $child.Dispose()
            }
        }
    }
}

Push-Location (Split-Path -Parent $PSScriptRoot)
try {
    $clientDir = (Resolve-Path -LiteralPath $ClientRoot).Path
    $serverDir = (Resolve-Path -LiteralPath $ServerRoot).Path
    $target = Join-Path (Get-Location).Path 'RustServer/target'
    $report = Join-Path $target ("classic-176-" + [guid]::NewGuid().ToString('N'))
    New-Item -ItemType Directory -Path $report | Out-Null
    Write-Host "验收报告目录 $report"
    Invoke-ClassicCargo 'workspace' 'test' @('--workspace','--no-fail-fast')
    $summary = Test-ClassicList
    Invoke-ClassicCargo 'client-check' 'check' @('-p','crystal-client-bin')
    Invoke-ClassicCargo 'content' 'run' @('-p','crystal-server-core','--example','check_classic','--',$serverDir,$report)
    Invoke-ClassicCargo 'maps' 'run' @('-p','crystal-game-model','--example','check_maps','--',"$clientDir/Map","$serverDir/Maps","$report/content.tsv")
    Invoke-ClassicCargo 'images' 'run' @('-p','crystal-client-asset','--example','check_images','--',"$clientDir/Data",$report)
    Invoke-ClassicCargo 'audio' 'run' @('-p','crystal-client-asset','--example','check_audio','--',"$clientDir/Sound")
    Invoke-ClassicCargo 'binaries' 'build' @('-p','crystal-server-bin','-p','crystal-client-bin')
    Invoke-ClassicCargo 'window-build' 'build' @('-p','crystal-client-app','--example','classic_smoke')
    Invoke-ClassicWindow
    & git diff --check *> (Join-Path $report 'diff.log')
    if ($LASTEXITCODE -ne 0) { throw 'git diff --check 未通过，详见 diff.log' }
    & git diff --cached --check *> (Join-Path $report 'staged-diff.log')
    if ($LASTEXITCODE -ne 0) { throw '暂存区差异检查未通过，详见 staged-diff.log' }
    "$summary，内容、地图、图库、音效、图形联调和差异检查均通过" | Tee-Object -FilePath (Join-Path $report 'passed.txt')
} finally {
    Pop-Location
}
