# Auto Drive SG

App desktop (Mac + Windows) tải file **gốc** từ Google Drive thẳng về ổ cứng / USB: không bị Drive nén zip, không cắt thành nhiều tệp 2GB, không đi qua thư mục Downloads. Tải thư mục trên máy lên Drive, và sao chép file/folder của người khác vào Drive của mình ngay trên máy chủ Google.

## Cài đặt (cho người dùng)

Vào [Releases](../../releases/latest) và tải:
- **Mac** (chip M và Intel): file `.dmg`. Mở ra, kéo app vào Applications, rồi **chuột phải vào app → Open → Open**.
  Nếu báo app "bị hỏng", mở Terminal và chạy: `xattr -cr "/Applications/Auto Drive SG.app"`
- **Windows**: file `-setup.exe`. Nếu hiện "Windows protected your PC" thì bấm **More info → Run anyway**.

Lần đầu đăng nhập, Google hiện màn hình **"Google chưa xác minh ứng dụng này"**: bấm **Nâng cao → Đi tới Auto Drive SG (không an toàn)**, rồi ở màn hình xin quyền nhớ **tick ô Google Drive**. App chỉ đọc và tải file trên Drive của chính bạn.

App tự báo khi có bản mới, bấm **Cập nhật và khởi động lại** là xong.

## Cách hoạt động

Tải trên giao diện web Drive sẽ bị nén zip. App gọi thẳng Google Drive API (`files.get?alt=media`) cho từng file, nên nhận đúng file gốc, rồi dựng lại cây thư mục y như trên Drive.

- Mỗi file được ghi vào `<tên>.part`. Tải xong và md5 khớp với Drive thì mới đổi sang tên thật.
- Tiến độ của từng đoạn lưu trong SQLite. Tắt app, mất mạng hay rút ổ giữa chừng thì lần sau vẫn tải tiếp từ chỗ dở.
- Ổ APFS/HFS+: file lớn được chia thành nhiều đoạn, mỗi đoạn một kết nối. Ổ NTFS/exFAT/FAT32: mỗi file 1 kết nối (tránh bị hệ điều hành điền số 0), tốc độ lấy từ việc tải nhiều file cùng lúc.
- Kiểm tra trước khi tải: ổ còn đủ chỗ không, có file nào trên 4GB định ghi vào ổ FAT32 không.

**Tải lên Drive** (tick chọn file/thư mục bên Máy tính, mở thư mục đích bên Drive, bấm **Tải lên →**): mỗi file dùng một phiên tải lên resumable của Google, đẩy từng đoạn 16MB. Đứt mạng hay tắt app thì hỏi Google đã nhận tới đâu rồi đẩy tiếp. Giữ nguyên cấu trúc thư mục và ngày sửa của file, bỏ qua file ẩn/hệ thống (`.DS_Store`, `Thumbs.db`...). Xong thì đối chiếu md5 của Google với file trên máy.

**Sao chép vào Drive của tôi** (chọn file/folder bên Drive, kể cả của người khác, bấm **⧉ Sao chép…**, chọn thư mục đích): dùng `files.copy` nên Google sao chép ngay trên máy chủ, không tải về máy, không tốn mạng. Sao chép được cả Google Docs/Sheets. Giới hạn: chủ file có thể tắt quyền sao chép, và Google cho tối đa 750GB tải lên + sao chép mỗi ngày.

Với cả hai: thư mục cùng tên đã có ở nơi đến thì gộp vào. File trùng tên xử lý theo Cài đặt → "Khi file đã có" (ghi đè khi tải lên = thêm phiên bản mới cho file cũ; ghi đè khi sao chép = bỏ file cũ vào thùng rác).

## Ai dùng được

Phải đăng nhập bằng tài khoản Google mới vào được app (mở app lên chỉ có màn hình đăng nhập). OAuth app để ở **In production, chưa xác minh** (chốt 2026-12-09): Gmail nào cũng đăng nhập được, không cần thêm Test users, không bị hết phiên sau 7 ngày. Đổi lại:
- Người dùng thấy màn hình "Google chưa xác minh ứng dụng này" và phải bấm Nâng cao → Đi tới.
- Tối đa **100 người dùng tính cả đời app** (Google giới hạn app chưa xác minh dùng quyền Drive). Muốn hơn thì phải xin xác minh kèm đánh giá bảo mật CASA hằng năm.

