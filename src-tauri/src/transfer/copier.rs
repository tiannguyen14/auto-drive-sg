//! Sao chép một file Drive → Drive ngay trên máy chủ Google (không tải về máy, không tốn băng thông).

use super::downloader::{Failure, Outcome};
use super::xfer::{drive_name, split_rel, Target, XCtx};
use crate::db::FileRow;

pub async fn copy(x: &XCtx<'_>, f: &FileRow) -> Result<Outcome, Failure> {
    if x.cancel.is_cancelled() {
        return Err(Failure::Canceled);
    }
    let size = f.size as u64;
    let (dir, last) = split_rel(&f.rel_path);
    let parent = x.ensure_dir(f.job_id, dir).await?;
    let name = drive_name(last, &f.name);

    let name = match x.resolve_target(&parent, &name, size).await? {
        Target::Skip => {
            x.live.add(size);
            return Ok(Outcome::Skipped);
        }
        Target::New(n) => n,
        Target::Replace(old) => {
            // Sao chép không ghi đè tại chỗ được: bỏ bản cũ vào thùng rác (khôi phục được 30 ngày).
            x.tm.drive.trash(x.email, &old).await?;
            name
        }
    };

    tokio::select! {
        r = x.tm.drive.copy_file(x.email, &f.drive_id, &parent, &name) => { r?; }
        _ = x.cancel.cancelled() => return Err(Failure::Canceled),
    }
    x.live.add(size);
    Ok(Outcome::Done)
}
