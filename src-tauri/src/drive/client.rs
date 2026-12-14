//! Gọi Google Drive API v3: liệt kê, lấy metadata, tải theo Range.

use crate::auth::Auth;
use crate::error::{AppError, AppResult};
use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use std::sync::{Arc, Mutex};
use std::time::Duration;

pub(crate) const API: &str = "https://www.googleapis.com/drive/v3";
pub const FOLDER_MIME: &str = "application/vnd.google-apps.folder";
pub(crate) const FILE_FIELDS: &str =
    "id,name,mimeType,size,md5Checksum,modifiedTime,resourceKey,shortcutDetails(targetId,targetMimeType,targetResourceKey)";

#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ShortcutDetails {
    pub target_id: String,
    pub target_mime_type: Option<String>,
    pub target_resource_key: Option<String>,
}

#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct DriveFile {
    pub id: String,
    pub name: String,
    pub mime_type: String,
    pub size: Option<String>,
    pub md5_checksum: Option<String>,
    pub modified_time: Option<String>,
    pub resource_key: Option<String>,
    pub shortcut_details: Option<ShortcutDetails>,
}

impl DriveFile {
    pub fn is_folder(&self) -> bool {
        self.mime_type == FOLDER_MIME
    }
    /// Google Docs/Sheets/Slides... không có nội dung nhị phân để tải nguyên bản.
    pub fn is_google_native(&self) -> bool {
        self.mime_type.starts_with("application/vnd.google-apps.") && !self.is_folder()
    }
    pub fn size_u64(&self) -> u64 {
        self.size.as_deref().and_then(|s| s.parse().ok()).unwrap_or(0)
    }
}

/// Mục hiển thị trên panel Drive.
#[derive(Debug, Clone, Serialize)]
pub struct DriveEntry {
    pub id: String,
    pub name: String,
    pub mime_type: String,
    pub is_folder: bool,
    pub is_google_doc: bool,
    pub size: Option<u64>,
    pub modified_time: Option<String>,
}

