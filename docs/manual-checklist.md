# 人工验证清单

在真实 Windows 机器上执行。需要 Rust（rustup）、Visual Studio 2022 Build Tools（“使用 C++ 的桌面开发”）和 Node.js。

## A. Codex（需要登录，消耗少量额度）

```powershell
npm install -g @openai/codex@0.180.0
codex login
cargo test -p tenon-ai --test codex -- --ignored --skip signed_out --test-threads=1
```

3 项测试应全部通过：流式与两轮会话、停止生成、拒绝后命令没有执行。模型没有请求权限时最后一项会失败，重试一次。Codex 不在 PATH 中时，用环境变量 `TENON_CODEX` 指定完整路径。

然后运行 `cargo run --release -p tenon-desktop`：

1. 打开一个工作区，选中一段文字，按 Ctrl+L。确认侧栏显示的选区正确，用中文输入法提问并发送；回答应逐步出现，并与选区有关。
2. 继续追问一次，确认记得上文。
3. 提一个需要长回答的问题，点击“停止”。
4. 回答期间关闭窗口，任务管理器中不应留下由 Tenon 启动的 `codex.exe` 或 `node.exe`。

## C. Claude（需要登录，消耗少量额度）

```powershell
npm install -g @agentclientprotocol/claude-agent-acp@0.119.2
claude-agent-acp --cli auth login
cargo test -p tenon-ai --test claude -- --ignored --skip signed_out --test-threads=1
```

3 项测试应全部通过：流式与两轮会话、停止生成、拒绝后没有读到文件。不在 PATH 中时，用环境变量 `TENON_CLAUDE` 指定完整路径。

然后在 Tenon 侧栏顶部从 Codex 切换到 Claude，重复 A 节的界面步骤 1–4；切换后应是新会话，再切回 Codex 也能正常提问。

## D. Skill（需要登录）

1. 在 Tenon 中不选择文件，向 Codex 提问：“写一篇介绍番茄工作法的 Tenon 笔记，包含表格与提示块，再写一个深色主题。”
2. 把两段内容分别保存为 `test.md` 与 `test.toml`，运行 `tenon markdown check test.md` 与 `tenon theme validate test.toml`，应都显示“通过”。
3. 切换到 Claude 重复一次。

## B. 界面

运行 `cargo run --release -p tenon-desktop`，打开 `fixtures/markdown`。

1. **输入法**：在 AI 输入框用常用的中文输入法输入一句话。候选框应紧跟光标；按 Enter 选字时不应发送；Esc 可取消组字。
2. **DPI**：在系统设置中依次使用 100%、150%、200%，窗口保持打开。文字应清晰，布局不重叠。有多台显示器时，在不同缩放的显示器间拖动窗口。
3. **滚动**：运行 `powershell -ExecutionPolicy Bypass -File scripts/bench.ps1`，记录 `frame_interval_ms` 的 `p95`，60 Hz 显示器上应接近 16.7。
4. **GPU**：滚动文档时，任务管理器的“详细信息”中 `tenon-desktop.exe` 应占用 GPU；记录“专用 GPU 内存”。

## F. Phase 03 体验（约 10 分钟，部分需要登录）

运行 `cargo run --release -p tenon-desktop`，打开 `fixtures/experience`，再打开“两条规则”。

1. **键盘与布局（2 分钟）**：调窄再放宽窗口，切换三个主题。只用键盘操作：Tab 到组件，方向键切换样本与选项，Enter 提交自测，Tab 离开。焦点框应始终可见。
2. **一致性与复制（3 分钟）**：把 K 依次改为 1、2、3，柱形、高亮、数值与说明应一致。提交自测之前，跨过它拖选并按 Ctrl+C 粘贴，不应出现答案；Ctrl+Shift+C 应先提示。打开讲述人，浏览到未提交的自测时，不应读出答案。
3. **真实回答（3 分钟，需要登录）**：选中“改变 K”一节，提问：“换成 aabbcc，请用 tenon-ui 参数图解说明。”回答完成后点击一次“发送到试验区微调”。不应出现第二轮回答、登录或审批。
4. **离线修改（2 分钟）**：断开网络。在试验区用中文输入法修改说明，组词期间预览不应变化。删掉一个逗号，应显示原因与“旧预览”；恢复后预览更新。点击“复制全文”，保存为新的测试笔记并用 Tenon 打开，组件应可操作。

## E. Phase 02 体验（约 10 分钟，部分需要登录）

运行 `cargo run --release -p tenon-desktop`，打开 `fixtures/experience`，再打开“滑动窗口”。

1. **布局（2 分钟）**：在 150% 缩放下把窗口调窄再放宽，切换三个主题，按 F11 进出专注阅读。侧栏应自动收起或覆盖正文，正在读的段落始终可见。
2. **输入与引用（2 分钟）**：跨段选中文字，右键选择“就选区询问 AI”，用中文输入法输入问题。候选框应紧跟光标，确认候选不会发送。选中全文再引用一次，预览应折叠；移除引用后不应有任何发送。
3. **真实问答（4 分钟，需要登录）**：选中“例子：abba”下的两段，提问：“为什么最后一个 a 不让左端回退？请用 tenon-ui 逐步演示。”回答应说明旧的 a 已在窗口外。操作生成的演示，切换主题，再点击问题下方的引用回到原段。回答中没有演示时，本项不算通过。
4. **离线与复制（2 分钟）**：断开网络，操作样本中的演示，从上向下和从下向上各拖选一次并跨过演示。按 Ctrl+C 与 Ctrl+Shift+C 分别粘贴：前者是标题与当前一步的说明，后者包含完整围栏，前后正文都不缺失。
