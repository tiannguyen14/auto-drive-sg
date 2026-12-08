//! Đăng nhập Google cho app desktop: OAuth loopback (127.0.0.1) + PKCE.
//! Refresh token nằm trong Keychain (Mac) / Credential Manager (Windows).

use crate::db::{Account, Db};
use crate::error::{msg, AppResult};
use anyhow::Context;
use base64::engine::general_purpose::URL_SAFE_NO_PAD;
use base64::Engine;
use rand::RngCore;
use serde::Deserialize;
use sha2::{Digest, Sha256};
use std::collections::HashMap;
use std::path::PathBuf;
use std::time::{Duration, Instant};
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::TcpListener;
use tokio::sync::Mutex;

const KEYRING_SERVICE: &str = "vn.spacegray.autodrive";
const AUTH_URL: &str = "https://accounts.google.com/o/oauth2/v2/auth";
const TOKEN_URL: &str = "https://oauth2.googleapis.com/token";
const USERINFO_URL: &str = "https://www.googleapis.com/oauth2/v3/userinfo";
/// Quyền `drive` đầy đủ: cần cho tải về, và sau này cho copy Drive→Drive / tải lên.
const SCOPES: &str = "openid email profile https://www.googleapis.com/auth/drive";

#[derive(Debug, Clone)]
pub struct ClientConfig {
    pub client_id: String,
    pub client_secret: String,
}

#[derive(Deserialize)]
struct ClientFile {
    installed: Option<ClientInner>,
    web: Option<ClientInner>,
}
#[derive(Deserialize)]
struct ClientInner {
    client_id: String,
    client_secret: String,
}

#[derive(Deserialize)]
struct TokenResponse {
    access_token: String,
    expires_in: u64,
    refresh_token: Option<String>,
    /// Các quyền người dùng thật sự cấp (Google cho bỏ tick từng quyền).
    #[serde(default)]
    scope: String,
}

const DRIVE_SCOPE: &str = "https://www.googleapis.com/auth/drive";
pub const MISSING_DRIVE_SCOPE: &str = "Bạn chưa cấp quyền Google Drive cho app. Đăng xuất, đăng nhập lại và tick vào ô \"Xem, chỉnh sửa, tạo và xóa tất cả các tệp trên Google Drive\" ở màn hình xin quyền.";

#[derive(Deserialize)]
struct UserInfo {
    email: String,
    name: Option<String>,
    picture: Option<String>,
}

struct CachedToken {
    token: String,
    expires_at: Instant,
}

pub struct Auth {
    http: reqwest::Client,
    db: Db,
    client_file: PathBuf,
    cache: Mutex<HashMap<String, CachedToken>>,
    login_cancel: Mutex<Option<tokio_util::sync::CancellationToken>>,
}

impl Auth {
    pub fn new(http: reqwest::Client, db: Db, config_dir: PathBuf) -> Self {
        Auth {
            http,
            db,
            client_file: config_dir.join("google_client.json"),
            cache: Mutex::new(HashMap::new()),
            login_cancel: Mutex::new(None),
        }
    }

    /// Hủy lượt đăng nhập đang chờ (ví dụ Google chặn và không gọi về app).
    pub async fn cancel_login(&self) {
        if let Some(c) = self.login_cancel.lock().await.take() {
            c.cancel();
        }
    }

    pub fn client_file_path(&self) -> &PathBuf {
        &self.client_file
    }

    /// Đọc client OAuth: ưu tiên file google_client.json trong thư mục cấu hình,
    /// sau đó tới biến môi trường lúc build (GOOGLE_CLIENT_ID / GOOGLE_CLIENT_SECRET).
    pub fn client_config(&self) -> Option<ClientConfig> {
        if let Ok(text) = std::fs::read_to_string(&self.client_file) {
            if let Ok(f) = serde_json::from_str::<ClientFile>(&text) {
                if let Some(c) = f.installed.or(f.web) {
                    return Some(ClientConfig { client_id: c.client_id, client_secret: c.client_secret });
                }
            }
        }
        match (option_env!("GOOGLE_CLIENT_ID"), option_env!("GOOGLE_CLIENT_SECRET")) {
            (Some(id), Some(secret)) => {
                Some(ClientConfig { client_id: id.into(), client_secret: secret.into() })
            }
            _ => None,
        }
    }

    /// Chép file JSON tải từ Google Cloud Console vào thư mục cấu hình.
    pub fn import_client_file(&self, src: &str) -> AppResult<()> {
        let text = std::fs::read_to_string(src)?;
        let f: ClientFile = serde_json::from_str(&text)
            .map_err(|_| crate::error::AppError::Msg("File không đúng định dạng client OAuth của Google".into()))?;
        if f.installed.is_none() && f.web.is_none() {
            return msg("File không có mục \"installed\". Hãy tạo OAuth client loại Desktop app.");
        }
        if let Some(dir) = self.client_file.parent() {
            std::fs::create_dir_all(dir)?;
        }
        std::fs::write(&self.client_file, text)?;
        Ok(())
    }

