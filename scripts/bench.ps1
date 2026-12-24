# 测量性能预算，结果写到标准输出。只使用 fixtures 与临时目录。
param([int]$Runs = 20, [int]$IdleSeconds = 60)

$ErrorActionPreference = "Stop"
Set-Location (Split-Path $PSScriptRoot)
# 使用独立的目标目录，避免测量版本混入发布产物。
cargo build --release --locked -p tenon-desktop --features bench --target-dir target/bench
if ($LASTEXITCODE -ne 0) { exit $LASTEXITCODE }

$app = (Resolve-Path "target/bench/release/tenon-desktop.exe").Path
$root = Join-Path $env:TEMP "tenon-bench"
if (Test-Path $root) { Remove-Item $root -Recurse -Force }
$small = Join-Path $root "small"
$large = Join-Path $root "large"
$output = Join-Path $root "output.txt"
$env:TENON_DATA_DIR = Join-Path $root "data"
Copy-Item fixtures/markdown $small -Recurse

$note = [IO.File]::ReadAllText((Resolve-Path "fixtures/markdown/mixed.md"))
$plain = $note -replace "images/", "missing/"
$ordinary = foreach ($index in 1..4) {
    $path = Join-Path $small "ordinary-$index.md"
    [IO.File]::WriteAllText($path, ($plain * [math]::Floor(90KB / [Text.Encoding]::UTF8.GetByteCount($plain))))
    $path
}
$long = Join-Path $small "long.md"
[IO.File]::WriteAllText($long, ($plain * 200))
$demo = [IO.File]::ReadAllText((Resolve-Path "skills/tenon-markdown/examples/stepper.md"))
$demos = Join-Path $small "demos.md"
[IO.File]::WriteAllText($demos, (($plain + "`n" + $demo + "`n") * 30))
$components = foreach ($kind in "explorer", "compare", "stepper", "quiz") {
    [IO.File]::ReadAllText((Resolve-Path "skills/tenon-markdown/examples/$kind.md"))
}
$mixed = Join-Path $small "components.md"
# 每篇最多显示 32 个组件。以围栏开头，便于测量时点中。
$group = $components -join "`n$plain`n"
[IO.File]::WriteAllText($mixed, ($group.Substring($group.IndexOf('```tenon-ui')) + (("`n" + $group) * 7)))
foreach ($folder in 1..100) {
    $directory = Join-Path $large "folder-$folder"
    $null = New-Item $directory -ItemType Directory
    foreach ($file in 1..99) { [IO.File]::WriteAllText("$directory/note-$file.md", "# $file") }
}
$typical = Join-Path $large "typical.md"
[IO.File]::WriteAllText($typical, $plain)

function Start-Bench([string]$Scenario, [string]$Workspace, [string[]]$Documents) {
    $env:TENON_BENCH = $Scenario
    $env:TENON_BENCH_DOCUMENT = if ($Documents) { $Documents -join ";" } else { $null }
    $options = @{ FilePath = $app; PassThru = $true; RedirectStandardOutput = $output }
    if ($Workspace) { $options.ArgumentList = "`"$Workspace`"" }
    $process = Start-Process @options
    $null = $process.Handle
    $process
}

function Wait-FirstFrame($Process) {
    for ($i = 0; $i -lt 300; $i++) {
        $line = Select-String -Path $output -Pattern '"first_frame_ms":([\d.]+)' -ErrorAction SilentlyContinue
        if ($line) { return [double]$line.Matches[0].Groups[1].Value }
        if ($Process.HasExited) { throw "进程提前退出：$($Process.ExitCode)" }
        Start-Sleep -Milliseconds 50
    }
    throw "15 秒内没有首帧"
}

function Stop-Bench($Process) {
    Stop-Process $Process -ErrorAction SilentlyContinue
    $Process.WaitForExit()
}

function Measure-Scenario([string]$Name, [string]$Scenario, [string[]]$Documents) {
    $process = Start-Bench $Scenario $small $Documents
    if (-not $process.WaitForExit(300000)) { Stop-Bench $process; throw "$Name 超时" }
    "$Name："
    Get-Content $output -Encoding UTF8 | Where-Object { $_ -notmatch "first_frame_ms" } | ForEach-Object { "  $_" }
}

function Measure-Idle([string]$Name, [string]$Workspace, [string[]]$Documents) {
    $process = Start-Bench "idle" $Workspace $Documents
    try {
        $null = Wait-FirstFrame $process
        Start-Sleep -Seconds 10
        $process.Refresh()
        $cpu = $process.TotalProcessorTime.TotalSeconds
        Start-Sleep -Seconds $IdleSeconds
        $process.Refresh()
        "空闲 {0}：private={1:n1} MiB working_set={2:n1} MiB CPU={3:n2}%（{4} s 平均，占单核）" -f $Name,
            ($process.PrivateMemorySize64 / 1MB), ($process.WorkingSet64 / 1MB),
            (($process.TotalProcessorTime.TotalSeconds - $cpu) / $IdleSeconds * 100), $IdleSeconds
    } finally { Stop-Bench $process }
}

$samples = foreach ($run in 1..$Runs) {
    $process = Start-Bench "idle" $small
    try { Wait-FirstFrame $process } finally { Stop-Bench $process }
}
$sorted = $samples | Sort-Object
"启动：n={0} 第1次={1:n0} ms P50={2:n0} ms P95={3:n0} ms max={4:n0} ms" -f $Runs, $samples[0],
    $sorted[[math]::Ceiling($Runs * 0.5) - 1], $sorted[[math]::Ceiling($Runs * 0.95) - 1], $sorted[-1]

Measure-Scenario "打开 90 KiB 文档" "open" $ordinary
Measure-Scenario "滚动典型文档" "scroll" @($ordinary[0])
Measure-Scenario ("滚动长文档 {0:n0} KiB" -f ((Get-Item $long).Length / 1KB)) "scroll" @($long)
Measure-Scenario "滚动含 30 个演示的文档" "scroll" @($demos)
Measure-Scenario ("滚动含 32 个混合组件的文档 {0:n0} KiB" -f ((Get-Item $mixed).Length / 1KB)) "scroll" @($mixed)
Measure-Scenario "连续切换参数图解的样本，600 帧" "operate" @($mixed)
Measure-Scenario "回复流式输出时滚动典型文档" "scroll-stream" @($ordinary[0])
Measure-Scenario "回复流式输出时滚动含演示的文档" "scroll-stream" @($demos)
Measure-Scenario "流式回复" "stream"
Measure-Scenario "反复切换文档、主题与会话" "cycle" $ordinary
Measure-Idle "空工作区" ""
Measure-Idle "小工作区，未打开文档" $small
Measure-Idle "10,000 项工作区与普通文档" $large @($typical)
Measure-Idle "长文档" $small @($long)

Remove-Item $root -Recurse -Force
