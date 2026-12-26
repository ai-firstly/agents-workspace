# Agents Workspace

[![Deploy on Railway](https://railway.com/button.svg)](https://railway.com/new/template/agents-workspace?utm_medium=integration&utm_source=button&utm_campaign=agents-workspace)

面向个人可信设备的自托管远程 AI 开发环境。控制面采用 [Laravel for Rust](https://github.com/laravel/rust-framework) 0.5.0；工作区、终端、配对和加密 RPC 使用 [Orca v1.4.323](https://github.com/stablyai/orca/releases/tag/v1.4.323) 官方 Linux 发行包，并以官方 `--supervise` 模式运行；可选在同一容器内并启 [T3 Code](https://github.com/pingdotgg/t3code)。

它把一个带持久卷的 Linux 工作区、浏览器网页端、原生 Orca 桌面端 / CLI 配对、一次性浏览器邀请、设备撤销和严格域名边界打包为一个 Railway 服务。

> **重要安全边界**：工作区授权等同于在同一个 Linux 帐号里运行任意命令。这里不是多租户环境。只邀请自己的可信设备，不要把实例当作公开协作终端。遗失设备时先在控制台撤销，再轮换可能接触过的开发凭据。

## Railway 模板部署

点击上方 **Deploy on Railway** 按钮，或打开 [Railway 模板页](https://railway.com/deploy/agents-workspace) 直接部署。模板会创建：

- 一个从此 GitHub 仓库构建 Dockerfile 的服务；
- 一个挂载到 `/data` 的持久卷（默认 5 GB），保存项目、Orca 身份、工具配置和原生配对设备；
- 一个目标端口为 `8080` 的 Railway 公网域名；
- 首次部署时由模板函数生成的 64 位十六进制 `ORCA_ADMIN_PASSWORD`。

服务默认监听 `8080`，模板域名目标端口也已设为 `8080`，通常不需要额外填写 `PORT`。

部署后：

1. 等待部署健康检查通过，进入服务的 **Variables**，复制 `ORCA_ADMIN_PASSWORD`。不要把值贴进日志、聊天或 Git。
2. 打开 `https://<RAILWAY_PUBLIC_DOMAIN>/control`，核对浏览器地址后登录。
3. 首次进入工作区时点击左栏项目下的 **workspace** 打开终端。初始目录是 `/data/home/projects/workspace`。
4. 给其他可信浏览器授权时，在控制台点 **生成一次性链接**，私下扫码或发送完整链接。链接 **2 分钟内只能兑换一次**；成功打开后收藏地址栏中的 `/web-index.html`，不要收藏邀请页。
5. 给原生 Orca 桌面端或 CLI 授权时，在控制台点 **生成原生访问链接**，复制 `orca://pair?code=...`：
   - 桌面端：打开 **设置 → Remote Orca Servers → 添加服务器** 并粘贴；
   - CLI：运行 `orca environment add --name <名称> --pairing-code '<链接>'`。
6. 管理员可在控制台分别撤销浏览器会话和 Orca 运行时设备。浏览器会话最长 7 天，服务重启或重新部署后需要重新登录；原生配对持久保存在 `/data` 中，需单独撤销。

## 变量与域名

| 变量 | 说明 |
| --- | --- |
| `ORCA_ADMIN_PASSWORD` | 必填，32–256 个可打印 ASCII 字符且不含空格。模板默认生成 64 位十六进制串。仅网关进程读取。 |
| `PORT` | 可选服务监听端口，默认 `8080`；修改时必须与公网域名目标端口一致。 |
| `ORCA_PUBLIC_URL` | 可选默认公开源。未设置时使用 Railway 注入的 `RAILWAY_PUBLIC_DOMAIN`。 |
| `ORCA_ALLOWED_URLS` | 可选额外授权源，多个完整 HTTPS 源用英文逗号分隔。 |
| `T3CODE_PUBLIC_URL` | 可选 T3 Code 独立域名源（如 `https://t3.example.com`）。设置后默认在同一容器内并启 T3 Code，必须与 Orca 域名不同。 |
| `ENABLE_T3CODE` | 可选开关（`1`/`0`）。未设 `T3CODE_PUBLIC_URL` 时默认关闭；设 `0` 可在保留变量的情况下停用。 |

网关严格校验 `Host`。新增或更换域名时，必须先完成 Railway 域名和证书配置，再把完整 HTTPS 地址写入 `ORCA_PUBLIC_URL` 或 `ORCA_ALLOWED_URLS`；未授权的域名会返回 `421 Misdirected Request`。已授权多个地址时，可在控制台选择 **链接域名 → 保存域名**，新邀请、原生配对链接、工作区和 WebSocket 会使用选中的源。详见 [运维手册](docs/operations.md)。

### 可选启用 T3 Code（双子域名共享工作区）

同一容器内置了官方 [T3 Code](https://github.com/pingdotgg/t3code) `v0.1.18`（[MIT 声明](docker/T3CODE-LICENSE)），默认**不启动**，不会占用额外内存。如需同时启用：

1. 在 Railway 为同一服务再绑定一个独立子域名（例如 `t3.example.com`），目标端口仍选 `8080`，等待证书生效。
2. 在服务 Variables 添加 `T3CODE_PUBLIC_URL=https://t3.example.com`（与 Orca 域名不同，避免 `/assets/*`、`/pair`、Cookie 冲突）。
3. 重部署后打开 Orca `/control`，即可看到 **T3 Code 工作区** 卡片：生成一次性配对二维码/网页链接与 `t3code://pair?pairingUrl=...` 客户端链接，并查看或撤销未使用配对链接和活跃会话。

Orca 与 T3 Code 共享 `/data/home/projects/workspace` 与 CLI 登录态（`~/.codex`、`~/.claude`），各自状态目录独立（`/data/home/.config/Orca` 与 `/data/home/.t3`）。两端同时操作同一仓库时，建议使用不同目录或 Git worktree；并启时建议留意容器内存余量（T3 Code 常驻约 360+ MB 起步）。

## 本地运行

需要 Docker。仅在宿主机回环地址发布端口，运行后在提示处粘贴密码管理器生成的随机口令（不会回显）：

```bash
docker build -t agents-workspace .
printf '管理口令（至少 32 位随机字符）'
read -rs ORCA_ADMIN_PASSWORD
printf '\n'
export ORCA_ADMIN_PASSWORD
docker run --rm --name agents-workspace-local -p 127.0.0.1:8080:8080 \
  -e ORCA_ADMIN_PASSWORD -e ORCA_ALLOWED_URLS=http://127.0.0.1:8080 \
  -v agents-local-data:/data agents-workspace
```

访问 [本地控制台](http://localhost:8080/control)。退出容器后执行 `unset ORCA_ADMIN_PASSWORD`。也可按 [.env.example](.env.example) 在受保护本地文件中配置，并通过 Docker `--env-file` 传入。不要挂载宿主机 HOME、SSH、Docker socket 或本机 Orca 个人资料。

## 实现要点

- `src/app.rs` 建立 Laravel 应用、依赖注入、Host / Origin 检查与原生 WebSocket 并发/握手限额。
- `src/routes/web.rs` 注册控制面路由、登录、邀请、域名选择、原生配对生成和设备撤销。
- `src/auth.rs` 负责口令验证、票据、内存会话和一次性 CSRF 校验；会话不写入持久卷。
- `src/proxy.rs` 代理官方白名单资源、同源浏览器 WebSocket，以及原生 Orca 客户端根路径 WebSocket；上游不会收到网关 Cookie 或不可信代理头。
- `src/t3_proxy.rs` 在配置 `T3CODE_PUBLIC_URL` 时按独立 `Host` 分流 HTTP/WebSocket 到回环 T3 Code（`127.0.0.1:3773`），剥离不可信代理头并覆写可信 `X-Forwarded-*`，在 HTTPS 源下强制补全 `Set-Cookie` 的 `Secure` 属性，并限制上传请求体 ≤ 64 MiB。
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

完整测试会构建临时容器并创建一次性测试卷，验证双域名、浏览器终端、一次性邀请、T3 Code 双端隔离，以及本机真实 `orca` CLI 的配对 / RPC / 重放拒绝 / 域名切换 / 撤销流程。更多历史结果见 [验收记录](docs/acceptance.md)。