    /// Mở trình duyệt để đăng nhập, chờ Google gọi lại về 127.0.0.1.
    pub async fn login(&self) -> AppResult<Account> {
        let Some(cfg) = self.client_config() else {
            return msg("Chưa có Google OAuth client. Vào Cài đặt → Nhập file client JSON.");
        };

        let verifier = random_b64(64);
        let challenge = URL_SAFE_NO_PAD.encode(Sha256::digest(verifier.as_bytes()));
        let state = random_b64(16);

        let listener = TcpListener::bind("127.0.0.1:0").await?;
        let redirect_uri = format!("http://127.0.0.1:{}", listener.local_addr()?.port());

        let mut url = url::Url::parse(AUTH_URL).unwrap();
        url.query_pairs_mut()
            .append_pair("client_id", &cfg.client_id)
            .append_pair("redirect_uri", &redirect_uri)
            .append_pair("response_type", "code")
            .append_pair("scope", SCOPES)
            .append_pair("code_challenge", &challenge)
            .append_pair("code_challenge_method", "S256")
            .append_pair("state", &state)
            .append_pair("access_type", "offline")
            .append_pair("prompt", "consent select_account");

        tauri_plugin_opener::open_url(url.as_str(), None::<&str>)
            .context("Không mở được trình duyệt")?;

        // Chờ trình duyệt gọi về, hết 5 phút, hoặc người dùng bấm Hủy trong app.
        let cancel = tokio_util::sync::CancellationToken::new();
        *self.login_cancel.lock().await = Some(cancel.clone());
        let waited = tokio::select! {
            r = tokio::time::timeout(Duration::from_secs(300), wait_for_code(&listener, &state)) => Some(r),
            _ = cancel.cancelled() => None,
        };
        *self.login_cancel.lock().await = None;
        let code = match waited {
            None => return msg("Đã hủy đăng nhập"),
            Some(Err(_)) => return msg("Hết thời gian chờ đăng nhập (5 phút)"),
            Some(Ok(r)) => r?,
        };

        let resp = self
            .http
            .post(TOKEN_URL)
            .form(&[
                ("client_id", cfg.client_id.as_str()),
                ("client_secret", cfg.client_secret.as_str()),
                ("code", code.as_str()),
                ("code_verifier", verifier.as_str()),
                ("grant_type", "authorization_code"),
                ("redirect_uri", redirect_uri.as_str()),
            ])
            .send()
            .await
            .context("Không gọi được máy chủ Google")?;
        if !resp.status().is_success() {
            let body = resp.text().await.unwrap_or_default();
            return msg(format!("Google từ chối đổi mã đăng nhập: {body}"));
        }
        let tok: TokenResponse = resp.json().await.context("Phản hồi token không hợp lệ")?;
        if !tok.scope.split_whitespace().any(|s| s == DRIVE_SCOPE) {
            // Người dùng bỏ tick quyền Drive: không lưu tài khoản, thu hồi token vừa cấp.
            let _ = self
                .http
                .post("https://oauth2.googleapis.com/revoke")
                .form(&[("token", tok.access_token.as_str())])
                .send()
                .await;
            return msg(MISSING_DRIVE_SCOPE);
        }
        let Some(refresh) = tok.refresh_token.clone() else {
            return msg("Google không trả refresh token. Gỡ quyền app trong tài khoản Google rồi đăng nhập lại.");
        };

        let info: UserInfo = self
            .http
            .get(USERINFO_URL)
            .bearer_auth(&tok.access_token)
            .send()
            .await
            .context("Không lấy được thông tin tài khoản")?
            .json()
            .await
            .context("Thông tin tài khoản không hợp lệ")?;

        keyring::Entry::new(KEYRING_SERVICE, &info.email)
            .and_then(|e| e.set_password(&refresh))
            .context("Không lưu được token vào Keychain")?;

        self.cache.lock().await.insert(
            info.email.clone(),
            CachedToken { token: tok.access_token, expires_at: expiry(tok.expires_in) },
        );

        let acc = Account { email: info.email, name: info.name, picture: info.picture };
        self.db.upsert_account(&acc)?;
        log::info!("đăng nhập thành công: {}", acc.email);
        Ok(acc)
    }

