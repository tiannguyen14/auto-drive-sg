use crate::db::Db;
use serde::{Deserialize, Serialize};

/// Xử lý khi file đích đã tồn tại.
#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum ConflictPolicy {
    /// Bỏ qua nếu cùng dung lượng, khác thì đổi tên.
    SkipSame,
    /// Luôn đổi tên: "file (1).mp4".
    Rename,
    /// Ghi đè.
    Overwrite,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(default)]
pub struct Settings {
    /// Số file tải cùng lúc.
    pub max_parallel_files: usize,
    /// Số kết nối cho mỗi file lớn.
    pub connections_per_file: usize,
    /// So md5 với Drive sau khi tải xong.
    pub verify_md5: bool,
    pub conflict: ConflictPolicy,
    /// Giữ máy không ngủ khi đang tải.
    pub keep_awake: bool,
}

impl Default for Settings {
    fn default() -> Self {
        Settings {
            max_parallel_files: 3,
            connections_per_file: 4,
            verify_md5: true,
            conflict: ConflictPolicy::SkipSame,
            keep_awake: true,
        }
    }
}

impl Settings {
    pub fn load(db: &Db) -> Settings {
        db.get_setting("settings")
            .ok()
            .flatten()
            .and_then(|s| serde_json::from_str::<Settings>(&s).ok())
            .unwrap_or_default()
            .clamped()
    }

    pub fn save(&self, db: &Db) -> rusqlite::Result<()> {
        db.set_setting("settings", &serde_json::to_string(&self.clone().clamped()).unwrap())
    }

    fn clamped(mut self) -> Self {
        self.max_parallel_files = self.max_parallel_files.clamp(1, 10);
        self.connections_per_file = self.connections_per_file.clamp(1, 8);
        self
    }
}
