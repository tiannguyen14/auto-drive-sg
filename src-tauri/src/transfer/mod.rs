//! Hàng chờ tải: lấy file từ DB, chạy song song theo cài đặt, báo tiến độ lên giao diện.

pub mod downloader;

use crate::db::{Db, NewFile};
use crate::disk;
use crate::drive::walker::{self, ScanProgress};
use crate::drive::Drive;
use crate::error::AppResult;
use crate::settings::Settings;
use crate::system::KeepAwake;
use downloader::{Ctx, Failure, Live, Outcome};
use serde::Serialize;
use std::collections::HashMap;
use std::sync::atomic::Ordering;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};
use tauri::{AppHandle, Emitter};
use tokio::sync::Notify;
use tokio_util::sync::CancellationToken;

struct ActiveFile {
    job_id: i64,
    name: String,
    size: u64,
    cancel: CancellationToken,
    live: Arc<Live>,
}

#[derive(Serialize, Clone)]
pub struct FileProgress {
    pub file_id: i64,
    pub job_id: i64,
    pub name: String,
    pub size: u64,
    pub received: u64,
    pub speed: u64,
    pub phase: &'static str,
}

#[derive(Serialize, Clone)]
pub struct ProgressEvent {
    pub files: Vec<FileProgress>,
    pub total_speed: u64,
}

#[derive(Serialize, Clone)]
struct ScanEvent {
    job_id: i64,
    files: usize,
    folders: usize,
}

pub struct TransferManager {
    app: AppHandle,
    db: Db,
    drive: Drive,
    active: Mutex<HashMap<i64, ActiveFile>>,
    notify: Notify,
    awake: Mutex<Option<KeepAwake>>,
}

impl TransferManager {
    pub fn new(app: AppHandle, db: Db, drive: Drive) -> Arc<Self> {
        Arc::new(TransferManager {
            app,
            db,
            drive,
            active: Mutex::new(HashMap::new()),
            notify: Notify::new(),
            awake: Mutex::new(None),
        })
    }

    pub fn start(self: &Arc<Self>) {
        let me = self.clone();
        tauri::async_runtime::spawn(async move { me.scheduler().await });
        let me = self.clone();
        tauri::async_runtime::spawn(async move { me.ticker().await });
    }

    pub fn wake(&self) {
        self.notify.notify_one();
    }

    fn jobs_changed(&self) {
        let _ = self.app.emit("jobs-changed", ());
    }

    async fn scheduler(self: Arc<Self>) {
        loop {
            let settings = Settings::load(&self.db);
            loop {
                let ids: Vec<i64> = self.active.lock().unwrap().keys().copied().collect();
                if ids.len() >= settings.max_parallel_files {
                    break;
                }
                match self.db.claim_next_file(&ids) {
                    Ok(Some(f)) => self.spawn_file(f, settings.clone()),
                    Ok(None) => break,
                    Err(e) => {
                        log::error!("claim_next_file: {e}");
                        break;
                    }
                }
            }
            self.update_keep_awake(&settings);
            tokio::select! {
                _ = self.notify.notified() => {}
                _ = tokio::time::sleep(Duration::from_secs(3)) => {}
            }
        }
    }

    fn update_keep_awake(&self, settings: &Settings) {
        let busy = !self.active.lock().unwrap().is_empty();
        let mut awake = self.awake.lock().unwrap();
        if busy && settings.keep_awake && awake.is_none() {
            *awake = KeepAwake::new();
        } else if !busy || !settings.keep_awake {
            *awake = None;
        }
    }

