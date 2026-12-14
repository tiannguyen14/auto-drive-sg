mod auth;
mod commands;
mod db;
mod disk;
mod drive;
mod error;
mod settings;
mod system;
mod transfer;

use std::sync::Arc;
use std::time::Duration;
use tauri::Manager;

pub struct AppState {
    pub db: db::Db,
    pub auth: Arc<auth::Auth>,
    pub drive: drive::Drive,
    pub transfers: Arc<transfer::TransferManager>,
}

pub fn run() {
    tauri::Builder::default()
        .plugin(
            tauri_plugin_log::Builder::new()
                .targets([
                    tauri_plugin_log::Target::new(tauri_plugin_log::TargetKind::Stdout),
                    tauri_plugin_log::Target::new(tauri_plugin_log::TargetKind::LogDir {
                        file_name: Some("autodrive".into()),
                    }),
                ])
                .level(log::LevelFilter::Info)
                .level_for("reqwest", log::LevelFilter::Warn)
                .level_for("hyper", log::LevelFilter::Warn)
                .max_file_size(5_000_000)
                .rotation_strategy(tauri_plugin_log::RotationStrategy::KeepOne)
                .timezone_strategy(tauri_plugin_log::TimezoneStrategy::UseLocal)
                .build(),
        )
        .plugin(tauri_plugin_updater::Builder::new().build())
        .plugin(tauri_plugin_process::init())
        .plugin(tauri_plugin_dialog::init())
        .plugin(tauri_plugin_opener::init())
        .setup(|app| {
            let data_dir = app.path().app_data_dir()?;
            let config_dir = app.path().app_config_dir()?;
            std::fs::create_dir_all(&data_dir)?;
            std::fs::create_dir_all(&config_dir)?;

            let db = db::Db::open(&data_dir.join("autodrive.db"))?;
            // HTTP/1.1: mỗi đoạn tải là một kết nối TCP riêng. HTTP/2 sẽ dồn hết vào một kết nối,
            // mất tác dụng tải nhiều luồng.
            let http = reqwest::Client::builder()
                .user_agent(concat!("AutoDriveSG/", env!("CARGO_PKG_VERSION")))
                .http1_only()
                .connect_timeout(Duration::from_secs(20))
                .pool_max_idle_per_host(32)
                .build()?;

            let auth = Arc::new(auth::Auth::new(http.clone(), db.clone(), config_dir));
            let drive = drive::Drive::new(http, auth.clone());
            let transfers = transfer::TransferManager::new(app.handle().clone(), db.clone(), drive.clone());
            transfers.start();
            log::info!("Auto Drive SG {} khởi động ({} {})", env!("CARGO_PKG_VERSION"), std::env::consts::OS, std::env::consts::ARCH);

            app.manage(AppState { db, auth, drive, transfers });
            Ok(())
        })
        .invoke_handler(tauri::generate_handler![
            commands::app_info,
            commands::import_client_file,
            commands::login,
            commands::cancel_login,
            commands::logout,
            commands::list_accounts,
            commands::drive_list,
            commands::drive_resolve_link,
            commands::list_volumes,
            commands::list_dir,
            commands::create_dir,
            commands::volume_for,
            commands::create_download_job,
            commands::create_upload_job,
            commands::create_copy_job,
            commands::drive_create_folder,
            commands::list_jobs,
            commands::job_files,
            commands::pause_job,
            commands::resume_job,
            commands::retry_failed,
            commands::cancel_job,
            commands::remove_job,
            commands::get_settings,
            commands::save_settings,
            commands::read_log,
            commands::log_path,
        ])
        .run(tauri::generate_context!())
        .expect("Không khởi động được Auto Drive SG");
}
