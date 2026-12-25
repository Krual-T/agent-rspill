<div align="center">

# agent-rspill (`rspill`)

**给 AI 编程助手装上输出泄压阀：省下 70%+ 上下文，同时绝不丢报错定位。**

> **R**ust + **spill**（溢出落盘）+ **respect**（尊重原始输出，绝不暴力乱砍代码）。

单文件 Rust 二进制，面向 **Codex CLI**、**Antigravity (`agy`)**、**Claude Code** 与日常终端：声明式 TOML 精炼规则、全量原文 `0600` 落盘、天然穿透 SSH 零远端安装。

[English](README.md) · [简体中文](README.zh-CN.md) · [宿主 Hook 契约说明](docs/host-contracts.md)

<p>
  <img alt="Rust 2021" src="https://img.shields.io/badge/Rust-2021-111827?style=flat-square&logo=rust&logoColor=F97316">
  <img alt="Hosts" src="https://img.shields.io/badge/Hosts-Codex%20%7C%20AGY%20%7C%20Claude-111827?style=flat-square">
  <img alt="Rules" src="https://img.shields.io/badge/Rules-Declarative%20TOML-111827?style=flat-square">
  <img alt="Overhead" src="https://img.shields.io/badge/Overhead-~0.6ms%2Frun-064E3B?style=flat-square">
</p>

<br />

<img src="assets/hero-before-after.svg" alt="agent-rspill 使用前后对比与 7 天实测统计" width="100%" />

</div>

---

## 为什么需要 `rspill`？

Agent 每次跑 `pytest`、`vitest`、`tsc`、`cargo test` 或 `rg` 时，通常会踩两个坑：

1. **跑通也在白烧上下文**：几百行框架头信息、进度点和通过列表塞满上下文，其实有效结论只有一句“全部通过”。
2. **报错时被宿主一刀切**：宿主硬截断线（如 Codex 2,000 tokens、Antigravity 10 KiB）往往把最关键的断言和项目堆栈切没了。

`rspill` 静默挂在宿主的 `PreToolUse` Hook 上，同时解决这两个问题：

- **成功时压成必要结论**：`pytest`、`vitest`、`node --test`、`cargo test`、`tsc`/`ruff`/`eslint` 及构建命令跑通时收敛为 1–5 行摘要。
- **失败或超长时保真落盘**：原文以 `0600` 权限落盘到 `/tmp/rspill/runs/` 并附 1 行取回路径，终端保留断言与项目内堆栈帧，折叠三方库刷屏帧。
- **绝不篡改代码与行号**：小输出（`<= 40` 行且 `<= 3 KiB` 且无超宽单行）原字节直通不落盘；`git diff` 保留业务源码 hunk 仅折叠 lockfile/压缩产物；`sed`/`cat` 仅裁超宽单行压缩代码。
- **SSH 远端零安装**：本机自动拆包 `ssh <host> '...'`（剥离 `set -o pipefail`、`cd &&`、`env -C`、`bash -lc` 等包装），远端无需装任何东西；裸 `ssh` / `-t` / `-tt` 直接放行。
- **严控在宿主硬切线之下**：默认软预算 `6.5 KiB` / `160` 行，避免触发宿主二次截断。

> **刻意不做什么**：不改写源码注释或行号，不吞 `stderr` 和非零退出码，不在执行热路径里调用任何 LLM。

---

## 60 秒快速上手

### 1. 安装二进制

需要本机已安装 Rust 工具链（`cargo`）：

```bash
cargo install --git https://github.com/Krual-T/agent-rspill.git
```

<details>
<summary>或从源码编译到 <code>~/.local/bin/rspill</code></summary>

```bash
git clone https://github.com/Krual-T/agent-rspill.git
cd agent-rspill
cargo build --release
cp target/release/rspill ~/.local/bin/rspill
```

</details>

### 2. 预览并安装宿主 Hook

写入任何宿主配置前都会自动生成 `.rspill.bak` 备份，建议先 `--dry-run` 预览改动：

```bash
# 先预览，不改文件
rspill install codex --dry-run
rspill install agy --dry-run
rspill install claude --dry-run

# 确认后安装
rspill install codex
rspill install agy
rspill install claude
```

**成功信号**：宿主 `PreToolUse` Hook 已指向 `~/.rspill/sh -c '<cmd>'`。之后当测试、构建或搜索输出被精炼时，末尾会出现一行 `[rspill: ...]` 摘要与原始落盘路径。

**随时一键撤销或绕过**：

```bash
rspill install codex --uninstall        # 卸载 Hook
RAW=1 rspill run -- uv run pytest -v    # 单次全局绕过，原样直通
```

<details>
<summary><strong>直接让你的 AI Agent 帮你装</strong></summary>

