<script>
  import { api, fmtBytes, fmtDate, errText } from "./api.js";
  import { open as openDialog } from "@tauri-apps/plugin-dialog";

  /** @type {{ path: string|null, volume: any, selected?: any[], picked?: any[] }} */
  // selected = mục chọn bên Drive (để xem trước). picked = mục chọn trên máy để tải lên.
  let { path = $bindable(null), volume = $bindable(null), selected = [], picked = $bindable([]) } = $props();
  const pickedSet = $derived(new Set(picked.map((p) => p.path)));
  let lastPick = -1;

  function togglePick(e, idx, ev) {
    ev?.stopPropagation();
    if (ev?.shiftKey && lastPick >= 0) {
      const [a, b] = [Math.min(lastPick, idx), Math.max(lastPick, idx)];
      const add = entries.slice(a, b + 1).filter((x) => !pickedSet.has(x.path));
      picked = [...picked, ...add];
    } else if (pickedSet.has(e.path)) {
      picked = picked.filter((p) => p.path !== e.path);
    } else {
      picked = [...picked, e];
    }
    lastPick = idx;
  }

  let volumes = $state([]);
  let entries = $state([]);
  let error = $state("");
  let newName = $state("");
  let showNew = $state(false);
  let notice = $state("");

  const sep = navigator.userAgent.includes("Windows") ? "\\" : "/";

  async function loadVolumes() {
    volumes = await api.listVolumes();
  }

  async function loadDir() {
    if (!path) return;
    error = "";
    try {
      entries = await api.listDir(path);
      volume = await api.volumeFor(path);
      notice = "";
    } catch (e) {
      // Thư mục không còn (ổ đã rút, bị xóa): quay về danh sách ổ và báo lý do.
      notice = `Không mở được "${path}" (ổ đã rút hoặc thư mục đã bị xóa). Chọn lại nơi lưu.`;
      entries = [];
      path = null;
    }
  }

  $effect(() => {
    path;
    picked = [];
    lastPick = -1;
  });

  $effect(() => {
    if (path) loadDir();
    else {
      volume = null;
      loadVolumes();
    }
  });

  // Đường dẫn → các mảnh để làm breadcrumb.
  const crumbs = $derived.by(() => {
    if (!path || !volume) return [];
    const root = volume.mount_point;
    const rest = path.slice(root.length).split(/[\\/]/).filter(Boolean);
    const out = [{ name: volume.name, path: root }];
    let acc = root;
    for (const r of rest) {
      acc = acc.endsWith(sep) ? acc + r : acc + sep + r;
      out.push({ name: r, path: acc });
    }
    return out;
  });

  const fat32 = $derived(volume && ["msdos", "vfat", "fat32", "fat"].includes(volume.file_system.toLowerCase()));

  // Xem trước: mỗi mục chọn bên Drive sẽ nằm ở đâu trong thư mục lưu.
  const existing = $derived(new Set(entries.map((e) => e.name.toLowerCase())));
  const preview = $derived(
    selected.map((s) => ({ name: s.name, is_folder: s.is_folder, exists: existing.has(s.name.toLowerCase()) }))
  );
  const PREVIEW_MAX = 4;

  function up() {
    if (crumbs.length <= 1) path = null;
    else path = crumbs[crumbs.length - 2].path;
  }

  async function pick() {
    const p = await openDialog({ directory: true, multiple: false, defaultPath: path ?? undefined });
    if (p) path = p;
  }

  async function makeDir() {
    if (!newName.trim()) return;
    try {
      path = await api.createDir(path, newName.trim());
      newName = "";
      showNew = false;
    } catch (e) {
      error = errText(e);
    }
  }
</script>

