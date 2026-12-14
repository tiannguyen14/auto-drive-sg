//! Tải một file: chia đoạn, ghi vào `<tên>.part`, chạy tiếp khi đứt, kiểm tra md5, đổi tên.

use crate::db::{ChunkRow, Db, FileRow};
use crate::disk;
use crate::drive::client::{backoff, DriveErr};
use crate::drive::walker::with_suffix;
use crate::drive::Drive;
use crate::settings::{ConflictPolicy, Settings};
use futures_util::StreamExt;
use std::io::{Read, SeekFrom};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicI64, AtomicU64, Ordering};
use std::sync::Arc;
use std::time::Duration;
use tokio::io::{AsyncSeekExt, AsyncWriteExt};
use tokio_util::sync::CancellationToken;

/// File dưới ngưỡng này tải bằng 1 kết nối.
const MIN_SEGMENT: u64 = 32 * 1024 * 1024;
/// Gom dữ liệu trong RAM rồi mới ghi xuống ổ, đỡ tốn lời gọi hệ thống.
const WRITE_BUF: usize = 4 * 1024 * 1024;
/// Không nhận được byte nào trong khoảng này thì coi như kết nối treo.
const STALL_TIMEOUT: Duration = Duration::from_secs(60);
/// Số lần lỗi liên tiếp (không có tiến triển) trước khi bỏ cuộc.
const MAX_RETRIES: u32 = 8;

pub enum Outcome {
    Done,
    Skipped,
}

pub enum Failure {
    Canceled,
    Error(String),
}

impl<E: std::fmt::Display> From<E> for Failure {
    fn from(e: E) -> Self {
        Failure::Error(io_msg(&e.to_string()))
    }
}

fn io_msg(m: &str) -> String {
    let l = m.to_lowercase();
    if l.contains("no space") || l.contains("not enough space") || l.contains("disk full") {
        "Ổ đích đã đầy".into()
    } else if l.contains("no such file") || l.contains("cannot find the path") || l.contains("device not configured") {
        format!("Không ghi được vào ổ đích (ổ đã bị rút?): {m}")
    } else {
        m.to_string()
    }
}

/// Bộ đếm chia sẻ với vòng báo tiến độ.
pub struct Live {
    /// Byte đã xong của file này (cho thanh tiến độ).
    pub received: AtomicU64,
    /// Bộ đếm byte đã truyền của cả job, chỉ tăng. Tốc độ tính từ đây nên không tụt về 0 khi chuyển file.
    pub job_bytes: Arc<AtomicU64>,
    /// Byte đã ghi xuống ổ theo từng đoạn (để lưu vào DB, chạy tiếp được).
    pub chunk_done: std::sync::Mutex<Vec<(i64, Arc<AtomicI64>)>>,
    pub phase: std::sync::Mutex<&'static str>,
}

impl Live {
    pub fn new(job_bytes: Arc<AtomicU64>) -> Self {
        Live {
            received: AtomicU64::new(0),
            job_bytes,
            chunk_done: Default::default(),
            phase: std::sync::Mutex::new("downloading"),
        }
    }
    /// Ghi nhận n byte vừa truyền.
    pub fn add(&self, n: u64) {
        self.received.fetch_add(n, Ordering::Relaxed);
        self.job_bytes.fetch_add(n, Ordering::Relaxed);
    }
    pub fn chunk_snapshot(&self) -> Vec<(i64, i64)> {
        self.chunk_done.lock().unwrap().iter().map(|(i, d)| (*i, d.load(Ordering::Relaxed))).collect()
    }
}

pub struct Ctx<'a> {
    pub db: &'a Db,
    pub drive: &'a Drive,
    pub email: &'a str,
    pub dest_root: &'a str,
    pub settings: &'a Settings,
    pub cancel: &'a CancellationToken,
    pub live: &'a Arc<Live>,
}