把下面这句发给 Codex / Antigravity / Claude Code：

```text
请用 cargo 从 https://github.com/Krual-T/agent-rspill 安装 agent-rspill，先执行 `rspill install <我的宿主> --dry-run` 给我看变更，等我确认后再应用。
```

</details>

---

## 7 天真实使用统计

数据来自本机真实本地 + SSH 编码会话的 `rspill stats --days 7` 账本（**9,315 次命令**，**103.9 MB → 31.6 MB**，总额外耗时仅 **5.58 秒**，约 **0.6 ms/次**）：

| 规则 | 次数 | 原始输出 | 精炼后输出 | 节省比例 | 落盘次数 |
| --- | ---: | ---: | ---: | ---: | ---: |
| `js-test`（`vitest` / `node --test` / `jest`） | 70 | 1.74 MB | 58.8 KB | **96.6%** | 46 |
| `typecheck-lint`（`tsc` / `ruff` / `eslint`） | 113 | 3.34 MB | 162.4 KB | **95.1%** | 35 |
| `pytest` | 221 | 2.13 MB | 515.6 KB | **75.8%** | 114 |
| `generic`（兜底 / 多段混合批查） | 5,842 | 74.10 MB | 19.54 MB | **73.6%** | 2,095 |
| `search`（`rg` / `grep` / `find`） | 969 | 8.60 MB | 2.34 MB | **72.8%** | 308 |
| `build-install`（`npm` / `cargo` / `uv`） | 20 | 10.8 KB | 3.0 KB | **72.0%** | 3 |
| `git`（`diff` / `show` / `status` / `log`） | 192 | 1.21 MB | 572.5 KB | **52.6%** | 83 |
| `read`（`sed` / `cat` / `head`） | 1,888 | 12.82 MB | 8.39 MB | **34.6%** | 789 |
| **合计** | **9,315** | **103.94 MB** | **31.58 MB** | **69.6%（约省 18.1M tok）** | **3,473** |

---

## 常用命令与 TOML 规则定制

```bash
# 直接包装执行（日常终端或无 Hook 宿主）
rspill run -- uv run pytest -q

# 管道离线调试规则
cat failure.log | rspill filter --cmd "npm run typecheck" --exit-code 2

# 查看与覆盖声明式 TOML 规则（优先级：.rspill/rules/ > ~/.config/rspill/rules/ > 内嵌默认）
rspill rules list
rspill rules show pytest
rspill rules init            # 导出到 ~/.config/rspill/rules/
rspill rules init --project  # 导出到当前项目 ./.rspill/rules/

# 查看节省统计与清理过期落盘文件
rspill stats --days 7
rspill stats --days 7 --json
rspill clean --hours 24
```

<details>
<summary>环境变量与宿主 Hook 契约</summary>

| 环境变量 | 默认值 | 说明 |
| --- | --- | --- |
| `RAW` / `RSPILL_RAW` | 未设置 | 设为 `1` 时全局绕过，原样直通 |
| `RSPILL_MAX_BYTES` | `6656` | 单次输出软字节上限（`6.5 KiB`） |
| `RSPILL_MAX_LINES` | `160` | 单次输出软行数上限 |
| `RSPILL_KEEP_HOURS` | `24` | `/tmp/rspill/runs/` 过期自动清理时长 |
| `RSPILL_SPILL_DIR` | `/tmp/rspill/runs` | 自定义原文落盘目录（文件权限 `0600`） |
| `RSPILL_STATE_DIR` | `~/.local/state/rspill` | 统计账本目录（`metrics.jsonl`） |

关于多入口 Shell Shim (`~/.rspill/sh`) 及 Codex / Antigravity / Claude Code 的精确 JSON 协议细节，见 [docs/host-contracts.md](docs/host-contracts.md)。

</details>

---

## 本地开发与校验

```bash
cargo fmt --check
cargo clippy --all-targets -- -D warnings
cargo test
```

---

## Krual Agent Stack 生态

| 项目 | 定位 |
| --- | --- |
| [**Agent Yard**](https://github.com/Krual-T/agent-yard) | 自托管 Codex 浏览器工作台（本机 + SSH、文件预览、定时任务） |
| [**OpenRelay**](https://github.com/Krual-T/OpenRelay) | 把本地 Codex 真实会话按目录接进飞书线程 |
| [**Mneme**](https://github.com/Krual-T/mneme) | 本地优先的纯 Markdown + Git 长期记忆系统（MCP） |
| **agent-rspill** *(本仓库)* | Rust 输出精炼与落盘工具，节省 70%+ Agent 上下文 |
| [**Krual-Skills**](https://github.com/Krual-T/Krual-Skills) | 15 个可按需软链的 `SKILL.md` 工程/科研/写作技能库 |