    fn spawn_file(self: &Arc<Self>, f: crate::db::FileRow, settings: Settings) {
        let cancel = CancellationToken::new();
        let live = Arc::new(Live::new());
        self.active.lock().unwrap().insert(
            f.id,
            ActiveFile {
                job_id: f.job_id,
                name: f.name.clone(),
                size: f.size as u64,
                cancel: cancel.clone(),
                live: live.clone(),
            },
        );
        self.jobs_changed();

        let me = self.clone();
        tauri::async_runtime::spawn(async move {
            let result = match me.db.job_account_dest(f.job_id) {
                Ok((email, dest)) => {
                    let ctx = Ctx {
                        db: &me.db,
                        drive: &me.drive,
                        email: &email,
                        dest_root: &dest,
                        settings: &settings,
                        cancel: &cancel,
                        live: &live,
                    };
                    downloader::download(ctx, &f).await
                }
                Err(e) => Err(Failure::Error(e.to_string())),
            };

            let received = live.received.load(Ordering::Relaxed) as i64;
            let _ = me.db.set_file_progress(f.id, received);
            let _ = match result {
                Ok(Outcome::Done) => {
                    log::info!("job {} xong: {} ({} byte)", f.job_id, f.rel_path, f.size);
                    me.db.set_file_status(f.id, "done", None)
                }
                Ok(Outcome::Skipped) => {
                    log::info!("job {} bỏ qua (đã có): {}", f.job_id, f.rel_path);
                    me.db.set_file_status(f.id, "skipped", Some("Đã có file giống trên ổ"))
                }
                Err(Failure::Canceled) => {
                    // Trạng thái file đã được pause_job/cancel_job đặt sẵn.
                    Ok(())
                }
                Err(Failure::Error(m)) => {
                    log::warn!("job {} lỗi file {}: {m}", f.job_id, f.rel_path);
                    me.db.set_file_status(f.id, "failed", Some(&m))
                }
            };
            me.active.lock().unwrap().remove(&f.id);
            let _ = me.db.refresh_job_completion(f.job_id);
            me.jobs_changed();
            me.wake();
        });
    }

    /// Mỗi 0,5s gửi tiến độ; mỗi 2s lưu tiến độ xuống DB để chạy tiếp được.
    async fn ticker(self: Arc<Self>) {
        let mut last: HashMap<i64, (u64, Instant)> = HashMap::new();
        let mut speeds: HashMap<i64, u64> = HashMap::new();
        let mut tick = 0u64;
        loop {
            tokio::time::sleep(Duration::from_millis(500)).await;
            tick += 1;
            let mut files = Vec::new();
            let mut persist = Vec::new();
            {
                let active = self.active.lock().unwrap();
                for (id, a) in active.iter() {
                    let received = a.live.received.load(Ordering::Relaxed);
                    let now = Instant::now();
                    let (prev, t) = last.get(id).copied().unwrap_or((received, now));
                    let dt = now.duration_since(t).as_secs_f64();
                    if dt >= 1.0 {
                        let inst = (received.saturating_sub(prev)) as f64 / dt;
                        // Làm mượt để số tốc độ không nhảy liên tục.
                        let s = speeds.entry(*id).or_insert(inst as u64);
                        *s = (*s as f64 * 0.6 + inst * 0.4) as u64;
                        last.insert(*id, (received, now));
                    } else if !last.contains_key(id) {
                        last.insert(*id, (received, now));
                    }
                    files.push(FileProgress {
                        file_id: *id,
                        job_id: a.job_id,
                        name: a.name.clone(),
                        size: a.size,
                        received,
                        speed: *speeds.get(id).unwrap_or(&0),
                        phase: *a.live.phase.lock().unwrap(),
                    });
                    if tick % 4 == 0 {
                        persist.push((*id, received as i64, a.live.chunk_snapshot()));
                    }
                }
                last.retain(|id, _| active.contains_key(id));
                speeds.retain(|id, _| active.contains_key(id));
            }
            for (id, received, chunks) in persist {
                let _ = self.db.set_file_progress(id, received);
                let _ = self.db.save_chunk_progress(id, &chunks);
            }
            let total_speed = files.iter().map(|f| f.speed).sum();
            let _ = self.app.emit("transfer-progress", ProgressEvent { files, total_speed });
        }
    }

    fn cancel_job_tasks(&self, job_id: i64) {
        for a in self.active.lock().unwrap().values() {
            if a.job_id == job_id {
                a.cancel.cancel();
            }
        }
    }

    // ---------- điều khiển job ----------

    /// Tạo job: quét Drive ở nền, kiểm tra ổ đích, rồi đưa vào hàng chờ.
    pub fn create_job(self: &Arc<Self>, email: String, ids: Vec<String>, title: String, dest: String) -> AppResult<i64> {
        let job_id = self.db.create_job(&email, &title, &dest)?;
        log::info!("job {job_id} tạo: {} mục → {dest}", ids.len());
        self.jobs_changed();
        let me = self.clone();
        tauri::async_runtime::spawn(async move {
            if let Err(e) = me.prepare_job(job_id, &email, &ids, &dest).await {
                log::error!("job {job_id} quét thất bại: {e}");
                let _ = me.db.set_job_status(job_id, "failed", Some(&e.to_string()));
            }
            me.jobs_changed();
            me.wake();
        });
        Ok(job_id)
    }

