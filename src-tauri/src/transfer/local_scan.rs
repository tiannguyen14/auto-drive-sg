//! Quét file/thư mục trên máy để tải lên Drive, giữ nguyên cấu trúc thư mục.

use crate::db::NewFile;
use crate::error::{AppError, AppResult};
use std::path::Path;

/// File hệ thống không nên đưa lên Drive.
fn is_junk(name: &str) -> bool {
    name.starts_with('.')
        || matches!(
            name.to_ascii_lowercase().as_str(),
            "thumbs.db" | "desktop.ini" | "$recycle.bin" | "system volume information"
        )
}

fn mtime(meta: &std::fs::Metadata) -> Option<String> {
    let t = meta.modified().ok()?;
    Some(chrono::DateTime::<chrono::Utc>::from(t).to_rfc3339_opts(chrono::SecondsFormat::Millis, true))
}

/// Trả về danh sách file và số thư mục đã đi qua. `progress(files, folders)` gọi định kỳ.
pub fn scan(paths: &[String], progress: &dyn Fn(usize, usize)) -> AppResult<(Vec<NewFile>, usize)> {
    let mut files = Vec::new();
    let mut folders = 0usize;
    for p in paths {
        let path = Path::new(p);
        let top = path
            .file_name()
            .map(|n| n.to_string_lossy().into_owned())
            .ok_or_else(|| AppError::Msg(format!("Không tải lên cả ổ đĩa được: {p}. Chọn thư mục bên trong.")))?;
        let meta = std::fs::symlink_metadata(path)?;
        if meta.is_file() {
            push(&mut files, path, &top, &meta);
            continue;
        }
        if !meta.is_dir() {
            continue;
        }
        // Duyệt theo chiều sâu, giữ thứ tự tên để hàng chờ dễ theo dõi.
        let mut stack = vec![(path.to_path_buf(), top)];
        while let Some((dir, rel)) = stack.pop() {
            folders += 1;
            let mut entries: Vec<_> = std::fs::read_dir(&dir)?.filter_map(|e| e.ok()).collect();
            entries.sort_by_key(|e| e.file_name());
            let mut subdirs = Vec::new();
            for e in entries {
                let name = e.file_name().to_string_lossy().into_owned();
                if is_junk(&name) {
                    continue;
                }
                let Ok(m) = std::fs::symlink_metadata(e.path()) else { continue };
                let child_rel = format!("{rel}/{name}");
                if m.is_dir() {
                    subdirs.push((e.path(), child_rel));
                } else if m.is_file() {
                    push(&mut files, &e.path(), &child_rel, &m);
                }
            }
            stack.extend(subdirs.into_iter().rev());
            if folders % 20 == 0 {
                progress(files.len(), folders);
            }
        }
    }
    progress(files.len(), folders);
    Ok((files, folders))
}

fn push(files: &mut Vec<NewFile>, path: &Path, rel: &str, meta: &std::fs::Metadata) {
    files.push(NewFile {
        drive_id: String::new(),
        src: Some(path.to_string_lossy().into_owned()),
        name: rel.rsplit('/').next().unwrap_or(rel).to_string(),
        rel_path: rel.to_string(),
        size: meta.len() as i64,
        md5: None,
        modified_time: mtime(meta),
    });
}
