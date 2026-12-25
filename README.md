# agent-rspill (`rspill`)

> **R**ust + **spill**（溢出落盘）+ **respect**（瑞斯拜原始输出，绝不暴力乱砍代码）。

`rspill` 是一个跨 AI Agent 宿主（**Codex CLI**、**Antigravity (`agy`)**、**Claude Code** 及日常终端）的**声明式 TOML 温和输出精炼与大输出卸载工具**：

- **成功时返必要结论**：`pytest`、`vitest`、`node --test`、`cargo test`、`tsc`/`typecheck`、`ruff`/`eslint`、`build` 成功时收敛为 1–5 行摘要。
- **失败或超长时全量卸载**：原文以 `0600` 权限落盘到 `/tmp/rspill/runs/` 并附 1 行取回路径，终端保留报错定位、断言与项目内堆栈帧（折叠三方库刷屏帧）。
- **绝不改写代码正文与行号**：小输出（普通读文件/搜索/diff `<= 40` 行且 `<= 3 KiB` 且无超宽单行）原字节直通不落盘；`git diff` 保留业务源码 hunk 仅折 lockfile/压缩产物；`sed`/`cat` 仅裁单行 `> 500` 字符的压缩代码。
- **天然穿透 `ssh`**：本机 `PreToolUse` 自动拆包 `ssh <host> '...'`（剥离 `set -o pipefail`、`repo=...`、`cd &&`、`env -C`、`bash -lc` 与路径前缀），远端零安装；多段混合批查与 heredoc 自动降级 `generic` 防误伤；裸 `ssh` / `-t` / `-tt` 直接放行。
- **单次输出严控在宿主硬切线之下**：默认软预算 `6.5 KiB` / `160` 行，严格低于 Codex `tool_output_token_limit = 2000` 和 Antigravity `10 KiB` 字节硬切线，避免双重截断。

## 构建与安装

```bash
export PATH="$HOME/.cargo/bin:$PATH"
cargo build --release
cp target/release/rspill ~/.local/bin/rspill
```

## 常用命令

```bash
# 直接包装执行（日常终端或无 Hook Agent）
rspill run -- uv run pytest -q

# 管道过滤（调试规则或离线样本测试）
cat log.txt | rspill filter --cmd "npm run typecheck" --exit-code 2

# 一键绕过过滤
RAW=1 rspill run -- uv run pytest -v

# 查看/定制声明式 TOML 规则（优先级：.rspill/rules/ > ~/.config/rspill/rules/ > 内嵌默认）
rspill rules list
rspill rules show pytest
rspill rules init            # 导出到 ~/.config/rspill/rules/ 供微调
rspill rules init --project  # 导出到当前项目 .rspill/rules/

# 宿主 Hook 安装预览（写入前自动生成 .rspill.bak 备份）
rspill install codex --dry-run
rspill install agy --dry-run
rspill install claude --dry-run

# 查看节省统计与清理过期落盘文件
rspill stats
rspill stats --days 7 --json
rspill clean --hours 24
```

## 环境变量

- `RAW=1` / `RSPILL_RAW=1`：全局绕过，原样直通
- `RSPILL_MAX_BYTES`（默认 `6656`）：软字节上限
- `RSPILL_MAX_LINES`（默认 `160`）：软行数上限
- `RSPILL_KEEP_HOURS`（默认 `24`）：`/tmp/rspill/runs/` 自动保留时长
- `RSPILL_SPILL_DIR`（默认 `/tmp/rspill/runs`）：自定义落盘目录
- `RSPILL_STATE_DIR`（默认 `~/.local/state/rspill`）：统计账本目录

## 宿主 Hook 契约备注

- **多入口 Shell Shim (`~/.rspill/sh`)**：Hook 默认将命中命令改写为 `~/.rspill/sh -c '<单引号转义原文>'`（`~/.rspill/sh` 软链指向 `~/.local/bin/rspill`，不在 `PATH` 内）。这样既消除 Base64 乱码，又能让 Agent Yard 等前端沿用原生 shell 拆包逻辑恢复 `Searched for ...`、`Read ...`、`... on <host>` 等语义展示；仅当命令含非常规控制字符或无法建软链时回退到 `rspill run --b64 ...`。
- **Codex (`codex-cli 0.178.0`)**：`PreToolUse` 不改写时必须空 stdout 退出 `0`；改写 `Bash` 时同时返回 `permissionDecision: "allow"` 与 `updatedInput: { "command": "~/.rspill/sh -c '...'" }`。
- **Antigravity (`agy`)**：`PreToolUse` 读取 camelCase protojson `toolCall.args.CommandLine` 与 `toolCall.args.IsDaemon`；改写时返回 `{"decision":"allow","overwrite":{"CommandLine":"..."}}`。
- **Claude Code**：`PreToolUse` 读取 `tool_input.command`，返回 `hookSpecificOutput.updatedInput.command`。
