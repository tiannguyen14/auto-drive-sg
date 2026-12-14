//! SQLite: tài khoản, cài đặt, job tải và từng file/đoạn (chunk) để chạy tiếp khi app tắt giữa chừng.

use rusqlite::{params, Connection, OptionalExtension};
use serde::{Deserialize, Serialize};
use std::path::Path;
use std::sync::{Arc, Mutex};

#[derive(Clone)]
pub struct Db(Arc<Mutex<Connection>>);

const SCHEMA: &str = r#"
PRAGMA journal_mode = WAL;
PRAGMA foreign_keys = ON;

CREATE TABLE IF NOT EXISTS accounts (
    email       TEXT PRIMARY KEY,
    name        TEXT,
    picture     TEXT,
    added_at    TEXT NOT NULL DEFAULT (datetime('now'))
);

CREATE TABLE IF NOT EXISTS settings (
    key   TEXT PRIMARY KEY,
    value TEXT NOT NULL
);

CREATE TABLE IF NOT EXISTS jobs (
    id          INTEGER PRIMARY KEY AUTOINCREMENT,
    account     TEXT NOT NULL,
    title       TEXT NOT NULL,
    dest_root   TEXT NOT NULL,
    status      TEXT NOT NULL,          -- scanning | active | paused | done | failed | canceled
    error       TEXT,
    created_at  TEXT NOT NULL DEFAULT (datetime('now'))
);

CREATE TABLE IF NOT EXISTS files (
    id            INTEGER PRIMARY KEY AUTOINCREMENT,
    job_id        INTEGER NOT NULL REFERENCES jobs(id) ON DELETE CASCADE,
    drive_id      TEXT NOT NULL,
    name          TEXT NOT NULL,
    rel_path      TEXT NOT NULL,        -- đường dẫn tương đối so với dest_root, dùng '/'
    size          INTEGER NOT NULL,
    md5           TEXT,
    modified_time TEXT,
    status        TEXT NOT NULL,        -- queued | downloading | verifying | done | skipped | failed | paused | canceled
    bytes_done    INTEGER NOT NULL DEFAULT 0,
    error         TEXT
);
CREATE INDEX IF NOT EXISTS idx_files_job ON files(job_id);
CREATE INDEX IF NOT EXISTS idx_files_status ON files(status);

-- Thư mục đã tạo trên Drive cho job tải lên / sao chép (để chạy tiếp không tạo trùng).
CREATE TABLE IF NOT EXISTS folders (
    job_id    INTEGER NOT NULL REFERENCES jobs(id) ON DELETE CASCADE,
    rel_dir   TEXT NOT NULL,
    drive_id  TEXT NOT NULL,
    PRIMARY KEY (job_id, rel_dir)
);

CREATE TABLE IF NOT EXISTS chunks (
    file_id   INTEGER NOT NULL REFERENCES files(id) ON DELETE CASCADE,
    idx       INTEGER NOT NULL,
    start     INTEGER NOT NULL,
    end_incl  INTEGER NOT NULL,
    done      INTEGER NOT NULL DEFAULT 0,
    PRIMARY KEY (file_id, idx)
);
"#;

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Account {
    pub email: String,
    pub name: Option<String>,
    pub picture: Option<String>,
}

/// Cột thêm sau bản đầu: (bảng, cột, định nghĩa).
const MIGRATIONS: &[(&str, &str, &str)] = &[
    // download | upload | copy
    ("jobs", "kind", "TEXT NOT NULL DEFAULT 'download'"),
    // Tên hiển thị của nơi đến trên Drive (dest_root lúc đó là id folder).
    ("jobs", "dest_label", "TEXT"),
    // Đường dẫn file trên máy (job tải lên).
    ("files", "src", "TEXT"),
    // Phiên tải lên resumable của Google, để chạy tiếp khi đứt.
    ("files", "upload_url", "TEXT"),
];

#[derive(Debug, Clone, Serialize)]
pub struct JobRow {
    pub id: i64,
    pub kind: String,
    pub account: String,
    pub title: String,
    pub dest_root: String,
    pub dest_label: Option<String>,
    pub status: String,
    pub error: Option<String>,
    pub created_at: String,
    pub total_files: i64,
    pub done_files: i64,
    pub failed_files: i64,
    pub total_bytes: i64,
    pub done_bytes: i64,
    /// Tiến độ theo từng mục gốc đã chọn (folder/file cấp cao nhất).
    pub sources: Vec<SourceRow>,
}

