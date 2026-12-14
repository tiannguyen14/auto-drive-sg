<script>
  import { onMount } from "svelte";
  import { api, fmtBytes, errText } from "./lib/api.js";
  import DrivePanel from "./lib/DrivePanel.svelte";
  import LocalPanel from "./lib/LocalPanel.svelte";
  import QueuePanel from "./lib/QueuePanel.svelte";
  import SettingsDialog from "./lib/SettingsDialog.svelte";
  import DriveFolderPicker from "./lib/DriveFolderPicker.svelte";
  import UpdateBanner from "./lib/UpdateBanner.svelte";
  import { startUpdateChecks } from "./lib/updater.svelte.js";

  let info = $state(null);
  let accounts = $state([]);
  let email = $state(null);
  let selected = $state([]);
  let localPath = $state(localStorage.getItem("localPath"));
  let volume = $state(null);
  let showSettings = $state(false);
  let busy = $state(false);
  let toast = $state("");
  let picked = $state([]); // mục chọn trên máy để tải lên
  let driveLoc = $state(null); // thư mục đang mở bên Drive {id, label}
  let showCopy = $state(false);

  const pickedBytes = $derived(picked.reduce((a, p) => a + (p.is_dir ? 0 : p.size ?? 0), 0));
  const canUpload = $derived(email && driveLoc && picked.length > 0 && !busy);
  const uploadHint = $derived(
    !picked.length ? "Tick chọn file/thư mục bên Máy tính" : !driveLoc ? "Mở một thư mục bên Drive làm nơi tải lên" : ""
  );

  const titleOf = (list) => (list.length === 1 ? list[0].name : `${list[0].name} và ${list.length - 1} mục khác`);

  async function startUpload() {
    busy = true;
    try {
      await api.createUploadJob(email, picked.map((p) => p.path), titleOf(picked), driveLoc.id, driveLoc.label);
      flash("Đã thêm vào hàng chờ tải lên");
      picked = [];
    } catch (e) {
      flash(errText(e));
    } finally {
      busy = false;
    }
  }

  async function startCopy(dest) {
    await api.createCopyJob(email, selected.map((s) => s.id), titleOf(selected), dest.id, dest.label);
    showCopy = false;
    flash("Đã thêm vào hàng chờ sao chép");
    selected = [];
  }

  const selBytes = $derived(selected.reduce((a, s) => a + (s.size ?? 0), 0));
  const hasFolder = $derived(selected.some((s) => s.is_folder));
  const canStart = $derived(email && localPath && selected.length > 0 && !busy);

  function flash(m) {
    toast = m;
    setTimeout(() => (toast = ""), 5000);
  }

  async function loadInfo() {
    info = await api.appInfo();
    accounts = await api.listAccounts();
    const saved = localStorage.getItem("account");
    email = accounts.find((a) => a.email === saved)?.email ?? accounts[0]?.email ?? null;
  }

  onMount(() => {
    loadInfo();
    return startUpdateChecks();
  });

  $effect(() => {
    if (email) localStorage.setItem("account", email);
  });

  // Nhớ nơi lưu lần trước.
  $effect(() => {
    if (localPath) localStorage.setItem("localPath", localPath);
  });

  async function login() {
    busy = true;
    try {
      const acc = await api.login();
      accounts = await api.listAccounts();
      email = acc.email;
    } catch (e) {
      flash(errText(e));
    } finally {
      busy = false;
    }
  }

  async function logout() {
    if (!email || !confirm(`Đăng xuất ${email}?`)) return;
    await api.logout(email);
    accounts = await api.listAccounts();
    email = accounts[0]?.email ?? null;
  }

  async function start() {
    const title =
      selected.length === 1 ? selected[0].name : `${selected[0].name} và ${selected.length - 1} mục khác`;
    busy = true;
    try {
      await api.createDownloadJob(email, selected.map((s) => s.id), title, localPath);
      flash("Đã thêm vào hàng chờ");
      selected = [];
    } catch (e) {
      flash(errText(e));
    } finally {
      busy = false;
    }
  }
</script>

