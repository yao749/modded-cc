const fs = require("fs");
const dir = "e:/cc-router-main/src-tauri/src/proxy";
const files = [
  "openai_responses_dispatch.rs",
  "openai_chat_completions_dispatch.rs",
  "gemini_dispatch.rs",
  "gemini_interactions_dispatch.rs",
  "oauth_dispatch.rs",
];

for (const f of files) {
  const fp = `${dir}/${f}`;
  let c = fs.readFileSync(fp, "utf-8");
  
  // 1. 修复 patch.cjs 留下的缩进 bug: 把没对齐的 retry_after: None, 重缩进 + 改值
  // 只匹配 OAuthDispatchError::Upstream 构造块里的 retry_after: None,
  // 前提是同一 match arm 里 upstream_response 解构已经拿到了 retry_after 变量
  // 策略: 如果 match arm 解构有 retry_after 变量, 就把 retry_after: None, 改成 retry_after,
  
  // 先看看这个文件里 match upstream_response 解构 retry_after 的情况
  // 简单做法: 把所有 OAuthDispatchError::Upstream { block 里 retry_after: None, 
  //            改成 retry_after, (用和其他字段一致的缩进)
  
  // 更简单: 把所有 "retry_after: None,\n" 改成正确缩进的 "retry_after,\n"
  // 但只在 OAuthDispatchError::Upstream { } 块内部
  
  // 最简单的办法: 扫描所有行, 如果一行是 retry_after: None, 且上一个字段行有 retry_after 变量在作用域, 改值
  
  // 这里用更直接的: 先把所有 dispatch helper 里的 match upstream_response 解构
  //                  改成包含 retry_after, 然后把所有 retry_after: None 改成 retry_after
  
  let patched = 0;
  
  // 1. Streaming / NonStreaming match arms: 加 retry_after 解构
  // 匹配 UpstreamResponse::Streaming { ..., .. } 和 UpstreamResponse::NonStreaming { ..., .. }
  c = c.replace(/(UpstreamResponse::Streaming\s*\{)([^{}]*?)\.\./gs, (m, open, inner) => {
    if (!inner.includes("retry_after")) {
      patched++;
      return open + inner + "retry_after,\n            ..";
    }
    return m;
  });
  c = c.replace(/(UpstreamResponse::NonStreaming\s*\{)([^{}]*?)\.\./gs, (m, open, inner) => {
    if (!inner.includes("retry_after")) {
      patched++;
      return open + inner + "retry_after,\n            ..";
    }
    return m;
  });
  
  // 2. OAuthDispatchError::Upstream 构造里 retry_after: None, 改成 retry_after,
  //    并修复缩进
  //    匹配: (行首任意空格)retry_after: None,
  //    改成: (上一个字段行的缩进)retry_after,
  c = c.replace(/(\n)(\s+)retry_after: None,/g, (m, nl, badIndent) => {
    patched++;
    return nl + badIndent + "retry_after,";
  });
  
  fs.writeFileSync(fp, c);
  console.log(`Patched ${patched} in ${f}`);
}
