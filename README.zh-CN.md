<div align="center">

# agent-rspill (`rspill`)

**你的 Agent 宿主正在悄悄截断命令输出。`rspill` 保住报错堆栈、压干跑通日志，并把完整原文无损落盘。**

> **R**ust + **spill**（溢出落盘）+ **respect**（尊重原始输出，绝不暴力乱砍代码）。

单文件 Rust 输出精炼器，面向 **Codex CLI**、**Antigravity (`agy`)** 与 **Claude Code**：声明式 TOML 规则、可读的 `~/.rspill/sh` Shell Shim、全量 `0600` 落盘、SSH 零远端安装。

[English](README.md) · [简体中文](README.zh-CN.md) · [宿主 Hook 契约说明](docs/host-contracts.md)

<p>
  <img alt="Rust 2021" src="https://img.shields.io/badge/Rust-2021-111827?style=flat-square&logo=rust&logoColor=F97316">
  <img alt="Hosts" src="https://img.shields.io/badge/Hosts-Codex%20%7C%20AGY%20%7C%20Claude-111827?style=flat-square">
  <img alt="7 天实测" src="https://img.shields.io/badge/7%20%E5%A4%A9%E5%AE%9E%E6%B5%8B-%E7%9C%81%2069.6%25-064E3B?style=flat-square">
  <a href="LICENSE"><img alt="MIT License" src="https://img.shields.io/badge/License-MIT-111827?style=flat-square"></a>
</p>

<br />

<img src="assets/hero-before-after.svg" alt="agent-rspill 使用前后对比与 7 天实测统计" width="100%" />

</div>

---

## 真正做对了哪几件事？

编码 Agent 跑测试和搜索时有两个死结：跑通时几百行进度日志白烧上下文；失败时宿主硬切线（Codex 2,000 tokens / Antigravity 10 KiB）往往把最关键的断言切没了。`rspill` 挂在 `PreToolUse` 上，把工程边界划得很干净：

- **多入口 POSIX Shell Shim（`~/.rspill/sh -c '...'`）**：同类包装器常把命令编成 Base64，导致 Agent 界面里全是乱码。`rspill` 用不在 `PATH` 内的软链保留合法 POSIX shell 语法，让 Agent Yard 等前端照常拆包显示 `Read ...`、`Searched for ...`、`... on <host>`。
- **一套幂等安装器通吃三家宿主格式**：自动处理 Codex（带标记 TOML 块）、Antigravity（合并 `hooks.json`）、Claude Code（`settings.json` 数组），支持 `--dry-run` 预览、自动 `.rspill.bak` 备份与 `--uninstall`。
- **23 KB Shell/SSH 分类器，远端零安装**：本机自动剥离 `ssh <host> '...'` 里的 `set -o pipefail`、`cd &&`、`env -C`、`timeout`、`bash -lc` 并精炼输出，无需在远端装任何程序；自动放行交互式 `ssh -t` 及带标准输出重定向（`> out.json`）的命令，绝不误伤文件写入。
- **6 个领域感知的 Rust 内置精炼器 + 声明式 TOML**：
  - `stack_compact`：保留报错断言与项目内堆栈帧，折叠三方库刷屏帧。
  - `diag_group`：按文件聚合编译器与 Linter 诊断（`tsc`、`ruff`、`eslint`）。
  - `git_diff_compact` & `git_status_compact`：保留业务源码 hunk，仅折叠 lockfile 与压缩产物。
  - `search_group` & `clip_long_lines`：聚合搜索命中，仅裁切超宽压缩单行（`> 500` 字符），绝不删注释或改行号。
- **全量原文 `0600` 无损落盘**：只要改动或压缩了输出，完整原文就以 `0600` 权限写入 `/tmp/rspill/runs/` 并附 1 行取回路径；小而干净的输出（`<= 40` 行且 `<= 3 KiB`）原字节直通不落盘；绝不吞 `stderr` 与非零退出码，热路径不调用 LLM。

---

## 7 天真实使用统计

采集自 Linux x64 真实本机 + SSH 会话的 `rspill stats --days 7`（**9,315 次运行**，**103.94 MB → 31.58 MB**，总处理耗时 **5.58 秒 ≈ 0.6 ms/次**）：

