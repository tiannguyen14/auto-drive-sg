//! Phần dùng chung cho job có nơi đến là Drive (tải lên, sao chép):
//! tạo cây thư mục ở nơi đến và xử lý khi đã có file trùng tên.

use super::downloader::{Failure, Live};
use super::TransferManager;
use crate::drive::walker::{sanitize, with_suffix};
use crate::settings::{ConflictPolicy, Settings};
use std::sync::Arc;
use tokio_util::sync::CancellationToken;

pub struct XCtx<'a> {
    pub tm: &'a Arc<TransferManager>,
    pub email: &'a str,
    /// Id folder đích trên Drive.
    pub dest_root: &'a str,
    pub settings: &'a Settings,
    pub cancel: &'a CancellationToken,
    pub live: &'a Arc<Live>,
}

/// Làm gì với file ở nơi đến.
pub enum Target {
    /// Đã có file giống: bỏ qua.
    Skip,
    /// Tạo file mới với tên này.
    New(String),
    /// Ghi đè file có sẵn (id).
    Replace(String),
}

/// "a/b/c.mp4" → ("a/b", "c.mp4").
pub fn split_rel(rel: &str) -> (&str, &str) {
    match rel.rfind('/') {
        Some(i) => (&rel[..i], &rel[i + 1..]),
        None => ("", rel),
    }
}

/// Tên đặt trên Drive: giữ tên gốc, trừ khi lúc quét đã phải đổi để tránh trùng.
pub fn drive_name(rel_last: &str, original: &str) -> String {
    if rel_last == sanitize(original) {
        original.to_string()
    } else {
        rel_last.to_string()
    }
}

impl XCtx<'_> {
    /// Id folder trên Drive ứng với đường dẫn tương đối `dir` (tạo nếu chưa có).
    /// Thư mục cùng tên đã có ở nơi đến thì dùng luôn (gộp vào), không tạo trùng.
    pub async fn ensure_dir(&self, job_id: i64, dir: &str) -> Result<String, Failure> {
        if dir.is_empty() {
            return Ok(self.dest_root.to_string());
        }
        if let Some(id) = self.tm.db.folder_id(job_id, dir)? {
            return Ok(id);
        }
        // Một lúc chỉ một luồng tạo thư mục, tránh hai file cùng thư mục tạo ra hai folder trùng.
        let _g = self.tm.dir_lock.lock().await;
        let mut parent = self.dest_root.to_string();
        let mut acc = String::new();
        for part in dir.split('/') {
            acc = if acc.is_empty() { part.to_string() } else { format!("{acc}/{part}") };
            if let Some(id) = self.tm.db.folder_id(job_id, &acc)? {
                parent = id;
                continue;
            }
            let existing = self.tm.drive.find_children_named(self.email, &parent, part).await?;
            let id = match existing.into_iter().find(|f| f.is_folder()) {
                Some(f) => f.id,
                None => self.tm.drive.create_folder(self.email, &parent, part).await?.id,
            };
            self.tm.db.save_folder_id(job_id, &acc, &id)?;
            parent = id;
        }
        Ok(parent)
    }

    /// Quyết định theo Cài đặt → "Khi file đã có".
    pub async fn resolve_target(&self, parent: &str, name: &str, size: u64) -> Result<Target, Failure> {
        let existing: Vec<_> = self
            .tm
            .drive
            .find_children_named(self.email, parent, name)
            .await?
            .into_iter()
            .filter(|f| !f.is_folder())
            .collect();
        if existing.is_empty() {
            return Ok(Target::New(name.to_string()));
        }
        match self.settings.conflict {
            ConflictPolicy::SkipSame if existing.iter().any(|f| f.size_u64() == size) => Ok(Target::Skip),
            ConflictPolicy::Overwrite => Ok(Target::Replace(existing[0].id.clone())),
            _ => {
                for n in 1..1000 {
                    let candidate = with_suffix(name, n);
                    if self.tm.drive.find_children_named(self.email, parent, &candidate).await?.is_empty() {
                        return Ok(Target::New(candidate));
                    }
                }
                Err(Failure::Error("Có quá nhiều file trùng tên ở nơi đến".into()))
            }
        }
    }
}
