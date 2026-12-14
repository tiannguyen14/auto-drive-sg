//! Tải một file trên máy lên Drive bằng phiên resumable: đẩy từng đoạn 16MB,
//! đứt mạng hay tắt app thì hỏi Google đã nhận tới đâu rồi đẩy tiếp từ đó.

use super::downloader::{md5_file, Failure, Outcome};
use super::xfer::{split_rel, Target, XCtx};
use crate::db::FileRow;
use crate::drive::client::{backoff, DriveErr, DriveFile};
use crate::drive::write::UploadState;
use bytes::Bytes;
use std::path::PathBuf;
use std::sync::atomic::Ordering;
use tokio::io::{AsyncReadExt, AsyncSeekExt};

/// Mỗi lần PUT một đoạn. Google yêu cầu bội số của 256KB.
const CHUNK: u64 = 16 * 1024 * 1024;
/// Cắt đoạn thành mẩu nhỏ khi gửi để thanh tiến độ chạy đều.
const PIECE: usize = 256 * 1024;
/// Số lần lỗi liên tiếp (không có tiến triển) trước khi bỏ cuộc.
const MAX_RETRIES: u32 = 8;
const SESSION_GONE: &str = "SESSION_GONE";

pub async fn upload(x: &XCtx<'_>, f: &FileRow) -> Result<Outcome, Failure> {
    let path = PathBuf::from(f.src.clone().ok_or_else(|| Failure::Error("Thiếu đường dẫn file trên máy".into()))?);
    let size = tokio::fs::metadata(&path)
        .await
        .map_err(|e| Failure::Error(format!("Không đọc được file trên máy (đã xóa hoặc ổ đã rút?): {e}")))?
        .len();
    if size != f.size as u64 {
        return Err(Failure::Error(
            "File trên máy đã đổi dung lượng sau khi thêm vào hàng chờ. Xóa tác vụ và tạo lại.".into(),
        ));
    }
    let mut file = tokio::fs::File::open(&path).await?;

    let mut session = f.upload_url.clone();
    let mut need_status = session.is_some();
    let mut offset = 0u64;
    let mut fails = 0u32;

    loop {
        if x.cancel.is_cancelled() {
            return Err(Failure::Canceled);
        }

        // Chưa có phiên: tìm thư mục đích, xử lý trùng tên, mở phiên mới.
        if session.is_none() {
            let (dir, name) = split_rel(&f.rel_path);
            let parent = x.ensure_dir(f.job_id, dir).await?;
            let (name, replace) = match x.resolve_target(&parent, name, size).await? {
                Target::Skip => {
                    x.live.add(size);
                    return Ok(Outcome::Skipped);
                }
                Target::New(n) => (n, None),
                Target::Replace(id) => (name.to_string(), Some(id)),
            };
            match x
                .tm
                .drive
                .start_upload(x.email, &parent, &name, size, f.modified_time.as_deref(), replace.as_deref())
                .await
            {
                Ok(u) => {
                    x.tm.db.set_upload_url(f.id, Some(&u))?;
                    session = Some(u);
                    offset = 0;
                    need_status = false;
                    x.live.received.store(0, Ordering::Relaxed);
                }
                Err(e) => {
                    on_error(x, e, &mut fails).await?;
                    continue;
                }
            }
        }
        let url = session.clone().unwrap();

        // Có phiên cũ hoặc vừa lỗi: hỏi Google đã nhận tới đâu.
        if need_status {
            match x.tm.drive.upload_status(x.email, &url, size).await {
                Ok(UploadState::Offset(n)) => {
                    offset = n;
                    need_status = false;
                    x.live.received.store(n, Ordering::Relaxed);
                }
                Ok(UploadState::Done(df)) => return finish(x, f, path, df).await,
                Err(DriveErr::Fatal(m)) if m == SESSION_GONE => {
                    session = None;
                    x.tm.db.set_upload_url(f.id, None)?;
                    continue;
                }
                Err(e) => {
                    on_error(x, e, &mut fails).await?;
                    continue;
                }
            }
        }

        // Đọc đoạn kế tiếp rồi đẩy lên.
        let len = CHUNK.min(size - offset);
        let mut buf = vec![0u8; len as usize];
        file.seek(std::io::SeekFrom::Start(offset)).await?;
        file.read_exact(&mut buf).await?;
        let data = Bytes::from(buf);
        let live = x.live.clone();
        let pieces: Vec<Bytes> = (0..data.len())
            .step_by(PIECE)
            .map(|i| data.slice(i..(i + PIECE).min(data.len())))
            .collect();
        let stream = futures_util::stream::iter(pieces.into_iter().map(move |b| {
            live.add(b.len() as u64);
            Ok::<Bytes, std::io::Error>(b)
        }));
        let body = reqwest::Body::wrap_stream(stream);

        let sent_from = offset;
        // Một đoạn 16MB mà quá 10 phút thì coi như kết nối treo.
        let put = tokio::time::timeout(
            std::time::Duration::from_secs(600),
            x.tm.drive.upload_chunk(x.email, &url, offset, len, size, body),
        );
        let r = tokio::select! {
            r = put => r.unwrap_or_else(|_| Err(DriveErr::Retryable("Kết nối bị treo".into()))),
            _ = x.cancel.cancelled() => return Err(Failure::Canceled),
        };
        match r {
            Ok(UploadState::Offset(n)) => {
                offset = n;
                fails = 0;
                x.live.received.store(n, Ordering::Relaxed);
            }
            Ok(UploadState::Done(df)) => return finish(x, f, path, df).await,
            Err(DriveErr::Fatal(m)) if m == SESSION_GONE => {
                session = None;
                x.tm.db.set_upload_url(f.id, None)?;
            }
            Err(e) => {
                x.live.received.store(sent_from, Ordering::Relaxed);
                need_status = true;
                on_error(x, e, &mut fails).await?;
            }
        }
    }
}

