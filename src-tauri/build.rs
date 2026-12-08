//! Đóng sẵn OAuth client vào app lúc build để nhân viên cài xong là đăng nhập được.
//! Nguồn (theo thứ tự): biến môi trường GOOGLE_CLIENT_ID/GOOGLE_CLIENT_SECRET (dùng cho CI),
//! hoặc file google_client.json ở thư mục gốc dự án (đã .gitignore, không commit).

fn main() {
    println!("cargo:rerun-if-changed=../google_client.json");
    println!("cargo:rerun-if-env-changed=GOOGLE_CLIENT_ID");
    println!("cargo:rerun-if-env-changed=GOOGLE_CLIENT_SECRET");

    let from_env = std::env::var("GOOGLE_CLIENT_ID").is_ok() && std::env::var("GOOGLE_CLIENT_SECRET").is_ok();
    if !from_env {
        if let Ok(text) = std::fs::read_to_string("../google_client.json") {
            let v: serde_json::Value = serde_json::from_str(&text).expect("google_client.json không phải JSON hợp lệ");
            let c = v.get("installed").or_else(|| v.get("web")).expect("google_client.json thiếu mục \"installed\"");
            let id = c["client_id"].as_str().expect("thiếu client_id");
            let secret = c["client_secret"].as_str().expect("thiếu client_secret");
            println!("cargo:rustc-env=GOOGLE_CLIENT_ID={id}");
            println!("cargo:rustc-env=GOOGLE_CLIENT_SECRET={secret}");
        } else {
            println!("cargo:warning=Không có google_client.json: bản build này sẽ bắt người dùng tự nhập file client.");
        }
    }

    tauri_build::build()
}
