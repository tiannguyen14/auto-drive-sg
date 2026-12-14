//! Các thao tác ghi lên Drive: tạo thư mục, sao chép, tải lên resumable.

use super::client::{backoff, classify, DriveErr, DriveFile, API, FILE_FIELDS, FOLDER_MIME};
use super::Drive;
use crate::error::{AppError, AppResult};
use serde::Deserialize;
use serde_json::{json, Value};

const UPLOAD_API: &str = "https://www.googleapis.com/upload/drive/v3/files";

/// Kết quả hỏi/đẩy một phiên tải lên.
pub enum UploadState {
    /// Google đã nhận tới byte này (chưa xong).
    Offset(u64),
    Done(DriveFile),
}

/// Chuỗi an toàn để đặt trong câu truy vấn q của Drive.
fn q_escape(s: &str) -> String {
    s.replace('\\', "\\\\").replace('\'', "\\'")
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Caps {
    capabilities: Option<CapsInner>,
    drive_id: Option<String>,
}
#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct CapsInner {
    can_add_children: Option<bool>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct About {
    storage_quota: Option<Quota>,
}
#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Quota {
    limit: Option<String>,
    usage: Option<String>,
}

impl Drive {
    /// Gửi yêu cầu JSON có tự làm mới token và thử lại khi lỗi tạm thời.
    async fn send_json<T: for<'de> Deserialize<'de>>(
        &self,
        email: &str,
        build: impl Fn(&reqwest::Client) -> reqwest::RequestBuilder,
    ) -> AppResult<T> {
        let mut attempt = 0u32;
        loop {
            let req = self.authorize(email, build(&self.http)).await?;
            let err = match req.send().await {
                Ok(r) if r.status().is_success() => {
                    return r.json::<T>().await.map_err(|e| AppError::Msg(format!("Phản hồi Drive không hợp lệ: {e}")))
                }
                Ok(r) => classify(r).await,
                Err(e) => DriveErr::Retryable(format!("Lỗi mạng: {e}")),
            };
            attempt += 1;
            match err {
                DriveErr::Unauthorized if attempt <= 2 => self.auth.invalidate(email).await,
                DriveErr::Retryable(_) if attempt <= 6 => tokio::time::sleep(backoff(attempt)).await,
                e => return Err(e.into()),
            }
        }
    }

    pub async fn create_folder(&self, email: &str, parent: &str, name: &str) -> AppResult<DriveFile> {
        let body = json!({ "name": name, "mimeType": FOLDER_MIME, "parents": [parent] });
        self.send_json(email, |h| {
            h.post(format!("{API}/files"))
                .query(&[("supportsAllDrives", "true"), ("fields", FILE_FIELDS)])
                .json(&body)
        })
        .await
    }

    /// Các mục trong folder có đúng tên này.
    pub async fn find_children_named(&self, email: &str, parent: &str, name: &str) -> AppResult<Vec<DriveFile>> {
        #[derive(Deserialize)]
        struct L {
            files: Vec<DriveFile>,
        }
        let q = format!("'{}' in parents and name = '{}' and trashed = false", q_escape(parent), q_escape(name));
        let l: L = self
            .send_json(email, |h| {
                h.get(format!("{API}/files")).query(&[
                    ("q", q.as_str()),
                    ("fields", &format!("files({FILE_FIELDS})")),
                    ("supportsAllDrives", "true"),
                    ("includeItemsFromAllDrives", "true"),
                    ("corpora", "allDrives"),
                    ("pageSize", "100"),
                ])
            })
            .await?;
        Ok(l.files)
    }

    /// (tạo được file trong folder này không, folder có nằm trong Shared drive không).
    pub async fn folder_info(&self, email: &str, folder: &str) -> AppResult<(bool, bool)> {
        if folder == "root" {
            return Ok((true, false));
        }
        let c: Caps = self
            .send_json(email, |h| {
                h.get(format!("{API}/files/{folder}"))
                    .query(&[("fields", "capabilities(canAddChildren),driveId"), ("supportsAllDrives", "true")])
            })
            .await?;
        Ok((c.capabilities.and_then(|c| c.can_add_children).unwrap_or(false), c.drive_id.is_some()))
    }

    /// Dung lượng còn trống của My Drive. None = không giới hạn hoặc không đọc được.
    pub async fn free_space(&self, email: &str) -> Option<u64> {
        let a: About = self
            .send_json(email, |h| h.get(format!("{API}/about")).query(&[("fields", "storageQuota")]))
            .await
            .ok()?;
        let q = a.storage_quota?;
        let limit: u64 = q.limit?.parse().ok()?;
        let usage: u64 = q.usage.and_then(|u| u.parse().ok()).unwrap_or(0);
        Some(limit.saturating_sub(usage))
    }

    /// Sao chép file trên máy chủ Google (không tải về máy).
    pub async fn copy_file(&self, email: &str, id: &str, parent: &str, name: &str) -> AppResult<DriveFile> {
        let body = json!({ "name": name, "parents": [parent] });
        let rk = self.rk_header(id);
        self.send_json(email, |h| {
            let mut r = h
                .post(format!("{API}/files/{id}/copy"))
                .query(&[("supportsAllDrives", "true"), ("fields", FILE_FIELDS)])
                .json(&body);
            if let Some(k) = &rk {
                r = r.header("X-Goog-Drive-Resource-Keys", k);
            }
            r
        })
        .await
    }

