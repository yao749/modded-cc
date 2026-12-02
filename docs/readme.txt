docs — 方案与设计文档目录
========================================

用途：存放 cc-router（魔改分支）的方案、设计、调研类文档，与根目录的用户教程/架构说明区分。

版本：v6.6.0 基线
修改时间：2026-11-21
维护规则（用户强制要求）：
  1. 本目录新增/删除/修改文件后，必须同步更新本 readme.txt；
  2. 每个文件在下方「文件清单」中登记：用途、版本、修改时间、改动点、关键文件名称、注意事项。

----------------------------------------
文件清单
----------------------------------------

[lan-access-plan.md]
  用途：让 cc-router 在局域网使用的实施方案（现状盘点 + P0/P1/P2 分层 + 安全红线 + 验证清单）。
  版本：v1.0（基于 v6.6.0 源码现状核对）
  修改时间：2026-11-21
  改动点：新建。核心结论——代码层已内置约 90% 局域网能力（listen_all / web_ui / token 鉴权 /
          LAN 地址发现），重点是配置顺序、防火墙放行与安全红线，而非重写网络栈。
  关键文件名称：src-tauri/src/settings/model.rs、src-tauri/src/proxy/listeners.rs、
          src-tauri/src/proxy/web/mod.rs、src-tauri/src/proxy/web/auth.rs、
          src-tauri/src/commands/proxy.rs、src/routes/settings/ProxyTab.tsx。
  注意事项：文档含魔改声明（原作者 cc，@//cc/）；本次仅生成方案，未改动任何代码。

[capability-redefinition-plan.md]
  用途：能力池语义重定义方案（vision=媒体生成 / multimodal=全模态翻译），含实现状态。
  版本：v6.5.0+（已实现）
  修改时间：2026-11-02
  改动点：P0/P1 标记完成，图片理解归 multimodal，output_modality 列定案，新增 §9 实现状态。
  关键文件名称：migrations/025、src-tauri/src/proxy/pipeline.rs、src/lib/virtualModels.ts。
  注意事项：与 docs/pool-subscription-page-plan.md 联动阅读。

[failover-smooth-plan.md]
  用途：故障转移平滑化方案。
  版本：讨论稿 / 部分实现
  修改时间：2026-11-02
  改动点：补充魔改声明。
  关键文件名称：src-tauri/src/proxy/retry.rs、src-tauri/src/proxy/pipeline.rs。
  注意事项：方案中标注「讨论稿」的章节未落代码，勿当作现状。

[pool-subscription-page-plan.md]
  用途：池订阅页 UI 设计方案。
  版本：已实现
  修改时间：2026-11-02
  改动点：补充魔改声明。
  关键文件名称：src/routes/Pool.tsx、src/components/ModelPoolPicker.tsx。
  注意事项：订阅顺序调整功能已落地，见 Pool 页「订阅顺序」卡片。

[responses-api-probe.md]
  用途：Responses API 协议探测记录。
  版本：调研稿
  修改时间：2026-11-02
  改动点：补充魔改声明。
  关键文件名称：src-tauri/src/proxy/openai_responses_dispatch.rs。
  注意事项：探测数据为特定时间点快照，协议变更需重新验证。

[routing-mode-portal-plan.md]
  用途：路由模式门面（slots / pool 切换）方案。
  版本：已实现
  修改时间：2026-11-02
  改动点：补充魔改声明。
  关键文件名称：src-tauri/src/settings/model.rs、src/routes/settings/。
  注意事项：与能力池语义重定义方案联动。

----------------------------------------
目录注意事项
----------------------------------------
1. 所有文档均带魔改声明：原作者 cc（@//cc/），本人仅二次开发。
2. 方案文档须标注状态（讨论稿 / 已实现 / 部分实现），避免与代码真源混淆。
3. 新增文档后同步更新本文件；删除文档后同步移除对应条目。
