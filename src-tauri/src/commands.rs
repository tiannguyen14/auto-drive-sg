//! Các lệnh giao diện gọi xuống qua `invoke`.

use crate::db::{Account, FileRow, JobRow};
use crate::disk::{self, DirEntry, Volume};
use crate::drive::client::DriveEntry;
use crate::drive::link_parser;
use crate::error::{msg, AppResult};
use crate::settings::Settings;
use crate::AppState;
use serde::Serialize;
use tauri::State;

#[derive(Serialize)]
pub struct AppInfo {
    client_configured: bool,
    client_file_path: String,
    version: String,
}

#[tauri::command]
pub fn app_info(s: State<'_, AppState>) -> AppInfo {
    AppInfo {
        client_configured: s.auth.client_config().is_some(),
        client_file_path: s.auth.client_file_path().to_string_lossy().to_string(),
        version: env!("CARGO_PKG_VERSION").to_string(),
    }
}

#[tauri::command]
pub fn import_client_file(s: State<'_, AppState>, path: String) -> AppResult<()> {
    s.auth.import_client_file(&path)
}

// ---------- tài khoản ----------

#[tauri::command]
pub async fn login(s: State<'_, AppState>) -> AppResult<Account> {
    let r = s.auth.login().await;
    if let Err(e) = &r {
        log::warn!("đăng nhập thất bại: {e}");
    }
    r
}

#[tauri::command]
pub async fn cancel_login(s: State<'_, AppState>) -> AppResult<()> {
    s.auth.cancel_login().await;
    Ok(())
}

#[tauri::command]
pub async fn logout(s: State<'_, AppState>, email: String) -> AppResult<()> {
    s.auth.logout(&email).await
}

#[tauri::command]
pub fn list_accounts(s: State<'_, AppState>) -> AppResult<Vec<Account>> {
    Ok(s.db.accounts()?)
}

// ---------- Drive ----------

/// location: "root" (My Drive) | "shared" (Được chia sẻ) | "drives" (Shared drives) | id folder.
#[tauri::command]
pub async fn drive_list(s: State<'_, AppState>, email: String, location: String) -> AppResult<Vec<DriveEntry>> {
    match location.as_str() {
        "drives" => s.drive.list_shared_drives(&email).await,
        "shared" => Ok(s.drive.list_shared_with_me(&email).await?.iter().map(DriveEntry::from).collect()),
        id => Ok(s.drive.list_children(&email, id).await?.iter().map(DriveEntry::from).collect()),
    }
    .inspect_err(|e| log::warn!("liệt kê Drive {location} thất bại: {e}"))
}

// ---------- log ----------

fn log_file(app: &tauri::AppHandle) -> AppResult<std::path::PathBuf> {
    use tauri::Manager;
    let dir = app.path().app_log_dir().map_err(|e| crate::error::AppError::Msg(e.to_string()))?;
    Ok(dir.join("autodrive.log"))
}

/// Phần cuối file log (tối đa ~200KB) để người dùng copy gửi khi báo lỗi.
#[tauri::command]
pub fn read_log(app: tauri::AppHandle) -> AppResult<String> {
    let p = log_file(&app)?;
    let bytes = std::fs::read(&p).unwrap_or_default();
    let tail = &bytes[bytes.len().saturating_sub(200 * 1024)..];
    let mut text = String::from_utf8_lossy(tail).into_owned();
    if tail.len() < bytes.len() {
        if let Some(i) = text.find('\n') {
            text.drain(..=i);
        }
    }
    Ok(format!(
        "Auto Drive SG {} · {} {}\n{}",
        env!("CARGO_PKG_VERSION"),
        std::env::consts::OS,
        std::env::consts::ARCH,
        text
    ))
}

#[tauri::command]
pub fn log_path(app: tauri::AppHandle) -> AppResult<String> {
    Ok(log_file(&app)?.to_string_lossy().into_owned())
}

/// Dán link Drive: trả về mục tương ứng (file hoặc folder) để mở hoặc tải.
#[tauri::command]
pub async fn drive_resolve_link(s: State<'_, AppState>, email: String, link: String) -> AppResult<DriveEntry> {
    let Some(p) = link_parser::parse(&link) else {
        return msg("Link không phải link Google Drive hợp lệ");
    };
    if let Some(k) = &p.resource_key {
        s.drive.register_resource_key(&p.id, k);
    }
    let f = s.drive.get_file(&email, &p.id).await.inspect_err(|e| log::warn!("mở link thất bại ({}): {e}", p.id))?;
    Ok(DriveEntry::from(&f))
}

