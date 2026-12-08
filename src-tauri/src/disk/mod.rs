//! Ổ đĩa và thư mục trên máy: liệt kê ổ, duyệt thư mục, kiểm tra dung lượng / định dạng.

use crate::error::{msg, AppResult};
use serde::Serialize;
use std::path::{Path, PathBuf};
use sysinfo::Disks;

/// File lớn nhất FAT32 chứa được: 4 GiB - 1 byte.
pub const FAT32_MAX: u64 = 4 * 1024 * 1024 * 1024 - 1;

#[derive(Debug, Clone, Serialize)]
pub struct Volume {
    pub name: String,
    pub mount_point: String,
    pub file_system: String,
    pub total: u64,
    pub available: u64,
    pub removable: bool,
}

pub fn list_volumes() -> Vec<Volume> {
    let disks = Disks::new_with_refreshed_list();
    let mut out: Vec<Volume> = disks
        .list()
        .iter()
        .filter_map(|d| {
            let mount = d.mount_point().to_string_lossy().to_string();
            // macOS: bỏ các volume hệ thống ẩn (Preboot, VM, Data...).
            if cfg!(target_os = "macos") && mount.starts_with("/System/Volumes") {
                return None;
            }
            let name = d.name().to_string_lossy().to_string();
            Some(Volume {
                name: if name.is_empty() { mount.clone() } else { name },
                mount_point: mount,
                file_system: d.file_system().to_string_lossy().to_string(),
                total: d.total_space(),
                available: d.available_space(),
                removable: d.is_removable(),
            })
        })
        .collect();
    out.sort_by(|a, b| a.removable.cmp(&b.removable).then(a.mount_point.cmp(&b.mount_point)));
    out.dedup_by(|a, b| a.mount_point == b.mount_point);
    out
}

/// Ổ chứa đường dẫn (mount point dài nhất là tiền tố của path).
pub fn volume_for(path: &Path) -> Option<Volume> {
    let p = path.to_string_lossy().to_lowercase();
    list_volumes()
        .into_iter()
        .filter(|v| p.starts_with(&v.mount_point.to_lowercase()))
        .max_by_key(|v| v.mount_point.len())
}

pub fn is_fat32(fs: &str) -> bool {
    matches!(fs.to_ascii_lowercase().as_str(), "msdos" | "vfat" | "fat32" | "fat" | "fat16")
}

/// Hệ thống file cho phép file thưa (sparse): ghi song song nhiều đoạn vào một file
/// mà không bị hệ điều hành điền số 0 phía trước. NTFS/exFAT thì không, nên dùng 1 kết nối/file.
pub fn supports_sparse(fs: &str) -> bool {
    matches!(
        fs.to_ascii_lowercase().as_str(),
        "apfs" | "hfs" | "ext4" | "ext3" | "xfs" | "btrfs" | "zfs"
    )
}

#[derive(Debug, Clone, Serialize)]
pub struct DirEntry {
    pub name: String,
    pub path: String,
    pub is_dir: bool,
    pub size: u64,
    pub modified: Option<i64>,
}

pub fn list_dir(path: &str) -> AppResult<Vec<DirEntry>> {
    let mut out = Vec::new();
    for e in std::fs::read_dir(path)? {
        let Ok(e) = e else { continue };
        let name = e.file_name().to_string_lossy().to_string();
        if name.starts_with('.') || name.starts_with('$') || name.ends_with(".part") {
            continue;
        }
        let Ok(meta) = e.metadata() else { continue };
        out.push(DirEntry {
            path: e.path().to_string_lossy().to_string(),
            is_dir: meta.is_dir(),
            size: if meta.is_dir() { 0 } else { meta.len() },
            modified: meta
                .modified()
                .ok()
                .and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok())
                .map(|d| d.as_secs() as i64),
            name,
        });
    }
    out.sort_by(|a, b| b.is_dir.cmp(&a.is_dir).then(a.name.to_lowercase().cmp(&b.name.to_lowercase())));
    Ok(out)
}

pub fn create_dir(parent: &str, name: &str) -> AppResult<String> {
    let clean = crate::drive::walker::sanitize(name);
    let p: PathBuf = Path::new(parent).join(clean);
    if p.exists() {
        return msg("Thư mục đã tồn tại");
    }
    std::fs::create_dir(&p)?;
    Ok(p.to_string_lossy().to_string())
}

pub fn fmt_bytes(b: u64) -> String {
    const U: [&str; 5] = ["B", "KB", "MB", "GB", "TB"];
    let mut v = b as f64;
    let mut i = 0;
    while v >= 1024.0 && i < U.len() - 1 {
        v /= 1024.0;
        i += 1;
    }
    format!("{v:.1} {}", U[i])
}
