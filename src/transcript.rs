//! Claude Code transcript（JSONL）增量读取 —— 优先级 3：mid-turn 模型叙事。
//!
//! `transcript_path` 是 Claude Code hook 通用字段，指向
//! `~/.claude/projects/<proj>/<session>.jsonl`。官方文档明确：该文件异步写入、
//! 可能滞后于内存会话，且行格式未承诺稳定。因此本模块采取全量容错降级：
//! 坏行跳过、IO 失败返回空集，绝不影响 hook 主流程（Constitution II）。
//!
//! 触发策略：仅在 `PreToolUse` 到达时消费增量 —— 模型在调用工具前输出的
//! 正文（text block）此时已写入 transcript；Stop 的最终消息由
//! `last_assistant_message` 字段直接承载（优先级 2），不在本模块范围内，
//! 以避免与 transcript 尾条重复。

use std::collections::{HashMap, HashSet};

use serde_json::Value;

/// 每次触发最多读取的新增字节数；超出则只保留文件尾部最近一个完整行窗口。
const MAX_READ_BYTES: u64 = 256 * 1024;
/// 单条叙事文本上限（字符数），超出截断。
const MAX_TEXT_CHARS: usize = 8000;
/// 每次触发最多产生的叙事条数（保留最近的 N 条）。
const MAX_EVENTS_PER_TAIL: usize = 20;
/// 已发出 uuid 去重集合上限，超出整体清空（防膨胀，宁可偶发重复）。
const MAX_SEEN_UUIDS: usize = 1024;

/// 一条从 transcript 增量解析出的模型叙事（assistant text block）。
#[derive(Debug, Clone, PartialEq)]
pub struct TranscriptNarrative {
    pub text: String,
    pub uuid: Option<String>,
}

/// transcript_path -> 已消费字节偏移 的增量读取器。
#[derive(Default)]
pub struct TranscriptTailer {
    offsets: HashMap<String, u64>,
    seen_uuids: HashSet<String>,
}

impl TranscriptTailer {
    pub fn new() -> Self {
        Self::default()
    }

    /// 读取自上次消费以来的新增叙事条目。
    /// - 首次见到该路径：从文件头开始消费，但读取窗口截取尾部 ≤MAX_READ_BYTES
    ///   且每次触发最多 MAX_EVENTS_PER_TAIL 条 —— 「有界回填」：新会话的第一轮
    ///   叙事（写在首次 PreToolUse 之前）不丢失，中途接入长会话也不会刷屏；
    /// - 文件变短（重建/轮转）：视为从当前尾部开始；
    /// - 任何 IO / 解析失败：静默返回空集。
    pub async fn collect_new(&mut self, path: &str) -> Vec<TranscriptNarrative> {
        let file_len = match tokio::fs::metadata(path).await {
            Ok(meta) => meta.len(),
            Err(_) => {
                self.offsets.remove(path);
                return Vec::new();
            }
        };

        // 首次见到：从 0 开始（有界回填）；文件缩短：从当前尾部开始。
        let prev = self.offsets.get(path).copied().unwrap_or(0).min(file_len);
        if file_len == prev {
            self.offsets.insert(path.to_string(), file_len);
            return Vec::new();
        }

        // 只读尾部窗口；窗口起点越过上次偏移时，首行可能是残行，需丢弃。
        let window_start = prev.max(file_len.saturating_sub(MAX_READ_BYTES));
        let skip_first = window_start > prev;
        let bytes = match read_range(path, window_start, file_len).await {
            Ok(bytes) => bytes,
            // 读取失败不推进 offset，下次触发重试。
            Err(_) => return Vec::new(),
        };

        let (mut items, new_offset) = parse_window(&bytes, window_start, skip_first);
        if items.len() > MAX_EVENTS_PER_TAIL {
            items = items.split_off(items.len() - MAX_EVENTS_PER_TAIL);
        }
        items.retain(|n| {
            if let Some(uuid) = &n.uuid {
                if self.seen_uuids.contains(uuid) {
                    return false;
                }
                if self.seen_uuids.len() >= MAX_SEEN_UUIDS {
                    self.seen_uuids.clear();
                }
                self.seen_uuids.insert(uuid.clone());
            }
            true
        });
        self.offsets.insert(path.to_string(), new_offset);
        items
    }
}

