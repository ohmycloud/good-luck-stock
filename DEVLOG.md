# DEVLOG

倒序追加：最新的在最上面。每节记录——做了什么 / 坑 / 下次从哪继续。

---

## 2026-07-14 · M8 完成（全部 milestone 收官）

**做了什么**
- 存储层 SqlitePool → AnyPool：M1 埋的「SQL 只写 PG 兼容子集」关口一次兑现，
  repo.rs 20 处 SQL 零改动，只换了 4 行类型签名。
- HWS_DB_URL 贯通 GUI/CLI/守护进程；hws-engined 无头进程（调度+日历+心跳）；
  systemd 模板 + DEPLOY.md。
- 本机 PG 14 实测全链：70952 条导入 → analyze 500 快照 → engined 调度器
  启动 → GUI 连 PG 存活。112 tests 全绿。

**坑**
- sqlx Any 驱动三件事：`install_default_drivers()` 必须显式调；
  内存库写法是 `sqlite::memory:` 不是 `sqlite://:memory:`（empty host）；
  文件 URL 里相对路径含 `..` 解析不可靠（open_db 先 canonicalize）。
- PRAGMA 是 SQLite 方言，AnyPool 下要按 url 前缀条件执行。

**当初三个拆分关口的复盘**
- 关口1（SQL 收口 repo + PG 子集）：兑现成本 ≈ 0，最值的一笔预留。
- 关口2（引擎与 UI 消息通信）：engined 直接复用 TradingContext + 调度器，
  一行业务代码没改。
- 关口3（UI 只消费快照）：GUI 换 HWS_DB_URL 即连远程，零改动。
- 简化取舍：M8 用「共享库」而非网络 RPC——GUI 交易操作在本进程执行写远程库。
  跨进程交易互斥（PG advisory lock）列入后续迭代。

**项目状态**：M0-M8 全部完成。遗留清单（按优先级）：
1. 终极对照（需 TS 版同日在线）
2. PG advisory lock（双进程写库互斥）
3. FactPool 数据代理（25+ AKShare 接口）+ 07:30 晨间补充
4. 中期记忆 LLM 压缩（现为统计降级）
5. 板块异动告警

## 2026-07-14 · M7 完成

**做了什么**
- hws-core::memory（10 单测）：记忆提取/结算、专家表现同步、画像、
  短期截断+中期统计压缩、复盘四维分析、周报月报、表现面板。
- hws-engine::postmarket：16:00 盘后全链 + 调度器接入。
- UI：自定义 KlineChart（ChartView 低层 API 重画蜡烛 + draw_line_series
  叠 MA5/20/60）、Tab ● 选中标记、总览页通知行。
- 真实库验收：权益快照与实盘持仓一致（3 仓/90%/浮盈 26.38%）。

**坑**
- **Button.draw_text 是私有字段**（Label 是 pub）——Tab 高亮不能改字色，
  换 set_text 加 ● 前缀方案。Makepad 各 widget 字段可见性不统一，
  动态改样式前先查 struct 定义。
- CandlestickChart 不支持叠加线系列，但 ChartView 的低层 API
  （begin/draw_candle/draw_line_series/end）全是 pub——自定义 Widget
  直接组合即可，不用 fork 组件。nice_ticks 私有，等价重实现 20 行。
- chrono::Datelike::iso_week 直接给 ISO 周标签，与 TS 手写的
  getWeekLabel 算法等价（测过 2026-07-14 → 2026-W29）。
- 权益快照的复利基准：TS 版从 1.0 起步逐日复利，Rust 版取
  all_daily_equity 最后一条的 total_equity 为基准——首日无历史时 =1.0，
  语义一致且天然支持从 TS 版导入的历史快照续算。

**下次从哪继续（M8：生产部署）**
1. hws-engine + hws-store 编译无头守护进程（bin: hws-engined）：
   main 里就是 TradingContext + spawn_scheduler + 简单健康检查。
