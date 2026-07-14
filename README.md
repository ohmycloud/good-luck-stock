# high-winning-stock

用 Rust + [Makepad](https://github.com/makepad/makepad) 重写的 A 股 AI 辅助决策工作台
（原型：ClawOS 的 AI 炒股模块，TS/React 前后端 → 单个 Rust 可执行文件）。

## 状态

- [x] **M0** 脚手架（workspace + Makepad 空窗口）
- [x] **M1** 领域模型 + SQLite 存储 + 老数据导入
- [x] **M2** 交易日历 + AKShare 数据采集
- [x] **M3** UI 骨架（Dashboard / 信号 / 持仓 / 自选 + K线）
- [x] **M4** 评分与信号引擎
- [x] **M5** LLM 专家投票层
- [x] **M6** 调度 + 盘中监控 + 风控
- [x] **M7** 记忆复盘 + 报表
- [x] **M8** 生产部署（engine 守护进程 + PostgreSQL）

方案与进度：[docs/PLAN.md](docs/PLAN.md) · [DEVLOG.md](DEVLOG.md) · [docs/milestones/](docs/milestones/)

## 运行

```bash
cargo run -p hws-app        # GUI（单机模式，本地 SQLite）
cargo test                  # 全部测试

# 生产模式（见 docs/DEPLOY.md）
HWS_DB_URL=postgres://…  hws-engined   # 服务器：引擎守护进程
HWS_DB_URL=postgres://…  hws           # 本机：GUI 连远程库
```

## 结构

```
crates/
├── hws-core/      # 领域模型 + 纯业务逻辑（无 IO）
├── hws-store/     # sqlx repository（SQLite / PostgreSQL 双后端）
├── hws-engine/    # 调度、数据采集、LLM、交易执行
├── hws-engined/   # 无头守护进程（bin: hws-engined，服务器 7×24）
└── hws-app/       # Makepad GUI（bin: hws）
```

## 免责声明

本软件只做辅助分析、风险提示和本地记录，不构成投资建议，不保证收益。
任何交易决策和资金风险由使用者自行承担。
