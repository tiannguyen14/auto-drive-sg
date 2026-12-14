//! Duyệt đệ quy các mục được chọn trên Drive → danh sách file kèm đường dẫn tương đối,
//! giữ nguyên cấu trúc thư mục khi ghi ra ổ cứng.

use super::client::{Drive, DriveFile, FOLDER_MIME};
use crate::db::NewFile;
use crate::error::AppResult;
use std::collections::{HashMap, HashSet, VecDeque};

pub struct ScanResult {
    pub files: Vec<NewFile>,
    /// Google Docs/Sheets... bị bỏ qua vì không có file gốc.
    pub skipped: Vec<String>,
}

/// Dò tiến độ quét để hiện lên giao diện.
pub trait ScanProgress: Send + Sync {
    fn on_progress(&self, files: usize, folders: usize);
}

/// Giữ tên duy nhất trong cùng một thư mục (Drive cho phép trùng tên, ổ cứng thì không).
#[derive(Default)]
struct NameBook(HashMap<String, HashSet<String>>);

impl NameBook {
    fn unique(&mut self, dir: &str, name: &str) -> String {
        let used = self.0.entry(dir.to_string()).or_default();
        let mut candidate = name.to_string();
        let mut n = 1;
        // So sánh không phân biệt hoa thường vì APFS/NTFS mặc định như vậy.
        while used.contains(&candidate.to_lowercase()) {
            candidate = with_suffix(name, n);
            n += 1;
        }
        used.insert(candidate.to_lowercase());
        candidate
    }
}

pub fn with_suffix(name: &str, n: u32) -> String {
    match name.rfind('.') {
        Some(i) if i > 0 => format!("{} ({n}){}", &name[..i], &name[i..]),
        _ => format!("{name} ({n})"),
    }
}

/// Tên file hợp lệ trên cả Windows và macOS.
pub fn sanitize(name: &str) -> String {
    let mut s: String = name
        .chars()
        .map(|c| match c {
            '<' | '>' | ':' | '"' | '/' | '\\' | '|' | '?' | '*' => '_',
            c if c.is_control() => '_',
            c => c,
        })
        .collect();
    while s.ends_with('.') || s.ends_with(' ') {
        s.pop();
    }
    let s = s.trim_start().to_string();
    let mut s = if s.is_empty() { "_".to_string() } else { s };
    let stem = s.split('.').next().unwrap_or("").to_ascii_uppercase();
    let reserved = matches!(stem.as_str(), "CON" | "PRN" | "AUX" | "NUL")
        || (stem.len() == 4
            && (stem.starts_with("COM") || stem.starts_with("LPT"))
            && stem.as_bytes()[3].is_ascii_digit());
    if reserved {
        s = format!("_{s}");
    }
    // Giới hạn ~200 byte để còn chỗ cho đường dẫn và đuôi .part.
    if s.len() > 200 {
        let ext = s.rfind('.').map(|i| s[i..].to_string()).filter(|e| e.len() <= 16).unwrap_or_default();
        let mut cut = 200 - ext.len();
        while !s.is_char_boundary(cut) {
            cut -= 1;
        }
        s = format!("{}{}", &s[..cut], ext);
    }
    s
}

fn join(dir: &str, name: &str) -> String {
    if dir.is_empty() {
        name.to_string()
    } else {
        format!("{dir}/{name}")
    }
}

pub async fn scan(
    drive: &Drive,
    email: &str,
    ids: &[String],
    progress: &dyn ScanProgress,
    // Sao chép Drive→Drive thì Google Docs/Sheets sao chép được, không phải bỏ qua.
    include_native: bool,
) -> AppResult<ScanResult> {
    let mut files = Vec::new();
    let mut skipped = Vec::new();
    let mut names = NameBook::default();
    let mut visited = HashSet::new();
    // (folder_id, đường dẫn tương đối của folder)
    let mut queue: VecDeque<(String, String)> = VecDeque::new();
    let mut folders = 0usize;

    let mut push_item = |f: DriveFile,
                         dir: &str,
                         files: &mut Vec<NewFile>,
                         skipped: &mut Vec<String>,
                         queue: &mut VecDeque<(String, String)>| {
        if f.is_folder() {
            let name = names.unique(dir, &sanitize(&f.name));
            queue.push_back((f.id, join(dir, &name)));
        } else if f.is_google_native() && !include_native {
            skipped.push(join(dir, &f.name));
        } else {
            let name = names.unique(dir, &sanitize(&f.name));
            files.push(NewFile {
                src: None,
                drive_id: f.id.clone(),
                size: f.size_u64() as i64,
                md5: f.md5_checksum.clone(),
                modified_time: f.modified_time.clone(),
                rel_path: join(dir, &name),
                name: f.name,
            });
        }
    };

    for id in ids {
        let mut f = drive.get_file(email, id).await?;
        f = resolve_shortcut(drive, email, f).await?;
        push_item(f, "", &mut files, &mut skipped, &mut queue);
    }

    while let Some((folder_id, dir)) = queue.pop_front() {
        if !visited.insert(folder_id.clone()) {
            continue;
        }
        folders += 1;
        for child in drive.list_children(email, &folder_id).await? {
            let shortcut = child.shortcut_details.clone();
            let child = match shortcut {
                // Shortcut tới folder: theo vào trong. Shortcut tới file: lấy file thật.
                Some(s) if s.target_mime_type.as_deref() == Some(FOLDER_MIME) => DriveFile {
                    id: s.target_id.clone(),
                    mime_type: FOLDER_MIME.into(),
                    ..child
                },
                Some(_) => match resolve_shortcut(drive, email, child.clone()).await {
                    Ok(f) => DriveFile { name: child.name.clone(), ..f },
                    Err(_) => {
                        skipped.push(join(&dir, &child.name));
                        continue;
                    }
                },
                None => child,
            };
            push_item(child, &dir, &mut files, &mut skipped, &mut queue);
        }
        progress.on_progress(files.len(), folders);
    }

    Ok(ScanResult { files, skipped })
}

async fn resolve_shortcut(drive: &Drive, email: &str, f: DriveFile) -> AppResult<DriveFile> {
    match &f.shortcut_details {
        Some(s) => drive.get_file(email, &s.target_id).await,
        None => Ok(f),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sanitizes_names() {
        assert_eq!(sanitize("a:b/c?.mp4"), "a_b_c_.mp4");
        assert_eq!(sanitize("CON.txt"), "_CON.txt");
        assert_eq!(sanitize("clip. "), "clip");
        assert_eq!(sanitize(""), "_");
    }

    #[test]
    fn dedupes_case_insensitive() {
        let mut b = NameBook::default();
        assert_eq!(b.unique("", "A.mp4"), "A.mp4");
        assert_eq!(b.unique("", "a.mp4"), "a (1).mp4");
        assert_eq!(b.unique("x", "a.mp4"), "a.mp4");
    }
}
