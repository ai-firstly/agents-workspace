# 交付与验收记录

2026-12-26，北京时间 / 新加坡时间（UTC+8）。GitHub 仓库：[ai-firstly/agents-workspace](https://github.com/ai-firstly/agents-workspace)（原 `ai-firstly/orca-workspace`）。

## 可直接使用的地址

- **Orca 公开源（唯一授权源）**：[管理员登录](https://orca.lagent.run/login) · [控制台](https://orca.lagent.run/control) · [工作区书签](https://orca.lagent.run/web-index.html) · [健康检查](https://orca.lagent.run/healthz)
- **平台入口**：[Railway 服务](https://railway.com/project/b766f116-9054-4a3e-805e-4101d5a83ede/service/dc99f8b4-65b2-4cb3-9e5e-03643d793301?environmentId=12fc6dec-a20f-47b9-93cb-fae3dab32700) · [最新部署](https://railway.com/project/b766f116-9054-4a3e-805e-4101d5a83ede/service/dc99f8b4-65b2-4cb3-9e5e-03643d793301?id=fff4fd83-c534-4ec9-914e-df870b0e79c0)（上一可回滚部署：`d684ab7e-a791-49b4-af92-dd5bf83b46d5`）

在该服务的 Variables 中读取 `ADMIN_PASSWORD`，登录后即可：
- 点击 **生成一次性链接** 给新浏览器扫码或打开（2 分钟有效、仅可兑换一次、无管理权限）；
- 点击 **生成原生访问链接** 复制 `orca://pair?code=...` 给原生 Orca 桌面端（设置 → Remote Orca Servers → 添加服务器）或 `orca` CLI（`orca environment add` / `--pairing-code`），端点为当前 Orca 公开源，首次添加后自动兑换独立凭据并作废原链接。
- 在控制台分栏管理 **已登录的浏览器（网关会话）** 与 **Orca 已配对设备与访问链接（运行时）**。**浏览器网关会话最长有效期为 7 天，服务重启、更新环境变量或重新部署后需重新登录**；原生 Orca 配对持久化保存在 `/data` 卷中，撤销后立即断开连接并永久失效。

Orca 只认单一公开源：默认优先取 `ORCA_PUBLIC_URL`（当前已设为 `https://orca.lagent.run`），未配置时回退到 Railway 注入的 `RAILWAY_PUBLIC_DOMAIN`，本地缺省 `http://localhost:$PORT`。**域名发生任何变化时，必须同步更新 `ORCA_PUBLIC_URL` 并等待部署就绪，否则网关会因 `Host` 不匹配而返回 `421 Misdirected Request`**（Railway 平台域名 `orca-server.up.railway.app` 自 2026-12-26 起即处于此状态，属预期）。`ORCA_ALLOWED_URLS` 已废弃。详见 [运维手册与检查清单](operations.md)。

## 文件与版本

| 文件 | 作用 |
| --- | --- |
| `Cargo.toml`、`Cargo.lock`、`src/main.rs`、`src/app.rs` | Laravel for Rust 0.5.0，Axum 0.8.9，Tokio，Docker 构建使用 Rust 1.100 系列 |
| `src/routes/web.rs`、`src/auth.rs`、`src/config.rs`、`src/proxy.rs`、`src/t3_proxy.rs` | 控制台、管理员与工作区权限、一次性浏览器邀请、原生 `orca://pair?code=...` 生成、运行时设备列表与撤销、域名持久化、同源静态资源、浏览器 WS 与原生 Orca E2EE WS 桥接、可选 T3 Code 独立 Host HTTP/WS 代理 |
| `resources/{login,control,guest,join}.html`、`style.css`、`portal.js`、`bootstrap.js` | 中文页面、复制、二维码、原生 Orca 添加服务器面板、运行时设备撤销列表、T3 Code 配对与会话管理、官方 Web 启动 |
| `Dockerfile`、`docker/start`、`docker/runtime.mjs`、`docker/t3-runtime.mjs`、`docker/{ORCA,T3CODE}-LICENSE` | 官方 Orca v1.4.323 AppImage 与 T3 Code v0.1.18，构建核验 amd64/arm64 发布 SHA-256；`orca-ide serve --supervise` 与可选 `t3 serve` 独立监督运行，Node 24、Codex CLI 0.180.0、Claude Code 2.1.358；私有 Unix 套接字分别支持 Orca `pair`/`devices`/`revoke` 与 T3 Code 配对/会话白名单操作 |
| `.env.example`、`.dockerignore`、`.railwayignore`、`.gitignore` | 配置示例与上传边界 |
| `package.json`、`pnpm-lock.yaml`、`tests/{browser.mjs,edge.mjs,native.mjs,t3.mjs,local.sh}` | pnpm 管理的 Playwright 1.58.2 浏览器验收、无凭据边界探针、本机真实 `orca` CLI 原生配对/RPC/切换/撤销验收、T3 Code 双端隔离验收与隔离 Docker 回归 |
| `README.md`、`docs/{operations.md,acceptance.md,railway.graphql,railway.toml}` | 快速开始、运维与检查清单、验收报告、真实实例设置和旧格式参考 |

## 单域名复用、生产部署与 Railway 模板正式发布（2026-12-27 UTC+8）

- **代码与文档**：提交 `116d757` 实现单域名复用（`T3CODE_PUBLIC_URL` 与 Orca 公开源相同时启用，保留双域名兼容）：网关管理路径 `/login`、`/logout`、`/control*`、`/join`、`/redeem`、`/portal.js`、`/healthz` 与 Orca 路径 `/web-index.html`、`/orca/assets/*`、`/cmaps/*`、`/standard_fonts/*`、`/wasm/*`、`POST /pair`、`WS /` 走网关 / Orca；`GET /`、`GET /pair`、`/assets/*`、`/api/*`、`/oauth/*`、`/.well-known/*`、`WS /ws*` 走 T3 Code；Orca HTML 的 `./assets/` 与 `bootstrap.js` 入口重写到 `/orca/assets/`，转发 T3 前剥离 `__Host-orca` / `local-orca` Cookie。本地 `cargo fmt`、`cargo test`（16 passed, 0 failed）、`cargo clippy --all-targets -- -D warnings` 全通过。提交 `a2ddecc` 更新 README、`RAILWAY_TEMPLATE.md` 与 `docs/operations.md` 的单域名说明。
- **生产部署与域名槽位**：Railway 生产部署 `fff4fd83-c534-4ec9-914e-df870b0e79c0` 状态 `SUCCESS`，仍以双域名兼容模式运行（`orca.lagent.run/healthz`、`/login` 200，`tests/edge.mjs` PASS）。因当前套餐限制单服务最多 2 个自定义域名，经确认解绑 `t3.lagent.run`（`56ad926e-b9ae-46f9-8f42-62971a10466a`），注册单域名 `workspace.lagent.run`（`8bc16bcd-0e10-4156-a927-73f54b95323d`，`targetPort: 8080`，CNAME 目标 `ztypsot9.up.railway.app`）。DNS 与 TLS 就绪前暂保留现有 `ORCA_PUBLIC_URL=https://orca.lagent.run` / `T3CODE_PUBLIC_URL=https://t3.lagent.run` 与 `orca.lagent.run` 绑定；待 `workspace.lagent.run` 证书有效后再同时切换两个变量并验收单域名路由。
- **Railway 模板正式发布**：执行 `railway templates publish 23f0c437-9dd2-42ea-b432-381d709491aa --category AI/ML --description "Self-hosted AI workspace with Orca, optional T3 Code, and auth gateway" --readme-file RAILWAY_TEMPLATE.md`，状态 `PUBLISHED`。正式模板 `code: cloud-agents`（由草稿 code `tRRIcf` 变更），名称 `Cloud Agents`，描述与 overview 已更新；`https://railway.com/deploy/cloud-agents` 与 `https://railway.com/new/template/cloud-agents` 均返回 `200`，`railway templates search cloud-agents` 可检索到。发布后回读 `serializedConfig`：仓库 `https://github.com/ai-firstly/agents-workspace`、服务 `agents-workspace`、`/data` 卷 `sizeMB: 5120`、公网域名目标端口 `8080`、健康检查 `/healthz`、唯一变量 `ADMIN_PASSWORD` 为 `${{secret(64, "abcdef0123456789")}}`；模板部署按仓库 HEAD 构建，包含单域名复用代码。README 的 Deploy on Railway 按钮与模板页链接已同步为 `cloud-agents`。

## 单域名化、`ADMIN_PASSWORD` 改名与 Railway 模板重生成（2026-12-26 17:00–17:40 UTC+8）

- **代码改造**（提交 `5df3389`，推送至 `main`）：彻底移除 `ORCA_ALLOWED_URLS` 多源授权与控制台域名切换（`/control/domain` 路由、`selection.json` 持久化、跨域邀请/配对失效逻辑、模板下拉 UI 全部移除）；Orca 改为只认单一公开源；遗留 `ORCA_ALLOWED_URLS` 仅在启动日志警告并忽略。`ORCA_ADMIN_PASSWORD` 改名 `ADMIN_PASSWORD`（网关同时保护 Orca 与 T3 Code 管理面）。README 重写为 Orca + T3 Code 双客户端能力对照；`operations.md` 检查清单按单域名重写。
- **本地验证**：`cargo fmt`/`test`（14/14）/`clippy -D warnings` 全净；`bash tests/local.sh` 隔离 Docker 全量回归一次通过（edge、浏览器全流程、T3 双端隔离、原生配对/RPC/撤销、崩溃隔离、卷持久化）。
- **生产变量迁移（零停机、零口令轮换）**：全程 `--skip-deploys`——先复制原值设 `ADMIN_PASSWORD`（64 字符不变，用户口令零影响），`railway up` 部署 `8ab96d42` SUCCESS 后删除 `ORCA_ADMIN_PASSWORD` 与 `ORCA_ALLOWED_URLS`。实测 Railway 变量删除不触发重部署；运行中实例始终持原快照，无 crash 窗口。
- **生产验收**：`orca.lagent.run` `/healthz`、`/login` 均 200，`tests/edge.mjs` PASS；`tests/browser.mjs` 生产全流程 PASS（登录/邀请/兑换/真实 WS/终端无泄露/精确撤销/登出）；`tests/native.mjs` 生产 PASS（真实 `orca` CLI 配对、`supervised-headless-serve`/`available`、重放拒绝、权限隔离、撤销即失效）；`orca-server.up.railway.app` 按预期返回 421。
- **Railway 模板重生成**：`templates create` 要求服务连接 GitHub source（临时连接 `ai-firstly/agents-workspace`@main，触发了一次同代码部署 `51e2c0b8` SUCCESS，生成后即断开恢复手动 `railway up` 模式）。实测：`${{secret(64, "abcdef0123456789")}}` 写入服务变量后列表 API 显示解析值，但 templateGenerate 捕获原始表达式；字面量变量在模板中变空必填项，故生成前临时摘除 `ORCA_PUBLIC_URL`/`PORT`（`--skip-deploys`，生成后秒级恢复并核验）。新模板 `23f0c437-9dd2-42ea-b432-381d709491aa`（code `tRRIcf`，UNPUBLISHED）变量仅含 `ADMIN_PASSWORD` 的 secret 函数，经 `templateVolumeUpdate` 补齐 `sizeMB: 5120`，networking/healthcheck/卷挂载与旧模板逐项一致；`/new/template/tRRIcf` 与 `/deploy/tRRIcf` 均 200。已删除变量名过时、对新代码必然 crash 的旧草稿 `zLknWY`。
- **遗留事项（已处理）**：`tRRIcf` 的市场正式发布受「每天仅可新发布 1 个模板」限流，已于 2026-12-27 正式发布为 `cloud-agents`（见上节），最终名称取自项目名 `Cloud Agents`；旧市场模板 `orca-workspace` 已下架（`UNPUBLISHED`）。

## Agents Workspace 改名、pnpm 迁移、可选 T3 Code 支持与 Railway 生产/模板更新（2026-12-26 15:50–16:20 UTC+8）

- **代码改名与 pnpm 迁移**：
  - 删除 `package-lock.json`，迁移至 `pnpm-lock.yaml`（`packageManager: "pnpm@10.33.2"`），`package.json`、`Cargo.toml`、`Cargo.lock`、`Dockerfile`、`/usr/local/bin/agents-workspace`、`docker/start`、前端页面品牌（`resources/{login,control,guest,join}.html`）及 `README.md` / `RAILWAY_TEMPLATE.md` / `docs/operations.md` 全量更名为 `agents-workspace` / `Agents Workspace`。
  - 本地验证全通：`cargo fmt --check`、`cargo test --locked`（15/15）、`cargo clippy --all-targets --locked -- -D warnings`、`pnpm install --frozen-lockfile`，以及完整隔离 Docker 回归 `bash tests/local.sh`（覆盖 `tests/edge.mjs`、`tests/browser.mjs`、`tests/t3.mjs`、`tests/native.mjs`、T3 崩溃隔离恢复与卷持久化重启）。
- **GitHub 仓库改名与主分支合并**：
  - 将 `ai-firstly/orca-workspace` 改名为 `ai-firstly/agents-workspace`（GitHub 保留旧路径 301 重定向），合并 `feat/t3code-support`（`7915083`）到 `main` 并推送 `origin/main`。
- **Cloud Agents 生产部署与线上验收**：
  - 将生产服务 `dc99f8b4-65b2-4cb3-9e5e-03643d793301` 更名为 `agents-workspace`，活动卷 `97f22d12-3b5c-42bd-aab5-5b7faa2f639b` 更名为 `agents-workspace-volume`（未触碰已解绑遗留卷 `48631179`、域名绑定与环境变量）；重启前已核实线上唯一 PTY 空闲且无在跑 agent。
  - 白名单源码上传部署 **`2e6e793d-a528-4d3f-b0f3-f1d4868d6726`** 状态 `SUCCESS`、`stopped: false`，挂载原卷 `vol_nx1o5xl0cckbsd5w`，运行日志仅输出 `Gateway listening on 8080` 与 `Orca ready on loopback`（生产未配置 `T3CODE_PUBLIC_URL`，T3 Code 默认不启动）。
  - `https://orca.lagent.run` 与 `https://orca-server.up.railway.app` 的 `/healthz`（200）、`/login`（200，标题 `管理员登录 · Agents Workspace`）及 `tests/edge.mjs` 全部通过；备用域名 `/web-index.html` 保持 `303` 跳转至 `https://orca.lagent.run/web-index.html#`。
  - 独立临时浏览器登录两域名 `/control` 核实品牌、服务在线状态、双域名下拉项、`hasT3Card: 0`、1366/390/320px 零横向溢出及既有 6 条运行时设备原样保留，随后立即退出测试管理会话（零新增配对）。
  - 本机既有原生配对 `orca.lagent.run` 直接执行 `orca status`（`appVersion: "1.4.323"`、`remoteUpdateSupport: {"installMode":"supervised-headless-serve","automatic":true,"reason":"available"}`）与 `orca repo list`（`/data/home/projects/workspace`）全部通过。
- **Railway 模板更新**：
  - 已发布市场模板 `fdb6fef2-a980-4afa-b6b6-0da743fbc1c2`（`code: orca-workspace`）已就地通过 `railway templates update` 更新为 `Agents Workspace` 描述与最新 `RAILWAY_TEMPLATE.md`。
  - 模板源项目 `ef5e0de2-3228-48fe-bfd4-0b50369ac441`（服务 `e40da1fa-a391-4918-a25e-1a43b2757164`、卷 `865c17ef-f08e-4663-8b28-6e1aea31938b`）已更名为 `agents-workspace` / `agents-workspace-volume`；移除冗余字面量变量 `PORT` 后重部署 `f9248182-76b2-4a89-836a-9fab6490114e` 验证 `SUCCESS` 且 `/healthz` 返回 `200`。
  - 基于该源项目重新生成 `agents-workspace` 模板 `29c23faf-4236-4c43-bef0-ea53bb32ee9b`（`code: zLknWY`），配置 `sizeMB: 5120`，核验 `serializedConfig` 指向 `https://github.com/ai-firstly/agents-workspace`、保留 `ORCA_ADMIN_PASSWORD` 的 `${{secret(64, "abcdef0123456789")}}` 且无空 `PORT` 必填项；公网访问 `https://railway.com/new/template/zLknWY` 与 `https://railway.com/deploy/zLknWY` 均返回 `200`（`Deploy agents-workspace`）。
  - 因 Railway 工作区限流「每天仅可新发布 1 个模板」，`29c23faf-4236-4c43-bef0-ea53bb32ee9b` 的市场正式发布需在 2026-12-27 14:49 UTC+8 后执行 `railway templates publish`（届时按发布后的最终 `code` 同步 README 链接，并可决定是否下架旧 `orca-workspace` 模板）。

## Orca v1.4.323 升级与官方 `--supervise` 监督模式验收（2026-12-26 10:23–10:36 UTC+8）

- **官方版本与监督模式核实**：
  - 通过 `stablyai/orca` GitHub Releases 核实最新官方稳定版为 **`v1.4.323`**（`orca-linux.AppImage` SHA-256 `2ad03fb0137920cd1c182d7a37035809e7b8b12c13ff42b5d672f2f39d3f9563`、`orca-linux-arm64.AppImage` SHA-256 `2d091dd62d80e38e10a442d1fec17e151ad17a12a02c89ce884efea6466e3149`）。
  - 核查官方 `orcad-server.js`、`serve-orcad-launch.js`、`serve-orcad-supervised-base.js` 与 `orca.dev/docs/remote-servers`：保留完整 AppImage（含 `web-index.html`）并在容器内直接启用 `orca-ide serve --supervise`（无需 `systemd`、不扩权、不切纯服务包丢网页端），在 Linux x64 且数据目录可写时官方监督器原生启用 `supervised-headless-serve`；源码确认不存在无人值守后台自动安装定时器，更新仅由已配对用户显式触发。
  - `docker/runtime.mjs` 启用 `--supervise` 并在 `ready()` 加单次初始化守卫，避免后续监督重启重复绑定 `/run/pair/cli`。
- **重启前 PTY 保护检查**：升级部署前通过 `orca terminal list` 与 `orca agent list` 核实远端唯一 PTY（`term_6fa4343e-e9c2-46d3-bb6e-ff750217d5a9`）处于空闲 bash 提示符且无在跑 agent/任务（`agents: []`，`lastOutputAt` 为旧测试时间），确认可安全重启；记录上一稳定部署 `d1057aa2-0175-41a0-a257-66b9b56b5e1a`（v1.4.322）作为当前无 `/data` 更新副本条件下的保留卷回滚基线（未来若经客户端在 `/data` 激活更高版本，受数据目录版本优先规则制约且 `orca environment rollback`/`recover` 仅适用于本机 SSH 托管主机，详见 [运维手册](operations.md)）。
- **本地双架构实测**：
  - `cargo fmt --check`、`cargo test --locked`（10/10）、`cargo clippy --all-targets --locked -- -D warnings` 全部通过；
  - 本机 `arm64` 完整容器测试 `bash tests/local.sh` 全部通过（`appVersion: "1.4.323"`，`remoteUpdateSupport: {"installMode":"unsupported-headless-serve","automatic":false,"reason":"updater-unavailable","manualOnly":true}`）；
  - 本机 `linux/amd64` 容器模拟 Railway 宿主实测通过，`appVersion: "1.4.323"`，实测上报 `remoteUpdateSupport: {"installMode":"supervised-headless-serve","automatic":true,"reason":"available"}`。
- **Railway 生产部署与线上验收**：
  - 仅部署 `orca-workspace`（`dc99f8b4-65b2-4cb3-9e5e-03643d793301`），未修改变量、域名、其他服务或卷；新部署 **`a51e867c-89af-4c64-a5b1-d2be6606f375`** 状态 `SUCCESS`、`stopped: false`，同卷 `vol_nx1o5xl0cckbsd5w` 挂载，日志仅输出 `Gateway listening on 8080` 与 `Orca ready on loopback`。
  - **既有原生配对读 RPC 验证**：直接通过用户已保存环境 `orca.lagent.run`（`wss://orca.lagent.run`）执行 `orca status`、`orca repo list`、`orca terminal list`，全部成功且无需重配：`appVersion: "1.4.323"`、`remoteUpdateSupport: {"installMode":"supervised-headless-serve","automatic":true,"reason":"available"}`，`/data/home/projects/workspace` 完整保留。
  - **边界、控制页、浏览器与私有 IPC 验证**：`https://orca.lagent.run/healthz` 与 `https://orca-server.up.railway.app/healthz` 均返回 `200` 并通过 `tests/edge.mjs`；在 `https://orca.lagent.run`（未改域名选项）完成 `tests/native.mjs`（验证 `pair`/`devices`/`revoke` IPC、防重放与越权拦截）及 `tests/browser.mjs`（验证 `/control`、一次性邀请、`/web-index.html`、真实终端与书签刷新）。
  - **清理核对**：仅撤销本次临时浏览器测试新增的 2 条运行时设备（`e19f0c8d-...`、`7348b8f8-...`）并退出测试管理会话，线上保留全部 5 条既有运行时设备记录与 `https://orca.lagent.run` 选项，本机 `orca environment list` 仅保留原有 `orca.lagent.run` 无额外残留。

## 原生 Orca 客户端支持（`orca://pair?code=...`）本地与线上验收结果（2026-12-26 00:05–00:18 UTC+8）

### 本地验证
- **Rust 检查与单测/集成测试**：`cargo fmt --check`、`cargo test --locked`（10/10 通过，覆盖 `is_valid_e2ee_hello`、`validate_pairing_offer`、`valid_device_id`、`escape_html` 及完整 Axum 路由安全边界：未知 Host `421`、浏览器 WS 缺 Cookie `401` / 缺 Origin `403` / 尝试根路径 `400`、携带 `Authorization: Bearer` 访问 `/control` 及管理 POST 被拒 `303`/`403`、原生 WS 非法首帧被前置门控 `4001` 关闭）、`cargo clippy --all-targets --locked -- -D warnings` 零警告通过。
- **隔离 Docker 全量回归（`bash tests/local.sh`）**：构建临时镜像与一次性卷在 `127.0.0.1:18297` 上通过：
  - `tests/edge.mjs`（匿名浏览器 WS `401`、非法 Origin `403`、缺失 Origin 访问 `/?orca-client=web` `403`、浏览器 Origin 访问 `/` `400`、未知 Host 访问 `/` `421`、匿名原生 WS 非法首帧 `4001`、伪造 Bearer 访问管理接口 `303`/`403`）；
  - `tests/browser.mjs`（双域名控制页、1366/390/320px 响应式布局、一次性浏览器链接、真实终端、干净书签、单设备撤销、工作区用户访问 `/control/native-pair` 与 `/control/revoke-runtime` 返回 `403`、双域名切换与回退）；
  - `tests/native.mjs`（使用隔离临时 `ORCA_USER_DATA_PATH` 运行本机真实 `orca` 1.4.322 CLI，完整通过原生链接生成、目标地址核验、凭据 DOM 隐藏、`orca environment add`、`orca status` / `orca repo list`、重放/篡改拒绝、越权拒绝、切换域名作废旧未使用链接并签发新域链接连通、回退主域与 `/control/revoke-runtime` 撤销即失效）；
  - 卷隔离与容器重启持久化检查通过。

### 线上部署与端到端真实验收
- **部署与服务核对**：仅向 `orca-workspace`（`dc99f8b4-65b2-4cb3-9e5e-03643d793301`）上传白名单源码，未修改 `ORCA_PUBLIC_URL=https://orca.lagent.run`、`ORCA_ALLOWED_URLS=https://orca-server.up.railway.app`、`PORT=8080` 与 `/data`（`orca-workspace-volume`）挂载，未触碰原已删除服务、旧卷 `orca-volume`、域名绑定与 DNS。新部署 `d1057aa2-0175-41a0-a257-66b9b56b5e1a` 状态为 `SUCCESS`、`stopped: false`，运行日志仅输出启动信息（`Gateway listening on 8080` / `Orca ready on loopback`），无任何凭据或链接泄露。
- **无凭据探针**：`https://orca.lagent.run/healthz` 与 `https://orca-server.up.railway.app/healthz` 均返回 `200`，两域名均通过 `node tests/edge.mjs`（含 Cloudflare 代理下原生 WS 非法首帧 `4001` 关闭验证）。
- **线上原生 Orca 全链路验收（`tests/native.mjs https://orca.lagent.run https://orca-server.up.railway.app`）**：
  1. 在 `https://orca.lagent.run/control` 生成真实 `orca://pair?code=...`，解码核对 `v: 2`、`endpoint: "wss://orca.lagent.run"`、`scope: "runtime"`，页面仅展示目标域名/端点、不暴露原始配对串或 `deviceToken`；
  2. 使用隔离临时 `ORCA_USER_DATA_PATH` 的本机真实 `orca` 1.4.322 CLI 执行 `orca environment add` 并成功通过 `wss://orca.lagent.run` 完成远程 `orca status` 与 `orca repo list`（确认 `workspace` 存在）；
  3. 重复使用同一已兑换的 `orca://pair?code=...`（`orca environment add` 与 `orca status --pairing-code`）以及篡改 `deviceToken` 的配对码均被拒绝；
  4. 携带已配对原生 `deviceToken` 访问 `/control`（`303 /login`）、`/web-index.html`（`303 /login`）、`/control/native-pair` / `/control/revoke-runtime` / `/control/domain` / `/control/invite`（`403`）以及远程 `orca pair devices` 均被拒绝；
  5. 在控制台切换公开域名为 `https://orca-server.up.railway.app`：确认切换前生成的未使用 `orca.lagent.run` 原生链接立即失效，新生成的 `orca://pair?code=...` 端点自动变为 `wss://orca-server.up.railway.app` 且通过本机 `orca` CLI 实测连通并查询成功；随后切回并保留 `https://orca.lagent.run`；
  6. 通过控制台 **Orca 已配对设备与访问链接** 撤销两台测试原生设备，立即执行 `orca status --environment` 确认双端立刻失效。
- **线上浏览器全流程回归（`tests/browser.mjs https://orca.lagent.run https://orca-server.up.railway.app`）**：控制台登录、1366/390/320px 布局、一次性浏览器链接、真实工作区终端命令、干净书签刷新不二次配对、工作区权限拦截（含 `/control/native-pair` 与 `/control/revoke-runtime` 返回 403）、单浏览器撤销、双域名切换与恢复、管理员退出全部通过。
- **清理与无残留核对**：
  - 验收前线上既有 4 条运行时设备记录（`0ef1f9a2-a020-4ebc-8974-9291891dfa51`、`ff8ac431-0dca-476d-93a3-2f0e44dfb207`、`e539d000-9e73-4445-a056-b20273edf733`、`72499b36-10ce-44f2-8ba1-638e02d4b427`）全程未触碰；
  - 本次测试产生的所有原生配对设备与 4 条浏览器测试运行时记录（`ea88d99a-...`、`787c52e3-...`、`6605e106-...`、`500c2af8-...`）及网关测试会话已全部撤销并退出；
  - 最终核对控制台选中域名为 `https://orca.lagent.run`，运行时设备列表与验收前 4 条完全一致，其余网关会话为 `0`，本机 `orca environment list --json` 保持空数组 `[]` 无残留。

## 双域名线上验收结果（2026-12-25 23:37–23:48 UTC+8）

- **配置与代码核实**：核对服务 `dc99f8b4-65b2-4cb3-9e5e-03643d793301`（`orca-workspace`）环境变量为 `ORCA_PUBLIC_URL=https://orca.lagent.run`、`ORCA_ALLOWED_URLS=https://orca-server.up.railway.app`、`RAILWAY_PUBLIC_DOMAIN=orca.lagent.run`、`PORT=8080`。与 `src/config.rs`（`Domains::load`、`canonical`）及 `src/app.rs`（`trust_hosts` 与外层 `Host` 守卫）完全匹配：去重合并后的允许列表为 `["https://orca.lagent.run", "https://orca-server.up.railway.app"]`，解释了此前两域名未加入允许列表时返回 421 的原因。本次未修改任何线上配置、未重新部署、未触碰原服务/遗留卷/域名绑定/DNS，且未向失效旧域名发送任何请求或凭据。
- **部署就绪与路由归属确认**：部署 `633e0a5e-927e-44d8-b9c6-d2fff293638f` 状态为 `SUCCESS`，实例状态 `RUNNING`，运行日志输出 `Gateway listening on 8080` 与 `Orca ready on loopback`。先后请求 `https://orca.lagent.run` 与 `https://orca-server.up.railway.app` 的 `/healthz`（200）和 `/login`（200），在新服务的 Railway HTTP 日志中逐一核对到对应的 `x-railway-request-id`（`MAwqe1fNT5eGYcp1AXC71g`、`1Mr9y_94SPSmZRiFmrpb1w`、`vIR66uT7Rb-5GdBEr-Kk6A`、`-TW1Md6mSVWp0vTGJZ4jtQ`），确认两个域名均指向新服务。两个域名均通过 `node tests/edge.mjs` 无凭据边界探针。
- **两域名控制页、一次性授权、真实 WS、终端与书签**：
  - 使用独立临时 Chromium 上下文分别登录 `https://orca.lagent.run/control` 与 `https://orca-server.up.railway.app/control`，确认登录页 `<p class="host">` 与各自域名一致、控制页服务状态为 `服务在线`、下拉框已启用并列出两域名、1366/390/320 像素宽度无横向溢出、CSRF 单次令牌与非法源/非法域名拒绝（403/400/403）正常。
  - 在 `https://orca.lagent.run`（经 Cloudflare 代理至 Railway `sin1`）与 `https://orca-server.up.railway.app` 上分别完成：生成一次性邀请及二维码、拒绝跨域兑换（403）、独立新浏览器兑换后落点为干净书签 `/web-index.html`、`POST /pair` 仅调用一次（200）、`localStorage` 端点分别匹配 `wss://orca.lagent.run` 与 `wss://orca-server.up.railway.app`、真实 WebSocket（`/?orca-client=web`）建立并双向收发、票据重放拒绝（403）、工作区浏览器访问 `/control` 与控制 POST 被拒（403）、刷新干净书签不触发二次 `/pair` 并恢复真实 WS 通信，以及在两个域名下各自打开 `workspace` 终端执行命令，确认运行用户为 `orca`、工作目录为 `/data/home/projects/workspace`、无 `ORCA_ADMIN_PASSWORD` / `RAILWAY_PROJECT_ID` 泄露。
- **控制页双向切换与回退**：进入控制页时初始选中项为默认源 `https://orca.lagent.run`（未检测到用户其他选择）。先在 `orca.lagent.run` 控制台生成未兑换邀请，再切换为 `https://orca-server.up.railway.app`，确认两域名控制台同步更新链接、旧未兑换邀请失效（403）、访问 `https://orca.lagent.run/web-index.html` 返回 303 跳转至 `https://orca-server.up.railway.app/web-index.html#`；完成备用域名全流程验收后，再从 `orca-server.up.railway.app` 控制台切回 `https://orca.lagent.run`，确认两域名控制台同步回退，且访问 `https://orca-server.up.railway.app/web-index.html` 返回 303 跳转至 `https://orca.lagent.run/web-index.html#`。最终保留 `https://orca.lagent.run`。
- **旧域名排查**：已核实失效旧域名不再出现在两域名的 `/login`、`/control`、`/join`、`/portal.js`、邀请链接、工作区 DOM、`localStorage` 及本地全部文档与资料中。
- **测试记录清理与无新增授权核对**：
  - 仅撤销本次测试建立的全部网关浏览器会话，最终控制台设备列表仅剩退出前当前检查会话自身，随后退出全部测试管理会话并关闭临时浏览器上下文；抽查部署运行日志未见凭据或邀请片段。
  - 观察到每次浏览器配对会在 Orca 运行时产生两条设备记录（`Runtime 12/25/2026` 与 `Web browser (MacIntel)`）。本次测试前已存在的两条历史条目（`72499b36-10ce-44f2-8ba1-638e02d4b427` 与 `e539d000-9e73-4445-a056-b20273edf733`，配对时间 23:28:36 UTC+8）全程未触碰。
  - 除最后一次清理浏览器自身的配对外，本次测试产生的所有其他 Orca 配对条目均已调用 `orca-ide pair revoke` 撤销，并经 `orca-ide pair devices --json` 回读确认已移除。
  - 对最后一次清理浏览器自身的两条条目（`Web browser` `6305b6aa-27b4-46ad-965b-6bbfdcf17f38` 与 `Runtime` `b9fa61dc-7bc1-4d92-919a-073d41845616`），在网络层阻断 `**/pair`（确保零新增授权）后于同条受 SIGHUP 保护的子 Shell 中依次发出撤销命令：实测 8 条活跃 WebSocket 立即全部断开、`localStorage` 中的运行时凭据被客户端自动清除、刷新书签时被阻断 1 次 `/pair` 尝试且工作区无法重连（无新增配对，直接证实 `Web browser` 条目已在服务端撤销）；因不新建额外配对，未再开新终端回读 `orca-ide pair devices` 列表以二次确认 `Runtime` 条目 `b9fa61dc-7bc1-4d92-919a-073d41845616` 的列表移除状态（此前已观察到同类自撤销命令可生效，且该 `Runtime` 条目仅用于一次性握手，不具独立网关访问权限）。

## 既有基线验证记录

- **本地基线**：格式检查、Clippy、5 个 Rust 单元测试、完整隔离 Docker 验收（`tests/local.sh`，含卷持久化与重启后域名选择保留）均已通过。
- **边界与未提供项**：当前支持浏览器工作区与原生 Orca 桌面端 / CLI（`orca://pair?code=...`），未开放独立 Relay、桌面控制（`--grant-desktop-control`）、模型账户预置或自动卷备份计划。浏览器与原生客户端共享同一 `orca` Unix 环境，撤销会立即切断访问，但不会终止该设备此前已启动的后台进程。

源码对照见 [官方发行版](https://github.com/stablyai/orca/releases/tag/v1.4.322)、[官方远程服务说明](https://orca.dev/docs/remote-servers)、[Laravel Rust](https://github.com/laravel/rust-framework) 和 [参考项目](https://github.com/hmseeb/orca-railway)。参考仓库未识别到许可证，本项目独立实现。