fn target_path(dest_root: &str, rel: &str) -> PathBuf {
    let mut p = PathBuf::from(dest_root);
    for part in rel.split('/') {
        p.push(part);
    }
    p
}

fn part_path(p: &Path) -> PathBuf {
    let mut s = p.as_os_str().to_owned();
    s.push(".part");
    PathBuf::from(s)
}

/// Chọn đường dẫn cuối theo chính sách trùng tên. None = bỏ qua.
fn resolve_conflict(path: PathBuf, size: u64, policy: ConflictPolicy) -> Option<PathBuf> {
    let Ok(meta) = std::fs::metadata(&path) else { return Some(path) };
    match policy {
        ConflictPolicy::Overwrite => Some(path),
        ConflictPolicy::SkipSame if meta.len() == size => None,
        _ => {
            let name = path.file_name().unwrap().to_string_lossy().to_string();
            let dir = path.parent().unwrap().to_path_buf();
            (1..).map(|n| dir.join(with_suffix(&name, n))).find(|p| !p.exists())
        }
    }
}

fn plan_chunks(size: u64, connections: usize) -> Vec<ChunkRow> {
    let n = if connections <= 1 { 1 } else { ((size / MIN_SEGMENT).max(1) as usize).min(connections) };
    let seg = size.div_ceil(n as u64);
    (0..n)
        .map(|i| {
            let start = i as u64 * seg;
            let end = ((i as u64 + 1) * seg).min(size) - 1;
            ChunkRow { idx: i as i64, start: start as i64, end_incl: end as i64, done: 0 }
        })
        .collect()
}

pub async fn download(ctx: Ctx<'_>, f: &FileRow) -> Result<Outcome, Failure> {
    let size = f.size.max(0) as u64;
    let wanted = target_path(ctx.dest_root, &f.rel_path);
    if let Some(dir) = wanted.parent() {
        tokio::fs::create_dir_all(dir).await?;
    }
    let Some(final_path) = resolve_conflict(wanted, size, ctx.settings.conflict) else {
        return Ok(Outcome::Skipped);
    };
    let part = part_path(&final_path);

    if size == 0 {
        tokio::fs::File::create(&part).await?;
        return finish(&ctx, f, &part, &final_path).await;
    }

    // Kế hoạch chia đoạn: dùng lại từ DB nếu file .part còn đó, không thì lập mới.
    let mut chunks = ctx.db.chunks(f.id)?;
    let part_ok = tokio::fs::metadata(&part).await.map(|m| m.len() == size).unwrap_or(false);
    if chunks.is_empty() || !part_ok {
        let fs = disk::volume_for(&final_path).map(|v| v.file_system).unwrap_or_default();
        let conns = if disk::supports_sparse(&fs) { ctx.settings.connections_per_file } else { 1 };
        chunks = plan_chunks(size, conns);
        let file = tokio::fs::File::create(&part).await?;
        file.set_len(size).await?;
        ctx.db.replace_chunks(f.id, &chunks)?;
    }

    let already: u64 = chunks.iter().map(|c| c.done as u64).sum();
    ctx.live.received.store(already, Ordering::Relaxed);
    {
        let mut cd = ctx.live.chunk_done.lock().unwrap();
        *cd = chunks.iter().map(|c| (c.idx, Arc::new(AtomicI64::new(c.done)))).collect();
    }

    let counters = ctx.live.chunk_done.lock().unwrap().clone();
    let mut tasks = Vec::new();
    for (c, (_, done)) in chunks.iter().zip(counters) {
        if c.done > c.end_incl - c.start {
            continue; // đoạn đã xong
        }
        let drive = ctx.drive.clone();
        let email = ctx.email.to_string();
        let file_id = f.drive_id.clone();
        let part = part.clone();
        let cancel = ctx.cancel.clone();
        let live = ctx.live.clone();
        let c = c.clone();
        tasks.push(tokio::spawn(async move {
            fetch_segment(&drive, &email, &file_id, &part, &c, &done, &live, &cancel).await
        }));
    }

    let mut first_err: Option<Failure> = None;
    for t in tasks {
        let r = t.await.unwrap_or_else(|e| Err(Failure::Error(format!("Lỗi luồng tải: {e}"))));
        match r {
            Err(Failure::Error(m)) => {
                // Một đoạn hỏng thì dừng các đoạn còn lại; giữ lỗi thật, không giữ "đã hủy".
                ctx.cancel.cancel();
                if !matches!(first_err, Some(Failure::Error(_))) {
                    first_err = Some(Failure::Error(m));
                }
            }
            Err(Failure::Canceled) if first_err.is_none() => first_err = Some(Failure::Canceled),
            _ => {}
        }
    }
    ctx.db.save_chunk_progress(f.id, &ctx.live.chunk_snapshot())?;
    if let Some(e) = first_err {
        return Err(e);
    }
    if ctx.cancel.is_cancelled() {
        return Err(Failure::Canceled);
    }

    // Kiểm tra md5 với Drive.
    if ctx.settings.verify_md5 {
        if let Some(expected) = f.md5.clone() {
            *ctx.live.phase.lock().unwrap() = "verifying";
            ctx.db.set_file_status(f.id, "verifying", None)?;
            let p = part.clone();
            let cancel = ctx.cancel.clone();
            let got = tokio::task::spawn_blocking(move || md5_file(&p, &cancel))
                .await
                .map_err(|e| Failure::Error(e.to_string()))??;
            if ctx.cancel.is_cancelled() {
                return Err(Failure::Canceled);
            }
            if !got.eq_ignore_ascii_case(&expected) {
                let _ = tokio::fs::remove_file(&part).await;
                ctx.db.clear_chunks(f.id)?;
                return Err(Failure::Error("Sai md5 so với Drive, file đã bị xóa để tải lại".into()));
            }
        }
    }

    finish(&ctx, f, &part, &final_path).await
}

