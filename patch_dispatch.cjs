const fs = require("fs");
const dir = "e:/cc-router-main/src-tauri/src/proxy";
const files = [
  "openai_chat_completions_dispatch.rs",
  "gemini_dispatch.rs",
  "gemini_interactions_dispatch.rs",
  "oauth_dispatch.rs",
];

for (const f of files) {
  const fp = `${dir}/${f}`;
  let c = fs.readFileSync(fp, "utf-8");
  
  let patched = 0;
  
  // Step 1: match upstream_response 的 Streaming/NonStreaming 变体解构加 retry_after
  // 只改包含 "upstream_response" 的 match 块里的变体
  c = c.replace(
    /(upstream::UpstreamResponse::Streaming\s*\{)([^}]*?)\.\.(\s*\}\s*=>)/g,
    (m, open, inner, close) => {
      if (inner.includes("retry_after")) return m;
      patched++;
      return open + inner + "retry_after,\n            " + close.trim();
    }
  );
  c = c.replace(
    /(upstream::UpstreamResponse::NonStreaming\s*\{)([^}]*?)\.\.(\s*\}\s*=>)/g,
    (m, open, inner, close) => {
      if (inner.includes("retry_after")) return m;
      patched++;
      return open + inner + "retry_after,\n            " + close.trim();
    }
  );
  
  // Step 2: 修正 patch.cjs 加的缩进不齐的 retry_after
  // patch.cjs 加的都是 16 空格缩进（少了 4 空格），改成 20 空格
  c = c.replace(/(\n)\s{16}(retry_after): None,/g, (m, nl, field) => {
    patched++;
    return nl + "                    " + field + ": None,";
  });
  
  fs.writeFileSync(fp, c);
  console.log(`Patched ${patched} in ${f}`);
}