{#if !info}
  <!-- đang tải -->
{:else if accounts.length === 0}
  <!-- Chưa đăng nhập: chỉ có màn hình đăng nhập, không vào được app. -->
  <div class="gate">
    <div class="gate-upd"><UpdateBanner /></div>
    <div class="gate-card panel">
      <div class="brand">AUTO DRIVE <b>SG</b></div>
      <p>Tải file gốc từ Google Drive thẳng về ổ cứng, không bị nén zip.</p>
      {#if info.client_configured}
        <button class="primary big" onclick={login} disabled={busy}>
          {busy ? "Đang chờ đăng nhập trên trình duyệt…" : "Đăng nhập bằng Google"}
        </button>
        {#if busy}
          <button class="ghost" onclick={() => api.cancelLogin()}>Hủy</button>
        {/if}
        <span class="muted small">
          Trình duyệt sẽ mở trang đăng nhập Google. Nếu thấy "Google chưa xác minh ứng dụng này", bấm <b>Nâng cao → Đi tới Auto Drive SG</b>. Nhớ tick ô cho phép truy cập Google Drive, xong thì quay lại app.
        </span>
      {:else}
        <div class="setup">
          <b>App chưa có Google OAuth client.</b><br />
          Người quản trị cần tạo OAuth client loại <i>Desktop app</i> rồi nhập file JSON vào Cài đặt (xem README).
        </div>
        <button onclick={() => (showSettings = true)}>⚙ Mở Cài đặt</button>
      {/if}
      {#if toast}<div class="err small">{toast}</div>{/if}
    </div>
  </div>
{:else}
  <main>
    <div class="top">
    <header>
      <div class="brand">AUTO DRIVE <b>SG</b></div>
      <div class="spacer"></div>
      <select bind:value={email}>
        {#each accounts as a}<option value={a.email}>{a.email}</option>{/each}
      </select>
      <button class="ghost" onclick={logout} title="Đăng xuất tài khoản này">Đăng xuất</button>
      {#if busy}
        <button onclick={() => api.cancelLogin()}>Hủy đăng nhập</button>
      {:else}
        <button class="primary" onclick={login}>+ Thêm tài khoản</button>
      {/if}
      <button class="ghost" onclick={() => (showSettings = true)} title="Cài đặt">⚙</button>
    </header>
    <UpdateBanner />
    </div>

    <div class="panes">
      <LocalPanel bind:path={localPath} bind:volume {selected} bind:picked />

      <div class="mid">
        <button class="go primary" disabled={!canStart} onclick={start} title="Tải mục chọn bên Drive về thư mục bên trái">
          ←<br />Tải về
        </button>
        <button class="go" class:primary={canUpload} disabled={!canUpload} onclick={startUpload} title={uploadHint || "Tải mục chọn trên máy lên thư mục đang mở bên Drive"}>
          Tải lên<br />→
        </button>
      </div>

      <DrivePanel {email} bind:selected bind:location={driveLoc} />
    </div>

    <div class="actionbar">
      {#if picked.length}
        <span>
          Tải lên <b>{picked.length}</b> mục{pickedBytes ? ` (${fmtBytes(pickedBytes)}${picked.some((p) => p.is_dir) ? " + nội dung thư mục" : ""})` : ""}
          → {#if driveLoc}<b>☁ {driveLoc.label}</b>{:else}<span class="warn">mở một thư mục bên Drive làm nơi đến</span>{/if}
        </span>
      {:else if !selected.length}
        <span class="muted">Chọn file hoặc folder bên Drive để tải về / sao chép, hoặc tick chọn bên Máy tính để tải lên</span>
      {:else if !localPath}
        <span class="muted">Chọn thư mục lưu bên Máy tính</span>
      {:else}
        <span>
          Tải <b>{selected.length}</b> mục{selBytes ? ` (${fmtBytes(selBytes)}${hasFolder ? " + nội dung folder" : ""})` : hasFolder ? " (gồm folder)" : ""}
          → <b>{localPath}</b>
        </span>
      {/if}
      {#if selected.length && !picked.length}
        <button class="copy-btn" onclick={() => (showCopy = true)} disabled={busy} title="Sao chép trên máy chủ Google vào Drive của bạn, không cần tải về rồi tải lên lại">
          ⧉ Sao chép vào Drive của tôi…
        </button>
      {/if}
      {#if toast}<span class="toast">{toast}</span>{/if}
    </div>

    <div class="queue-wrap">
      <QueuePanel />
    </div>
  </main>
{/if}

{#if showCopy}
  <DriveFolderPicker
    {email}
    heading="Sao chép vào Drive của tôi"
    summary={`${selected.length} mục: ${titleOf(selected)}. Google sao chép trực tiếp trên máy chủ, không tốn mạng của bạn.`}
    confirmLabel="Sao chép vào đây"
    onpick={startCopy}
    onclose={() => (showCopy = false)}
  />
{/if}

{#if showSettings}
  <SettingsDialog {info} onclose={() => (showSettings = false)} onchanged={loadInfo} />
{/if}

<style>
  main { height: 100%; display: grid; grid-template-rows: auto 1fr auto minmax(180px, 32%); gap: 10px; padding: 12px; }
  .top { display: flex; flex-direction: column; gap: 8px; }
  .gate-upd { position: fixed; top: 12px; left: 12px; right: 12px; }
  header { display: flex; align-items: center; gap: 8px; }
  .brand { letter-spacing: 0.25em; font-size: 13px; padding: 6px 12px; border: 1px solid rgba(255, 138, 31, 0.5); border-radius: 8px; color: var(--accent); }
  .brand b { color: var(--text); }
  .spacer { flex: 1; }
  .setup { background: rgba(242, 201, 76, 0.08); border: 1px solid rgba(242, 201, 76, 0.35); border-radius: var(--radius); padding: 10px 14px; line-height: 1.5; text-align: left; }
  .panes { display: grid; grid-template-columns: 1fr 64px 1fr; gap: 10px; min-height: 0; }
  .mid { display: flex; flex-direction: column; justify-content: center; align-items: center; gap: 10px; }
  .go { width: 60px; height: 72px; border-radius: 12px; line-height: 1.3; font-size: 12px; }
  .actionbar { display: flex; align-items: center; gap: 12px; padding: 0 4px; min-height: 22px; overflow: hidden; white-space: nowrap; text-overflow: ellipsis; }
  .toast { margin-left: auto; color: var(--accent); }
  .copy-btn { flex: none; }
  .queue-wrap { min-height: 0; }

  .gate { height: 100%; display: grid; place-items: center; padding: 16px; }
  .gate-card { width: 420px; max-width: 100%; padding: 32px 28px; align-items: center; text-align: center; gap: 16px; }
  .gate-card p { margin: 0; color: var(--muted); line-height: 1.5; }
  .big { padding: 11px 22px; font-size: 14px; width: 100%; }
  .small { font-size: 12px; line-height: 1.5; }
</style>
