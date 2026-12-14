import { invoke } from "@tauri-apps/api/core";
import { listen } from "@tauri-apps/api/event";

export const api = {
  appInfo: () => invoke("app_info"),
  importClientFile: (path) => invoke("import_client_file", { path }),

  login: () => invoke("login"),
  cancelLogin: () => invoke("cancel_login"),
  logout: (email) => invoke("logout", { email }),
  listAccounts: () => invoke("list_accounts"),

  driveList: (email, location) => invoke("drive_list", { email, location }),
  driveResolveLink: (email, link) => invoke("drive_resolve_link", { email, link }),

  listVolumes: () => invoke("list_volumes"),
  listDir: (path) => invoke("list_dir", { path }),
  createDir: (parent, name) => invoke("create_dir", { parent, name }),
  volumeFor: (path) => invoke("volume_for", { path }),

  createDownloadJob: (email, ids, title, dest) =>
    invoke("create_download_job", { email, ids, title, dest }),
  createUploadJob: (email, paths, title, dest, destLabel) =>
    invoke("create_upload_job", { email, paths, title, dest, destLabel }),
  createCopyJob: (email, ids, title, dest, destLabel) =>
    invoke("create_copy_job", { email, ids, title, dest, destLabel }),
  driveCreateFolder: (email, parent, name) => invoke("drive_create_folder", { email, parent, name }),
  listJobs: () => invoke("list_jobs"),
  jobFiles: (jobId) => invoke("job_files", { jobId }),
  pauseJob: (jobId) => invoke("pause_job", { jobId }),
  resumeJob: (jobId) => invoke("resume_job", { jobId }),
  retryFailed: (jobId) => invoke("retry_failed", { jobId }),
  cancelJob: (jobId) => invoke("cancel_job", { jobId }),
  removeJob: (jobId) => invoke("remove_job", { jobId }),

  getSettings: () => invoke("get_settings"),
  saveSettings: (settings) => invoke("save_settings", { settings }),

  readLog: () => invoke("read_log"),
  logPath: () => invoke("log_path"),
};

export const on = (event, cb) => listen(event, (e) => cb(e.payload));

export function fmtBytes(b) {
  if (b == null) return "—";
  const u = ["B", "KB", "MB", "GB", "TB"];
  let i = 0;
  let v = b;
  while (v >= 1024 && i < u.length - 1) {
    v /= 1024;
    i++;
  }
  return `${v.toFixed(i === 0 ? 0 : 1)} ${u[i]}`;
}

export function fmtSpeed(bps) {
  return bps ? `${fmtBytes(bps)}/s` : "";
}

export function fmtEta(remaining, bps) {
  if (!bps || remaining <= 0) return "";
  const s = Math.round(remaining / bps);
  if (s < 60) return `${s}s`;
  if (s < 3600) return `${Math.floor(s / 60)}p ${s % 60}s`;
  return `${Math.floor(s / 3600)}h ${Math.floor((s % 3600) / 60)}p`;
}

export function fmtDate(iso) {
  if (!iso) return "";
  const d = typeof iso === "number" ? new Date(iso * 1000) : new Date(iso);
  return d.toLocaleDateString("vi-VN") + " " + d.toLocaleTimeString("vi-VN", { hour: "2-digit", minute: "2-digit" });
}

/** Lỗi từ Rust là chuỗi; lỗi JS là Error. */
export const errText = (e) => (typeof e === "string" ? e : e?.message ?? String(e));