    /// Bỏ vào thùng rác (khôi phục được trong 30 ngày).
    pub async fn trash(&self, email: &str, id: &str) -> AppResult<()> {
        let _: Value = self
            .send_json(email, |h| {
                h.patch(format!("{API}/files/{id}"))
                    .query(&[("supportsAllDrives", "true"), ("fields", "id")])
                    .json(&json!({ "trashed": true }))
            })
            .await?;
        Ok(())
    }

    /// Mở phiên tải lên resumable. `replace` = id file có sẵn để ghi thành phiên bản mới.
    pub async fn start_upload(
        &self,
        email: &str,
        parent: &str,
        name: &str,
        size: u64,
        modified_time: Option<&str>,
        replace: Option<&str>,
    ) -> Result<String, DriveErr> {
        let mut meta = json!({ "name": name });
        if replace.is_none() {
            meta["parents"] = json!([parent]);
        }
        if let Some(t) = modified_time {
            meta["modifiedTime"] = json!(t);
        }
        let mut attempt = 0u32;
        loop {
            let req = match replace {
                Some(id) => self.http.patch(format!("{UPLOAD_API}/{id}")),
                None => self.http.post(UPLOAD_API),
            }
            // fields áp dụng cho phản hồi cuối cùng khi tải xong: cần md5 để đối chiếu.
            .query(&[("uploadType", "resumable"), ("supportsAllDrives", "true"), ("fields", FILE_FIELDS)])
            .header("X-Upload-Content-Length", size.to_string())
            .json(&meta);
            let req = self.authorize(email, req).await.map_err(|e| DriveErr::Fatal(e.to_string()))?;
            let err = match req.send().await {
                Ok(r) if r.status().is_success() => {
                    return r
                        .headers()
                        .get(reqwest::header::LOCATION)
                        .and_then(|v| v.to_str().ok())
                        .map(String::from)
                        .ok_or_else(|| DriveErr::Fatal("Google không trả về phiên tải lên".into()));
                }
                Ok(r) => classify(r).await,
                Err(e) => DriveErr::Retryable(format!("Lỗi mạng: {e}")),
            };
            attempt += 1;
            match err {
                DriveErr::Unauthorized if attempt <= 2 => self.auth.invalidate(email).await,
                DriveErr::Retryable(_) if attempt <= 6 => tokio::time::sleep(backoff(attempt)).await,
                e => return Err(e),
            }
        }
    }

    /// Hỏi Google phiên tải lên đã nhận tới đâu.
    pub async fn upload_status(&self, email: &str, url: &str, size: u64) -> Result<UploadState, DriveErr> {
        let req = self
            .http
            .put(url)
            .header(reqwest::header::CONTENT_LENGTH, "0")
            .header(reqwest::header::CONTENT_RANGE, format!("bytes */{size}"));
        let req = self.authorize(email, req).await.map_err(|e| DriveErr::Fatal(e.to_string()))?;
        let r = req.send().await.map_err(|e| DriveErr::Retryable(format!("Lỗi mạng: {e}")))?;
        upload_response(r).await
    }

    /// Đẩy một đoạn [start, start+len) của file. `body` là dữ liệu của đoạn.
    pub async fn upload_chunk(
        &self,
        email: &str,
        url: &str,
        start: u64,
        len: u64,
        total: u64,
        body: reqwest::Body,
    ) -> Result<UploadState, DriveErr> {
        let range = if len == 0 {
            format!("bytes */{total}")
        } else {
            format!("bytes {start}-{}/{total}", start + len - 1)
        };
        let req = self
            .http
            .put(url)
            .header(reqwest::header::CONTENT_LENGTH, len.to_string())
            .header(reqwest::header::CONTENT_RANGE, range)
            .body(body);
        let req = self.authorize(email, req).await.map_err(|e| DriveErr::Fatal(e.to_string()))?;
        let r = req.send().await.map_err(|e| DriveErr::Retryable(format!("Đứt kết nối: {e}")))?;
        upload_response(r).await
    }
}

async fn upload_response(r: reqwest::Response) -> Result<UploadState, DriveErr> {
    match r.status().as_u16() {
        200 | 201 => {
            let f: DriveFile =
                r.json().await.map_err(|e| DriveErr::Retryable(format!("Phản hồi Drive không hợp lệ: {e}")))?;
            Ok(UploadState::Done(f))
        }
        308 => {
            // "Range: bytes=0-1234" nghĩa là đã nhận 1235 byte. Không có header = chưa nhận gì.
            let got = r
                .headers()
                .get(reqwest::header::RANGE)
                .and_then(|v| v.to_str().ok())
                .and_then(|v| v.rsplit('-').next())
                .and_then(|n| n.parse::<u64>().ok())
                .map(|end| end + 1)
                .unwrap_or(0);
            Ok(UploadState::Offset(got))
        }
        // Phiên hết hạn (sau ~1 tuần) hoặc không còn: phải mở phiên mới.
        404 | 410 => Err(DriveErr::Fatal("SESSION_GONE".into())),
        _ => Err(classify(r).await),
    }
}