2. PG 迁移：migrations 换 PG 方言检查一遍（documents/JSON payload 均兼容），
   sqlx 连接串切换；PG advisory lock 替代进程内 Mutex（多实例安全）。
3. systemd unit + Tailscale 访问说明；GUI 连接远程库的配置项。
4. 终极对照仍待执行（需 TS 版同日在线）。

## 2026-07-14 · M6 完成

**做了什么**
- hws-core::trading：持仓运行时/风控状态机/交易构建全部纯函数化（14 单测）。
- hws-engine::trading::TradingContext：交易执行编排（锁/幂等/实时价回退/
  盘中轮询）；pipeline：盘前分析完整编排 + 调度器；EngineCommand/Event
  消息集 + spawn_engine_loop。
- UI 交互闭环：信号确认/拒绝、持仓减半/平仓按钮 → channel → 引擎 →
  EngineNotice 状态栏回显 + 快照重载。
- trading_flow 集成测试用 MockSource 模拟完整交易日，覆盖 12 个交易场景。
- `hws daily` 真实数据端到端：500 池 → 40 信号，全链生效。

**坑**
- **T+1 与盘中自动平仓的交互**：当天开仓的持仓触发自动止损时，
  close_position 会被 T+1 拦截——这是正确行为（A 股规则），但原 TS 代码
  没有测试覆盖这条路径，集成测试第一版差点把它当 bug "修掉"。
  教训：先查监管规则再改代码。
- tokio::spawn 在 Makepad 的 handle_startup 里直接调会 panic
  （no reactor running）——必须先 `let _guard = rt.enter()`。
- OpenGuardInputs 校验失败要区分「普通拒绝」和「需落 risk_event 的否决」，
  异步落库不能在纯函数里做——用 OpenVeto 枚举把事件语义带出来，
  IO 层拆开处理（第一版用字符串前缀 hack，重构成枚举后清爽了）。
- MockSource 的 K 线要「温和上涨 + 足量流动性」才能通过硬性过滤产出信号；
  随机数据全被 veto，集成测试一度 0 信号。

**下次从哪继续（M7：记忆复盘 + 报表 + 打磨）**
1. memory.ts（1408 行）剩余部分：runDailyMemoryUpdate（盘后记忆写入/回填/
   压缩）、专家表现同步、buildExpertProfile。
2. 盘后分析 runStockAnalysisPostMarket：收盘刷新、持仓重评、复盘记录
   （buildReviewRecord + 四维分析）、板块异动。
3. 周报月报（generateWeekly/MonthlyReport）+ 通知中心 + performanceDashboard。
4. UI：告警/通知展示、Tab 选中态高亮、K 线 MA 线（draw_line_series）。
5. 终极对照待执行：TS 版同日跑一次后 `hws compare`。

## 2026-07-14 · 设置页视觉修正（用户验收反馈）

- Toggle 开启态默认用主题灰（color_inset_active），肉眼几乎看不出开/关。
  覆盖 `draw_bg.color_active: #30a46c` + `mark_color_active: #ffffff`。
  Toggle 的 shader 是胶囊 SDF：color_* 系列控制背景，mark_* 控制滑块圆。
- **PortalList 空态陷阱**：`set_item_range(cx, 0, 1)` 后 `next_visible_item`
  仍会连续给出 item_id 0,1,2,… 直到把视口填满（虚拟列表的 fill 行为），
  不判断 item_id 会把 Empty 模板画 N 遍（用户截图里出现 4 次）。
  正解：空态循环里 `if item_id > 0 { continue }`。todo 官方示例没踩到
  是因为它的 Empty 模板 height 恰好撑满，这个行为对短模板必现。

## 2026-07-14 · 设置页（模型提供商配置）

**做了什么**
- 顶栏加 ⚙ 齿轮按钮 → 设置页（Tab::Settings）：左栏提供商列表
  （状态点：绿=启用+有key，红=未配置），右栏启用开关/API Key（密码框）/
  Base URL/模型列表（添加/删除/连通性测试）/保存。
