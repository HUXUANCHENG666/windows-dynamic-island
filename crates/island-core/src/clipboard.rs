#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ClipboardEntry {
    pub id: u64,
    pub text: String,
    pub preview: String,
    pub char_count: usize,
    pub time_label: String,
}

/// Pure in-memory clipboard history (max 20 entries, never persisted or logged).
#[derive(Debug, Default, Clone)]
pub struct ClipboardHistoryStore {
    entries: Vec<ClipboardEntry>,
    next_id: u64,
    suppressed: Option<String>,
}

impl ClipboardHistoryStore {
    pub const MAX_ENTRIES: usize = 20;
    pub const MAX_TEXT_CHARS: usize = 8000;

    pub fn entries(&self) -> &[ClipboardEntry] {
        &self.entries
    }

    pub fn len(&self) -> usize {
        self.entries.len()
    }

    pub fn is_empty(&self) -> bool {
        self.entries.is_empty()
    }

    pub fn suppress_next(&mut self, text: impl Into<String>) {
        self.suppressed = Some(text.into());
    }

    pub fn record(&mut self, raw: &str, time_label: String) -> bool {
        let trimmed = raw.trim();
        if trimmed.is_empty() {
            return false;
        }
        if self.suppressed.as_deref() == Some(raw) {
            self.suppressed = None;
            return false;
        }
        self.suppressed = None;

        let char_count = raw.chars().count();
        if char_count > Self::MAX_TEXT_CHARS {
            return false;
        }

        if let Some(pos) = self.entries.iter().position(|e| e.text == raw) {
            let mut item = self.entries.remove(pos);
            item.time_label = time_label;
            self.entries.insert(0, item);
            return true;
        }

        let preview = collapse_preview(trimmed, 72);
        self.next_id += 1;
        self.entries.insert(
            0,
            ClipboardEntry {
                id: self.next_id,
                text: raw.to_string(),
                preview,
                char_count,
                time_label,
            },
        );
        if self.entries.len() > Self::MAX_ENTRIES {
            self.entries.truncate(Self::MAX_ENTRIES);
        }
        true
    }

    pub fn remove(&mut self, id: u64) -> bool {
        if let Some(pos) = self.entries.iter().position(|e| e.id == id) {
            self.entries.remove(pos);
            true
        } else {
            false
        }
    }

    pub fn clear(&mut self) {
        self.entries.clear();
    }
}

fn collapse_preview(s: &str, max_chars: usize) -> String {
    let mut out = String::with_capacity(s.len().min(max_chars * 3));
    let mut prev_ws = false;
    let mut count = 0;
    for ch in s.chars() {
        let is_ws = ch.is_whitespace();
        if is_ws {
            if !prev_ws && count < max_chars {
                out.push(' ');
                count += 1;
            }
            prev_ws = true;
        } else {
            if count >= max_chars {
                out.push('…');
                break;
            }
            out.push(ch);
            count += 1;
            prev_ws = false;
        }
    }
    out.trim().to_string()
}