async fn finish(ctx: &Ctx<'_>, f: &FileRow, part: &Path, final_path: &Path) -> Result<Outcome, Failure> {
    tokio::fs::rename(part, final_path).await?;
    if let Some(t) = f.modified_time.as_deref().and_then(|s| chrono::DateTime::parse_from_rfc3339(s).ok()) {
        // Giữ ngày sửa đổi giống trên Drive.
        let when = std::time::SystemTime::from(t);
        if let Ok(file) = std::fs::OpenOptions::new().write(true).open(final_path) {
            let _ = file.set_modified(when);
        }
    }
    ctx.db.clear_chunks(f.id)?;
    Ok(Outcome::Done)
}

#[allow(clippy::too_many_arguments)]
async fn fetch_segment(
    drive: &Drive,
    email: &str,
    file_id: &str,
    part: &Path,
    c: &ChunkRow,
    done: &AtomicI64,
    live: &Live,
    cancel: &CancellationToken,
) -> Result<(), Failure> {
    let len = (c.end_incl - c.start + 1) as u64;
    let mut file = tokio::fs::OpenOptions::new().write(true).open(part).await?;
    let mut fails = 0u32;

    loop {
        let flushed = done.load(Ordering::Relaxed) as u64;
        if flushed >= len {
            return Ok(());
        }
        if cancel.is_cancelled() {
            return Err(Failure::Canceled);
        }
        let start = c.start as u64 + flushed;
        let resp = tokio::select! {
            _ = cancel.cancelled() => return Err(Failure::Canceled),
            r = drive.open_range(email, file_id, start, c.end_incl as u64) => r,
        };
        let resp = match resp {
            Ok(r) => r,
            Err(e) => {
                fails += 1;
                retry_or_fail(drive, email, e, fails, cancel).await?;
                continue;
            }
        };

        file.seek(SeekFrom::Start(start)).await?;
        let mut stream = resp.bytes_stream();
        let mut buf: Vec<u8> = Vec::with_capacity(WRITE_BUF);
        let mut pos = flushed;
        let mut stream_err: Option<DriveErr> = None;

        loop {
            let next = tokio::select! {
                _ = cancel.cancelled() => None,
                n = tokio::time::timeout(STALL_TIMEOUT, stream.next()) => Some(n),
            };
            match next {
                None => break, // hủy: vẫn ghi phần đã nhận
                Some(Err(_)) => {
                    stream_err = Some(DriveErr::Retryable("Kết nối bị treo".into()));
                    break;
                }
                Some(Ok(None)) => break,
                Some(Ok(Some(Err(e)))) => {
                    stream_err = Some(DriveErr::Retryable(format!("Đứt kết nối: {e}")));
                    break;
                }
                Some(Ok(Some(Ok(bytes)))) => {
                    // Không ghi quá giới hạn đoạn.
                    let room = (len - pos - buf.len() as u64) as usize;
                    let take = bytes.len().min(room);
                    buf.extend_from_slice(&bytes[..take]);
                    live.add(take as u64);
                    if buf.len() >= WRITE_BUF {
                        file.write_all(&buf).await?;
                        pos += buf.len() as u64;
                        done.store(pos as i64, Ordering::Relaxed);
                        buf.clear();
                        fails = 0;
                    }
                    if pos + buf.len() as u64 >= len {
                        break;
                    }
                }
            }
        }
        if !buf.is_empty() {
            file.write_all(&buf).await?;
            pos += buf.len() as u64;
            done.store(pos as i64, Ordering::Relaxed);
        }
        file.flush().await?;

        if cancel.is_cancelled() {
            return Err(Failure::Canceled);
        }
        if pos >= len {
            file.sync_data().await?;
            return Ok(());
        }
        // Luồng kết thúc sớm: thử lại từ chỗ đã ghi.
        fails += 1;
        let e = stream_err.unwrap_or_else(|| DriveErr::Retryable("Kết nối đóng sớm".into()));
        retry_or_fail(drive, email, e, fails, cancel).await?;
    }
}

