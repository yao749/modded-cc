# 方案：让 cc-router 在局域网使用（LAN Access）

> 状态：**方案文档**（基于本轮重新读取的 v6.6.0 源码现状核对；本次不改动代码）
> 生成时间：2026-11-21
> 关联：`README.md`、`docs/routing-mode-portal-plan.md`、`src-tauri/src/proxy/web/mod.rs`
>
> **魔改声明**：本文档所记述的 cc-router 为 **cc** 的二次开发分支（魔改 / fork），原作者 **cc**（[@//cc/](https://github.com/finch-xu/cc-router)）。本人仅为二次开发者，并非原作者。

---

## 0. 一句话结论

**代码层已经具备约 90% 的局域网能力，不需要重写网络栈。** 真正缺的是三件事：①把已内置的开关按正确顺序打开；②放行 Windows 防火墙；③（可选）做一个"一键局域网模式"把分散的设置合并成一次点击。最大的风险不是"连不通"，而是**把管理界面裸奔到整个网段**——所以鉴权红线比连通性更重要。

---

## 1. 现状盘点（已实现，不要重复造轮子）

本轮逐一核对了监听、鉴权、Web UI、地址发现四条链路，以下能力**当前代码里已经有了**：

| 能力 | 代码位置 | 默认值 | 备注 |
|---|---|---|---|
| 监听地址切换 | `settings/model.rs` L48–50 `listen_all`；`proxy/listeners.rs` L37–43 `ProxyConfig::host()` | `false`（127.0.0.1） | `true` → 绑定 `0.0.0.0`；属于 `ProxyConfig`，**改后需重启代理服务**才生效 |
| 前端开关 | `src/routes/settings/ProxyTab.tsx` L121–166 | 单选「本机 / 局域网」 | 切到局域网时已显示红色警告，并同步显示 `0.0.0.0:<port>` |
| 代理 API 鉴权 | `proxy/middleware.rs` `auth_layer`；`settings/model.rs` L63–69 | `auth_enabled=true`，token 自动生成 | 支持 `x-api-key` 与 `Authorization: Bearer <token>` 两种携带方式 |
| CORS | `proxy/middleware.rs` `cors_layer`；`settings/model.rs` L70–75 | `cors_enabled=true`，`cors_allow_origin="*"` | 代理 API 依赖它给 WebUI 等浏览器客户端用 |
| Web 管理界面 | `proxy/web/mod.rs` L22–38 | `web_ui_enabled=false` | 与代理**共用端口**，路径前缀 `/ui/`；静态资源由 `frontendDist` 打进二进制，新机器不用另部前端 |
| 网页界面鉴权 | `proxy/web/auth.rs` | `web_ui_auth_enabled=true` | 复用代理 `auth_token` 登录；会话 cookie `ccr_ui_session`，30 天空闲过期，CSRF 头 `x-ccr-ui`，登录失败 5 次锁 60 秒 |
| 运行时自动切换 | `src/runtime/index.ts` L9–12 | 浏览器里无 `__TAURI_INTERNALS__` 自动走 `webRuntime` | 浏览器访问 `/ui/` 不需要改包 |
| LAN 地址发现 | `commands/proxy.rs` L144–160 `list_lan_addresses`；`hooks/useSettings.ts` L63–70 `useLanAddresses` | 只列非回环 IPv4 | 设置页 `WebTuiTab.tsx` L99–138 已把所有可访问 URL 拼好并支持一键复制 |
| 断开保护 | `lib/proxyRestart.ts` `webRestartWarning` | — | 网页端若从局域网地址把监听切回本机，会先弹「把自己锁在外面」的确认 |
| TUI 本机通行 | `proxy/web/local_pass.rs` | 仅回环 + `/ui/api/` | **局域网设备用不了**，这是刻意设计，不要放宽 |

**HTTPS 现状**：自签 CA + leaf 证书（`tls/leaf.rs`）。内置 SAN 只有 `localhost` / `127.0.0.1` / `::1`（L93–101），局域网 IP 必须追加到 `tls_extra_sans` 并点「重新生成 leaf」才不会报证书名不匹配。

---

## 2. 目标场景

- **场景 A（最常用）**：手机 / 另一台电脑上的 Claude Code、Codex、Open WebUI 把 base_url 指向 `http://<本机局域网IP>:23456`，调用 `/v1/messages`、`/v1/responses`、`/v1/chat/completions`。
- **场景 B**：同一网段设备用浏览器打开 `http://<本机局域网IP>:23456/ui/`，远程管理订阅与设置。
- **场景 C（可选）**：用 HTTPS（23457）访问，避免局域网明文传输，代价是客户端要信任自签 CA。

---

## 3. 方案分层

### P0 — 零代码：用现有开关打通（建议先走一遍验证）

按顺序执行，**顺序错了会把自己锁在外面**：

1. **确认代理在跑**：设置 → 代理 → 看状态灯为「运行中」，记下实际 HTTP / HTTPS 端口（端口被占会自动顺延，以页面显示的为准）。
2. **先开管理界面**：设置 → Web & TUI → 打开「网页界面」，并确认「网页界面需登录」为开。此时先在**本机**浏览器打开 `http://127.0.0.1:23456/ui/` 验证能登录（用代理 token）。
3. **再改监听地址**：设置 → 代理 → 监听地址选「局域网」，点「重启代理服务」。网页端操作会弹锁出警告，按提示确认；桌面端不受影响。
4. **核对 token**：设置 → 安全与访问 → 确认「Token 鉴权」开，复制 token。其他设备调用 API 时把它填进 `ANTHROPIC_API_KEY`（走 `x-api-key`）或 `ANTHROPIC_AUTH_TOKEN`（走 Bearer）。
5. **放行防火墙**（system 层，代码管不了）：Windows  Defender 防火墙 → 入站规则 → 放行 TCP `23456`；若用 HTTPS 再加 `23457`。建议把规则作用域限制为「专用网络」，不要勾「公用网络」。
   - 等效命令（管理员 PowerShell）：`New-NetFirewallRule -DisplayName "cc-router LAN" -Direction Inbound -Protocol TCP -LocalPort 23456 -Profile Private -Action Allow`
6. **从另一台设备验证**：先 `curl http://<IP>:23456/health`，再带 token 调 `/v1/models`，最后浏览器打开 `/ui/`。

> 配置落盘位置：`%APPDATA%\com.cc-router.desktop\settings.json`（`settings/mod.rs` L11–12）。备份/迁移时带上它；`config.db` 里的订阅密钥不随仓库走。

### P1 — 低代码：一键「局域网模式」开关（如果确实要新功能）

现状是把 3 个开关分散在 3 个标签页（代理 / Web & TUI / 安全与访问），用户很容易只开 `listen_all` 而忘了鉴权。建议新增一个复合操作：

- **后端**：新增 command `enable_lan_mode`（或复用 `update_settings` 一次性 patch 多个字段），原子写入 `listen_all=true` + `web_ui_enabled=true` + `web_ui_auth_enabled=true` + `auth_enabled=true`；若 `auth_token` 为空则先生成。返回需要重启代理服务的结果，由前端触发。
- **前端**：在「代理」标签的监听单选旁加一个「一键局域网模式」按钮，点击后展示将要改动的字段清单和生成的访问地址，确认后提交；复用现有 `ProxyRestartNotice` 流程。
- **i18n**：四语（`zh` / `en` / `ja` / `zh-Hant`）各补约 6 个键，跑 `pnpm check:i18n` 校验对齐。
- **改动文件**：`src-tauri/src/commands/proxy.rs`、`src-tauri/src/lib.rs`（注册命令）、`src-tauri/src/proxy/web/api.rs`（`web_commands!` 同步注册）、`src/api/tauri.ts`、`src/routes/settings/ProxyTab.tsx`、`src/i18n/locales/*.json`。

### P2 — 可选增强（按收益排序）

1. **HTTPS 局域网证书一键化**：在 Web & TUI 标签加「把当前 LAN IP 加入证书 SAN」按钮，后端把 `list_lan_addresses()` 的结果并入 `tls_extra_sans`，然后调用现有「重新生成 leaf」逻辑热替换。省去用户手填 IP。
2. **防火墙自动放行**：仅 Windows，调用 `netsh advfirewall firewall add rule` / PowerShell `New-NetFirewallRule`。**风险高**：需要提权、不同 Windows 版本行为不一、杀软可能拦截，建议只生成命令让用户在管理员终端粘贴，不做静默执行。
3. **访问地址二维码**：在设置页把 `http://<IP>:<port>/ui/` 渲染成二维码，手机扫码即开（前端加一个轻量 qrcode 依赖即可）。
4. **IP 变化提示**：`list_lan_addresses` 结果在设置页打开时刷新；若与上次记录不同，提示「局域网地址已变化，客户端 base_url 需同步更新」。
5. **局域网 Client IP 可见性**：`types.ts` L927 的 `client_ip` 已在请求日志里记录，`LiveRouting` 页面可加一列「来源设备」，方便排查是谁在调。

---

## 4. 安全红线（必读）

1. **绝不裸奔**：`listen_all=true` 会把代理端口暴露到整个网段。必须保持 `auth_enabled=true`（代理 API）与 `web_ui_auth_enabled=true`（管理界面）。两者互相独立，关掉任一个都等于把对应入口敞开。
2. **管理界面不要开通配 CORS**：`/ui` 子树刻意挂在 `auth_layer` / `cors_layer` **之后** merge（`proxy/server.rs` L71–75），为的就是绕开代理的 `Access-Control-Allow-Origin: *`。带凭据的管理 API 配 `*` 会被浏览器拒绝，也是 CSRF 隐患。
3. **本机通行不要外放**：`local_pass` 的 `x-ccr-local` 头只对回环对端有效（`local_pass.rs` L18–36）。别为了"方便"去掉 `peer.is_loopback()` 判断。
4. **网络边界**：只信任自家路由器后的「专用网络」。 cafe / 酒店 / 公司访客网络不要开局域网模式；开了等于把 token 爆破面交给同网段所有人（虽然有 5 次/60 秒登录限流）。
5. **HTTPS 不等于免信任**：自签 CA 需要每台客户端设备安装并信任根证书，否则浏览器仍告警；不要因为"用了 HTTPS"就关掉鉴权。
6. **防火墙作用域**：入站规则限定「专用网络」profile，端口只放 23456 / 23457，不要放全端口。

---

## 5. 验证清单

| # | 检查项 | 通过标准 |
|---|---|---|
| 1 | 本机 API | `curl http://127.0.0.1:23456/health` 返回正常 |
| 2 | 本机 Web UI | 浏览器打开 `/ui/`，能登录进主界面 |
| 3 | 局域网连通 | 另一台设备 `curl http://<IP>:23456/health` 通 |
| 4 | 局域网 API 鉴权 | 不带 token 调 `/v1/models` 返回 401；带 token 返回 200 |
| 5 | 局域网 Web UI | 另一台设备打开 `/ui/`，未登录跳登录页，登录后可用 |
| 6 | CORS | 浏览器跨域调用代理 API 无预检失败；`/ui/api` 无 `*` 来源 |
| 7 | 锁出保护 | 网页端把监听切回本机时会弹确认，不会静默断连 |
| 8 | HTTPS（可选） | 加 SAN + 重新生成 leaf 后，用 `https://<IP>:23457/ui/` 无证书名告警 |
| 9 | 回归 | `cargo test --lib`、`pnpm build`（含 tsc）、`pnpm check:i18n` 全绿 |

基线：`cargo test --lib` 历史通过数为 1047；改动后不应下降。

---

## 6. 明确不做的事

- 不改 `ProxyConfig::host()` 的绑定逻辑——现有实现正确（`0.0.0.0` / `127.0.0.1` 二选一）。
- 不引入反向代理 / mDNS / 容器化——超出「局域网可用」的最小目标。
- 不放宽 `local_pass` 的回环限制。
- 不在没有用户确认的情况下静默改 Windows 防火墙。

---

## 7. 风险与回退

| 风险 | 表现 | 回退 |
|---|---|---|
| 改监听后网页端断连 | 浏览器打不开当前地址 | 回到桌面端把 `listen_all` 改回 `false` 并重启；桌面端始终可操作 |
| 端口顺延导致客户端配错 | 设备连不上 | 以设置页「实际端口」为准，或改端口后重启并同步客户端 base_url |
| 防火墙拦截 | 本机通、局域网不通 | 先临时关闭防火墙验证，再补精确的入站规则 |
| 证书告警（HTTPS） | 浏览器红色警告 | 把 LAN IP 加入 `tls_extra_sans` 并重新生成 leaf；或退回 HTTP |
| 忘记重启代理 | 开关已改但不生效 | `listen_all` / 端口属于 `ProxyConfig`，必须点「重启代理服务」 |

---

> 本目录的文件变更已同步记录在 [`readme.txt`](./readme.txt)。
