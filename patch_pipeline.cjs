const fs = require("fs");
const fp = "e:/cc-router-main/src-tauri/src/proxy/pipeline.rs";
let c = fs.readFileSync(fp, "utf-8");

// 替换 dispatch 分支里的 state_machine::apply(...) 块
// 模式: 在 "Err(err) => { ... state_machine::apply(" 后面
const re = /Err\(err\)\s*=>\s*\{([^}]*?state_machine::)apply\(\s*\n(\s*&\s*state\.db,\s*\n\s*&\s*state\.app_handle,\s*\n\s*&\s*state\.event_log_tx,\s*\n\s*rt\.clone\(\),\s*\n\s*event,\s*\n\s*\)\s*\.await\s*;)/gs;

let count = 0;
c = c.replace(re, (match, prefix, applyBlock) => {
  count++;
  // 先加 hint 提取行
  let newBlock = `Err(err) => {\n                    emit_attempt_finished(state, sub_id, vm_name, false);\n                    let (event, retryable) = dispatch_err_to_event(&err);\n                    demote_failed_subject(state, &vm_name, sub_id, chain_mode, chain_capability, &real_model).await;\n                    let hint = if let OAuthDispatchError::Upstream { retry_after, .. } = &err { *retry_after } else { None };\n                    let _ = state_machine::apply_with_hint(\n                        &state.db,\n                        &state.app_handle,\n                        &state.event_log_tx,\n                        rt.clone(),\n                        event,\n                        hint,\n                    ).await;`;
  return newBlock;
});

fs.writeFileSync(fp, c);
console.log(`Patched ${count} dispatch branches`);
