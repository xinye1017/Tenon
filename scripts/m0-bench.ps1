# M0 性能基线。先执行 cargo build --release --locked，再在仓库根目录运行本脚本。
param([int]$Runs = 20, [int]$IdleSeconds = 60)

$ErrorActionPreference = "Stop"
$release = Join-Path $PSScriptRoot "..\target\release"
$output = Join-Path $env:TEMP "tenon-m0-bench.txt"

function Start-App([string]$Name, [string[]]$Arguments) {
    $options = @{ FilePath = "$release\$Name.exe"; PassThru = $true; RedirectStandardOutput = $output }
    if ($Arguments) { $options.ArgumentList = $Arguments }
    $process = Start-Process @options
    $null = $process.Handle
    $process
}

function Wait-FirstFrame($Process) {
    for ($i = 0; $i -lt 300; $i++) {
        $line = Select-String -Path $output -Pattern "first_frame_ms=([\d.]+)" -ErrorAction SilentlyContinue
        if ($line) { return [double]$line.Matches[0].Groups[1].Value }
        if ($Process.HasExited) { throw "进程提前退出：$($Process.ExitCode)" }
        Start-Sleep -Milliseconds 50
    }
    throw "15 秒内没有首帧"
}

function Get-Percentile([double[]]$Samples, [int]$Percent) {
    ($Samples | Sort-Object)[[math]::Ceiling($Samples.Count * $Percent / 100) - 1]
}

function Measure-App([string]$Name, [string[]]$Arguments) {
    $samples = foreach ($run in 1..$Runs) {
        $process = Start-App $Name $Arguments
        try { Wait-FirstFrame $process } finally { Stop-Process $process; $process.WaitForExit() }
    }
    "{0} {1}：首帧 n={2} 第1次={3:n0} ms P50={4:n0} ms P95={5:n0} ms max={6:n0} ms" -f `
        $Name, "$Arguments", $Runs, $samples[0], (Get-Percentile $samples 50), (Get-Percentile $samples 95), (Get-Percentile $samples 100)

    $process = Start-App $Name $Arguments
    try {
        $null = Wait-FirstFrame $process
        Start-Sleep -Seconds 10
        $process.Refresh()
        $cpu = $process.TotalProcessorTime.TotalSeconds
        Start-Sleep -Seconds $IdleSeconds
        $process.Refresh()
        "  空闲：private={0:n1} MiB working_set={1:n1} MiB CPU={2:n2}%（{3} s 平均，占单核）" -f `
            ($process.PrivateMemorySize64 / 1MB), ($process.WorkingSet64 / 1MB),
            (($process.TotalProcessorTime.TotalSeconds - $cpu) / $IdleSeconds * 100), $IdleSeconds
    } finally { Stop-Process $process; $process.WaitForExit() }
}

$fixture = "fixtures/markdown/mixed.md"
$long = Join-Path $env:TEMP "tenon-m0-long.md"
$section = [IO.File]::ReadAllText((Resolve-Path $fixture)) -replace "images/", "missing/"
[IO.File]::WriteAllText($long, ($section * 200))

Measure-App "m0-baseline"
"  " + ((Get-Content $output -Encoding UTF8 | Select-String "gpu=|scale_factor=") -join " ")
Measure-App "m0-native-shell" @($fixture)
"长文档：{0:n0} KiB" -f ((Get-Item $long).Length / 1KB)
Measure-App "m0-native-shell" @($long)
$process = Start-App "m0-native-shell" @("--bench-scroll", $long)
if (-not $process.WaitForExit(120000)) { Stop-Process $process; throw "滚动测试超时" }
Get-Content $output