#[derive(Debug, Clone, Serialize)]
pub struct SourceRow {
    pub name: String,
    pub total_files: i64,
    pub done_files: i64,
    pub failed_files: i64,
    pub total_bytes: i64,
    pub done_bytes: i64,
}

/// Mục gốc của một file = đoạn đầu của rel_path.
pub fn source_of(rel_path: &str) -> &str {
    rel_path.split('/').next().unwrap_or(rel_path)
}

#[derive(Debug, Clone, Serialize)]
pub struct FileRow {
    pub id: i64,
    pub job_id: i64,
    pub drive_id: String,
    pub name: String,
    pub rel_path: String,
    pub size: i64,
    pub md5: Option<String>,
    pub modified_time: Option<String>,
    pub status: String,
    pub bytes_done: i64,
    pub error: Option<String>,
    pub src: Option<String>,
    #[serde(skip)]
    pub upload_url: Option<String>,
}

/// Thông tin job cần để chạy một file.
pub struct JobInfo {
    pub kind: String,
    pub account: String,
    pub dest_root: String,
}

#[derive(Debug, Clone)]
pub struct ChunkRow {
    pub idx: i64,
    pub start: i64,
    pub end_incl: i64,
    pub done: i64,
}

/// File mới để chèn vào job.
pub struct NewFile {
    /// Id file nguồn trên Drive (tải về, sao chép). Rỗng với tải lên.
    pub drive_id: String,
    /// Đường dẫn trên máy (tải lên).
    pub src: Option<String>,
    pub name: String,
    pub rel_path: String,
    pub size: i64,
    pub md5: Option<String>,
    pub modified_time: Option<String>,
}

fn file_from_row(r: &rusqlite::Row) -> rusqlite::Result<FileRow> {
    Ok(FileRow {
        id: r.get(0)?,
        job_id: r.get(1)?,
        drive_id: r.get(2)?,
        name: r.get(3)?,
        rel_path: r.get(4)?,
        size: r.get(5)?,
        md5: r.get(6)?,
        modified_time: r.get(7)?,
        status: r.get(8)?,
        bytes_done: r.get(9)?,
        error: r.get(10)?,
        src: r.get(11)?,
        upload_url: r.get(12)?,
    })
}

const FILE_COLS: &str =
    "id, job_id, drive_id, name, rel_path, size, md5, modified_time, status, bytes_done, error, src, upload_url";

impl Db {
    pub fn open(path: &Path) -> rusqlite::Result<Self> {
        let conn = Connection::open(path)?;
        conn.execute_batch(SCHEMA)?;
        for (table, col, def) in MIGRATIONS {
            let has: bool = conn
                .prepare(&format!("SELECT 1 FROM pragma_table_info('{table}') WHERE name=?1"))?
                .exists([col])?;
            if !has {
                conn.execute_batch(&format!("ALTER TABLE {table} ADD COLUMN {col} {def}"))?;
            }
        }
        // App bị tắt ngang: những file đang tải/kiểm tra quay lại hàng chờ.
        conn.execute(
            "UPDATE files SET status='queued' WHERE status IN ('downloading','verifying')",
            [],
        )?;
        Ok(Db(Arc::new(Mutex::new(conn))))
    }