impl From<&DriveFile> for DriveEntry {
    fn from(f: &DriveFile) -> Self {
        // Shortcut tới folder hiển thị như folder.
        let (id, mime) = match &f.shortcut_details {
            Some(s) => (s.target_id.clone(), s.target_mime_type.clone().unwrap_or_default()),
            None => (f.id.clone(), f.mime_type.clone()),
        };
        DriveEntry {
            is_folder: mime == FOLDER_MIME,
            is_google_doc: mime.starts_with("application/vnd.google-apps.") && mime != FOLDER_MIME,
            id,
            name: f.name.clone(),
            mime_type: mime,
            size: f.size.as_deref().and_then(|s| s.parse().ok()),
            modified_time: f.modified_time.clone(),
        }
    }
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct FileList {
    files: Vec<DriveFile>,
    next_page_token: Option<String>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct SharedDrive {
    id: String,
    name: String,
}
#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct DriveList {
    drives: Vec<SharedDrive>,
    next_page_token: Option<String>,
}

#[derive(Deserialize)]
struct GErrorBody {
    error: GError,
}
#[derive(Deserialize)]
struct GError {
    message: String,
    #[serde(default)]
    errors: Vec<GErrorItem>,
}
#[derive(Deserialize)]
struct GErrorItem {
    reason: Option<String>,
}

/// Lỗi Drive đã phân loại để biết có nên thử lại không.
#[derive(Debug)]
pub enum DriveErr {
    /// Nên thử lại sau (rate limit, 5xx, mạng chập chờn).
    Retryable(String),
    /// 401: token hết hạn.
    Unauthorized,
    /// Lỗi vĩnh viễn (không có quyền, hết quota tải, không tồn tại...).
    Fatal(String),
}

impl From<DriveErr> for AppError {
    fn from(e: DriveErr) -> Self {
        match e {
            DriveErr::Retryable(m) | DriveErr::Fatal(m) => AppError::Msg(m),
            DriveErr::Unauthorized => AppError::Msg("Phiên đăng nhập hết hạn".into()),
        }
    }
}

pub async fn classify(resp: reqwest::Response) -> DriveErr {
    let status = resp.status().as_u16();
    let text = resp.text().await.unwrap_or_default();
    let (message, reason) = match serde_json::from_str::<GErrorBody>(&text) {
        Ok(b) => (b.error.message, b.error.errors.first().and_then(|e| e.reason.clone()).unwrap_or_default()),
        Err(_) => (text.chars().take(200).collect(), String::new()),
    };
    match (status, reason.as_str()) {
        (401, _) => DriveErr::Unauthorized,
        (403, "downloadQuotaExceeded") => DriveErr::Fatal(
            "File đã vượt hạn mức tải trong 24h của Google. Copy file về Drive của bạn rồi tải, hoặc chờ 24h.".into(),
        ),
        (403, "cannotCopyFile") => DriveErr::Fatal("Chủ file không cho người khác sao chép file này.".into()),
        (403, "storageQuotaExceeded") => {
            DriveErr::Fatal("Drive nơi đến đã hết dung lượng.".into())
        }
        (403, "teamDriveFileLimitExceeded" | "numChildrenInNonRootLimitExceeded") => {
            DriveErr::Fatal("Thư mục đích đã đạt giới hạn số file của Google.".into())
        }
        (403, "dailyLimitExceeded" | "uploadLimitExceeded") => DriveErr::Fatal(
            "Đã chạm hạn mức tải lên/sao chép 750GB mỗi ngày của Google. Bấm Thử lại sau 24h.".into(),
        ),
        (403, "cannotDownloadFile") => {
            DriveErr::Fatal("Chủ file đã tắt quyền tải xuống cho người xem.".into())
        }
        (403, "userRateLimitExceeded" | "rateLimitExceeded" | "sharingRateLimitExceeded") | (429, _) => {
            DriveErr::Retryable(format!("Google giới hạn tốc độ: {message}"))
        }
        (403, r) if r == "insufficientPermissions" || message.contains("insufficient authentication scopes") => {
            DriveErr::Fatal(crate::auth::MISSING_DRIVE_SCOPE.into())
        }
        (403, "insufficientFilePermissions" | "forbidden") => {
            DriveErr::Fatal("Tài khoản này không có quyền với file.".into())
        }
        (404, _) => DriveErr::Fatal(
            "Không tìm thấy file, hoặc tài khoản này không có quyền xem.".into(),
        ),
        (403, "cannotDownloadAbusiveFile") => {
            DriveErr::Fatal("Google đánh dấu file có thể chứa mã độc; chỉ chủ file mới tải được.".into())
        }
        (416, _) => DriveErr::Fatal("Range không hợp lệ (file đã đổi trên Drive?)".into()),
        (s, _) if s >= 500 => DriveErr::Retryable(format!("Google lỗi {s}: {message}")),
        (s, _) => DriveErr::Fatal(format!("Drive lỗi {s}: {message}")),
    }
}

#[derive(Clone)]
pub struct Drive {
    pub http: reqwest::Client,
    pub auth: Arc<Auth>,
    resource_keys: Arc<Mutex<HashMap<String, String>>>,
}

impl Drive {
    pub fn new(http: reqwest::Client, auth: Arc<Auth>) -> Self {
        Drive { http, auth, resource_keys: Arc::new(Mutex::new(HashMap::new())) }
    }

    pub fn register_resource_key(&self, id: &str, key: &str) {
        self.resource_keys.lock().unwrap().insert(id.to_string(), key.to_string());
    }

    fn remember(&self, f: &DriveFile) {
        if let Some(k) = &f.resource_key {
            self.register_resource_key(&f.id, k);
        }
        if let Some(s) = &f.shortcut_details {
            if let Some(k) = &s.target_resource_key {
                self.register_resource_key(&s.target_id, k);
            }
        }
    }

    /// Header X-Goog-Drive-Resource-Keys cho link chia sẻ kiểu cũ.
    pub(crate) fn rk_header(&self, id: &str) -> Option<String> {
        self.resource_keys.lock().unwrap().get(id).map(|k| format!("{id}/{k}"))
    }

    /// Gắn access token của tài khoản (tự làm mới khi sắp hết hạn).
    pub(crate) async fn authorize(&self, email: &str, req: reqwest::RequestBuilder) -> AppResult<reqwest::RequestBuilder> {
        Ok(req.bearer_auth(self.auth.access_token(email).await?))
    }

    /// GET JSON có tự làm mới token và thử lại với backoff.
    async fn get_json<T: for<'de> Deserialize<'de>>(
        &self,
        email: &str,
        url: &str,
        query: &[(&str, String)],
        rk_for: Option<&str>,
    ) -> AppResult<T> {
        let mut attempt = 0u32;
        loop {
            let mut req = self.authorize(email, self.http.get(url).query(query)).await?;
            if let Some(h) = rk_for.and_then(|id| self.rk_header(id)) {
                req = req.header("X-Goog-Drive-Resource-Keys", h);
            }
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
                DriveErr::Retryable(_) if attempt <= 6 => {
                    tokio::time::sleep(backoff(attempt)).await;
                }
                e => return Err(e.into()),
            }
        }
    }