async fn retry_or_fail(
    drive: &Drive,
    email: &str,
    e: DriveErr,
    fails: u32,
    cancel: &CancellationToken,
) -> Result<(), Failure> {
    match e {
        DriveErr::Fatal(m) => Err(Failure::Error(m)),
        _ if fails > MAX_RETRIES => Err(Failure::Error("Thử lại nhiều lần không được, kiểm tra mạng".into())),
        DriveErr::Unauthorized => {
            drive.auth.invalidate(email).await;
            Ok(())
        }
        DriveErr::Retryable(_) => {
            tokio::select! {
                _ = cancel.cancelled() => Err(Failure::Canceled),
                _ = tokio::time::sleep(backoff(fails)) => Ok(()),
            }
        }
    }
}

pub(crate) fn md5_file(path: &Path, cancel: &CancellationToken) -> Result<String, Failure> {
    let mut f = std::fs::File::open(path)?;
    let mut ctx = md5::Context::new();
    let mut buf = vec![0u8; 8 * 1024 * 1024];
    loop {
        if cancel.is_cancelled() {
            return Err(Failure::Canceled);
        }
        let n = f.read(&mut buf)?;
        if n == 0 {
            break;
        }
        ctx.consume(&buf[..n]);
    }
    Ok(format!("{:x}", ctx.compute()))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn chunks_cover_whole_file() {
        for (size, conns) in [(1u64, 4usize), (MIN_SEGMENT * 10 + 7, 4), (MIN_SEGMENT * 2, 8), (100, 1)] {
            let cs = plan_chunks(size, conns);
            assert_eq!(cs.first().unwrap().start, 0);
            assert_eq!(cs.last().unwrap().end_incl as u64, size - 1);
            for w in cs.windows(2) {
                assert_eq!(w[0].end_incl + 1, w[1].start);
            }
        }
    }
}
