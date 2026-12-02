const fs = require("fs");
const path = require("path");

const proxyDir = "e:/cc-router-main/src-tauri/src/proxy";
const files = [
  "gemini_dispatch.rs",
  "gemini_interactions_dispatch.rs",
  "oauth_dispatch.rs",
  "openai_chat_completions_dispatch.rs",
  "openai_responses_dispatch.rs",
  "pipeline.rs",
  "systemone.rs"
];

for (const f of files) {
  const fp = path.join(proxyDir, f);
  let content = fs.readFileSync(fp, "utf-8");
  
  let out = "";
  let i = 0;
  let count = 0;
  
  while (i < content.length) {
    const searchTerm = "OAuthDispatchError::Upstream";
    const idx = content.indexOf(searchTerm, i);
    
    if (idx === -1) { out += content.slice(i); break; }
    out += content.slice(i, idx);
    
    let braceStart = idx + searchTerm.length;
    while (braceStart < content.length && content[braceStart] !== "{") braceStart++;
    if (braceStart >= content.length) { out += content.slice(idx); break; }
    
    let depth = 1;
    let pos = braceStart + 1;
    while (pos < content.length && depth > 0) {
      if (content[pos] === "{") depth++;
      else if (content[pos] === "}") depth--;
      pos++;
    }
    
    const block = content.slice(idx, pos);
    
    if (/status\s*:/.test(block) && /message\s*:/.test(block) && !/retry_after\s*:/.test(block)) {
      const lastBrace = block.lastIndexOf("}");
      let beforeClose = block.slice(0, lastBrace);
      const afterClose = block.slice(lastBrace);
      
      // Find the line just before closing }
      // Trim trailing whitespace from beforeClose
      const trimmed = beforeClose.replace(/\s+$/, "");
      
      // Check if trimmed ends with comma (trailing comma on last field)
      const hasTrailingComma = trimmed.trim().endsWith(",");
      
      // Find indentation from closing brace line
      const lineStart = block.lastIndexOf("\n", lastBrace - 1);
      const indentMatch = block.slice(lineStart + 1, lastBrace).match(/^\s*/);
      const indent = indentMatch ? indentMatch[0] : "        ";
      
      // Build the replacement
      const newEnding = hasTrailingComma 
        ? trimmed + "\n" + indent + "retry_after: None,\n" + indent + afterClose.trim()
        : trimmed + ",\n" + indent + "retry_after: None,\n" + indent + afterClose.trim();
      
      out += newEnding;
      count++;
    } else {
      out += block;
    }
    
    i = pos;
  }
  
  fs.writeFileSync(fp, out);
  console.log(`Patched ${count} in: ${f}`);
}
