//! 任务感知路由 (model-auto): 按请求内容自动识别任务类型并映射到目标虚拟模型。
//!
//! 外部 agent (workbuddy / trae 等, 改不了请求头) 把模型名设为 `model-auto`,
//! dispatch 层在解析虚拟模型之前调用 [`classify`] 识别任务类型, 再用
//! [`resolve_auto_model`] 查用户配置的映射表得到目标虚拟模型名。
//! 也支持显式标签: 请求头 `x-cc-task: coding` 优先于自动识别。

use axum::http::HeaderMap;
use serde_json::Value;

use crate::settings::model::TaskRoutingSettings;

/// 可识别的任务类型 id。
pub const TASKS: [&str; 6] = ["coding", "docs", "image_gen", "vision", "chat", "translate"];

/// 文本抽取总量上限 (20KB), 防超大请求拖慢分类。
const TEXT_BUDGET: usize = 20 * 1024;

/// 翻译特征关键词 (英文按小写比对)。
const TRANSLATE_KEYWORDS: [&str; 6] = ["翻译", "译成", "译为", "translate", "translation", "localize"];
/// 编码特征关键词 (英文按小写比对)。
const CODING_KEYWORDS: [&str; 10] = [
    "报错", "堆栈", "stack trace", "traceback", "编译", "exception", "函数", "重构", "refactor",
    "debug",
];
/// 代码文件扩展名 (按「前面像路径、后面不是单词字符」匹配)。
const CODE_EXTS: [&str; 8] = [".rs", ".py", ".ts", ".tsx", ".js", ".go", ".java", ".cpp"];
/// 文档写作特征关键词 (英文按小写比对)。
const DOCS_KEYWORDS: [&str; 12] = [
    "写一篇", "撰写", "起草", "文档", "报告", "方案", "总结", "润色", "扩写", "write an article",
    "write a report", "draft",
];

/// 图片/视频生成特征关键词 (生成意图, 识别为 image_gen)。
const IMAGE_GEN_KEYWORDS_ZH: [&str; 9] = [
    "生成图片", "生成图像", "出一张", "出图", "画一张", "画一幅", "绘图", "做视频", "剪辑视频",
];
const IMAGE_GEN_KEYWORDS_EN: [&str; 12] = [
    "generate image", "generate a picture", "draw an image", "create an image", "make an image",
    "make a video", "create a video", "text to image", "text-to-image", "text to video",
    "text-to-video", "image to video",
];
/// 模型名特征 (请求里提到生成模型时, 即使没带 image 块也归入 image_gen)。
const IMAGE_GEN_MODEL_HINTS: [&str; 16] = [
    "diffusion", "dalle", "flux", "sdxl", "stable diffusion", "sd3", "midjourney",
    "即梦", "jimeng", "kling", "可灵", "sora", "pika", "runway", "veo", "hunyuan-video",
];

/// 归一化显式任务标签: 小写后命中 6 类之一才认。
fn normalize_task(value: &str) -> Option<&'static str> {
    match value.trim().to_ascii_lowercase().as_str() {
        "coding" => Some("coding"),
        "docs" => Some("docs"),
        "image_gen" | "image-gen" | "imagegen" => Some("image_gen"),
        "vision" => Some("vision"),
        "chat" => Some("chat"),
        "translate" => Some("translate"),
        _ => None,
    }
}

/// 把文本块拼进 out, 总量封顶 TEXT_BUDGET; 返回 false 表示预算已尽。
fn push_budget(out: &mut String, text: &str) -> bool {
    if !out.is_empty() {
        out.push('\n');
    }
    out.push_str(text);
    out.len() < TEXT_BUDGET
}

/// 截断到不超过 max 字节的字符边界。
fn truncate_boundary(s: &mut String, max: usize) {
    if s.len() > max {
        let mut end = max;
        while !s.is_char_boundary(end) {
            end -= 1;
        }
        s.truncate(end);
    }
}

/// 从单条 message 的 content 抽文本: string 直接取, 数组取各块的 text 字段。
fn message_text(message: &Value, out: &mut String) -> bool {
    match message.get("content") {
        Some(Value::String(s)) => push_budget(out, s),
        Some(Value::Array(blocks)) => {
            for b in blocks {
                if let Some(t) = b.get("text").and_then(Value::as_str) {
                    if !push_budget(out, t) {
                        return false;
                    }
                }
            }
            true
        }
        _ => true,
    }
}