- SETTINGS 全局状态（RwLock<AIConfig 工作副本>）：编辑先进内存，
  「保存配置」才落库（documents/ai_config）——切 provider 不丢未保存编辑。
- 预置六家提供商骨架（OpenAI/Anthropic/OpenRouter/Grok/Gemini/DeepSeek），
  load 时按名称去重合并进用户已有配置（用户导入的 deepseek 原样保留）。
- 模型「测试」按钮：真实调一次 chat（16 token 上限），
  结果经 DataAction::ModelTestDone 回 UI，绿/红着色。

**坑**
- Splash DSL 的 `#9999ee` 撞上 Rust 浮点字面量歧义（9999e+e 缺指数），
  编译错误 "expected at least one digit in exponent"。**六位十六进制色值
  第 5 位是 e 且前面全数字时会踩**，换 #aabbee 绕开。教训：DSL 色值
  避开 `[0-9]+e[0-9a-f]` 模式。
- Toggle 即 CheckBox 皮肤，API 是 check_box(...).active(cx)/set_active。
- TextInput.returned(actions) 返回 Option<(String, KeyModifiers)>，
  可实现回车快捷添加模型。

**遗留**
- Anthropic 原生协议（非 OpenAI 兼容）只有 Kimi coding 特例支持；
  真正的 anthropic.com API 需要 x-api-key 头 + /v1/messages，M6/M7 补。
- 专家模型分配 UI（45 专家 × 模型下拉）尚未做，属 M6/M7 AI 配置页范畴。

## 2026-07-14 · M5 完成

**做了什么**
- LLM 层六模块移植（~2200 行 TS → hws-engine::llm）：provider 适配 /
  响应解析 / 规则专家 / prompt 组装 / 45 专家投票编排 / 3 提取 agent。
- mock HTTP 集成测试：手写 20 行 TcpListener 假 OpenAI 服务器，
  测通全成功 / 跨 provider fallback / 全失败降级三条链路，不烧真 token。
- 真实 deepseek key 冒烟：30 专家全 LLM 投票零降级，深科技 consensus 0.49
  被正确压 watch——LLM 真实分歧比规则 fallback 有信息量得多。

**坑**
- **发现 TS 版聚合 bug**：buildFallbackVote 保留 assignedModel.modelId，
  而 aggregateVotes 用 `modelId === 'rule-fallback'` 识别规则降级——
  有模型分配的专家降级后会被误计为 llmFallbackCount，isSimulated 失真。
  Rust 版统一改写 "rule-fallback"（记入 M5.md 有意差异清单）。
- 用户的 ai-config.json 里 provider.models 为空、专家均未分配模型
  ——老系统靠 UI 配置，导入的数据反映的是「还没配完」的状态。
  CLI 加 --model 临时分配，正式路径等 AI 配置 UI。
- reqwest 客户端复用：每专家新建 Client 会耗尽连接池，
  mock 测试 10 并发下偶发 hang——用 builder 每次新建但 Connection: close。
- Rust 闭包捕获 &FactPool 传给 async fn 的生命周期：run_agent_with_fallback
  的 call_fn 用 `Fn(AIProvider, String) -> Fut`（owned 参数）绕开。

**下次从哪继续（M6：调度 + 盘中 + 风控 + 交互）**
1. 目标清单已写在 docs/milestones/M6.md（含 M4 遗留的终极对照验收）。
2. scheduler.ts（442 行）→ tokio 定时任务：07:30/08:05/09:25/09:31/16:00，
   用 hws-core::calendar 判交易日，非交易日跳过。
3. 完整盘前分析编排（runStockAnalysisDaily，service.ts:4139-）：
   刷新池→行情→市场状态→快照→LLM投票→信号→持仓评估→落库。
4. updatePositionRuntime / pollIntradayOnce / 风控状态机 / 交互指令
   （确认/拒绝/平仓/减仓）——EngineCommand/EngineEvent 要扩展成真的消息集。
