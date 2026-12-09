// Tự cập nhật: hỏi file latest.json trên GitHub Releases, có bản mới thì báo người dùng.
import { check } from "@tauri-apps/plugin-updater";
import { relaunch } from "@tauri-apps/plugin-process";
import { api, errText } from "./api.js";

export const upd = $state({
  update: null, // đối tượng Update của plugin khi có bản mới
  checking: false,
  installing: false,
  got: 0,
  total: 0,
  dismissed: false,
  message: "", // kết quả khi bấm "Kiểm tra cập nhật" bằng tay
});

export async function checkUpdate(manual = false) {
  if (upd.checking || upd.installing) return;
  upd.checking = true;
  upd.message = "";
  try {
    const u = await check();
    upd.update = u;
    if (u) upd.dismissed = false;
    if (manual) upd.message = u ? `Có bản ${u.version}` : "Đang dùng bản mới nhất";
  } catch (e) {
    // Không có mạng hoặc chưa phát hành bản nào: chỉ báo khi người dùng tự bấm.
    if (manual) upd.message = "Không kiểm tra được: " + errText(e);
  } finally {
    upd.checking = false;
  }
}

export async function installUpdate() {
  const u = upd.update;
  if (!u || upd.installing) return;

  const running = (await api.listJobs()).filter((j) => j.status === "active" || j.status === "scanning").length;
  if (running && !confirm(`Đang có ${running} tác vụ tải dở. App sẽ khởi động lại và tải tiếp từ chỗ đang dừng. Cập nhật ngay?`)) return;

  upd.installing = true;
  upd.got = 0;
  upd.total = 0;
  try {
    await u.downloadAndInstall((ev) => {
      if (ev.event === "Started") upd.total = ev.data.contentLength ?? 0;
      else if (ev.event === "Progress") upd.got += ev.data.chunkLength;
    });
    await relaunch();
  } catch (e) {
    upd.installing = false;
    upd.message = "Cập nhật lỗi: " + errText(e);
    alert(upd.message);
  }
}

/** Kiểm tra lúc mở app, sau đó mỗi 6 tiếng. */
export function startUpdateChecks() {
  checkUpdate();
  const t = setInterval(checkUpdate, 6 * 3600 * 1000);
  return () => clearInterval(t);
}
