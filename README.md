# Agents Workspace

[![Deploy on Railway](https://railway.com/button.svg)](https://railway.com/new/template/cloud-agents?utm_medium=integration&utm_source=button&utm_campaign=agents-workspace)

面向个人可信设备的自托管远程 AI 开发环境，**同时支持 [Orca](https://github.com/stablyai/orca) 与 [T3 Code](https://github.com/pingdotgg/t3code) 双端访问同一个云端工作区**。控制面采用 [Laravel for Rust](https://github.com/laravel/rust-framework) 0.5.0；Orca 使用 v1.4.323 官方 Linux 发行包并以官方 `--supervise` 模式运行，T3 Code 使用 v0.1.18 官方发行版（默认关闭，可配置独立子域名或与 Orca 同域复用启用）。

它把一个带持久卷的 Linux 工作区、Orca 浏览器网页端、原生 Orca 桌面端 / CLI 配对、T3 Code 网页与客户端配对、一次性浏览器邀请、设备撤销和严格域名边界打包为一个 Railway 服务。两端**共享同一份工作区文件与 CLI 登录态**：在 Orca 终端里启动的任务，可以换一台设备用 T3 Code 接着看；`~/.codex`、`~/.claude` 等登录态只需配置一次。

> **重要安全边界**：工作区授权等同于在同一个 Linux 帐号里运行任意命令。这里不是多租户环境。只邀请自己的可信设备，不要把实例当作公开协作终端。遗失设备时先在控制台撤销，再轮换可能接触过的开发凭据。

## 双端能力一览

| | Orca | T3 Code |
| --- | --- | --- |
| 访问方式 | 浏览器网页端、原生桌面端、CLI | 浏览器网页端、桌面 / 移动客户端 |
| 默认状态 | 始终启用 | 可选启用（独立子域名或与 Orca 同域复用） |
| 配对方式 | 一次性浏览器邀请、`orca://pair?code=...` | 一次性配对链接 / 二维码、`t3code://pair?...` |
| 状态目录 | `/data/home/.config/Orca` | `/data/home/.t3` |
| 撤销入口 | 控制台「Orca 已配对设备与访问链接」 | 控制台「T3 Code 配对链接与已授权会话」 |

两端共享 `/data/home/projects/workspace` 与 CLI 登录态，状态目录各自独立，进程崩溃互不影响、各自自动重启。同时操作同一仓库时，建议使用不同目录或 Git worktree。

## Railway 模板部署

点击上方 **Deploy on Railway** 按钮，或打开 [Railway 模板页](https://railway.com/deploy/cloud-agents) 直接部署。模板会创建：

- 一个从此 GitHub 仓库构建 Dockerfile 的服务；
- 一个挂载到 `/data` 的持久卷（默认 5 GB），保存项目、两端身份、工具配置和原生配对设备；
- 一个目标端口为 `8080` 的 Railway 公网域名；
- 首次部署时由模板函数生成的 64 位十六进制 `ADMIN_PASSWORD`。

服务默认监听 `8080`，模板域名目标端口也已设为 `8080`，通常不需要额外填写 `PORT`。

部署后：

1. 等待部署健康检查通过，进入服务的 **Variables**，复制 `ADMIN_PASSWORD`。不要把值贴进日志、聊天或 Git。
2. 打开 `https://<RAILWAY_PUBLIC_DOMAIN>/control`，核对浏览器地址后登录。
3. 首次进入 Orca 工作区时点击左栏项目下的 **workspace** 打开终端。初始目录是 `/data/home/projects/workspace`。
4. 给其他可信浏览器授权时，在控制台点 **生成一次性链接**，私下扫码或发送完整链接。链接 **2 分钟内只能兑换一次**；成功打开后收藏地址栏中的 `/web-index.html`，不要收藏邀请页。
5. 给原生 Orca 桌面端或 CLI 授权时，在控制台点 **生成原生访问链接**，复制 `orca://pair?code=...`：
   - 桌面端：打开 **设置 → Remote Orca Servers → 添加服务器** 并粘贴；
   - CLI：运行 `orca environment add --name <名称> --pairing-code '<链接>'`。
6. 启用 T3 Code 后（见下节），在控制台 **T3 Code 工作区** 卡片点 **生成 T3 配对链接**，用浏览器扫码打开或复制 `t3code://pair?pairingUrl=...` 到客户端配对。
7. 管理员可在控制台分别撤销浏览器会话、Orca 运行时设备和 T3 Code 配对链接 / 会话。浏览器会话最长 7 天，服务重启或重新部署后需要重新登录；两端配对均持久保存在 `/data` 中，需单独撤销。

## 变量与域名

| 变量 | 说明 |
| --- | --- |
| `ADMIN_PASSWORD` | 必填，32–256 个可打印 ASCII 字符且不含空格。模板默认生成 64 位十六进制串。仅网关进程读取。 |
| `PORT` | 可选服务监听端口，默认 `8080`；修改时必须与公网域名目标端口一致。 |
| `ORCA_PUBLIC_URL` | 可选 Orca 公开源。未设置时使用 Railway 注入的 `RAILWAY_PUBLIC_DOMAIN`。 |
| `T3CODE_PUBLIC_URL` | 可选 T3 Code HTTPS 源（如 `https://t3.example.com`）。设置后默认在同一容器内并启 T3 Code；可与 Orca 公开源相同以启用单域名复用，也可使用独立子域名。 |
| `ENABLE_T3CODE` | 可选开关（`1`/`0`）。未设 `T3CODE_PUBLIC_URL` 时默认关闭；设 `0` 可在保留变量的情况下停用。 |

网关严格校验 `Host`：**Orca 只认一个公开域名**（`ORCA_PUBLIC_URL` 或 `RAILWAY_PUBLIC_DOMAIN`），T3 Code 只认 `T3CODE_PUBLIC_URL`，其余访问一律返回 `421 Misdirected Request`。当 `T3CODE_PUBLIC_URL` 与 Orca 公开源相同时启用单域名复用模式：`GET /` 为 T3 Code Web，`/web-index.html` 为 Orca Web，`/control`、`/login` 为网关管理页，`/orca/assets/*` 与 `/assets/*` 分别服务两端静态资源；三个前端同源会共享浏览器安全边界，若更看重隔离请使用独立子域名。新增或更换域名时，必须先完成 Railway 域名和证书配置，再把完整 HTTPS 地址写入对应变量并等待新部署就绪。详见 [运维手册](docs/operations.md)。

## 启用 T3 Code（同域复用或独立子域名共享工作区）

同一容器内置了官方 [T3 Code](https://github.com/pingdotgg/t3code) `v0.1.18`（[MIT 声明](docker/T3CODE-LICENSE)），默认**不启动**，不会占用额外内存。如需启用：

1. 配置 `T3CODE_PUBLIC_URL`（二选一）：
   - **单域名复用（无需额外域名）**：设为与当前 Orca 公开源完全相同。例如 `ORCA_PUBLIC_URL=https://workspace.example.com` 时也设为 `https://workspace.example.com`；若使用 Railway 公网域名，则填完整的 `https://<RAILWAY_PUBLIC_DOMAIN>`。
   - **独立子域名（更严格隔离）**：在 Railway 为同一服务再绑定一个独立子域名（例如 `t3.example.com`），目标端口选 `8080` 并等待证书生效，再把 `T3CODE_PUBLIC_URL` 设为 `https://t3.example.com`。
2. 重部署。单域名模式下 `GET /` 为 T3 Code Web，`/web-index.html` 为 Orca Web，`/control` 为管理端；Orca 的 `./assets/` 自动重写到 `/orca/assets/`，T3 使用 `/assets/`，转发给 T3 前剥离 Orca 会话 Cookie。三个前端同源，接受同源 XSS 权衡；独立子域名模式按 `Host` 分流，不共享 Cookie。
3. 打开控制台 `/control`，即可看到 **T3 Code 工作区** 卡片：生成一次性配对二维码/网页链接与 `t3code://pair?pairingUrl=...` 客户端链接，并查看或撤销未使用配对链接和活跃会话。

Orca 与 T3 Code 共享 `/data/home/projects/workspace` 与 CLI 登录态（`~/.codex`、`~/.claude`），各自状态目录独立（`/data/home/.config/Orca` 与 `/data/home/.t3`）。并启时建议留意容器内存余量（T3 Code 常驻约 360+ MB 起步）。

## 本地运行

需要 Docker。仅在宿主机回环地址发布端口，运行后在提示处粘贴密码管理器生成的随机口令（不会回显）：

```bash
docker build -t agents-workspace .
printf '管理口令（至少 32 位随机字符）'
read -rs ADMIN_PASSWORD
printf '\n'
export ADMIN_PASSWORD
docker run --rm --name agents-workspace-local -p 127.0.0.1:8080:8080 \
  -e ADMIN_PASSWORD -v agents-local-data:/data agents-workspace
```

访问 [本地控制台](http://localhost:8080/control)。退出容器后执行 `unset ADMIN_PASSWORD`。也可按 [.env.example](.env.example) 在受保护本地文件中配置，并通过 Docker `--env-file` 传入。不要挂载宿主机 HOME、SSH、Docker socket 或本机 Orca 个人资料。

## 实现要点

- `src/app.rs` 建立 Laravel 应用、依赖注入、Host / Origin 检查、单域名复用路由分流（`/control`、`/login`、`/web-index.html`、`/orca/assets/*` 走网关 / Orca，`/`、`/assets/*`、`/api/*`、`/oauth/*`、`/ws*` 走 T3 Code）与原生 WebSocket 并发/握手限额。
- `src/routes/web.rs` 注册控制面路由、登录、邀请、原生配对生成和设备撤销。
- `src/auth.rs` 负责口令验证、票据、内存会话和一次性 CSRF 校验；会话不写入持久卷。
- `src/proxy.rs` 代理官方白名单资源（单域名模式下把 Orca HTML 的 `./assets/` 与 `bootstrap.js` 入口重写到 `/orca/assets/`）、同源浏览器 WebSocket，以及原生 Orca 客户端根路径 WebSocket；上游不会收到网关 Cookie 或不可信代理头。
- `src/t3_proxy.rs` 在配置 `T3CODE_PUBLIC_URL` 时按独立 `Host` 或单域名路由分流 HTTP/WebSocket 到回环 T3 Code（`127.0.0.1:3773`），转发前剥离 `__Host-orca` / `local-orca` Cookie、剥离不可信代理头并覆写可信 `X-Forwarded-*`，在 HTTPS 源下强制补全 `Set-Cookie` 的 `Secure` 属性，并限制上传请求体 ≤ 64 MiB。
- `docker/start` 在空白卷上创建独立用户目录，降权启动网关、Orca 运行时及可选 T3 Code 运行时；运行时子进程使用清理后的环境，不继承 Railway 服务变量，并在双端并启时隔离各自崩溃重启。
- `docker/runtime.mjs` 以官方 `orca-ide serve --supervise` 启动回环运行时，初始化 `/data/home/projects/workspace`，并通过私有 Unix 套接字 `/run/pair/cli` 只暴露 `pair`、`devices`、`revoke` 三项白名单操作。
- `docker/t3-runtime.mjs` 在启用时启动官方 `t3 serve`（不转发包含初始配对票据的 stdout/stderr），自动注册 `/data/home/projects/workspace`，并通过 `/run/pair/t3` 仅暴露 `pair`、`pairings`、`revoke_pairing`、`sessions`、`revoke_session` 白名单操作。
- 镜像内置 Git、gh、Node、Python、Codex CLI 和 Claude Code，但不预置任何个人凭据或模型账户；AI 服务需要部署者自行登录。
- 官方 Orca 的 [MIT 声明](docker/ORCA-LICENSE) 随镜像保留。本项目对照 [hmseeb/orca-railway](https://github.com/hmseeb/orca-railway) 的行为独立实现，未复制其源码。

## 验证

```bash
cargo fmt --check
cargo test --locked
cargo clippy --all-targets --locked -- -D warnings
pnpm install --frozen-lockfile
pnpm exec playwright install chromium
bash tests/local.sh
```

完整测试会构建临时容器并创建一次性测试卷，验证单域名边界、浏览器终端、一次性邀请、T3 Code 双端隔离，以及本机真实 `orca` CLI 的配对 / RPC / 重放拒绝 / 撤销流程。更多历史结果见 [验收记录](docs/acceptance.md)。