/// 从窗口字节中解析完整行叙事，返回 (条目, 消费后的绝对字节偏移)。纯函数便于测试。
/// 只消费完整行（以 `\n` 结尾）；`skip_first` 为 true 时丢弃窗口首行（可能是残行）。
pub fn parse_window(bytes: &[u8], window_start: u64, skip_first: bool) -> (Vec<TranscriptNarrative>, u64) {
    let mut items = Vec::new();
    let mut new_offset = window_start;
    let mut line_start = 0usize;
    let mut skip_next = skip_first;
    for (i, &b) in bytes.iter().enumerate() {
        if b == b'\n' {
            let line = &bytes[line_start..i];
            line_start = i + 1;
            new_offset = window_start + line_start as u64;
            if skip_next {
                skip_next = false;
                continue;
            }
            if let Some(n) = parse_narrative_line(line) {
                items.push(n);
            }
        }
    }
    (items, new_offset)
}

/// 解析单行 transcript JSONL（同时兼容 Claude Code 与 Antigravity/AGY 格式）。
/// 非 assistant / 子代理条目 / 纯 thinking 条目 / 坏行一律返回 None（静默跳过）。
fn parse_narrative_line(line: &[u8]) -> Option<TranscriptNarrative> {
    if line.is_empty() {
        return None;
    }
    let value: Value = serde_json::from_slice(line).ok()?;
    let entry_type = value.get("type").and_then(Value::as_str)?;

    // 1. Antigravity (AGY) transcript format:
    // {"step_index": 3, "source": "MODEL", "type": "PLANNER_RESPONSE", "response": "...", ...}
    if entry_type == "PLANNER_RESPONSE" {
        if let Some(src) = value.get("source").and_then(Value::as_str) {
            if src != "MODEL" {
                return None;
            }
        }
        let raw_text = value
            .get("response")
            .or_else(|| value.get("content"))
            .or_else(|| value.get("text"))
            .and_then(Value::as_str)?;
        let trimmed = raw_text.trim();
        if trimmed.is_empty() {
            return None;
        }
        let text = crate::protocol::truncate_chars(trimmed, MAX_TEXT_CHARS);
        let uuid = value
            .get("uuid")
            .and_then(Value::as_str)
            .map(str::to_string)
            .or_else(|| {
                value
                    .get("step_index")
                    .and_then(Value::as_u64)
                    .map(|idx| format!("agy-step-{}", idx))
            });
        return Some(TranscriptNarrative { text, uuid });
    }

    // 2. Claude Code transcript format:
    if entry_type != "assistant" {
        return None;
    }
    // 子代理（Task 等）叙事不进主时间线，保持可读性。
    if value.get("isSidechain").and_then(Value::as_bool) == Some(true) {
        return None;
    }
    let content = value
        .get("message")
        .and_then(|m| m.get("content"))
        .and_then(Value::as_array)?;
    let mut text = String::new();
    for block in content {
        if block.get("type").and_then(Value::as_str) == Some("text") {
            if let Some(t) = block.get("text").and_then(Value::as_str) {
                if !text.is_empty() {
                    text.push('\n');
                }
                text.push_str(t);
            }
        }
    }
    let text = text.trim().to_string();
    if text.is_empty() {
        // 纯 thinking / 纯 tool_use 条目：不产生叙事。
        return None;
    }
    let text = crate::protocol::truncate_chars(&text, MAX_TEXT_CHARS);
    let uuid = value.get("uuid").and_then(Value::as_str).map(str::to_string);
    Some(TranscriptNarrative { text, uuid })
}

