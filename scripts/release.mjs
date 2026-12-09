#!/usr/bin/env node
// Phát hành bản mới: tăng số phiên bản, commit, tạo tag kèm ghi chú rồi đẩy lên GitHub.
// GitHub Actions (.github/workflows/release.yml) sẽ build và đăng bản cập nhật.
//
//   npm run release -- 0.2.0 "Thêm nút chọn tất cả" "Sửa lỗi hàng chờ"
//
// Mỗi chuỗi sau số phiên bản là một dòng trong ghi chú "Có gì mới?" hiện trên app.

import { readFileSync, writeFileSync } from "node:fs";
import { execFileSync } from "node:child_process";

const [version, ...notes] = process.argv.slice(2);
if (!/^\d+\.\d+\.\d+$/.test(version ?? "")) {
  console.error('Cách dùng: npm run release -- 0.2.0 "Ghi chú 1" "Ghi chú 2"');
  process.exit(1);
}
if (!notes.length) {
  console.error("Cần ít nhất một dòng ghi chú để nhân viên biết bản mới có gì.");
  process.exit(1);
}

const git = (...args) => execFileSync("git", args, { encoding: "utf8" }).trim();

if (git("status", "--porcelain")) {
  console.error("Còn thay đổi chưa commit. Commit hoặc bỏ đi trước khi phát hành.");
  process.exit(1);
}
if (git("tag", "-l", `v${version}`)) {
  console.error(`Tag v${version} đã có.`);
  process.exit(1);
}

const edit = (file, fn) => writeFileSync(file, fn(readFileSync(file, "utf8")));

edit("package.json", (s) => s.replace(/"version":\s*"[^"]+"/, `"version": "${version}"`));
edit("src-tauri/tauri.conf.json", (s) => s.replace(/"version":\s*"[^"]+"/, `"version": "${version}"`));
edit("src-tauri/Cargo.toml", (s) => s.replace(/^version\s*=\s*"[^"]+"/m, `version = "${version}"`));
edit("src-tauri/Cargo.lock", (s) =>
  s.replace(/(name = "auto-drive-sg"\nversion = )"[^"]+"/, `$1"${version}"`)
);

const body = notes.map((n) => `- ${n}`).join("\n");
git("add", "package.json", "src-tauri/tauri.conf.json", "src-tauri/Cargo.toml", "src-tauri/Cargo.lock");
git("commit", "-m", `Phát hành v${version}\n\n${body}`);
git("tag", "-a", `v${version}`, "-m", body);
git("push", "origin", "HEAD");
git("push", "origin", `v${version}`);

console.log(`Đã đẩy v${version}. GitHub đang build (khoảng 15 phút):`);
console.log("  gh run watch");