Sau khi đăng nhập, tải được mọi thứ tài khoản đó xem được: My Drive, Được chia sẻ, Shared drives, và cả link công khai của người khác.

## Cài đặt Google OAuth (làm 1 lần, khoảng 5 phút)

1. Vào https://console.cloud.google.com → tạo project mới (ví dụ `auto-drive-sg`).
2. **APIs & Services → Library** → bật **Google Drive API**.
3. **APIs & Services → OAuth consent screen**:
   - User type: **External** (hoặc **Internal** nếu team dùng Google Workspace cùng domain; Internal thì không giới hạn user và không cần thêm test user).
   - Điền tên app và email, lưu lại.
   - Bấm **Publish app** để chuyển sang In production, bỏ qua bước xin xác minh. (Nếu muốn giới hạn người dùng thì để Testing và thêm email vào **Test users**.)
4. **APIs & Services → Credentials → Create credentials → OAuth client ID**:
   - Application type: **Desktop app**.
   - Tạo xong bấm **Download JSON**.
5. Mở app → ⚙ Cài đặt → **Nhập file client JSON** → chọn file vừa tải.
6. Bấm **Đăng nhập Google**.

> Nếu để Testing, Google bắt đăng nhập lại sau 7 ngày (refresh token hết hạn). In production thì không bị.
>
> File client JSON không phải bí mật tuyệt đối (Google coi client của app desktop là "public"), nhưng đừng đưa lên repo công khai. File đã được thêm vào `.gitignore`.

**Đóng sẵn client vào bản build** (bản phát cho nhân viên nên làm vậy, cài xong là đăng nhập được): đặt file JSON tải từ Google Cloud vào thư mục gốc dự án với tên `google_client.json`, rồi build như bình thường. `src-tauri/build.rs` sẽ đọc file này. Trên CI thì dùng biến môi trường thay cho file:

```bash
GOOGLE_CLIENT_ID=xxx.apps.googleusercontent.com GOOGLE_CLIENT_SECRET=yyy npm run tauri build
```

Nếu máy người dùng có file client nhập qua Cài đặt thì file đó được ưu tiên hơn client đóng sẵn.

## Chạy và build

Cần Node 18+ và Rust (`rustup`). Trên Windows cần thêm Visual Studio Build Tools (C++) và WebView2 (Windows 10/11 đã có sẵn).

```bash
npm install
```

```bash
npm run tauri dev
```

Build bản cài đặt (Mac ra `.app`/`.dmg`, Windows ra `.exe` NSIS). Mỗi hệ điều hành phải build trên chính máy đó:

```bash
npm run tauri build -- --bundles app,dmg
```

Bản Mac build trên máy Apple Silicon chỉ chạy trên Mac chip M. Muốn chạy cả Mac Intel thì build bản universal (`rustup target add x86_64-apple-darwin`, rồi thêm `--target universal-apple-darwin`).