    pub async fn logout(&self, email: &str) -> AppResult<()> {
        log::info!("đăng xuất: {email}");
        self.cache.lock().await.remove(email);
        if let Ok(e) = keyring::Entry::new(KEYRING_SERVICE, email) {
            if let Ok(refresh) = e.get_password() {
                // Thu hồi token phía Google, lỗi cũng bỏ qua.
                let _ = self
                    .http
                    .post("https://oauth2.googleapis.com/revoke")
                    .form(&[("token", refresh.as_str())])
                    .send()
                    .await;
            }
            let _ = e.delete_credential();
        }
        self.db.remove_account(email)?;
        Ok(())
    }

    /// Access token còn hạn cho tài khoản, tự làm mới khi sắp hết hạn.
    pub async fn access_token(&self, email: &str) -> AppResult<String> {
        let mut cache = self.cache.lock().await;
        if let Some(c) = cache.get(email) {
            if c.expires_at > Instant::now() + Duration::from_secs(60) {
                return Ok(c.token.clone());
            }
        }
        let Some(cfg) = self.client_config() else {
            return msg("Chưa có Google OAuth client");
        };
        let refresh = keyring::Entry::new(KEYRING_SERVICE, email)
            .and_then(|e| e.get_password())
            .map_err(|_| crate::error::AppError::Msg(format!("Tài khoản {email} cần đăng nhập lại")))?;

        let resp = self
            .http
            .post(TOKEN_URL)
            .form(&[
                ("client_id", cfg.client_id.as_str()),
                ("client_secret", cfg.client_secret.as_str()),
                ("refresh_token", refresh.as_str()),
                ("grant_type", "refresh_token"),
            ])
            .send()
            .await
            .context("Không gọi được máy chủ Google")?;
        if !resp.status().is_success() {
            let body = resp.text().await.unwrap_or_default();
            if body.contains("invalid_grant") {
                return msg(format!("Phiên đăng nhập của {email} đã hết hạn, hãy đăng nhập lại"));
            }
            return msg(format!("Không làm mới được token: {body}"));
        }
        let tok: TokenResponse = resp.json().await.context("Phản hồi token không hợp lệ")?;
        let t = tok.access_token.clone();
        cache.insert(email.to_string(), CachedToken { token: tok.access_token, expires_at: expiry(tok.expires_in) });
        Ok(t)
    }

    /// Bỏ token trong bộ nhớ (khi gặp 401), lần gọi sau sẽ làm mới.
    pub async fn invalidate(&self, email: &str) {
        self.cache.lock().await.remove(email);
    }
}

fn expiry(secs: u64) -> Instant {
    Instant::now() + Duration::from_secs(secs)
}

fn random_b64(n: usize) -> String {
    let mut buf = vec![0u8; n];
    rand::thread_rng().fill_bytes(&mut buf);
    URL_SAFE_NO_PAD.encode(buf)
}

/// Nhận request GET /?code=...&state=... từ trình duyệt.
async fn wait_for_code(listener: &TcpListener, state: &str) -> AppResult<String> {
    loop {
        let (mut sock, _) = listener.accept().await?;
        let mut buf = vec![0u8; 8192];
        let n = sock.read(&mut buf).await.unwrap_or(0);
        let req = String::from_utf8_lossy(&buf[..n]);
        let path = req.lines().next().and_then(|l| l.split_whitespace().nth(1)).unwrap_or("/");
        let Ok(u) = url::Url::parse(&format!("http://127.0.0.1{path}")) else { continue };
        let q: HashMap<_, _> = u.query_pairs().into_owned().collect();

        // Trình duyệt hay gọi thêm /favicon.ico: bỏ qua.
        if !q.contains_key("code") && !q.contains_key("error") {
            let _ = sock.write_all(b"HTTP/1.1 404 Not Found\r\nContent-Length: 0\r\n\r\n").await;
            continue;
        }

        let (ok, body) = if let Some(err) = q.get("error") {
            (Err(format!("Đăng nhập bị hủy: {err}")), "Đăng nhập bị hủy. Bạn có thể đóng tab này.")
        } else if q.get("state").map(String::as_str) != Some(state) {
            (Err("Sai state, thử đăng nhập lại".to_string()), "Lỗi xác thực. Hãy thử lại trong app.")
        } else {
            (Ok(q["code"].clone()), "Đăng nhập xong. Quay lại Auto Drive SG nhé.")
        };
        let html = format!(
            "<!doctype html><meta charset=utf-8><title>Auto Drive SG</title>\
             <body style=\"font-family:system-ui;background:#16181d;color:#eee;display:grid;place-items:center;height:100vh\">\
             <h2>{body}</h2></body>"
        );
        let resp = format!(
            "HTTP/1.1 200 OK\r\nContent-Type: text/html; charset=utf-8\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{html}",
            html.len()
        );
        let _ = sock.write_all(resp.as_bytes()).await;
        let _ = sock.shutdown().await;
        return ok.map_err(crate::error::AppError::Msg);
    }
}