5. UI：信号页加确认/拒绝按钮，持仓页加平仓/减仓，接 EngineCommand。

## 2026-07-14 · M4 完成

**做了什么**
- service.ts 评分链全量移植为 hws-core 四个纯函数模块：
  indicators（指标）/ market（市场状态）/ scoring（快照+三流评分）/
  fusion（融合+Conviction Filter+动作判定）。全部无 IO、显式传时间。
- 黄金回归测试：把库里 308 个 TS 版历史信号当「输入输出对」回放——
  snapshot+marketState 喂给 Rust 版，比对 technical/quant/composite/action。
  技术分量化分 308/308 一致；composite/action 在 126 个可比样本上全一致。
- `hws analyze`：真实数据端到端（市场状态→快照→横截面→信号 TOP10）。

**坑**
- **黄金回归暴露历史数据版本差异**：库里信号是旧版 TS 生成的，缺「追高扣分」
  「LLM 全降级强制 watch」两个后加行为。最初 105 个 composite 不一致全是这个原因
  ——不是移植错了，是「黄金标准」本身旧了。教训：黄金回归要先确认基准数据
  和目标代码版本一致；版本不可比时按行为特征分级跳过（能比多少比多少，
  composite 可比就不因 action 不可比而全跳）。
- TS `Number(bool)` 隐式转换在技术分 trend 里大量出现，Rust 用 `as u8 as f64`
  精确复刻，不能改写成更"优雅"的分支——那会改变 0-5 区间的连续值。
- `quant_weights_shift_with_regime` 首版断言"牛市分>熊市分"是错的：
  mean_reversion 对站上均线的股票几乎恒满分，熊市加权它后总分反而更高。
  这是 TS 版既有行为。教训：断言前先跑 TS 版确认预期，别凭直觉。
- f64 字面量运算链推导不出类型时（`(a-b).abs()`）需显式 `: f64`。

**下次从哪继续（M5：LLM 层）**
1. llm-provider-adapter.ts（164 行）→ hws-engine::llm::provider：
   OpenAI 兼容 chat/completions，per-provider 并发限制（tokio Semaphore）。
2. llm-inference.ts（1384 行）：45 专家投票编排。核心是
   runExpertVoting：分层→组 prompt（含记忆/画像/FactPool 摘要）→并发调用
   →解析 verdict/confidence→聚合共识。fallback 链：主模型→备用模型→规则。
3. llm-extraction.ts（660 行）：公告/新闻/舆情三个提取 agent。
4. AI 配置已在 M1 导入（ai-config.json → documents 表），provider/expert
   定义直接可用；测试用 mock HTTP（不真调 LLM）+ 可选真实 key 冒烟。
5. UI：AIConfigTab 可后置，先保证引擎链路跑通。

## 2026-07-14 · M3 完成

**做了什么**
- Elm 式数据流落地：`SNAPSHOT`（static RwLock）为 UI 唯一数据源；
  App::handle_startup 里建 tokio Runtime + spawn 后台加载；
  完成后 `Cx::post_action(DataAction::SnapshotReady)` 通知 UI 线程刷新。
  这是 aichat 官方示例的同款模式（CHAT_DATA + post_action）。
- 四个 PortalList 自定义 Widget（TradesList/SignalsList/PositionsList/WatchList），
  `#(XxxList::register_widget(vm))` 注册进 script_mod，draw_walk 里读快照填充行。
- K 线：直接用 makepad 内置 CandlestickChart（chart.rs），set_data(Vec<Candle>)，
  A 股配色 live 属性覆盖。自选页点击行 → tokio 加载 kline → post_action 刷新。
- 验收测试跑真实库：2026-05-20 60 信号、3 持仓、K 线 120 根全部读出。

**坑**
- **Makepad 2.0 移除了 apply_over**（1.x 的 API）。运行期动态改样式的正路：
  `label.borrow_mut()` → 直接赋值 `inner.draw_text.color = vec4f(...)` → redraw。