    async fn prepare_job(&self, job_id: i64, email: &str, ids: &[String], dest: &str) -> AppResult<()> {
        struct Emit<'a>(&'a AppHandle, i64);
        impl ScanProgress for Emit<'_> {
            fn on_progress(&self, files: usize, folders: usize) {
                let _ = self.0.emit("scan-progress", ScanEvent { job_id: self.1, files, folders });
            }
        }
        let scan = walker::scan(&self.drive, email, ids, &Emit(&self.app, job_id)).await?;
        let mut notes: Vec<String> = Vec::new();
        if !scan.skipped.is_empty() {
            notes.push(format!(
                "Bỏ qua {} file Google Docs/Sheets/Slides (không có file gốc)",
                scan.skipped.len()
            ));
        }

        let vol = disk::volume_for(std::path::Path::new(dest));
        let (ok_files, too_big): (Vec<NewFile>, Vec<NewFile>) = match &vol {
            Some(v) if disk::is_fat32(&v.file_system) => {
                scan.files.into_iter().partition(|f| (f.size as u64) <= disk::FAT32_MAX)
            }
            _ => (scan.files, Vec::new()),
        };
        self.db.insert_files(job_id, &ok_files)?;
        if !too_big.is_empty() {
            self.db.insert_files(job_id, &too_big)?;
            for f in self.db.job_files(job_id)? {
                if (f.size as u64) > disk::FAT32_MAX {
                    self.db.set_file_status(
                        f.id,
                        "failed",
                        Some("File trên 4GB, ổ FAT32 không chứa được. Format ổ sang exFAT/APFS/NTFS."),
                    )?;
                }
            }
            notes.push(format!("{} file trên 4GB không ghi được vào ổ FAT32", too_big.len()));
        }

        let need: u64 = ok_files.iter().map(|f| f.size as u64).sum();
        let note = if notes.is_empty() { None } else { Some(notes.join(". ")) };
        if let Some(v) = &vol {
            // Chừa 200MB cho hệ thống.
            if need + 200 * 1024 * 1024 > v.available {
                let m = format!(
                    "Ổ không đủ chỗ: cần {}, còn trống {}. Dọn ổ rồi bấm Tiếp tục.",
                    disk::fmt_bytes(need),
                    disk::fmt_bytes(v.available)
                );
                self.db.set_job_files_status(job_id, &["queued"], "paused")?;
                self.db.set_job_status(job_id, "paused", Some(&m))?;
                return Ok(());
            }
        }
        self.db.set_job_status(job_id, "active", note.as_deref())?;
        self.db.refresh_job_completion(job_id)?;
        Ok(())
    }

    pub fn pause_job(&self, job_id: i64) -> AppResult<()> {
        self.db.set_job_status(job_id, "paused", None)?;
        self.db.set_job_files_status(job_id, &["queued", "downloading", "verifying"], "paused")?;
        self.cancel_job_tasks(job_id);
        self.jobs_changed();
        Ok(())
    }

    pub fn resume_job(&self, job_id: i64) -> AppResult<()> {
        self.db.set_job_files_status(job_id, &["paused"], "queued")?;
        self.db.set_job_status(job_id, "active", None)?;
        self.db.refresh_job_completion(job_id)?;
        self.jobs_changed();
        self.wake();
        Ok(())
    }

    pub fn retry_failed(&self, job_id: i64) -> AppResult<()> {
        self.db.set_job_files_status(job_id, &["failed", "canceled"], "queued")?;
        self.db.set_job_status(job_id, "active", None)?;
        self.db.refresh_job_completion(job_id)?;
        self.jobs_changed();
        self.wake();
        Ok(())
    }

    pub fn cancel_job(&self, job_id: i64) -> AppResult<()> {
        self.db.set_job_status(job_id, "canceled", None)?;
        self.db.set_job_files_status(job_id, &["queued", "downloading", "verifying", "paused"], "canceled")?;
        self.cancel_job_tasks(job_id);
        self.jobs_changed();
        Ok(())
    }

    /// Xóa job khỏi danh sách (không xóa file đã tải xong).
    pub fn remove_job(&self, job_id: i64) -> AppResult<()> {
        self.cancel_job_tasks(job_id);
        self.db.delete_job(job_id)?;
        self.jobs_changed();
        Ok(())
    }
}
