# 生产部署（M8）

目标形态：

```
Ubuntu 服务器（7×24）
  ├── hws-engined（systemd 用户服务）──► PostgreSQL（本机，仅监听 127.0.0.1）
  └── Tailscale（组网）
你的电脑
  └── hws GUI ── HWS_DB_URL ──► 服务器 PG（经 Tailscale 内网地址）
```

引擎在服务器上按时刻表干活（08:05 盘前 / 09:31 自动执行 / 盘中轮询 / 16:00 盘后），
GUI 随开随关，打开即看到最新状态；确认信号/平仓等操作直接落库，
风控校验在共享的 TradingContext 逻辑里两端一致。

## 1. 服务器准备（Ubuntu 24.04）

```bash
# PostgreSQL
sudo apt install postgresql
sudo -u postgres createuser --pwprompt hws     # 记住密码
sudo -u postgres createdb -O hws hws

# PG 监听保持默认 127.0.0.1（不暴露公网）；GUI 经 Tailscale 访问时，
# 在 postgresql.conf 加 listen_addresses = 'localhost, <tailscale IP>'
# 并在 pg_hba.conf 允许 tailscale 网段：
#   host  hws  hws  100.64.0.0/10  scram-sha-256

# Python + akshare（股票池/交易日历/宏观数据）
python3 -m pip install --user akshare

# Tailscale
curl -fsSL https://tailscale.com/install.sh | sh && sudo tailscale up
```

## 2. 部署引擎

本机交叉编译或服务器上编译：

```bash
cargo build --release -p hws-engined -p hws-app
mkdir -p ~/hws && cp target/release/hws-engined target/release/hws ~/hws/
```

环境文件 `~/hws/.env`（chmod 600）：

```
HWS_DB_URL=postgres://hws:密码@localhost/hws
HWS_LLM_TOP=10
```

一次性数据导入（老 TS 版 JSON → PG）：

```bash
cd ~/hws && HWS_DB_URL=postgres://hws:密码@localhost/hws ./hws import ~/文档/AI炒股分析
```

systemd 用户服务：

```bash
mkdir -p ~/.config/systemd/user
cp scripts/hws-engined.service ~/.config/systemd/user/
systemctl --user daemon-reload
systemctl --user enable --now hws-engined
loginctl enable-linger $USER        # 注销后服务继续跑
journalctl --user -u hws-engined -f # 看日志
```

## 3. 本机 GUI 连远程

```bash
HWS_DB_URL=postgres://hws:密码@<服务器tailscale名>/hws cargo run --release -p hws-app
```

所有 CLI 子命令（daily/postmarket/analyze/compare/fetch）同样认 `HWS_DB_URL`。

## 4. 备份

```bash
# crontab：每日收盘后备份
30 16 * * 1-5 pg_dump hws | gzip > ~/backups/hws-$(date +\%F).sql.gz
```

## 5. 单机模式（不想上服务器）

一切照旧：不设 `HWS_DB_URL` 时 GUI 用本地 `data/hws.db`（SQLite），
调度器随 GUI 进程内跑——代价是电脑必须在交易时段开机。

## 已知边界

- **两端同时写**：交易操作的互斥锁是进程内 Mutex，GUI 与 engined 分属两个进程时
  不互斥。实际风险低（人工操作与 09:31/盘中自动平仓撞毫秒级窗口才会竞争，
  且幂等窗口/nonce 仍然生效），彻底解法是 PG advisory lock，列入后续迭代。
- 指令流是「共享库」模式而非网络 RPC：GUI 的交易操作在 GUI 进程内执行、
  直接写远程库。engined 下一轮轮询即可见。