| 规则 | 次数 | 原始输出 | 精炼后输出 | 节省比例 | 落盘次数 |
| --- | ---: | ---: | ---: | ---: | ---: |
| `js-test`（`vitest` / `node --test` / `jest`） | 70 | 1.74 MB | 58.8 KB | **96.6%** | 46 |
| `typecheck-lint`（`tsc` / `ruff` / `eslint`） | 113 | 3.34 MB | 162.4 KB | **95.1%** | 35 |
| `pytest` | 221 | 2.13 MB | 515.6 KB | **75.8%** | 114 |
| `generic`（兜底 / 复合命令） | 5,842 | 74.10 MB | 19.54 MB | **73.6%** | 2,095 |
| `search`（`rg` / `grep` / `find`） | 969 | 8.60 MB | 2.34 MB | **72.8%** | 308 |
| `build-install`（`npm` / `cargo` / `uv`） | 20 | 10.8 KB | 3.0 KB | **72.0%** | 3 |
| `git`（`diff` / `show` / `status` / `log`） | 192 | 1.21 MB | 572.5 KB | **52.6%** | 83 |
| `read`（`sed` / `cat` / `head`） | 1,888 | 12.82 MB | 8.39 MB | **34.6%** | 789 |
| **合计** | **9,315** | **103.94 MB** | **31.58 MB** | **69.6%（约省 18.1M tok）** | **3,473（37%）** |

> **如实说明权衡**：测试运行器（`75–97%`）和类型检查（`95%`）收益最高；`read` 为保护源码完整性刻意保守（`34.6%`）；约 37% 的命令会触发落盘并在末尾附带一行 `[rspill: ...]` 路径提示。

---

## 安装与接入

### 1. 安装二进制（需 Rust / `cargo`）

```bash
cargo install --git https://github.com/Krual-T/agent-rspill.git
```

<details>
<summary>或从本地源码编译到 <code>~/.local/bin/rspill</code></summary>

```bash
git clone https://github.com/Krual-T/agent-rspill.git
cd agent-rspill
cargo build --release
cp target/release/rspill ~/.local/bin/rspill
```

</details>

### 2. 预览并安装宿主 Hook

```bash
# 先预览精确改动（不写入文件）
rspill install codex --dry-run
rspill install agy --dry-run
rspill install claude --dry-run

# 应用安装（写入前自动生成 .rspill.bak 备份）
rspill install codex     # 或 agy / claude
```

随时卸载或单次绕过：

```bash
rspill install codex --uninstall        # 干净卸载
RAW=1 rspill run -- uv run pytest -v    # 单次绕过，原样直通
```

---

## 常用命令与 TOML 规则定制

```bash
# 直接包装执行（无 Hook 环境也可用）
rspill run -- uv run pytest -q

# 用离线日志调试规则
cat failure.log | rspill filter --cmd "npm run typecheck" --exit-code 2

# 查看或覆盖 TOML 规则（优先级：.rspill/rules/ > ~/.config/rspill/rules/ > 内嵌默认）
rspill rules list
rspill rules show pytest
rspill rules init            # 导出到 ~/.config/rspill/rules/
rspill rules init --project  # 导出到 ./.rspill/rules/

# 查看账本与清理过期落盘文件
rspill stats --days 7
rspill clean --hours 24
```

<details>
<summary>环境变量、宿主契约与本地校验</summary>

| 环境变量 | 默认值 | 说明 |
| --- | --- | --- |
| `RAW` / `RSPILL_RAW` | 未设置 | 设为 `1` 时全局绕过 |
| `RSPILL_MAX_BYTES` | `6656` | 单次输出软字节上限（`6.5 KiB`） |
| `RSPILL_MAX_LINES` | `160` | 单次输出软行数上限 |
| `RSPILL_KEEP_HOURS` | `24` | `/tmp/rspill/runs/` 保留时长 |
| `RSPILL_SPILL_DIR` | `/tmp/rspill/runs` | 自定义落盘目录（`0600` 权限） |
| `RSPILL_STATE_DIR` | `~/.local/state/rspill` | 统计账本目录（`metrics.jsonl`） |

三家宿主的精确 JSON Hook 协议见 [docs/host-contracts.md](docs/host-contracts.md)。

```bash
cargo fmt --check && cargo clippy --all-targets -- -D warnings && cargo test
```

</details>

---

*属于 **Krual Agent Stack**：[Agent Yard](https://github.com/Krual-T/agent-yard) · [Mneme](https://github.com/Krual-T/mneme) · **agent-rspill** · [Krual-Skills](https://github.com/Krual-T/Krual-Skills)*