    pub async fn get_file(&self, email: &str, id: &str) -> AppResult<DriveFile> {
        let f: DriveFile = self
            .get_json(
                email,
                &format!("{API}/files/{id}"),
                &[("fields", FILE_FIELDS.into()), ("supportsAllDrives", "true".into())],
                Some(id),
            )
            .await?;
        self.remember(&f);
        Ok(f)
    }

    /// Liệt kê toàn bộ con trực tiếp của một folder (đã gộp các trang).
    pub async fn list_children(&self, email: &str, folder_id: &str) -> AppResult<Vec<DriveFile>> {
        self.list_query(email, format!("'{folder_id}' in parents and trashed=false"), Some(folder_id), "allDrives")
            .await
    }

    pub async fn list_shared_with_me(&self, email: &str) -> AppResult<Vec<DriveFile>> {
        self.list_query(email, "sharedWithMe=true and trashed=false".into(), None, "user").await
    }

    async fn list_query(
        &self,
        email: &str,
        q: String,
        rk_for: Option<&str>,
        corpora: &str,
    ) -> AppResult<Vec<DriveFile>> {
        let mut out = Vec::new();
        let mut page: Option<String> = None;
        loop {
            let mut query = vec![
                ("q", q.clone()),
                ("fields", format!("nextPageToken,files({FILE_FIELDS})")),
                ("pageSize", "1000".into()),
                ("orderBy", "folder,name_natural".into()),
                ("supportsAllDrives", "true".into()),
                ("includeItemsFromAllDrives", "true".into()),
                ("corpora", corpora.into()),
            ];
            if let Some(p) = &page {
                query.push(("pageToken", p.clone()));
            }
            let list: FileList = self.get_json(email, &format!("{API}/files"), &query, rk_for).await?;
            for f in &list.files {
                self.remember(f);
            }
            out.extend(list.files);
            match list.next_page_token {
                Some(p) => page = Some(p),
                None => break,
            }
        }
        Ok(out)
    }

    /// Các Shared drive, trả về như folder.
    pub async fn list_shared_drives(&self, email: &str) -> AppResult<Vec<DriveEntry>> {
        let mut out = Vec::new();
        let mut page: Option<String> = None;
        loop {
            let mut query = vec![("pageSize", "100".to_string())];
            if let Some(p) = &page {
                query.push(("pageToken", p.clone()));
            }
            let list: DriveList = self.get_json(email, &format!("{API}/drives"), &query, None).await?;
            out.extend(list.drives.into_iter().map(|d| DriveEntry {
                id: d.id,
                name: d.name,
                mime_type: FOLDER_MIME.into(),
                is_folder: true,
                is_google_doc: false,
                size: None,
                modified_time: None,
            }));
            match list.next_page_token {
                Some(p) => page = Some(p),
                None => break,
            }
        }
        Ok(out)
    }

    /// Mở luồng tải cho đoạn [start, end_incl]. Gọi lại khi lỗi do người gọi quyết định.
    pub async fn open_range(
        &self,
        email: &str,
        id: &str,
        start: u64,
        end_incl: u64,
    ) -> Result<reqwest::Response, DriveErr> {
        let req = self
            .http
            .get(format!("{API}/files/{id}"))
            .query(&[("alt", "media"), ("supportsAllDrives", "true"), ("acknowledgeAbuse", "true")])
            .header(reqwest::header::RANGE, format!("bytes={start}-{end_incl}"));
        let mut req = self.authorize(email, req).await.map_err(|e| DriveErr::Fatal(e.to_string()))?;
        if let Some(h) = self.rk_header(id) {
            req = req.header("X-Goog-Drive-Resource-Keys", h);
        }
        match req.send().await {
            Ok(r) if r.status().as_u16() == 206 => Ok(r),
            // 200 nghĩa là máy chủ bỏ qua Range: chỉ chấp nhận khi xin từ byte 0.
            Ok(r) if r.status().as_u16() == 200 && start == 0 => Ok(r),
            Ok(r) if r.status().as_u16() == 200 => {
                Err(DriveErr::Retryable("Máy chủ không hỗ trợ tải theo đoạn".into()))
            }
            Ok(r) => Err(classify(r).await),
            Err(e) => Err(DriveErr::Retryable(format!("Lỗi mạng: {e}"))),
        }
    }
}

/// 1s, 2s, 4s... tối đa 60s, có thêm nhiễu ngẫu nhiên.
pub fn backoff(attempt: u32) -> Duration {
    let base = 1000u64.saturating_mul(1 << attempt.min(6)).min(60_000);
    let jitter = rand::random::<u64>() % 1000;
    Duration::from_millis(base + jitter)
}
