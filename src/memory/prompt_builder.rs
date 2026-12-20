//! KV-cache-friendly prompt assembly for Ollama.
//!
//! Static system prompt + `core_memory.yaml` remain untouched at the top of the
//! conversation so Ollama's prefix KV cache hits across turns. Retrieved dynamic
//! memories are injected in a `<relevant_memory>` block immediately before the
//! latest user message.

use crate::memory::store::{CoreMemory, MemoryRecord, CORE_MEMORY_MAX_TOKENS};
use serde_json::{json, Value};

#[derive(Clone, Debug, PartialEq, Eq)]
#[allow(dead_code)]
pub struct ChatMessage {
    pub role: String,
    pub content: String,
}

#[derive(Clone, Debug, PartialEq, Eq)]
#[allow(dead_code)]
pub struct BuiltPrompt {
    pub system: String,
    pub user: String,
    pub messages: Vec<Value>,
}

/// Renders the static system prompt + `core_memory.yaml` prefix (untouched across turns).
pub fn build_system_prompt(static_system: &str, core: &CoreMemory) -> String {
    let base = static_system.trim_end();
    let core_block = core.render_compact(CORE_MEMORY_MAX_TOKENS);
    if core_block.is_empty() {
        base.to_string()
    } else if base.is_empty() {
        format!("<core_memory>\n{core_block}\n</core_memory>")
    } else {
        format!("{base}\n\n<core_memory>\n{core_block}\n</core_memory>")
    }
}

/// Formats retrieved memories into a `<relevant_memory>` block, or `None` if empty.
pub fn format_relevant_memory(memories: &[MemoryRecord]) -> Option<String> {
    if memories.is_empty() {
        return None;
    }
    let lines: Vec<String> = memories
        .iter()
        .map(|m| {
            let sig = m.error_signature.trim();
            if sig.is_empty() {
                format!("- [{}] {}", m.kind.as_str(), m.content.trim())
            } else {
                format!("- [{}] ({}) {}", m.kind.as_str(), sig, m.content.trim())
            }
        })
        .collect();
    Some(format!(
        "<relevant_memory>\n{}\n</relevant_memory>",
        lines.join("\n")
    ))
}

/// Injects `<relevant_memory>` immediately before `latest_user_message`.
#[allow(dead_code)]
pub fn build_user_message(memories: &[MemoryRecord], latest_user_message: &str) -> String {
    match format_relevant_memory(memories) {
        Some(block) => format!("{block}\n\n{latest_user_message}"),
        None => latest_user_message.to_string(),
    }
}

/// Builds the full Ollama prompt (`system`, `user`, and `messages` array) while
/// preserving the static prefix and placing `<relevant_memory>` right before the latest turn.
#[allow(dead_code)]
pub fn build_prompt(
    static_system: &str,
    core: &CoreMemory,
    history: &[ChatMessage],
    memories: &[MemoryRecord],
    latest_user_message: &str,
) -> BuiltPrompt {
    let system = build_system_prompt(static_system, core);
    let user = build_user_message(memories, latest_user_message);

    let mut messages = Vec::with_capacity(history.len() + 2);
    messages.push(json!({ "role": "system", "content": system }));
    for msg in history {
        messages.push(json!({ "role": msg.role, "content": msg.content }));
    }
    messages.push(json!({ "role": "user", "content": user }));

    BuiltPrompt {
        system,
        user,
        messages,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::memory::store::{MemoryKind, MemoryStatus};

    fn sample_memory(id: i64, kind: MemoryKind, content: &str, sig: &str) -> MemoryRecord {
        MemoryRecord {
            id,
            kind,
            content: content.into(),
            error_signature: sig.into(),
            status: MemoryStatus::Active,
            success_count: 1,
            last_used_at: None,
            created_at: 0,
        }
    }

    #[test]
    fn preserves_static_system_prefix_and_injects_before_latest_user_msg() {
        let mut core = CoreMemory::default();
        core.user_profile.name = "Abhay".into();

        let hist = vec![
            ChatMessage { role: "user".into(), content: "hi".into() },
            ChatMessage { role: "assistant".into(), content: "hello".into() },
        ];
        let mems_t1 = vec![sample_memory(1, MemoryKind::Fix, "Use cargo check", "E0433")];
        let p1 = build_prompt("SYSTEM PROMPT", &core, &hist, &mems_t1, "cargo build failed");

        let mems_t2 = vec![sample_memory(2, MemoryKind::Fact, "Uses Windows 11", "")];
        let p2 = build_prompt("SYSTEM PROMPT", &core, &hist, &mems_t2, "where is python?");

        // KV cache invariant: system + history stay byte-for-byte identical across turns.
        assert_eq!(p1.system, p2.system);
        assert!(p1.system.starts_with("SYSTEM PROMPT\n\n<core_memory>"));
        assert!(p1.system.contains("user_name: Abhay"));
        assert_eq!(p1.messages[0], p2.messages[0]);
        assert_eq!(p1.messages[1], p2.messages[1]);
        assert_eq!(p1.messages[2], p2.messages[2]);

        // Relevant memory sits immediately before the latest user message.
        let latest = p1.messages.last().unwrap()["content"].as_str().unwrap();
        assert!(latest.starts_with("<relevant_memory>\n- [fix] (E0433) Use cargo check\n</relevant_memory>\n\ncargo build failed"));
    }
}