<section class="panel">
  <div class="panel-head">
    <h2>Máy tính</h2>
    <span class="muted">Nơi lưu file</span>
  </div>

  <!-- Nơi lưu đang chọn: luôn hiện rõ ở đầu khung. -->
  <div class="dest" class:empty-dest={!path}>
    <div class="dest-head">
      <span class="label">Lưu vào</span>
      <span class="spacer"></span>
      <button class="ghost small" onclick={pick}>Chọn thư mục…</button>
    </div>
    {#if path}
      <div class="dest-vol">
        <span>{volume?.removable ? "🔌" : "💽"}</span>
        <b>{volume?.name ?? ""}</b>
        {#if volume}<span class="muted">· {volume.file_system} · trống {fmtBytes(volume.available)}</span>{/if}
      </div>
      <div class="dest-path" title={path}>📁 {path}</div>
      {#if fat32}<div class="warn small">Ổ FAT32: file trên 4GB sẽ không ghi được.</div>{/if}

      {#if preview.length}
        <div class="preview">
          <div class="muted small">Sẽ tạo trong thư mục này:</div>
          {#each preview.slice(0, PREVIEW_MAX) as it}
            <div class="pv-row">
              <span class="pv-name">{it.is_folder ? "📁" : "📄"} {it.name}{it.is_folder ? "/" : ""}</span>
              {#if it.exists}
                <span class="badge warn" title={it.is_folder ? "Đã có thư mục cùng tên: file mới được thêm vào trong đó" : "Đã có file cùng tên: xử lý theo Cài đặt → Khi file đã có"}>
                  {it.is_folder ? "đã có, gộp vào" : "đã có file"}
                </span>
              {/if}
            </div>
          {/each}
          {#if preview.length > PREVIEW_MAX}
            <div class="muted small">… và {preview.length - PREVIEW_MAX} mục khác</div>
          {/if}
        </div>
      {/if}
    {:else}
      {#if notice}<div class="warn small">{notice}</div>{/if}
      <div class="muted small">Chưa chọn. Bấm vào một ổ bên dưới rồi mở tới thư mục muốn lưu, hoặc bấm <b>Chọn thư mục…</b></div>
    {/if}
  </div>

  <div class="toolbar">
    <button onclick={up} disabled={!path} title="Lên thư mục cha">← Lên</button>
    <button onclick={() => (path = null)} disabled={!path}>Ổ đĩa</button>
    <button onclick={() => (showNew = !showNew)} disabled={!path}>+ Thư mục mới</button>
    <span class="spacer"></span>
    <button class="ghost" onclick={() => (path ? loadDir() : loadVolumes())} title="Tải lại">↻</button>
  </div>

  {#if showNew}
    <div class="toolbar">
      <!-- svelte-ignore a11y_autofocus -->
      <input autofocus style="flex:1" placeholder="Tên thư mục mới (tạo trong thư mục đang lưu)" bind:value={newName} onkeydown={(e) => e.key === "Enter" && makeDir()} />
      <button class="primary" onclick={makeDir}>Tạo và lưu vào đó</button>
    </div>
  {/if}

  {#if path}
    <div class="crumbs">
      {#each crumbs as c, i}
        {#if i > 0}<span>›</span>{/if}
        <button class:here={i === crumbs.length - 1} onclick={() => (path = c.path)}>{c.name}</button>
      {/each}
    </div>
  {/if}

  <div class="list">
    {#if !path}
      <div class="hint muted">Chọn ổ để lưu</div>
      {#each volumes as v}
        <!-- svelte-ignore a11y_click_events_have_key_events, a11y_no_static_element_interactions -->
        <div class="row" style="grid-template-columns:28px 1fr 160px" onclick={() => (path = v.mount_point)}>
          <span style="font-size:18px">{v.removable ? "🔌" : "💽"}</span>
          <div>
            <div class="name">{v.name} <span class="muted">{v.mount_point}</span></div>
            <div style="display:flex;gap:6px;margin-top:4px">
              <span class="badge">{v.file_system}</span>
              {#if v.removable}<span class="badge accent">USB / ổ ngoài</span>{/if}
              {#if ["msdos", "vfat", "fat32", "fat"].includes(v.file_system.toLowerCase())}
                <span class="badge warn">FAT32: file tối đa 4GB</span>
              {/if}
            </div>
          </div>
          <div>
            <div class="bar"><i style="width:{v.total ? ((v.total - v.available) / v.total) * 100 : 0}%"></i></div>
            <div class="muted" style="font-size:11px;margin-top:3px">Trống {fmtBytes(v.available)} / {fmtBytes(v.total)}</div>
          </div>
        </div>
      {/each}
    {:else if error}
      <div class="empty err">{error}</div>
    {:else if entries.length === 0}
      <div class="empty">Thư mục trống. File tải về sẽ nằm ở đây.</div>
    {:else}
      <div class="hint muted">Bấm tên thư mục để mở · tick ô để chọn tải lên Drive</div>
      {#each entries as e, idx (e.path)}
        {@const merge = e.is_dir && selected.some((s) => s.is_folder && s.name.toLowerCase() === e.name.toLowerCase())}
        <!-- svelte-ignore a11y_click_events_have_key_events, a11y_no_static_element_interactions -->
        <div
          class="row"
          class:dir={e.is_dir}
          class:file={!e.is_dir}
          class:sel={pickedSet.has(e.path)}
          style="grid-template-columns:22px 1fr 90px 120px 16px"
          onclick={(ev) => (e.is_dir ? (path = e.path) : togglePick(e, idx, ev))}
        >
          <input type="checkbox" checked={pickedSet.has(e.path)} onclick={(ev) => togglePick(e, idx, ev)} title="Chọn để tải lên Drive" />
          <span class="name">{e.is_dir ? "📁" : "📄"} {e.name} {#if merge}<span class="badge warn">sẽ gộp vào</span>{/if}</span>
          <span class="muted" style="text-align:right">{e.is_dir ? "" : fmtBytes(e.size)}</span>
          <span class="muted">{fmtDate(e.modified)}</span>
          <span class="muted">{e.is_dir ? "›" : ""}</span>
        </div>
      {/each}
    {/if}
  </div>

  <div class="foot">
    {#if path}
      <span>{entries.filter((e) => e.is_dir).length} thư mục · {entries.filter((e) => !e.is_dir).length} file</span>
      {#if picked.length}
        <span class="accent-text">{picked.length} mục chọn để tải lên</span>
        <button class="ghost small" onclick={() => (picked = [])}>Bỏ chọn</button>
      {/if}
    {:else}
      <span>{volumes.length} ổ</span>
    {/if}
  </div>
</section>

<style>
  .dest { margin: 10px 12px 4px; padding: 10px 12px; border: 1px solid rgba(255, 138, 31, 0.55); background: rgba(255, 138, 31, 0.07); border-radius: var(--radius); display: flex; flex-direction: column; gap: 5px; }
  .dest.empty-dest { border-style: dashed; border-color: var(--line); background: none; }
  .dest-head { display: flex; align-items: center; gap: 8px; }
  .label { font-size: 12px; color: var(--accent); font-weight: 600; }
  .empty-dest .label { color: var(--muted); }
  .spacer { flex: 1; }
  .small { font-size: 12px; line-height: 1.45; }
  button.small { padding: 3px 9px; font-size: 12px; }
  .dest-vol { display: flex; gap: 6px; align-items: baseline; font-size: 13px; }
  .dest-path { font-size: 13px; word-break: break-all; line-height: 1.45; user-select: text; }
  .preview { margin-top: 4px; padding-top: 6px; border-top: 1px dashed rgba(255, 138, 31, 0.3); display: flex; flex-direction: column; gap: 3px; }
  .pv-row { display: flex; gap: 8px; align-items: center; font-size: 12px; min-width: 0; padding-left: 14px; }
  .pv-name { overflow: hidden; text-overflow: ellipsis; white-space: nowrap; min-width: 0; }
  .pv-row .badge { flex: none; }
  .hint { font-size: 11px; padding: 6px 12px 2px; }
  .row.dir { cursor: pointer; }
  .row.file { opacity: 0.6; cursor: pointer; }
  .row.file.sel { opacity: 1; }
  .accent-text { color: var(--accent); }
  .crumbs button.here { color: var(--text); font-weight: 600; }
</style>
