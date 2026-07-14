# high-winning-stock 开发方案（定稿 2026-07-14）

用 Rust + Makepad 重写 ClawOS 的 AI 炒股模块（原项目：`../ClawOS-HighWinningStock`，
TS 后端约 18k 行 + React 前端约 9.6k 行），目标是把「前后端分开部署」收敛为
「单个可执行文件」，并为后期上服务器预留拆分能力。

## 已敲定的决策

1. **独立新仓库**（本仓库），与原 TS 仓库并列，方便对照移植。
2. **数据采集**：`DataSource` trait 抽象；第一阶段用 python3 子进程调 AKShare
   （与原项目行为一致，可并行、可 kill、崩溃不连带 GUI）。不用 PyO3
   （GIL 串行、C 扩展崩溃连带、构建复杂）；后期可换纯 Rust HTTP 直连。
3. **存储**：sqlx，SQLite 先行；SQL 只写 SQLite/PG 兼容子集；低频配置仍用 JSON。
   老 JSON 实盘数据通过一次性导入工具迁入。
4. **形态**：先单机单体（GUI + 引擎 + SQLite 同进程），M8 拆 engine 守护进程
   + PostgreSQL 上服务器（生产环境）。
5. **UI ↔ 引擎**：只通过消息通信（`EngineCommand` / `EngineEvent`，
   异步侧用 `Cx::post_action` 桥回 UI 线程），不共享内存状态。

## 架构（M8 拆分的三个关口）

```
crates/
├── hws-core/      # 领域模型 + 评分/风控/记忆等纯逻辑（无 IO）
├── hws-store/     # sqlx repository 层        ← 关口1：SQL 全部收口在此
├── hws-engine/    # 调度、DataSource、LLM     ← 关口2：与 UI 只通过消息通信
└── hws-app/       # Makepad GUI               ← 关口3：只消费状态快照+发指令
```

M8 拆分时：`hws-engine + hws-store` 编译为无头守护进程（连接串换 PG），
`hws-app` 变远程客户端，通信层从进程内 channel 换 gRPC/HTTP over Tailscale。

## Milestones

| # | 内容 | 验收 |
|---|---|---|
| M0 | 脚手架：workspace 四 crate、Makepad 空窗口、DEVLOG 机制 | `cargo run` 出窗口 ✅ |
| M1 | 领域模型 + sqlx/SQLite schema + 老 JSON 导入工具 | 导入实盘数据，查询与原文件一致 |
| M2 | 交易日历 + DataSource trait + AKShare 子进程实现 | CLI 拉到真实行情落库 |
| M3 | UI 骨架：Tab 导航、Dashboard/信号/持仓/自选只读、Sdf2d K线 | 打开应用看到真实历史数据 |
| M4 | 评分与信号引擎（技术/量化/融合/Conviction Filter） | 与 TS 版输出一致（原测试为基准） |
| M5 | LLM 层：提供商适配、45 专家投票、FactPool、AI 配置页 | 真实 API key 跑通一次盘前分析 |
| M6 | 调度 + 盘中监控 + 风控 + 交互（确认/拒绝/平仓/减仓） | 模拟完整交易日；**终极对照**：与仍在运行的 TS 版同一交易日并行跑盘前分析，逐信号比对 |
| M7 | 记忆复盘 + 周报月报 + 通知 + 主题打磨 | 功能对齐清单勾完 |
| M8 | 生产部署：拆 engine 守护进程 + PG 迁移 + systemd/Tailscale | 服务器 7×24 跑引擎，桌面远程连 |

## 原项目炒股代码地图（移植来源）

后端 `backend/src/services/stock-analysis/`：

| 文件 | 行数 | 去向 |
|---|---:|---|
| types.ts | 1460 | hws-core::types（M1） |
| store.ts | 1144 | hws-store（M1，JSON→SQLite） |
| trading-calendar.ts | 609 | hws-core::calendar（M2） |
| data-agents.ts | 2100 | hws-engine::data（M2） |
| service.ts | 7148 | 按职责拆散：评分→M4，交互→M6，报表→M7 |
| llm-inference.ts / llm-extraction.ts / llm-provider-adapter.ts | ~2200 | hws-engine::llm（M5） |
| scheduler.ts | 442 | hws-engine::scheduler（M6） |
| memory.ts | 1408 | hws-core::memory + hws-store（M7） |
| sa-logger.ts / fundamentals.ts | ~580 | tracing / M4 |
| routes/stock-analysis.ts | 984 | 消失（单体无 HTTP 层） |

前端 `frontend/src/apps/AIQuant/`（12 个 Tab，9.6k 行）→ hws-app::tabs（M3/M5/M6/M7）。

行为基准：原仓库 `backend/tests/stockAnalysis*.test.ts` 等约 20 个测试文件。

## 记录机制

- `DEVLOG.md`：每次开发会话追加（日期、做了什么、坑、下次从哪继续）。
- `docs/milestones/Mx.md`：milestone 开始写目标清单，结束逐项打勾 + 验收输出。
- git：随做随 commit，每个 milestone 打 tag（`m0-done` …）。
