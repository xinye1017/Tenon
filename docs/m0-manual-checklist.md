# M0 人工验证清单

在真实 Windows 机器上执行。需要 Rust（rustup）、Visual Studio 2022 Build Tools（“使用 C++ 的桌面开发”）和 Node.js。

```powershell
git switch <M0 分支>
cargo build --release --locked
```

## A. Codex（需要登录）

```powershell
npm install -g @openai/codex@0.180.0
codex login
.\target\release\m0-codex.exe chat
.\target\release\m0-codex.exe cancel
.\target\release\m0-codex.exe deny
```

| 命令 | 通过标准 |
|---|---|
| `chat` | 输出两行 PASS：流式增量多于 1 个，第二轮记得数字 42 |
| `cancel` | 输出 `PASS turn/interrupt` |
| `deny` | 输出 PASS，被拒绝的文件没有写入。模型没有请求权限时会报错，重试一次 |

命令默认查找 PATH 中的 `codex.cmd`；其他安装方式把完整路径作为第二个参数。命令会消耗少量额度。

## B. 界面

以下步骤需要 M0 的提交（`git switch --detach 5bba692` 后重新构建），界面原型已在 M3 删除。

运行 `.\target\release\m0-native-shell.exe`。

1. **输入法**：在右下输入框用常用的中文输入法输入一句话。候选框应紧跟光标；换行后仍跟随；Esc 可取消组字。
2. **DPI**：在系统设置中依次使用 100%、150%、200%，窗口保持打开。文字应清晰，布局不重叠。有多台显示器时，在不同缩放的显示器间拖动窗口。
3. **滚动**：运行 `powershell -File scripts/m0-bench.ps1`，记录最后一行的 `p95_ms`，60 Hz 显示器上应接近 16.7。
4. **GPU**：同一脚本输出中的 `device_name` 应为真实显卡，`is_software_emulated` 应为 `false`。
