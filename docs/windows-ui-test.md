# Tenon 工作台 UI · Windows 本地测试

适用分支为 [ui/tenon-dark-workbench](https://github.com/xinye1017/Tenon/tree/ui/tenon-dark-workbench)，对照基线为 `dcb1b70`。以下命令在 Windows x64 的同一个 PowerShell 窗口执行。先完成快速验证，再按需跑完整检查和打包。无需配置 AI 服务。

## 1. 准备环境

安装 Git for Windows、[Rustup](https://rustup.rs/) 和 Visual Studio 2022 Build Tools。勾选“使用 C++ 的桌面开发”、MSVC v143 x64/x86 工具集与 Windows 10 或 11 SDK。重新打开 Developer PowerShell for VS 2022。

在一个新的父目录执行以下命令。已经下载本分支源码的用户可直接进入含 Cargo.toml 和 rust-toolchain.toml 的项目根目录，从第 2 节开始。

```powershell
git clone --branch ui/tenon-dark-workbench --single-branch https://github.com/xinye1017/Tenon.git Tenon-UI
if ($LASTEXITCODE -ne 0) { throw 'Clone failed' }
Set-Location .\Tenon-UI
git status --short --branch
git rev-parse HEAD
```

## 2. 构建并运行快速检查

项目锁定 Rust 1.100.0 和 MSVC x64。首次构建需要联网下载工具链和依赖。后续命令沿用本节定义的函数。将 Cargo 输出固定在当前检出的 target 目录，仅影响此 PowerShell 进程。

```powershell
$ErrorActionPreference = 'Stop'
$env:CARGO_TARGET_DIR = Join-Path $PWD.Path 'target'
rustup toolchain install 1.100.0-x86_64-pc-windows-msvc --profile minimal --component rustfmt,clippy
if ($LASTEXITCODE -ne 0) { throw 'Rust installation failed' }
$env:RUSTUP_TOOLCHAIN = '1.100.0-x86_64-pc-windows-msvc'
rustc -Vv
function Invoke-TenonCargo {
    & cargo @args
    if ($LASTEXITCODE -ne 0) { throw "cargo $args failed ($LASTEXITCODE)" }
}
Invoke-TenonCargo test --locked -p tenon-core theme::tests
Invoke-TenonCargo test --locked -p tenon-core settings::tests
Invoke-TenonCargo test --locked -p tenon-desktop grid_accounts_for_padding_and_gutters
Invoke-TenonCargo test --locked -p tenon-core outgoing_links_keep_targets_and_exclude_duplicates_code_and_images
Invoke-TenonCargo test --locked -p tenon-desktop samples_are_valid_interactive_documents
Invoke-TenonCargo test --locked -p tenon-ui reference_changes_are_absolute_and_safe_at_zero
Invoke-TenonCargo test --locked -p tenon-ui full_panel_selects_all_sixteen_rows
Invoke-TenonCargo build --locked -p tenon-desktop
$exe = (Resolve-Path '.\target\debug\tenon-desktop.exe').Path
```

预期分别运行 6 个主题、3 个设置、1 个网格测试，以及本文链接、示例解析、样本差值、清单全选各 1 项。查看各组的 test result，确保没有失败，也没有因筛选条件拼错而全部跳过。最后应生成桌面调试程序。

## 3. 启动独立样本

先从系统托盘退出其他 Tenon 实例。以下脚本使用仓库自带的中文笔记和图片副本。配置、收件箱与笔记均在本次独立目录下，无需打开私人知识库。

```powershell
$run = Join-Path $env:TEMP ('Tenon-UI-' + [guid]::NewGuid().ToString('N'))
$vault = Join-Path $run 'vault'
$inbox = Join-Path $run 'inbox'
$data = Join-Path $run 'data'
New-Item -ItemType Directory -Path $run, $inbox, $data | Out-Null
Copy-Item -LiteralPath '.\fixtures\experience' -Destination $vault -Recurse
$nested = Join-Path $vault '项目\资料\设计\验收'
New-Item -ItemType Directory -Path $nested -Force | Out-Null
Copy-Item -LiteralPath (Join-Path $vault '双指针.md') -Destination (Join-Path $nested '中文长文件名与多级目录对齐检查.md')
Write-Host "Test root = $run"
Write-Host "Inbox = $inbox"
function Start-TenonSample {
    $previous = $env:TENON_DATA_DIR
    try {
        $env:TENON_DATA_DIR = $data
        Start-Process -FilePath $exe -ArgumentList ('"' + $vault + '"') -PassThru
    } finally {
        $env:TENON_DATA_DIR = $previous
    }
}
$process = Start-TenonSample
```

重启验证时，先完全退出程序，再执行 `$process = Start-TenonSample`。要验证首次启动，重新执行本节的完整代码块。保留输出的 Test root 路径，便于查找设置和测试笔记。不要把真实收件箱选作测试目标。

## 4. 手工验收

先用 Windows 显示缩放 100% 执行，再切到 125% 并重启应用复测。尺寸均为逻辑像素。1920×1080 在 125% 时整屏约为 1536×864，实际客户区还要扣除任务栏和窗口边框。

| 编号 | 操作 | 通过条件 |
|---|---|---|
| A01 | 首次启动，查看文件树和正文，依次切换 Light、Paper、Dark | 首次为 Dark。画布、侧栏、卡片和菜单可区分，切换无残留色。选 Paper 后完全退出再启动，仍是 Paper，随后切回 Dark |
| A02 | 展开“项目”下的四层目录，悬停、点击并用方向键移动，按 Ctrl+B 收起再展开 | 默认栏宽 240，拖动范围 180–360，行高 28，每层缩进 12。当前行与悬停行可区分，长名称不覆盖邻栏 |
| A03 | 打开“双指针”，Ctrl+P 搜索“滑动窗口”，Ctrl+Enter 在新标签打开。分别在 1280 和 960 宽度下切换 | 有两个以上标签时，宽度达到 1200 嵌入 36 高顶栏，低于 1200 独立显示。激活标签顶部有 2px 指示线。单标签及专注阅读隐藏标签栏 |
| A04 | 点击标签、关闭按钮、中键关闭，测试 Ctrl+Tab、Ctrl+Shift+Tab、Ctrl+W。拖动标题栏空白处并双击 | 标签操作不会拖动窗口，空白处可以拖动和最大化，系统窗口按钮可操作 |
| A05 | 回主页，选择本次输出的 Inbox 目录。复制一段普通测试文字，焦点在主页时按 Ctrl+V，等待收藏完成 | 只在测试收件箱新增副本。主页出现收藏、最近工作区和最近阅读。缺少模块时先在主页菜单启用，并打开样本文件再返回 |
| A06 | 保持三个模块有数据，分别将窗口调到约 1280、960、720 宽，尝试调整模块顺序与隐藏模块 | 依次为 3、2、2 列，内容最大宽 1248，外边距 20，列间距 12。标题对齐，最后一行可铺满，操作按钮不遮字。无数据的模块会隐藏 |
| A07 | 在主页用 Tab 导航，打开 Ctrl+K 和 Ctrl+P，按 Esc 返回 | 焦点可见，菜单有纯色背景和清晰边框，选中、悬停和按下状态可区分 |
| A08 | 打开“滑动窗口”，切换 Ctrl+B、Ctrl+J、F11、Esc，滚动并查看标题、列表、图片和代码 | Dark 正文 16px，行高 28px，最大阅读宽 760px。文字不被侧栏截断，收放面板后仍能找到原阅读位置 |
| A09 | 仅在样本副本中点击“编辑”，用中文输入法输入一段文字，撤销后重新输入，主动保存并重新打开 | 候选窗、光标和选区位置正常，预览与保存内容一致，仓库 fixtures 未变 |
| A10 | 在高缩放下重复 A02–A09，并检查工具栏图标与窗口边缘 | 单色图标无背景方块，边框没有双线，按钮热区可点击，最小窗口无关键操作被遮挡 |

**断点说明**　主页以可用逻辑宽度计算，660 以下为 1 列，660–975 为 2 列，976 起为 3 列，实际列数受非空模块数限制。桌面窗口最小尺寸为 720×480，不能靠普通拖动复现 659/660。第 2 节网格测试覆盖 659、660、975、976。不要把 720 宽时仍有两列判成缺陷。

若要精确指定客户区宽度，可在退出测试实例后单独运行下面的仓库脚本。**该脚本每次都会删除并重建固定目录 %TEMP%\tenon-sample**，先确认其中没有需要保留的内容。它不复用第 3 节的数据，需重新准备主页模块。

```powershell
powershell.exe -NoProfile -ExecutionPolicy Bypass -File .\scripts\open-sample.ps1 -App target/debug/tenon-desktop.exe -Width 976 -Height 720
```

将 Width 改为 975、1199、1200 可复测列数和标签栏边界。以脚本输出的 client 和 dpi 为准。每次运行前退出上一实例。

### 智能文档与本文链接

原生窗口参考图（Linux，逻辑缩放 100%）　[周五与周一对照](images/workbench/Tenon-chart.png) · [阅读计划](images/workbench/Tenon-panel.png) · [窄窗口](images/workbench/Tenon-compact.png) · [本文链接](images/workbench/Tenon-reader.png)。Windows 字体度量可能不同，按下表核对行为与布局。

从样本库回到主页，在收件箱上方展开「智能文档示例」。如果看不到入口，确认隔离目录的 data/settings.toml 没有设置 `interactive_blocks = false`，然后重启。首次启动且没有最近记录或自定义主页时，示例默认展开。以下步骤在示例数据上运行，无需登录 AI 服务。

| 编号 | 操作 | 通过条件 |
|---|---|---|
| B01 | 专注趋势中固定周一，点击周五，再拖动滑块 | 周五为 155 分钟，相比周一增加 75 分钟。切换样本时保留对照，能回到周一、取消对照 |
| B02 | 选择阅读计划，勾选信息结构，点击全选、重置 | 剩余页数为 80 → 62 → 0 → 80，分段条和行颜色同步。切回专注趋势保留本次选择 |
| B03 | 在算法推演中点第 3 步，再用左右键切换 | 数字 19 所在格和下标 4 对应。方向键和上一步、下一步按钮同步 |
| B04 | 方案对照中勾选仅看差异 | 存储行隐藏，保留两项差异。取消后恢复三行 |
| B05 | 随堂自测选文档目录，提交，再试一次 | 提交前不标注答案，提交后显示正确项与原因，重试清除选择。查看源码和编辑入口标出含答案 |
| B06 | 点击在试验区编辑，修改样本数值，再尝试用另一示例替换 | 修改能预览，未保存草稿出现替换确认，取消后原文保留 |
| B07 | 打开滑动窗口.md，查看左栏底部本文链接，点击双指针 | 打开双指针.md。返回后 Ctrl+点击可在新标签打开。代码中的双括号和图片不进入列表 |

本文链接显示当前 Markdown 中指向其他笔记的前 24 个不同双链目标，不是全库反向链接。示例选择仅保存在当前窗口，不修改笔记。

## 5. 完整检查与可选打包

在第 2 节的 PowerShell 窗口中执行。先退出调试程序和正在运行的旧打包程序。以下命令对应仓库 Windows CI。打包脚本会重新生成 dist 下同版本的目录、ZIP 和校验文件。

```powershell
Invoke-TenonCargo fmt --all -- --check
Invoke-TenonCargo clippy --workspace --all-targets --locked -- -D warnings
Invoke-TenonCargo clippy -p tenon-desktop --features bench --locked -- -D warnings
Invoke-TenonCargo test --workspace --locked
powershell.exe -NoProfile -ExecutionPolicy Bypass -File .\scripts\package.ps1
if ($LASTEXITCODE -ne 0) { throw 'Packaging failed' }
Get-ChildItem .\dist\*.zip*
git status --short -- fixtures
```

预期 fixtures 没有变更。源码 ZIP 没有 Git 元数据时跳过最后一条。解压打包结果后保留同目录的 tenon.exe、themes 和 skills。若要复测便携版，把第 2 节的 $exe 改为解压后的 tenon-desktop.exe 完整路径，再执行第 3 节。

## 6. 排障与结果记录

- 找不到 link.exe 或 Windows SDK 时，检查 VS 的 C++ 工作负载，重新启动 Developer PowerShell。若 rustc -Vv 的 host 不是 x86_64-pc-windows-msvc，重新执行第 2 节。
- 首次启动不是深色时，检查是否重新激活了托盘旧实例，以及本次 data 目录是否已有 settings.toml。
- 构建提示 exe 被占用时，先从托盘退出程序。测试失败时记录首个错误和测试名，保留失败输出。
- 完成后退出实例。需要保留回归样本时保存本次 Test root。否则仅在确认路径后手动清理本次生成的 Tenon-UI-随机标识目录。

| 提交 SHA | Windows 版本 | 分辨率 / 缩放 | 客户区宽度 | 用例 | PASS / FAIL / NOT RUN | 实际现象、截图或日志 |
|---|---|---|---|---|---|---|
| | | | | | | |

Windows 真机结果由执行人填写。Linux 上通过的编译与单元测试不能替代 Windows 的标题栏、输入法和缩放验收。
