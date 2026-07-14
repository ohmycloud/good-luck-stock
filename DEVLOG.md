# DEVLOG

倒序追加：最新的在最上面。每节记录——做了什么 / 坑 / 下次从哪继续。

---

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