    fn c(&self) -> std::sync::MutexGuard<'_, Connection> {
        self.0.lock().unwrap_or_else(|e| e.into_inner())
    }

    // ---------- accounts ----------
    pub fn upsert_account(&self, a: &Account) -> rusqlite::Result<()> {
        self.c().execute(
            "INSERT INTO accounts(email,name,picture) VALUES (?1,?2,?3)
             ON CONFLICT(email) DO UPDATE SET name=excluded.name, picture=excluded.picture",
            params![a.email, a.name, a.picture],
        )?;
        Ok(())
    }

    pub fn accounts(&self) -> rusqlite::Result<Vec<Account>> {
        let c = self.c();
        let mut st = c.prepare("SELECT email,name,picture FROM accounts ORDER BY added_at")?;
        let rows = st
            .query_map([], |r| {
                Ok(Account { email: r.get(0)?, name: r.get(1)?, picture: r.get(2)? })
            })?
            .collect();
        rows
    }

    pub fn remove_account(&self, email: &str) -> rusqlite::Result<()> {
        self.c().execute("DELETE FROM accounts WHERE email=?1", [email])?;
        Ok(())
    }

    // ---------- settings ----------
    pub fn get_setting(&self, key: &str) -> rusqlite::Result<Option<String>> {
        self.c()
            .query_row("SELECT value FROM settings WHERE key=?1", [key], |r| r.get(0))
            .optional()
    }

    pub fn set_setting(&self, key: &str, value: &str) -> rusqlite::Result<()> {
        self.c().execute(
            "INSERT INTO settings(key,value) VALUES (?1,?2)
             ON CONFLICT(key) DO UPDATE SET value=excluded.value",
            params![key, value],
        )?;
        Ok(())
    }

    // ---------- jobs ----------
    pub fn create_job(
        &self,
        kind: &str,
        account: &str,
        title: &str,
        dest_root: &str,
        dest_label: Option<&str>,
    ) -> rusqlite::Result<i64> {
        let c = self.c();
        c.execute(
            "INSERT INTO jobs(kind,account,title,dest_root,dest_label,status) VALUES (?1,?2,?3,?4,?5,'scanning')",
            params![kind, account, title, dest_root, dest_label],
        )?;
        Ok(c.last_insert_rowid())
    }

    pub fn set_job_status(&self, id: i64, status: &str, error: Option<&str>) -> rusqlite::Result<()> {
        self.c().execute(
            "UPDATE jobs SET status=?2, error=?3 WHERE id=?1",
            params![id, status, error],
        )?;
        Ok(())
    }

    pub fn insert_files(&self, job_id: i64, files: &[NewFile]) -> rusqlite::Result<()> {
        let mut c = self.c();
        let tx = c.transaction()?;
        {
            let mut st = tx.prepare(
                "INSERT INTO files(job_id,drive_id,name,rel_path,size,md5,modified_time,status,src)
                 VALUES (?1,?2,?3,?4,?5,?6,?7,'queued',?8)",
            )?;
            for f in files {
                st.execute(params![
                    job_id, f.drive_id, f.name, f.rel_path, f.size, f.md5, f.modified_time, f.src
                ])?;
            }
        }
        tx.commit()
    }

    pub fn jobs(&self) -> rusqlite::Result<Vec<JobRow>> {
        let c = self.c();
        let mut st = c.prepare(
            "SELECT j.id, j.account, j.title, j.dest_root, j.status, j.error, j.created_at, j.kind, j.dest_label,
                    COUNT(f.id),
                    COALESCE(SUM(f.status IN ('done','skipped')),0),
                    COALESCE(SUM(f.status = 'failed'),0),
                    COALESCE(SUM(f.size),0),
                    -- File đang tải không tính ở đây: giao diện cộng số trực tiếp từ sự kiện tiến độ.
                    COALESCE(SUM(CASE WHEN f.status IN ('done','skipped') THEN f.size
                                      WHEN f.status IN ('downloading','verifying') THEN 0
                                      ELSE f.bytes_done END),0)
             FROM jobs j LEFT JOIN files f ON f.job_id = j.id
             GROUP BY j.id ORDER BY j.id DESC LIMIT 200",
        )?;
        let rows = st
            .query_map([], |r| {
                Ok(JobRow {
                    id: r.get(0)?,
                    account: r.get(1)?,
                    title: r.get(2)?,
                    dest_root: r.get(3)?,
                    status: r.get(4)?,
                    error: r.get(5)?,
                    created_at: r.get(6)?,
                    kind: r.get(7)?,
                    dest_label: r.get(8)?,
                    total_files: r.get(9)?,
                    done_files: r.get(10)?,
                    failed_files: r.get(11)?,
                    total_bytes: r.get(12)?,
                    done_bytes: r.get(13)?,
                    sources: Vec::new(),
                })
            })?
            .collect::<rusqlite::Result<Vec<_>>>()?;
        drop(st);

        // Gom theo mục gốc. Cùng cách tính done_bytes như trên.
        let mut st = c.prepare(
            "SELECT job_id,
                    CASE WHEN instr(rel_path,'/')>0 THEN substr(rel_path,1,instr(rel_path,'/')-1) ELSE rel_path END AS src,
                    COUNT(*),
                    COALESCE(SUM(status IN ('done','skipped')),0),
                    COALESCE(SUM(status = 'failed'),0),
                    COALESCE(SUM(size),0),
                    COALESCE(SUM(CASE WHEN status IN ('done','skipped') THEN size
                                      WHEN status IN ('downloading','verifying') THEN 0
                                      ELSE bytes_done END),0)
             FROM files WHERE job_id IN (SELECT id FROM jobs ORDER BY id DESC LIMIT 200)
             GROUP BY job_id, src ORDER BY job_id, MIN(id)",
        )?;
        let mut by_job: std::collections::HashMap<i64, Vec<SourceRow>> = Default::default();
        let srcs = st.query_map([], |r| {
            Ok((
                r.get::<_, i64>(0)?,
                SourceRow {
                    name: r.get(1)?,
                    total_files: r.get(2)?,
                    done_files: r.get(3)?,
                    failed_files: r.get(4)?,
                    total_bytes: r.get(5)?,
                    done_bytes: r.get(6)?,
                },
            ))
        })?;
        for s in srcs {
            let (job, row) = s?;
            by_job.entry(job).or_default().push(row);
        }
        Ok(rows
            .into_iter()
            .map(|mut j| {
                j.sources = by_job.remove(&j.id).unwrap_or_default();
                j
            })
            .collect())
    }

    pub fn job_info(&self, job_id: i64) -> rusqlite::Result<JobInfo> {
        self.c().query_row(
            "SELECT kind, account, dest_root FROM jobs WHERE id=?1",
            [job_id],
            |r| Ok(JobInfo { kind: r.get(0)?, account: r.get(1)?, dest_root: r.get(2)? }),
        )
    }

    pub fn set_upload_url(&self, file_id: i64, url: Option<&str>) -> rusqlite::Result<()> {
        self.c().execute("UPDATE files SET upload_url=?2 WHERE id=?1", params![file_id, url])?;
        Ok(())
    }

    // ---------- thư mục đã tạo trên Drive ----------
    pub fn folder_id(&self, job_id: i64, rel_dir: &str) -> rusqlite::Result<Option<String>> {
        self.c()
            .query_row(
                "SELECT drive_id FROM folders WHERE job_id=?1 AND rel_dir=?2",
                params![job_id, rel_dir],
                |r| r.get(0),
            )
            .optional()
    }

    pub fn save_folder_id(&self, job_id: i64, rel_dir: &str, drive_id: &str) -> rusqlite::Result<()> {
        self.c().execute(
            "INSERT OR REPLACE INTO folders(job_id,rel_dir,drive_id) VALUES (?1,?2,?3)",
            params![job_id, rel_dir, drive_id],
        )?;
        Ok(())
    }

    pub fn job_files(&self, job_id: i64) -> rusqlite::Result<Vec<FileRow>> {
        let c = self.c();
        let mut st = c.prepare(&format!(
            "SELECT {FILE_COLS} FROM files WHERE job_id=?1 ORDER BY rel_path"
        ))?;
        let rows = st.query_map([job_id], file_from_row)?.collect();
        rows
    }

    /// Lấy file kế tiếp trong hàng chờ (job đang active) và đánh dấu 'downloading'.
    pub fn claim_next_file(&self, exclude: &[i64]) -> rusqlite::Result<Option<FileRow>> {
        let c = self.c();
        let ex = if exclude.is_empty() {
            String::new()
        } else {
            format!(
                " AND f.id NOT IN ({})",
                exclude.iter().map(|i| i.to_string()).collect::<Vec<_>>().join(",")
            )
        };
        let row = c
            .query_row(
                &format!(
                    "SELECT f.{} FROM files f JOIN jobs j ON j.id=f.job_id
                     WHERE f.status='queued' AND j.status='active'{ex}
                     ORDER BY j.id, f.id LIMIT 1",
                    FILE_COLS.replace(", ", ", f.")
                ),
                [],
                file_from_row,
            )
            .optional()?;
        if let Some(f) = &row {
            c.execute("UPDATE files SET status='downloading', error=NULL WHERE id=?1", [f.id])?;
        }
        Ok(row)
    }

    pub fn set_file_status(&self, id: i64, status: &str, error: Option<&str>) -> rusqlite::Result<()> {
        self.c().execute(
            "UPDATE files SET status=?2, error=?3 WHERE id=?1",
            params![id, status, error],
        )?;
        Ok(())
    }

    pub fn set_file_progress(&self, id: i64, bytes_done: i64) -> rusqlite::Result<()> {
        self.c()
            .execute("UPDATE files SET bytes_done=?2 WHERE id=?1", params![id, bytes_done])?;
        Ok(())
    }

    /// Đổi trạng thái hàng loạt file của một job (pause/resume/cancel/retry).
    pub fn set_job_files_status(&self, job_id: i64, from: &[&str], to: &str) -> rusqlite::Result<()> {
        let list = from.iter().map(|s| format!("'{s}'")).collect::<Vec<_>>().join(",");
        self.c().execute(
            &format!("UPDATE files SET status=?2, error=NULL WHERE job_id=?1 AND status IN ({list})"),
            params![job_id, to],
        )?;
        Ok(())
    }

    /// Job xong khi không còn file nào đang chờ/đang chạy.
    pub fn refresh_job_completion(&self, job_id: i64) -> rusqlite::Result<Option<String>> {
        let c = self.c();
        let (pending, failed): (i64, i64) = c.query_row(
            "SELECT COALESCE(SUM(status IN ('queued','downloading','verifying')),0),
                    COALESCE(SUM(status='failed'),0)
             FROM files WHERE job_id=?1",
            [job_id],
            |r| Ok((r.get(0)?, r.get(1)?)),
        )?;
        let status: String =
            c.query_row("SELECT status FROM jobs WHERE id=?1", [job_id], |r| r.get(0))?;
        if status == "active" && pending == 0 {
            let new = if failed > 0 { "failed" } else { "done" };
            c.execute("UPDATE jobs SET status=?2 WHERE id=?1", params![job_id, new])?;
            return Ok(Some(new.to_string()));
        }
        Ok(None)
    }

    pub fn delete_job(&self, job_id: i64) -> rusqlite::Result<()> {
        self.c().execute("DELETE FROM jobs WHERE id=?1", [job_id])?;
        Ok(())
    }

    // ---------- chunks ----------
    pub fn chunks(&self, file_id: i64) -> rusqlite::Result<Vec<ChunkRow>> {
        let c = self.c();
        let mut st = c.prepare(
            "SELECT idx,start,end_incl,done FROM chunks WHERE file_id=?1 ORDER BY idx",
        )?;
        let rows = st
            .query_map([file_id], |r| {
                Ok(ChunkRow { idx: r.get(0)?, start: r.get(1)?, end_incl: r.get(2)?, done: r.get(3)? })
            })?
            .collect();
        rows
    }

    pub fn replace_chunks(&self, file_id: i64, chunks: &[ChunkRow]) -> rusqlite::Result<()> {
        let mut c = self.c();
        let tx = c.transaction()?;
        tx.execute("DELETE FROM chunks WHERE file_id=?1", [file_id])?;
        {
            let mut st = tx.prepare(
                "INSERT INTO chunks(file_id,idx,start,end_incl,done) VALUES (?1,?2,?3,?4,?5)",
            )?;
            for ch in chunks {
                st.execute(params![file_id, ch.idx, ch.start, ch.end_incl, ch.done])?;
            }
        }
        tx.commit()
    }

    pub fn save_chunk_progress(&self, file_id: i64, done: &[(i64, i64)]) -> rusqlite::Result<()> {
        let mut c = self.c();
        let tx = c.transaction()?;
        {
            let mut st = tx.prepare("UPDATE chunks SET done=?3 WHERE file_id=?1 AND idx=?2")?;
            for (idx, d) in done {
                st.execute(params![file_id, idx, d])?;
            }
        }
        tx.commit()
    }

    pub fn clear_chunks(&self, file_id: i64) -> rusqlite::Result<()> {
        self.c().execute("DELETE FROM chunks WHERE file_id=?1", [file_id])?;
        Ok(())
    }
}