/// 拼接 body.messages 的全部文本 (string content 或数组块的 text 字段), 截断到 20KB。
fn extract_text(body: &Value) -> String {
    let mut out = String::new();
    let Some(messages) = body.get("messages").and_then(Value::as_array) else {
        return out;
    };
    for m in messages {
        if !message_text(m, &mut out) {
            break;
        }
    }
    truncate_boundary(&mut out, TEXT_BUDGET);
    out
}

/// 最后一条 role=user 消息的文本 (string content 或数组块的 text 字段拼接)。
fn last_user_text(body: &Value) -> String {
    let Some(messages) = body.get("messages").and_then(Value::as_array) else {
        return String::new();
    };
    let mut out = String::new();
    for m in messages.iter().rev() {
        if m.get("role").and_then(Value::as_str) != Some("user") {
            continue;
        }
        message_text(m, &mut out);
        truncate_boundary(&mut out, TEXT_BUDGET);
        return out;
    }
    out
}

/// messages 里是否有图像块 (Anthropic `image` / OpenAI `image_url`)。
fn has_image_block(body: &Value) -> bool {
    let Some(messages) = body.get("messages").and_then(Value::as_array) else {
        return false;
    };
    messages.iter().any(|m| {
        m.get("content")
            .and_then(Value::as_array)
            .is_some_and(|blocks| {
                blocks.iter().any(|b| {
                    matches!(
                        b.get("type").and_then(Value::as_str),
                        Some("image") | Some("image_url")
                    )
                })
            })
    })
}

/// 扩展名按「文件路径模式」匹配: 前一个字符像路径成分 (字母数字 / _ - . / \),
/// 后一个字符 (若有) 不是字母数字 —— 这样 `a.json` 不会误中 `.js`, `a.tsx` 不误中 `.ts`。
fn contains_path_like(text: &str, ext: &str) -> bool {
    let bytes = text.as_bytes();
    let mut from = 0;
    while let Some(pos) = text[from..].find(ext) {
        let idx = from + pos;
        let prev_ok = idx > 0 && {
            let p = bytes[idx - 1];
            p.is_ascii_alphanumeric() || matches!(p, b'_' | b'-' | b'.' | b'/' | b'\\')
        };
        let next = idx + ext.len();
        let next_ok = next >= bytes.len() || !bytes[next].is_ascii_alphanumeric();
        if prev_ok && next_ok {
            return true;
        }
        from = idx + ext.len();
    }
    false
}

/// 识别任务类型。级联优先级: 显式头 → image_gen(生成意图) → vision(图片理解) → 翻译 → 编码 → 文档 → 闲聊。
pub fn classify(headers: &HeaderMap, body: &Value) -> &'static str {
    // a. 显式标签优先: 请求头 x-cc-task 值 (小写归一) 命中 6 类之一直接返回
    if let Some(task) = headers
        .get("x-cc-task")
        .and_then(|v| v.to_str().ok())
        .and_then(normalize_task)
    {
        return task;
    }

    let text = extract_text(body);
    let lower = text.to_lowercase();
    let last_user = last_user_text(body);
    let last_lower = last_user.to_lowercase();

    // b. 生成意图优先于图片理解 (带 image 块 + "画/生成图" = image_gen)
    let has_gen_hint = IMAGE_GEN_KEYWORDS_ZH.iter().any(|k| text.contains(k))
        || IMAGE_GEN_KEYWORDS_EN.iter().any(|k| lower.contains(k))
        || IMAGE_GEN_MODEL_HINTS.iter().any(|k| lower.contains(&k.to_lowercase()));
    if has_gen_hint {
        return "image_gen";
    }

    // c. 任何 content 块是图像 → vision (先于文本特征: 带图的编码问题也算 vision)
    if has_image_block(body) {
        return "vision";
    }

    // d. 最后一条 user 文本含翻译特征且不长 → translate
    //    (长文排除: 长篇文档里提一句「翻译」不该抢走路由)
    if last_user.chars().count() < 2000
        && TRANSLATE_KEYWORDS
            .iter()
            .any(|k| last_lower.contains(k))
    {
        return "translate";
    }

    // e. 编码特征任一 → coding
    let has_tools = body
        .get("tools")
        .and_then(Value::as_array)
        .is_some_and(|t| !t.is_empty());
    if has_tools {
        return "coding";
    }
    if lower.matches("```").count() >= 2 {
        return "coding";
    }
    if CODING_KEYWORDS.iter().any(|k| lower.contains(k)) {
        return "coding";
    }
    if CODE_EXTS.iter().any(|ext| contains_path_like(&lower, ext)) {
        return "coding";
    }

    // f. 文档特征, 或最后 user 文本本身很长 (长文写作/粘贴) → docs
    if DOCS_KEYWORDS.iter().any(|k| lower.contains(k)) || last_user.chars().count() > 800 {
        return "docs";
    }

    // g. 兜底 → chat
    "chat"
}

