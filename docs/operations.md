# Railway 运维

当前服务是 [Cloud Agents / production / agents-workspace](https://railway.com/project/b766f116-9054-4a3e-805e-4101d5a83ede/service/dc99f8b4-65b2-4cb3-9e5e-03643d793301?environmentId=12fc6dec-a20f-47b9-93cb-fae3dab32700)。当前 Orca 公开源为 `https://orca.lagent.run`（`ORCA_PUBLIC_URL`）。请始终核对服务名和 ID，不要在已有的其他服务或遗留卷上操作。

## 公开地址规则

| 项 | 行为 |
| --- | --- |
| `ORCA_PUBLIC_URL` | Orca 公开源，优先级最高。未指定时回退到 Railway 注入的 `RAILWAY_PUBLIC_DOMAIN`；本地缺省 `http://localhost:$PORT`。未指定时应删除变量，不要填空值。 |
| `PORT` | 当前为 8080，内网 6768（Orca）与 3773（T3 Code）仅供回环访问，不能配置给公共域名或 TCP Proxy。 |
| `T3CODE_PUBLIC_URL` | 可选，T3 Code 的 HTTPS 源。可设独立子域（例如 `https://t3.example.com`），也可设为与 `ORCA_PUBLIC_URL` 相同的值启用单域名复用模式；未设置时默认不启动 T3 Code。 |
| `ENABLE_T3CODE` | 可选开关（`1`/`0`）。显式设 `1` 时必须提供 `T3CODE_PUBLIC_URL`；显式设 `0` 时即使保留 `T3CODE_PUBLIC_URL` 也不启动 T3 Code。 |
| `ADMIN_PASSWORD` | 必填，建议使用 32 个随机字节的十六进制表示。仅网关读取。 |

**Orca 只认单一公开源**：gateway 外层中间件要求请求 `Host` 精确等于当前唯一 Orca 公开源（`ORCA_PUBLIC_URL`，或回退 `RAILWAY_PUBLIC_DOMAIN`），或独立域名模式下等于 `T3CODE_PUBLIC_URL` 的 `Host`，其余一律返回 `421 Misdirected Request`。当 `T3CODE_PUBLIC_URL` 与 `ORCA_PUBLIC_URL` 相同时启用单域名复用模式：

- 网关管理路由：`/login`、`/logout`、`/control`、`/control/*`、`/join`、`/redeem`、`/portal.js`、`/healthz`
- Orca 路由：`/web-index.html`、`/orca/assets/*`（HTML 中 `./assets/` 自动重写）、`/cmaps/*`、`/standard_fonts/*`、`/wasm/*`、`POST /pair`、`WS /`（原生）与 `WS /?orca-client=web`（网页）
- T3 Code 路由：`GET /`、`GET /pair`、`/assets/*`、`/api/*`、`/oauth/*`、`/.well-known/*`、`WS /ws`、`WS /ws/voice` 及静态/SPA 回退；转发给 T3 时剥离 `__Host-orca` / `local-orca` Cookie
- 安全权衡：单域名复用取消了 Orca Web、T3 Web 与 `/control` 之间的浏览器同源隔离（任一前端出现 XSS 时可借当前浏览器管理员 Cookie 访问 `/control`）；若更看重隔离，仍可使用独立子域。

**任何域名变更**——包括更换自定义域名或 Railway 平台域名变更——若未同步更新 `ORCA_PUBLIC_URL`（以及同域模式下的 `T3CODE_PUBLIC_URL`）并等待新部署就绪，访问该域名会直接返回 `421`。请勿向已解绑或已失效的旧域名发送请求或凭据。`ORCA_ALLOWED_URLS` 已废弃，设置后只会被忽略并在启动日志提示，不会授权任何额外域名。

输入小写、规范的 HTTPS 源，可有一个结尾斜杠。不能有账号、密码、通配符、路径、查询、片段、显式默认端口或 IP 地址。Railway 使用标准 HTTPS 端口，应用内的 8080 不写进公开地址。国际化域名请先转换成小写 ASCII 域名。任一配置非法都会拒绝启动，防止错误回退。

## 更换 Orca 域名

单一公开源意味着**换域是一次性切换，没有重叠期**：旧域名在新部署就绪后立即 421，已配对原生 Orca 客户端里保存的 `wss://<旧域名>` 端点同时失效，需要在新域名控制台上重新生成原生访问链接并重新添加服务器。操作顺序：

1. 在上述服务的 Settings → Networking → Public Networking 中添加 Custom Domain，目标端口选 **8080**。以下以 `work.example.com` 示意。选择自己控制且无其他站点、旧 Service Worker、共享 Cookie 或冲突 DNS 的专用子域。不要覆盖已有站点的记录。
2. 按 [Railway 域名说明](https://docs.railway.com/networking/domains/working-with-domains)，在 DNS 提供商逐字填写 Railway 为新域名显示的 CNAME 和 TXT，按控制台提示完成额外验证。不要猜测 CNAME 的目标。等待验证通过和 TLS 证书签发。初次验证建议用纯 DNS 模式，避免代理或缓存干扰 WebSocket。
3. 通过下列命令确认 DNS 和 TLS。不要使用 `-k` 跳过证书校验。此时若证书有效、应用返回 421，说明 `ORCA_PUBLIC_URL` 尚未指向该域名。

```bash
dig +short CNAME work.example.com
curl -sSI https://work.example.com/login
```

4. 确认新域名证书就绪后，把 `ORCA_PUBLIC_URL` 改为 `https://work.example.com`；单域名复用模式下同步把 `T3CODE_PUBLIC_URL` 改为同一地址（改前可通过旧域名控制台生成备用管理会话）。应用变量会更新实例、中断连接并清空会话。没有源码修改或手工镜像构建步骤。
5. 等待部署显示 SUCCESS。用 `curl -fsS -o /dev/null -w '%{http_code}\n' https://work.example.com/healthz` 验证 200，确认新域名 `/login` 显示正确地址后再登录控制台。
6. 换域后在新域名控制台重新授权：浏览器用 **生成一次性链接** 重新登录各设备；原生 Orca 端用 **生成原生访问链接** 重新添加服务器（旧端点已失效，可在控制台 **Orca 已配对设备与访问链接** 中撤销不再可用的旧设备记录）。
7. 全部迁移完成后，再到 Networking 移除旧域名绑定并清理 DNS，避免 CNAME 长期指向无人控制的目标。

如果错误的环境变量导致服务启动失败，在 Railway 恢复原先的变量，删除错误覆盖并重新部署，检查健康和登录。不要为回退而删除卷。

## 服务端 Orca 升级、监督模式与版本回退

- **监督模式（`orca-ide serve --supervise`）**：
  - `docker/runtime.mjs` 在容器内直接运行 `orca-ide serve --supervise --bind 127.0.0.1 --port 6768 --refuse-public --no-pairing --json`（无需安装 `systemd`，仍保持非特权 `orca` 用户与 `env -i` 隔离，并保留完整 AppImage 内置的 `web-index.html` 网页端）。
  - 在 Railway Linux x64 宿主上，官方监督模式自动识别 `/opt/orca/resources/app.asar.unpacked` 与可写的 `/data/home/.config/Orca`，上报 `remoteUpdateSupport: { installMode: "supervised-headless-serve", automatic: true, reason: "available" }`。其中 `automatic: true` 仅表示支持从已配对客户端手动触发远程检查/下载/安装更新，**不存在无人值守后台自动更新**。
  - 在 Linux arm64（如 Apple Silicon 本地 Docker）上，`--supervise` 仍负责进程监督，但 `remoteUpdateSupport` 按官方架构限制保持 `unsupported-headless-serve` / `updater-unavailable`（`manualOnly: true`）。
- **数据目录版本优先级、风险与安全恢复（关键）**：
  - 官方 `--supervise` 在通过已配对客户端执行原地远程更新后，会将新版本写入并运行在 `/data` 数据目录（`/data/home/.config/Orca/`）下的副本中；此后以 `--supervise` 启动时，监督程序会比较 **数据目录激活版本** 与 **Docker 镜像 `/opt/orca` 基础版本**：
    - **镜像版本 > 数据目录激活版本**：自动改用新版镜像（`/opt/orca`）启动，并继续支持后续远程更新。
    - **数据目录激活版本 >= 镜像版本**：**数据目录中的更高（或同）版本副本优先级高于基础镜像**（启动日志会记录忽略较旧基础版）。因此一旦未来在 `/data` 激活了更高版本，仅在 Railway 回滚到较旧的 `--supervise` 镜像并不会完成降级。
  - **CLI 限制说明**：`orca environment rollback` 与 `orca environment recover` 仅适用于本机通过 SSH 部署并登记在桌面端 SSH 注册表中的托管主机；无 SSH 注册的 headless `orca serve`（本 Railway 容器服务）会拒绝此类命令，**不可用于本服务回退**。
  - **不同场景下的安全回退与恢复方式（不删卷、不手改持久凭据）**：
    1. **当前/尚无 `/data` 更高版本更新副本时（如 `a51e867c-89af-4c64-a5b1-d2be6606f375` v1.4.323 回退至 `d1057aa2-0175-41a0-a257-66b9b56b5e1a` v1.4.322）**：在保留专用卷 `agents-workspace-volume`（`/data`）且不存在跨版不可逆数据迁移的前提下，可直接通过 Railway 重部署上一版本（或还原 `Dockerfile` 中的版本号与 SHA-256 后重新部署），工作区项目与既有配对均保留。
    2. **未来若通过客户端在 `/data` 激活了更高版本并出现异常时**：
       - **更新前建快照**：在通过客户端触发生产原地更新前，建议先停止写入并为 `agents-workspace-volume` 创建 Railway 卷备份/快照，作为完整可回退点。
       - **启动失败自动回退**：按官方说明（[Remote Servers](https://orca.dev/docs/remote-servers)），若新版本未通过启动检查，`--supervise` 会自行回退至更新前版本。
       - **优先正向升级镜像**：若官方已发布修复版且版本号高于 `/data` 激活版本，直接更新 `Dockerfile` 至该更高官方稳定版并重新部署，镜像基础版本会自动接管并保留 `/data` 全部数据。
       - **需要退回更新前状态或触发崩溃熔断（15 分钟内失败 6 次后监督程序停止重启）时**：先检查 Railway 部署日志定位原因，并通过更新前预留的 `agents-workspace-volume` 卷备份配合对应版本镜像恢复；**不要为回退而删除卷，也不要手工编辑 `/data` 中的持久配对或凭据文件**。

## 原生 Orca 客户端（`orca://pair?code=...`）与撤销

- **协议与安全边界**：
  - `orca://pair?code=<base64url>` 内含 Orca v2 运行时配对载荷（`v: 2`、`endpoint: "wss://<公开域名>"`、`scope: "runtime"`、`deviceToken`、`publicKeyB64`、`pairedDeviceId`），端点始终为当前 Orca 公开源。
  - 原生客户端通过 `GET /`（无查询串、无 `Origin`、合法 `Host`）建立 WebSocket，经网关前置 `e2ee_hello` 协议门控与并发/握手限额（64 总连接 / 16 并发握手）后直连回环 Orca 运行时，在 E2EE v2 加密信道内完成 `deviceToken` / 设备密钥认证，并在首次添加服务器时通过 `pairing.exchangeTicket` 兑换为客户端独立凭据、永久作废原配对链接。
  - 所有带 `Origin` 头的 WebSocket 升级严格走浏览器通道（必须匹配 `Origin == base`、查询串 `/?orca-client=web` 且持有有效网关 Cookie，否则返回 `400`/`401`/`403`）；匿名或伪造的原生连接在未通过 `e2ee_hello` 或 Orca `e2ee_auth` 时立即以 `4001` 关闭。
  - `/control`、`/login`、`/control/native-pair`、`/control/revoke-runtime` 等全部管理路径严格要求管理员 Cookie + 单次 CSRF + 同源 `Origin`，已配对的原生凭据无法访问任何网关管理接口，也无法调用远程 `orca pair devices` / `revoke`。
- **撤销方式**：
  - 在控制台展开 **Orca 已配对设备与访问链接（运行时）**，找到对应设备 ID 点击 **撤销**（提交 `POST /control/revoke-runtime`，经私有 Unix 套接字调用 `orca-ide pair revoke <id>`）。撤销后运行时立即断开该设备的活动 WebSocket 并从持久化设备表移除，客户端立即失效。
  - **已登录的浏览器（网关会话）** 与 **Orca 已配对设备（运行时）** 分栏展示、独立管理；**退出所有浏览器** 仅清空内存中的网关浏览器会话与未兑换浏览器邀请，不会误删持久化在 `/data` 中的原生 Orca 配对设备。

## T3 Code 并启与运维

- T3 Code 由 `T3CODE_PUBLIC_URL` 启用：与 Orca 公开源相同时启用单域名复用模式（路由表见上），不同时按独立子域名由网关在最外层按 `Host` 把该域名的全部 HTTP/WebSocket 分流到回环 `127.0.0.1:3773`。转发前剥离 `__Host-orca` / `local-orca` Cookie 与不可信代理头、覆写可信 `X-Forwarded-*`、HTTPS 源下强制补全 `Set-Cookie` 的 `Secure` 属性、限制上传请求体 ≤ 64 MiB。独立子域名模式下 Orca 域名上的 `/control`、`/login` 等路径不会路由到 T3，T3 域名上也不会出现网关管理页；单域名复用模式下按固定路径分流，三端同源，接受同源 XSS 权衡。
- 控制台 **T3 Code 工作区** 卡片仅在 `T3CODE_PUBLIC_URL` 配置后出现：生成一次性配对二维码 / 网页链接（10 分钟有效、仅可使用一次）与 `t3code://pair?pairingUrl=...` 客户端链接；**T3 Code 配对链接与已授权会话（运行时）** 分栏管理未使用配对链接和已授权会话，记录持久化在 `/data/home/.t3` 中，撤销后立即失效。
- 两端共享 `/data/home/projects/workspace` 与 CLI 登录态（`~/.codex`、`~/.claude`）；Orca 与 T3 Code 进程崩溃互不影响、各自独立重启。内存占用留意 T3 Code 常驻约 360+ MB 起步。

## 口令、会话和数据

- 只从本服务的 Variables 读取初始口令。轮换时用密码管理器生成新的 64 位随机十六进制串，替换 `ADMIN_PASSWORD`，应用变更并等健康检查通过。旧口令、旧网关会话和未兑换邀请随旧进程终止而失效。部署期间不要把新值写进 Shell 历史、日志或 Git。
- 管理员登录采用随机表单挑战、精确 Origin、单次提交和失败限流。全局每分钟最多 15 次口令失败，过多时等待 60 秒。会话是随机的 HttpOnly 主机 Cookie，生产启用 Secure。登录校验来源，表单令牌使用后销毁。短效邀请使用 256 位随机票据、同源 POST 原子兑换。前端先移除片段再发送票据，预渲染页面等待激活。会执行 JavaScript 的链接扫描器仍可能消耗邀请。
- **会话有效期与重启重登**：网关浏览器会话最长有效期为 **7 天**（`TTL = 7 * 86400` 秒）；所有会话与未兑换邀请仅存于网关进程内存中，**每次服务重启、变量变更触发的滚动部署或重新部署都会清空网关会话与未兑换票据，所有浏览器均需重新登录（工作区用户需重新领取一次性邀请）**。持久化在专用卷 `agents-workspace-volume`（挂载 `/data`，容量 5 GB）中的数据是工作区文件、工具配置、两端身份与底层设备配对。仅单实例运行。备份时先停止对文件的写入，使用该服务专用卷的备份或快照功能，保护其中的配对资料、代码和后续可能加入的密钥。恢复时核对卷 ID 和挂载路径，避免同时运行两个共享同一 HOME 的实例。没有自动配置备份计划。
- 控制面进程为 `gateway`，运行时为 `orca`。Orca 和子进程从空环境构造必要变量。官方网页的加密配对信息仍由官方客户端按站点保存。网关不向日志转发运行时原始输出。不要启用会记录 Cookie、请求体或片段的代理调试。不要在该服务变量里配置不必要的密钥。
- 当 `/healthz` 返回 503 时，上游网页或私有配对套接字尚未就绪。排查只读网关启动日志，检查卷权限和空间。421 表示 Host 未获授权，403 通常与会话、表单过期或 Origin 不符有关。失效表单刷新后重试。终端连不上时检查代理是否保留浏览器 Origin、WebSocket Upgrade 和固定查询参数。

## 再次部署此项目

Railway CLI 5.78 提示旧版配置文件即将停用。此项目使用 [服务实例配置](railway.graphql) 直接写入指定服务的 HTTP 健康检查与重试策略，并已在平台应用和回读；Dockerfile 由构建器自动识别。`docs/railway.toml` 仅供旧工具参考，不放在仓库根目录。无需将整个共享项目迁移为项目级 IaC。

只有修改服务端代码才需要上传源码。项目根目录运行以下命令，使用明确的目标 ID 和上传白名单，先检查输出再部署。变量和卷须事先存在。

```bash
project=b766f116-9054-4a3e-805e-4101d5a83ede
service=dc99f8b4-65b2-4cb3-9e5e-03643d793301
environment=12fc6dec-a20f-47b9-93cb-fae3dab32700
railway service status -p "$project" -s "$service" -e production --json
railway volume -p "$project" -s "$service" -e "$environment" list --json
```

核对服务名为 agents-workspace、挂载路径为 /data。仅当需要恢复健康检查配置时执行 `railway api -f docs/railway.graphql --var service="$service" --var environment="$environment"`。

```bash
stage=$(mktemp -d)
cp Cargo.toml Cargo.lock Dockerfile .dockerignore "$stage"
cp -R src resources docker "$stage"
find "$stage" -type f
railway up "$stage" --path-as-root -p "$project" -s "$service" -e production --detach
railway service status -p "$project" -s "$service" -e production --json
```

检查新部署的 ID 和状态，查看构建日志中的健康检查成功记录，最后回到公网验收。不要上传 `.env`、测试输出、个人 HOME、浏览器资料或其他项目。

## 域名变更与上线验收检查清单

每次调整域名绑定、更新 `ORCA_PUBLIC_URL` / `T3CODE_PUBLIC_URL` 或完成服务部署后，按以下清单逐项核对：

- [ ] **服务与变量核对**：确认目标服务为 `agents-workspace`（`dc99f8b4-65b2-4cb3-9e5e-03643d793301`），挂载卷为 `agents-workspace-volume`（`/data`），未触碰其他服务、遗留卷或 DNS；确认 `ORCA_PUBLIC_URL`（或回退 `RAILWAY_PUBLIC_DOMAIN`）与当前唯一生效 Orca 域名精确一致；若启用 T3 Code，`T3CODE_PUBLIC_URL` 要么与 Orca 公开源完全相同（单域名复用），要么是另一个已绑定并签发 TLS 的独立域名（独立子域名模式），防止出现 `421 Misdirected Request`。
- [ ] **部署就绪与归属确认**：确认最新部署状态为 `SUCCESS`、实例为 `RUNNING`；通过请求各域名 `/healthz`（200）与 `/login`（200），并在该服务的 Railway HTTP 日志中对照 `x-railway-request-id`，确认每个域名都确实路由到目标服务后再输入凭据。绝不向失效旧域名发送请求或凭据。
- [ ] **无凭据边界检查**：对 Orca 公开源运行 `node tests/edge.mjs <origin>`，确认匿名浏览器 WS 401、非法 Origin 403、缺失 Origin 访问 `/?orca-client=web` 403、浏览器 Origin 访问根路径 `/` 400、原生凭据请求 `/control*` 303/403、匿名原生 WS 发送非法首帧被 `4001` 关闭。
- [ ] **控制页与登录**：用独立临时浏览器上下文登录 `/login` → `/control`，核对页内显示的当前地址、服务在线状态、常用地址均指向当前公开源，1366/390/320 像素宽度无横向溢出。
- [ ] **原生 Orca 配对、RPC、防重放与撤销**：在控制台生成 `orca://pair?code=...`（核对目标地址为当前公开源且凭据不暴露在可见 DOM），使用隔离临时 `ORCA_USER_DATA_PATH` 的真实 `orca` CLI 完成 `orca environment add`、`orca status`、`orca repo list`；验证原配对码重放与错误配对码被拒、原生凭据访问 `/control*` 与远程 `pair devices` 被拒；在控制台 **Orca 已配对设备与访问链接** 撤销测试设备并确认客户端立即失效，清理临时 `ORCA_USER_DATA_PATH` 确保本机 `orca environment list` 无残留。
- [ ] **一次性授权、书签、真实 WS 与终端**：生成一次性浏览器邀请，独立新浏览器兑换后落点为干净书签 `/web-index.html`（无片段），确认 `POST /pair` 仅调用一次、`localStorage` 端点匹配 `wss://<域名>`、真实 WS 双向收发、刷新干净书签不触发二次配对，并在 `workspace` 终端执行只读命令验证非 root `orca` 身份且无管理口令/项目变量泄露；确认旧票据重放 403、工作区用户访问 `/control` 及 `/control/native-pair`、`/control/revoke-runtime` 等控制 POST 均为 403。
- [ ] **T3 Code（如启用）**：独立子域名模式下确认 `https://<t3 域名>/healthz` 200、`/.well-known/t3/environment` 返回版本信息、T3 域名 `/control` 不出现网关登录页；单域名复用模式下确认 `https://<公开源>/healthz` 200、`https://<公开源>/.well-known/t3/environment` 返回版本信息、`GET /` 为 T3 Code Web、`/web-index.html` 为 Orca Web、`/control` 为网关管理页。两种模式均确认 `/control/t3/status` 匿名 403；在控制台生成 T3 配对链接并用独立浏览器兑换，确认 `t3_session_` HttpOnly Cookie、真实 WS 收发与 `/api/auth/session` 已认证；重放票据失效、撤销未使用配对链接与活跃会话后立即失效。
- [ ] **会话周期说明复核**：确认页面与文档明确标注浏览器会话最长 7 天、服务重启/重新部署后需重新登录，两端配对持久化保存需单独撤销。
- [ ] **仅清理自身测试记录并退出**：先记录验收前已存在的运行时设备 ID 集合，验收结束后在控制台仅撤销本次测试产生的网关浏览器会话与新增运行时设备（严禁触碰既有用户配对、禁用“退出所有浏览器”），最后退出测试管理会话并关闭临时浏览器上下文。