/// Lỗi tạm thời: chờ rồi thử lại. Lỗi vĩnh viễn: dừng file này.
async fn on_error(x: &XCtx<'_>, e: DriveErr, fails: &mut u32) -> Result<(), Failure> {
    *fails += 1;
    match e {
        DriveErr::Unauthorized if *fails <= 2 => {
            x.tm.drive.auth.invalidate(x.email).await;
            Ok(())
        }
        DriveErr::Retryable(m) => {
            if *fails > MAX_RETRIES {
                return Err(Failure::Error(m));
            }
            tokio::select! {
                _ = tokio::time::sleep(backoff(*fails)) => Ok(()),
                _ = x.cancel.cancelled() => Err(Failure::Canceled),
            }
        }
        DriveErr::Unauthorized => Err(Failure::Error("Phiên đăng nhập hết hạn, đăng nhập lại".into())),
        DriveErr::Fatal(m) => Err(Failure::Error(m)),
    }
}

/// Tải xong: bỏ phiên, đối chiếu md5 của Google với file trên máy.
async fn finish(x: &XCtx<'_>, f: &FileRow, path: PathBuf, df: DriveFile) -> Result<Outcome, Failure> {
    x.tm.db.set_upload_url(f.id, None)?;
    x.live.received.store(f.size as u64, Ordering::Relaxed);
    if x.settings.verify_md5 {
        if let Some(remote) = df.md5_checksum {
            *x.live.phase.lock().unwrap() = "verifying";
            x.tm.db.set_file_status(f.id, "verifying", None)?;
            let cancel = x.cancel.clone();
            let local = tokio::task::spawn_blocking(move || md5_file(&path, &cancel))
                .await
                .map_err(|e| Failure::Error(e.to_string()))??;
            if !local.eq_ignore_ascii_case(&remote) {
                // Bỏ bản lỗi vào thùng rác để lần thử lại không tưởng là "đã có file giống".
                let _ = x.tm.drive.trash(x.email, &df.id).await;
                return Err(Failure::Error(
                    "md5 trên Drive không khớp với file trên máy. Bấm Thử lại để tải lên lại.".into(),
                ));
            }
        }
    }
    Ok(Outcome::Done)
}