- `View.draw_bg` 类型是 DrawQuad，**没有 color 字段**（SolidView/RoundedView
  的 DSL color 属性走 shader instance，不是 Rust 字段）。想动态改背景色，
  要么用 DrawColor 的 widget，要么换思路（本次给徽章文字上色替代底色）。
- Label 默认字色接近白色，深色背景没问题；但浅色背景必须显式设 color。
- 内置主题已含中文字体（LXGWWenKai），无需自带 ttf。
- macOS screencapture 在无录屏权限时静默失败，GUI 视觉验收只能人工。

**下次从哪继续（M4：评分与信号引擎）**
1. 移植 service.ts 里的评分部分：computeTechnicalScore / computeQuantScore /
   融合权重 / Conviction Filter / 信号动作判定。行数多但都是纯函数，
   放 hws-core（无 IO），适合逐函数对照移植 + 单测。
2. 行为基准：原仓库 backend/tests/stockAnalysisScoringUpgrade.test.ts、
   stockAnalysisService.test.ts 里的评分断言，可以把测试用例的输入输出
   抄成 Rust 测试夹具。
3. 市场状态计算（marketState/regime 判定）也在这一批：输入是指数历史 +
   行情宽度，输出 MarketState + MarketRegime。
4. UI 侧不动；M4 纯 hws-core，产出用 CLI 验证（hws analyze --dry-run 之类）。

## 2026-07-14 · M2 完成

**做了什么**
- trading-calendar.ts（609 行）→ hws-core::calendar。设计改动：不再隐式取
  「当前时间」，全部显式传 NaiveDate/NaiveTime（可测试、时区责任上移调用方）；
  在线日历从「模块级全局缓存」变为可注入的 TradingCalendar 结构。
- python3 子进程桥（hws-engine::python）：JSON envelope 协议、PYTHONPATH
  注入 pip --user 路径、tokio timeout + kill_on_drop 强杀。
- DataSource trait + AkshareSubprocess：股票池/全A/日历走 akshare 子进程，
  行情/K线/指数走东财→腾讯 HTTP 降级链（reqwest + rustls）。
- `hws fetch` 六个子命令全部真实数据验收通过（500 成分股、实时行情、
  90 根 K 线、40 日指数、242 个交易日）。

**坑**
- **最大的坑：本地 Clash 代理（localhost:7897）**。akshare 的国内数据源
  （中证官网 excel 下载）走代理后 120s 都拉不完，直连只要几秒。
  症状特征：shell 直跑 python 正常（zsh 配置里可能没 export 代理），
  从 Rust spawn 就超时（继承了 GUI/终端会话的代理变量）。
  用 `lsof -p <pid>` 看到 TCP 连到 localhost:7897 才定位。
  解决：子进程默认 env_remove 所有代理变量，HWS_KEEP_PROXY=1 逃生。
- csindex 接口即使直连也波动 14~48s，超时放宽到 120s。
- 腾讯行情 `~` 分隔协议测试夹具手写必错位，用 `vec!["0"; 46]` 按索引构造。

**下次从哪继续（M3：UI 骨架）**
1. Makepad Tab 导航（Dashboard/信号/持仓/自选四页只读）。
   参考 frontend/src/apps/AIQuant/ 的 Tab 结构与 dashboardMeta.ts。
2. 数据链路：GUI 启动 → tokio 后台加载 SQLite（data/hws.db 已有 M1 导入
   的 308 信号 + 70000 K线 + M2 拉的实时行情）→ Cx::post_action 推 UI。
3. K 线 MiniChart 用 Sdf2d 画（参考原 MiniChart.tsx 339 行的画法：
   蜡烛图 + MA 线）。涨红跌绿（A 股配色！别用美股红绿方向）。
4. 启动时 `cargo run -- --hot` 开热重载调 UI 布局。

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