async fn read_range(path: &str, start: u64, end: u64) -> std::io::Result<Vec<u8>> {
    use tokio::io::{AsyncReadExt, AsyncSeekExt, SeekFrom};
    let mut file = tokio::fs::File::open(path).await?;
    let len = end.saturating_sub(start);
    file.seek(SeekFrom::Start(start)).await?;
    let mut buf = vec![0u8; len as usize];
    file.read_exact(&mut buf).await?;
    Ok(buf)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn assistant_line(text: &str, uuid: &str) -> String {
        format!(
            r#"{{"type":"assistant","uuid":"{uuid}","isSidechain":false,"timestamp":"2026-12-03T10:00:00.000Z","message":{{"role":"assistant","content":[{{"type":"text","text":"{text}"}}]}}}}"#
        )
    }

    #[test]
    fn parse_narrative_line_accepts_assistant_text_entry() {
        let line = assistant_line("先看一下入口文件", "u1");
        let n = parse_narrative_line(line.as_bytes()).expect("should parse");
        assert_eq!(n.text, "先看一下入口文件");
        assert_eq!(n.uuid.as_deref(), Some("u1"));
    }

    #[test]
    fn parse_narrative_line_skips_non_text_entries() {
        // 纯 thinking 条目
        let thinking = r#"{"type":"assistant","uuid":"u2","message":{"role":"assistant","content":[{"type":"thinking","thinking":"内部推理"}]}}"#;
        assert_eq!(parse_narrative_line(thinking.as_bytes()), None);
        // user / tool_result 条目
        let user = r#"{"type":"user","uuid":"u3","message":{"role":"user","content":[{"type":"tool_result","content":"ok"}]}}"#;
        assert_eq!(parse_narrative_line(user.as_bytes()), None);
        // 子代理条目
        let sidechain = format!(
            r#"{{"type":"assistant","uuid":"u4","isSidechain":true,"message":{{"role":"assistant","content":[{{"type":"text","text":"子代理输出"}}]}}}}"#
        );
        assert_eq!(parse_narrative_line(sidechain.as_bytes()), None);
        // 坏行
        assert_eq!(parse_narrative_line(b"not json"), None);
        assert_eq!(parse_narrative_line(b""), None);
    }

    #[test]
    fn parse_window_consumes_only_complete_lines() {
        let mut buf = Vec::new();
        buf.extend_from_slice(assistant_line("第一条", "a").as_bytes());
        buf.push(b'\n');
        buf.extend_from_slice(assistant_line("第二条", "b").as_bytes());
        buf.push(b'\n');
        // 残行：无结尾换行
        buf.extend_from_slice(br#"{"type":"assistant","uuid":"c""#);

        let (items, offset) = parse_window(&buf, 0, false);
        assert_eq!(items.len(), 2);
        assert_eq!(items[0].text, "第一条");
        assert_eq!(items[1].text, "第二条");
        // offset 只推进到最后一个完整行（第二个 \n）之后，残行不计入
        let second_newline = buf
            .iter()
            .enumerate()
            .filter(|(_, &b)| b == b'\n')
            .nth(1)
            .map(|(i, _)| i)
            .expect("two newlines");
        assert_eq!(offset, (second_newline + 1) as u64);
    }

    #[test]
    fn parse_window_skips_first_line_when_window_starts_mid_file() {
        let mut buf = Vec::new();
        buf.extend_from_slice(br#"partial_first_line"#);
        buf.push(b'\n');
        buf.extend_from_slice(assistant_line("完整行", "k").as_bytes());
        buf.push(b'\n');

        let (items, offset) = parse_window(&buf, 100, true);
        assert_eq!(items.len(), 1);
        assert_eq!(items[0].text, "完整行");
        assert_eq!(offset, 100 + buf.len() as u64);
    }

    #[test]
    fn parse_window_empty_when_no_complete_line() {
        let (items, offset) = parse_window(br#"{"type":"assistant""#, 0, false);
        assert!(items.is_empty());
        assert_eq!(offset, 0);
    }

    #[test]
    fn parse_narrative_line_accepts_agy_planner_response_and_skips_others() {
        let planner = r#"{"step_index":3,"source":"MODEL","type":"PLANNER_RESPONSE","status":"DONE","thinking":"internal","response":"准备执行单元测试"}"#;
        let n = parse_narrative_line(planner.as_bytes()).expect("should parse AGY planner response");
        assert_eq!(n.text, "准备执行单元测试");
        assert_eq!(n.uuid.as_deref(), Some("agy-step-3"));

        // 纯 thinking + tool_calls 无 response/content 时跳过
        let thinking_only = r#"{"step_index":1,"source":"MODEL","type":"PLANNER_RESPONSE","thinking":"only thinking","tool_calls":[{"name":"read_file"}]}"#;
        assert_eq!(parse_narrative_line(thinking_only.as_bytes()), None);

        // USER_INPUT 与 GENERIC 跳过
        let user_input = r#"{"step_index":0,"source":"USER_EXPLICIT","type":"USER_INPUT","content":"fix bug"}"#;
        assert_eq!(parse_narrative_line(user_input.as_bytes()), None);
        let generic = r#"{"step_index":2,"source":"MODEL","type":"GENERIC","content":"tool stdout"}"#;
        assert_eq!(parse_narrative_line(generic.as_bytes()), None);
    }
}
