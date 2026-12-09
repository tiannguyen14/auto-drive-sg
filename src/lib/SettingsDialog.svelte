<script>
  import { api, errText } from "./api.js";
  import { open as openDialog } from "@tauri-apps/plugin-dialog";
  import { revealItemInDir } from "@tauri-apps/plugin-opener";
  import { upd, checkUpdate } from "./updater.svelte.js";

  let { onclose, info, onchanged } = $props();
  let s = $state(null);
  let error = $state("");
  let saved = $state(false);

  $effect(() => {
    api.getSettings().then((v) => (s = v));
  });

  async function save() {
    error = "";
    try {
      await api.saveSettings({ ...s, max_parallel_files: +s.max_parallel_files, connections_per_file: +s.connections_per_file });
      saved = true;
      setTimeout(onclose, 300);
    } catch (e) {
      error = errText(e);
    }
  }

  let logMsg = $state("");

  async function copyLog() {
    error = "";
    try {
      const text = await api.readLog();
      try {
        await navigator.clipboard.writeText(text);
      } catch {
        const ta = Object.assign(document.createElement("textarea"), { value: text });
        document.body.append(ta);
        ta.select();
        document.execCommand("copy");
        ta.remove();
      }
      logMsg = "Đã copy log, dán vào tin nhắn gửi người hỗ trợ";
      setTimeout(() => (logMsg = ""), 4000);
    } catch (e) {
      error = errText(e);
    }
  }

  async function openLogDir() {
    try {
      await revealItemInDir(await api.logPath());
    } catch (e) {
      error = errText(e);
    }
  }

  async function importClient() {
    const p = await openDialog({ filters: [{ name: "Google client JSON", extensions: ["json"] }] });
    if (!p) return;
    try {
      await api.importClientFile(p);
      onchanged?.();
    } catch (e) {
      error = errText(e);
    }
  }
</script>

<!-- svelte-ignore a11y_click_events_have_key_events, a11y_no_static_element_interactions -->
<div class="backdrop" onclick={onclose}>
  <div class="dialog panel" onclick={(e) => e.stopPropagation()}>
    <div class="panel-head"><h2>Cài đặt</h2><button class="ghost" style="margin-left:auto" onclick={onclose}>✕</button></div>
    {#if s}
      <div class="body">
        <label>
          <span>Số file tải cùng lúc</span>
          <input type="number" min="1" max="10" bind:value={s.max_parallel_files} />
        </label>
        <label>
          <span>Số kết nối cho mỗi file lớn
            <small class="muted">Chỉ áp dụng khi ổ đích là APFS/HFS+. Ổ NTFS/exFAT dùng 1 kết nối/file.</small></span>
          <input type="number" min="1" max="8" bind:value={s.connections_per_file} />
        </label>
        <label>
          <span>Khi file đã có trên ổ</span>
          <select bind:value={s.conflict}>
            <option value="skip_same">Bỏ qua nếu cùng dung lượng, khác thì đổi tên</option>
            <option value="rename">Luôn đổi tên (file (1).mp4)</option>
            <option value="overwrite">Ghi đè</option>
          </select>
        </label>
        <label class="check"><input type="checkbox" bind:checked={s.verify_md5} /> Kiểm tra md5 sau khi tải (chậm hơn, an toàn hơn)</label>
        <label class="check"><input type="checkbox" bind:checked={s.keep_awake} /> Không cho máy ngủ khi đang tải</label>

        <hr />
        <div>
          <div style="margin-bottom:6px">Google OAuth client:
            {#if info?.client_configured}<span class="ok">đã cấu hình</span>{:else}<span class="warn">chưa có</span>{/if}</div>
          <button onclick={importClient}>Nhập file client JSON…</button>
          <div class="muted" style="font-size:11px;margin-top:6px;user-select:text">{info?.client_file_path}</div>
        </div>
        <hr />
        <div>
          <div style="margin-bottom:6px">Báo lỗi</div>
          <div style="display:flex;gap:6px;align-items:center;flex-wrap:wrap">
            <button onclick={copyLog}>Copy log</button>
            <button class="ghost" onclick={openLogDir}>Mở thư mục log</button>
            {#if logMsg}<span class="ok" style="font-size:12px">{logMsg}</span>{/if}
          </div>
        </div>
        {#if error}<div class="err">{error}</div>{/if}
      </div>
      <div class="foot" style="justify-content:flex-end">
        <span class="muted">v{info?.version}</span>
        <button class="ghost" onclick={() => checkUpdate(true)} disabled={upd.checking}>
          {upd.checking ? "Đang kiểm tra…" : "Kiểm tra cập nhật"}
        </button>
        <span class="muted" style="margin-right:auto;font-size:12px">{upd.message}</span>
        <button onclick={onclose}>Đóng</button>
        <button class="primary" onclick={save}>{saved ? "Đã lưu" : "Lưu"}</button>
      </div>
    {/if}
  </div>
</div>

<style>
  .backdrop { position: fixed; inset: 0; background: rgba(0, 0, 0, 0.55); display: grid; place-items: center; z-index: 10; }
  .dialog { width: 520px; max-width: calc(100vw - 32px); max-height: calc(100vh - 60px); }
  .body { padding: 14px; display: flex; flex-direction: column; gap: 12px; overflow: auto; }
  label { display: flex; justify-content: space-between; align-items: center; gap: 12px; }
  label span { display: flex; flex-direction: column; gap: 2px; }
  label.check { justify-content: flex-start; }
  input[type="number"] { width: 80px; }
  select { max-width: 280px; }
  hr { border: none; border-top: 1px solid var(--line); width: 100%; margin: 4px 0; }
</style>