/// 查映射表: 命中任务 → 目标虚拟模型名; 未命中 → 兜底模型。
pub fn resolve_auto_model(task: &str, settings: &TaskRoutingSettings) -> String {
    settings
        .rules
        .iter()
        .find(|r| r.task == task)
        .map(|r| r.target.clone())
        .unwrap_or_else(|| settings.fallback_model.clone())
}

#[cfg(test)]
mod tests {
    use super::*;
    use axum::http::{HeaderName, HeaderValue};
    use serde_json::json;

    fn headers_with(pairs: &[(&str, &str)]) -> HeaderMap {
        let mut h = HeaderMap::new();
        for (k, v) in pairs {
            h.insert(HeaderName::from_bytes(k.as_bytes()).unwrap(), HeaderValue::from_str(v).unwrap());
        }
        h
    }

    fn chat_body(text: &str) -> Value {
        json!({ "messages": [{ "role": "user", "content": text }] })
    }

    // ---- a. 显式头 ----

    #[test]
    fn header_explicit_task_wins() {
        let h = headers_with(&[("x-cc-task", "coding")]);
        // body 看起来是闲聊, 头仍然优先
        assert_eq!(classify(&h, &chat_body("今天天气怎么样")), "coding");
    }

    #[test]
    fn header_case_normalized() {
        let h = headers_with(&[("x-cc-task", "  Vision ")]);
        assert_eq!(classify(&h, &chat_body("hello")), "vision");
    }

    #[test]
    fn header_invalid_value_falls_through() {
        let h = headers_with(&[("x-cc-task", "unknown-task")]);
        assert_eq!(classify(&h, &chat_body("你好")), "chat");
    }

    // ---- b. 图像 ----

    #[test]
    fn image_block_is_vision() {
        let body = json!({ "messages": [{ "role": "user", "content": [
            { "type": "image", "source": { "type": "base64", "data": "..." } },
            { "type": "text", "text": "这张图里是什么" }
        ]}]});
        assert_eq!(classify(&HeaderMap::new(), &body), "vision");
    }

    #[test]
    fn openai_image_url_block_is_vision() {
        let body = json!({ "messages": [{ "role": "user", "content": [
            { "type": "image_url", "image_url": { "url": "https://x/y.png" } }
        ]}]});
        assert_eq!(classify(&HeaderMap::new(), &body), "vision");
    }

    #[test]
    fn vision_beats_coding() {
        // 带图 + tools + 代码围栏, 图像仍优先 (级联 b 在 d 之前)
        let body = json!({
            "tools": [{ "name": "bash" }],
            "messages": [{ "role": "user", "content": [
                { "type": "image", "source": {} },
                { "type": "text", "text": "```py\nprint(1)\n```" }
            ]}]
        });
        assert_eq!(classify(&HeaderMap::new(), &body), "vision");
    }

    #[test]
    fn header_beats_vision() {
        let h = headers_with(&[("x-cc-task", "chat")]);
        let body = json!({ "messages": [{ "role": "user", "content": [
            { "type": "image", "source": {} }
        ]}]});
        assert_eq!(classify(&h, &body), "chat");
    }

    // ---- c. 翻译 ----

    #[test]
    fn translate_keyword_short_text() {
        assert_eq!(classify(&HeaderMap::new(), &chat_body("把这段话翻译成英文: 你好世界")), "translate");
        assert_eq!(classify(&HeaderMap::new(), &chat_body("translate this into Japanese")), "translate");
        assert_eq!(classify(&HeaderMap::new(), &chat_body("localize this string")), "translate");
    }

    #[test]
    fn translate_long_text_falls_to_docs() {
        // 含「翻译」但 >= 2000 字符 → 规则 c 不命中; 长文触发 docs (>800)
        let long = format!("翻译以下文章: {}", "长".repeat(2100));
        assert_eq!(classify(&HeaderMap::new(), &chat_body(&long)), "docs");
    }

    #[test]
    fn translate_uses_last_user_message_only() {
        // 历史消息里有「翻译」, 最后一条 user 没有 → 不是 translate
        let body = json!({ "messages": [
            { "role": "user", "content": "翻译这段话" },
            { "role": "assistant", "content": "done" },
            { "role": "user", "content": "你好" }
        ]});
        assert_eq!(classify(&HeaderMap::new(), &body), "chat");
    }