Log của app: Mac ở `~/Library/Logs/vn.spacegray.autodrive/autodrive.log`, Windows ở `%LOCALAPPDATA%\vn.spacegray.autodrive\logs\`. Người dùng lấy log bằng nút Cài đặt → Copy log.

Chạy unit test phần Rust:

```bash
cd src-tauri && cargo test
```

## Phát hành và tự cập nhật

App tự kiểm tra bản mới lúc mở và mỗi 6 tiếng, đọc file `latest.json` ở trang Releases của repo này. Có bản mới thì app hiện thanh thông báo,
người dùng bấm "Cập nhật và khởi động lại". Job đang tải dở sẽ tải tiếp sau khi app mở lại.
Ngoài ra có nút Cài đặt → Kiểm tra cập nhật.

Code và file cài cùng nằm ở repo công khai này. Client OAuth và khóa ký không nằm trong code mà ở GitHub Secrets
(`GOOGLE_CLIENT_ID`, `GOOGLE_CLIENT_SECRET`, `TAURI_SIGNING_PRIVATE_KEY`).

**Phát hành bản mới** (cây thư mục phải sạch, đã commit hết):

```bash
npm run release -- 0.2.0 "Thêm nút chọn tất cả" "Sửa lỗi hàng chờ"
```

Script tăng số phiên bản, commit, tạo tag `v0.2.0` kèm ghi chú rồi đẩy lên. GitHub Actions build bản Mac universal
(chip M + Intel) và Windows, ký bản cập nhật, đăng lên trang Releases. Xem tiến độ bằng `gh run watch`.

**Khóa ký bản cập nhật** nằm ở `~/.tauri/auto-drive-sg.key` (khóa công khai đã ghi trong `tauri.conf.json`).
Mất khóa này thì các app đã cài không nhận bản cập nhật nữa, phải gửi lại file cài cho từng người. Hãy sao lưu nó
(ví dụ vào trình quản lý mật khẩu). Không commit file này.

Build trên máy cũng cần khóa đó:

```bash
TAURI_SIGNING_PRIVATE_KEY="$(cat ~/.tauri/auto-drive-sg.key)" TAURI_SIGNING_PRIVATE_KEY_PASSWORD="" npm run tauri build -- --bundles app,dmg
```

**Cài lần đầu cho nhân viên:** tải file ở trang Releases:
Mac lấy file `.dmg`, Windows lấy file `-setup.exe`. App chưa ký với Apple/Microsoft nên lần đầu sẽ bị cảnh báo:
- Mac: kéo app vào Applications, chuột phải vào app → Open → Open. Nếu báo "bị hỏng", chạy
  `xattr -cr "/Applications/Auto Drive SG.app"` trong Terminal.
- Windows: SmartScreen hiện "Windows protected your PC" → More info → Run anyway.

Các lần cập nhật sau không bị cảnh báo này.

## Cấu trúc

```
src-tauri/src/
├── auth/          Đăng nhập OAuth loopback + PKCE, refresh token lưu trong Keychain / Credential Manager
├── drive/
│   ├── client.rs      Gọi Drive API: liệt kê, metadata, tải theo Range, phân loại lỗi, thử lại có backoff
│   ├── link_parser.rs Tách id (và resourcekey) từ mọi dạng link Drive
│   └── walker.rs      Duyệt đệ quy folder → danh sách file + đường dẫn; làm sạch tên file cho Windows
├── transfer/
│   ├── mod.rs         Hàng chờ: lấy file từ DB, chạy song song, pause/resume/cancel, báo tiến độ
│   └── downloader.rs  Tải 1 file: chia đoạn, ghi .part, chạy tiếp, kiểm tra md5, đổi tên, giữ ngày sửa đổi
├── disk/          Liệt kê ổ, duyệt thư mục, kiểm tra FAT32 / sparse / dung lượng
├── db/            SQLite: accounts, settings, jobs, files, chunks
├── settings.rs    Số file song song, số kết nối/file, md5, cách xử lý trùng tên
├── system.rs      Giữ máy không ngủ khi đang tải (caffeinate / SetThreadExecutionState)
└── commands.rs    Các lệnh frontend gọi
src/
├── App.svelte          Layout chính
└── lib/
    ├── LocalPanel      Chọn ổ / thư mục đích
    ├── DrivePanel      My Drive / Được chia sẻ / Shared drives / dán link
    ├── QueuePanel      Hàng chờ, tiến độ, tốc độ, ETA, lỗi từng file
    └── SettingsDialog
```

Dữ liệu app: `~/Library/Application Support/vn.spacegray.autodrive/` (Mac), `%APPDATA%\vn.spacegray.autodrive\` (Windows).

## Giới hạn hiện tại (MVP)

- Google Docs/Sheets/Slides bị bỏ qua (không có file gốc, chỉ export được).
- File share công khai bị "Download quota exceeded" thì phải chờ 24h. Giai đoạn 2 sẽ có nút copy về Drive mình rồi tải.
- Hủy job sẽ để lại các file `.part` dở dang trong thư mục đích.
- Chưa ký số (code signing): lần đầu mở trên Mac phải chuột phải → Open; trên Windows SmartScreen sẽ cảnh báo.

## Lộ trình

- **Giai đoạn 2**: copy Drive → Drive (server-side, vượt quota), tải lên resumable, chép thẻ nhớ → nhiều ổ có kiểm tra checksum.
- **Giai đoạn 3**: tự động tải folder Drive khi có file mới, tự động đẩy folder trên máy lên Drive.