// ---------- ổ đĩa ----------

#[tauri::command]
pub fn list_volumes() -> Vec<Volume> {
    disk::list_volumes()
}

#[tauri::command]
pub fn list_dir(path: String) -> AppResult<Vec<DirEntry>> {
    disk::list_dir(&path)
}

#[tauri::command]
pub fn create_dir(parent: String, name: String) -> AppResult<String> {
    disk::create_dir(&parent, &name)
}

#[tauri::command]
pub fn volume_for(path: String) -> Option<Volume> {
    disk::volume_for(std::path::Path::new(&path))
}

// ---------- tải ----------

#[tauri::command]
pub fn create_download_job(
    s: State<'_, AppState>,
    email: String,
    ids: Vec<String>,
    title: String,
    dest: String,
) -> AppResult<i64> {
    if ids.is_empty() {
        return msg("Chưa chọn file nào trên Drive");
    }
    if !std::path::Path::new(&dest).is_dir() {
        return msg("Thư mục đích không tồn tại");
    }
    s.transfers.create_job(email, ids, title, dest)
}

/// Tải lên Drive: `paths` là file/thư mục trên máy, `dest` là id folder trên Drive.
#[tauri::command]
pub async fn create_upload_job(
    s: State<'_, AppState>,
    email: String,
    paths: Vec<String>,
    title: String,
    dest: String,
    dest_label: String,
) -> AppResult<i64> {
    if paths.is_empty() {
        return msg("Chưa chọn file nào trên máy");
    }
    let shared = s.transfers.check_drive_dest(&email, &dest).await?;
    s.transfers.create_drive_job("upload", email, paths, title, dest, dest_label, shared)
}

/// Sao chép file/folder trên Drive (kể cả của người khác) vào folder của mình, chạy trên máy chủ Google.
#[tauri::command]
pub async fn create_copy_job(
    s: State<'_, AppState>,
    email: String,
    ids: Vec<String>,
    title: String,
    dest: String,
    dest_label: String,
) -> AppResult<i64> {
    if ids.is_empty() {
        return msg("Chưa chọn mục nào trên Drive");
    }
    let shared = s.transfers.check_drive_dest(&email, &dest).await?;
    s.transfers.create_drive_job("copy", email, ids, title, dest, dest_label, shared)
}

/// Tạo thư mục mới trên Drive (dùng khi chọn nơi đến).
#[tauri::command]
pub async fn drive_create_folder(
    s: State<'_, AppState>,
    email: String,
    parent: String,
    name: String,
) -> AppResult<DriveEntry> {
    let name = name.trim();
    if name.is_empty() {
        return msg("Tên thư mục trống");
    }
    let f = s.drive.create_folder(&email, &parent, name).await?;
    Ok(DriveEntry::from(&f))
}

#[tauri::command]
pub fn list_jobs(s: State<'_, AppState>) -> AppResult<Vec<JobRow>> {
    Ok(s.db.jobs()?)
}

#[tauri::command]
pub fn job_files(s: State<'_, AppState>, job_id: i64) -> AppResult<Vec<FileRow>> {
    Ok(s.db.job_files(job_id)?)
}

#[tauri::command]
pub fn pause_job(s: State<'_, AppState>, job_id: i64) -> AppResult<()> {
    s.transfers.pause_job(job_id)
}

#[tauri::command]
pub fn resume_job(s: State<'_, AppState>, job_id: i64) -> AppResult<()> {
    s.transfers.resume_job(job_id)
}

#[tauri::command]
pub fn retry_failed(s: State<'_, AppState>, job_id: i64) -> AppResult<()> {
    s.transfers.retry_failed(job_id)
}

#[tauri::command]
pub fn cancel_job(s: State<'_, AppState>, job_id: i64) -> AppResult<()> {
    s.transfers.cancel_job(job_id)
}

#[tauri::command]
pub fn remove_job(s: State<'_, AppState>, job_id: i64) -> AppResult<()> {
    s.transfers.remove_job(job_id)
}

// ---------- cài đặt ----------

#[tauri::command]
pub fn get_settings(s: State<'_, AppState>) -> Settings {
    Settings::load(&s.db)
}

#[tauri::command]
pub fn save_settings(s: State<'_, AppState>, settings: Settings) -> AppResult<()> {
    settings.save(&s.db)?;
    s.transfers.wake();
    Ok(())
}