    // ---- d. 编码 ----

    #[test]
    fn non_empty_tools_is_coding() {
        let body = json!({
            "tools": [{ "name": "read_file" }],
            "messages": [{ "role": "user", "content": "帮我看看这个目录" }]
        });
        assert_eq!(classify(&HeaderMap::new(), &body), "coding");
    }

    #[test]
    fn empty_tools_array_is_not_coding() {
        let body = json!({ "tools": [], "messages": [{ "role": "user", "content": "你好" }] });
        assert_eq!(classify(&HeaderMap::new(), &body), "chat");
    }

    #[test]
    fn two_code_fences_is_coding() {
        let body = chat_body("先这样:\n```\nfn main() {}\n```\n再这样:\n```\nfn f() {}\n```");
        assert_eq!(classify(&HeaderMap::new(), &body), "coding");
    }

    #[test]
    fn one_code_fence_alone_is_not_coding() {
        // 单个 ``` 不构成「≥2 个围栏」; 且无其他编码特征
        let body = chat_body("他发来的 ``` 符号是什么意思");
        assert_eq!(classify(&HeaderMap::new(), &body), "chat");
    }

    #[test]
    fn coding_keywords() {
        for text in [
            "这段代码报错怎么办",
            "panic 的堆栈信息如下",
            "here is the stack trace",
            "Traceback (most recent call last)",
            "编译失败了",
            "NullPointerException at line 3",
            "这个函数怎么写",
            "帮我重构一下",
            "please refactor this",
            "debug 一下",
        ] {
            assert_eq!(classify(&HeaderMap::new(), &chat_body(text)), "coding", "text: {text}");
        }
    }

    #[test]
    fn file_path_pattern_is_coding() {
        assert_eq!(classify(&HeaderMap::new(), &chat_body("看下 src/main.rs 的问题")), "coding");
        assert_eq!(classify(&HeaderMap::new(), &chat_body("open app/page.tsx")), "coding");
        assert_eq!(classify(&HeaderMap::new(), &chat_body("check util.py 的逻辑")), "coding");
    }

    #[test]
    fn json_extension_is_not_file_path_match() {
        // `.json` 里的 `.js` 后跟字母, 不算代码路径; 文本里也没有其他编码特征
        let body = chat_body("这个 a.json 配置项是什么意思");
        assert_eq!(classify(&HeaderMap::new(), &body), "chat");
    }

    // ---- e. 文档 ----

    #[test]
    fn docs_keywords() {
        for text in [
            "帮我写一篇博客",
            "撰写项目文档",
            "起草一份方案",
            "润色这段总结",
            "write an article about rust",
            "draft a proposal",
        ] {
            assert_eq!(classify(&HeaderMap::new(), &chat_body(text)), "docs", "text: {text}");
        }
    }

    #[test]
    fn long_last_user_text_is_docs() {
        let long = "文".repeat(900);
        assert_eq!(classify(&HeaderMap::new(), &chat_body(&long)), "docs");
    }

    // ---- f. 闲聊 ----

    #[test]
    fn plain_greeting_is_chat() {
        assert_eq!(classify(&HeaderMap::new(), &chat_body("你好, 最近怎么样")), "chat");
    }

    #[test]
    fn empty_body_is_chat() {
        assert_eq!(classify(&HeaderMap::new(), &json!({})), "chat");
    }

    // ---- 文本抽取 ----

    #[test]
    fn text_extraction_covers_string_and_block_forms() {
        let body = json!({ "messages": [
            { "role": "user", "content": "第一段" },
            { "role": "assistant", "content": [{ "type": "text", "text": "第二段" }] }
        ]});
        let text = extract_text(&body);
        assert!(text.contains("第一段"));
        assert!(text.contains("第二段"));
    }

    #[test]
    fn text_extraction_truncates_at_20kb() {
        let big = "a".repeat(30 * 1024);
        let body = chat_body(&big);
        assert!(extract_text(&body).len() <= TEXT_BUDGET);
    }

    // ---- resolve_auto_model ----

    #[test]
    fn resolve_hits_rule() {
        let s = TaskRoutingSettings::default();
        assert_eq!(resolve_auto_model("coding", &s), "model-opus");
        assert_eq!(resolve_auto_model("translate", &s), "model-llm");
    }

    #[test]
    fn resolve_miss_falls_back() {
        let s = TaskRoutingSettings {
            enabled: true,
            fallback_model: "model-fable".into(),
            rules: vec![],
        };
        assert_eq!(resolve_auto_model("coding", &s), "model-fable");
    }
}
