# DEVLOG

倒序追加：最新的在最上面。每节记录——做了什么 / 坑 / 下次从哪继续。

---

## 2026-07-14 · M1 完成

**做了什么**
- types.ts（1460 行 / ~60 类型）全量移植为 hws-core::types 七个子模块；
  用真实数据 round-trip 测试（~90 个 JSON 文件解析 → 重序列化 → 逐字段比对）验证。
- hws-store：migrations + Repo。设计取向：高频查询字段提升为列，
  完整对象存 payload（JSON 文本），读路径只反序列化 payload——保真优先。
- `hws import` CLI：真实数据导入 70952 条（signals 308、K线 70000、事实池 11…），
  验收测试从 SQLite 查询与原文件逐字段一致。

**坑**
- serde snake_case 推导 `TakeProfit1` → `take_profit1`，但老数据是
  `take_profit_1`（带下划线）。IntradayAlertType 需显式 rename。教训：
  **每个枚举都要拿真实数据验证，不能只信 types.ts 的字面量**。
- data-agents/ 混放两种文件前缀（fact-pool-*、llm-extraction-*），glob 要带前缀过滤。
- WatchLogEntry 的 `tPlus1Return` 也是 camelCase 推导不出来的（t_plus1_return
  → tPlus1Return 恰好能对上，但 `treasuryYield10y`、`us10yYieldChange` 不行，显式 rename）。
- memory-store.json 的 memories 是空对象：老系统还没积累专家记忆，导入 0 条正常。
- sqlx SQLite 内存库连接池默认多连接会各自打开独立内存库，测试必须 max_connections(1)。

**下次从哪继续（M2：交易日历 + 数据采集）**
1. `trading-calendar.ts`（609 行）→ hws-core::calendar：纯逻辑，直接移植 +
   拿原文件里的节假日表做测试基准。
2. hws-engine：`DataSource` trait（async fn 拉行情/K线/股票池/宏观…）+
   AKShare python3 子进程实现。原代码在 `data-agents.ts:457-` 内嵌 python
   脚本字符串，可以直接搬。注意超时（原代码 60s）与 PYTHONPATH 处理（data-agents.ts:108-140）。
3. CLI 增加 `hws fetch quotes` 之类的调试命令，验收=拉到真实行情落库。
4. 本机需装 akshare：`pip3 install akshare`（先 `python3 -c "import akshare"` 探测）。


## 2026-07-14 · M0 完成

**做了什么**
- 盘点原仓库：炒股相关 = 后端 `services/stock-analysis/`（18k 行 TS）+
  前端 `apps/AIQuant/`（9.6k 行 React），其余模块（音乐/Reader/网盘…）全部无关。
- 定稿方案（见 docs/PLAN.md）：单机单体先行、sqlx+SQLite、AKShare 子进程、
  M8 拆 engine+PG 上生产。
- 建 workspace 四 crate，空窗口跑通，`cargo test` 4 个占位测试全过。

**坑**
- Makepad 2.0 的 `app_main!` 只在非 macOS 主 crate 情况下自动生成 `main()`；
  实际展开是生成 `pub fn app_main()`，需要在 `main.rs` 手动调用
  `app::app_main()`（官方 hello_world 用 `src/main.rs` 单文件所以没这问题）。
- makepad 必须钉 rev：dev 分支 API 变动频繁，`branch = "dev"` 会在某天
  `cargo update` 后突然编译不过。已钉 `4f9ce7a8`（2026-07-10）。
- 本机 `~/.cargo/git/checkouts` 里已有该 rev 缓存，首次构建 ~26s。

**下次从哪继续（M1）**
1. 通读原 `types.ts`（1460 行，~60 类型），按域拆成 hws-core::types 子模块
   （market / signal / position / trade / expert / memory / config）。
2. serde 全部 `rename_all = "camelCase"` 或按字段核对——TS 侧是 camelCase，
   M0 的 SignalAction 已验证枚举值是 snake_case 字符串，**结构体字段名要逐一核对**。
3. hws-store：migrations 目录 + 核心表（signals/positions/trades/…），
   SQL 记住只写 SQLite/PG 兼容子集。
4. 导入工具：`hws import <老目录>`，老数据在 `~/文档/AI炒股分析/`
   （market/signals/journal/portfolio/reports/experts/cache/config 子目录，
   文件名模式见原 store.ts:268-876）。
