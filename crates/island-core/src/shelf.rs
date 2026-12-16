#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ShelfItem {
    pub full_path: String,
    pub name: String,
    pub size_bytes: u64,
    pub is_dir: bool,
}

/// Pure in-memory file shelf store (max 24 items, case-insensitive path deduplication).
#[derive(Debug, Default, Clone)]
pub struct ShelfStore {
    items: Vec<ShelfItem>,
}

impl ShelfStore {
    pub const MAX_ITEMS: usize = 24;

    pub fn items(&self) -> &[ShelfItem] {
        &self.items
    }

    pub fn len(&self) -> usize {
        self.items.len()
    }

    pub fn is_empty(&self) -> bool {
        self.items.is_empty()
    }

    pub fn add_range(&mut self, incoming: impl IntoIterator<Item = ShelfItem>) -> usize {
        let mut added = 0;
        for item in incoming {
            if item.full_path.trim().is_empty() {
                continue;
            }
            if let Some(pos) = self
                .items
                .iter()
                .position(|x| x.full_path.eq_ignore_ascii_case(&item.full_path))
            {
                self.items.remove(pos);
                self.items.insert(0, item);
                continue;
            }
            self.items.insert(0, item);
            added += 1;
            if self.items.len() > Self::MAX_ITEMS {
                self.items.truncate(Self::MAX_ITEMS);
            }
        }
        added
    }

    pub fn remove(&mut self, full_path: &str) -> bool {
        if let Some(pos) = self
            .items
            .iter()
            .position(|x| x.full_path.eq_ignore_ascii_case(full_path))
        {
            self.items.remove(pos);
            true
        } else {
            false
        }
    }

    pub fn clear(&mut self) {
        self.items.clear();
    }

    pub fn format_size(bytes: u64, is_dir: bool) -> String {
        if is_dir {
            return "文件夹".to_string();
        }
        if bytes < 1024 {
            return format!("{bytes} B");
        }
        let kb = bytes as f64 / 1024.0;
        if kb < 1024.0 {
            return format!("{kb:.1} KB");
        }
        let mb = kb / 1024.0;
        if mb < 1024.0 {
            return format!("{mb:.1} MB");
        }
        format!("{:.2} GB", mb / 1024.0)
    }
}
