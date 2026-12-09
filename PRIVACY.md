# Chính sách bảo mật: Auto Drive SG

*Cập nhật: 09/12/2026*

Auto Drive SG là app desktop (Mac, Windows) giúp tải file gốc từ Google Drive của bạn về ổ cứng hoặc USB.

## App truy cập dữ liệu gì
- **Thông tin tài khoản Google** (email, tên, ảnh đại diện) để hiện tài khoản đang đăng nhập.
- **Google Drive**: liệt kê thư mục và tải về các file **do chính bạn chọn**. App không sửa, không xóa và không chia sẻ file nào trên Drive của bạn.

## Dữ liệu được lưu ở đâu
- Mọi thứ nằm **trên máy của bạn**: file tải về, hàng chờ tải, cài đặt và file log.
- Mã đăng nhập (refresh token) được cất trong kho bảo mật của hệ điều hành (Keychain trên Mac, Credential Manager trên Windows).
- **App không có máy chủ riêng.** App chỉ kết nối thẳng tới Google, không gửi dữ liệu của bạn cho bên nào khác. App không thu thập số liệu sử dụng và không có quảng cáo.

## Thu hồi quyền
- Bấm **Đăng xuất** trong app: mã đăng nhập bị thu hồi và xóa khỏi máy.
- Hoặc vào https://myaccount.google.com/permissions và gỡ quyền của Auto Drive SG.
- Gỡ cài đặt app rồi xóa thư mục dữ liệu của app để xóa hết dữ liệu còn lại trên máy.

## Tuân thủ chính sách của Google
Việc app sử dụng và chuyển giao thông tin nhận được từ Google API tuân thủ [Google API Services User Data Policy](https://developers.google.com/terms/api-services-user-data-policy), bao gồm các yêu cầu về Limited Use.

## Liên hệ
Có câu hỏi thì mở issue tại https://github.com/tiannguyen14/auto-drive-sg/issues
