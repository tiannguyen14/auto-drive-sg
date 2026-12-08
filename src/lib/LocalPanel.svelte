<script>
  import { api, fmtBytes, fmtDate, errText } from "./api.js";
  import { open as openDialog } from "@tauri-apps/plugin-dialog";

  /** @type {{ path: string|null, volume: any }} */
  let { path = $bindable(null), volume = $bindable(null) } = $props();

  let volumes = $state([]);
  let entries = $state([]);
  let error = $state("");
  let newName = $state("");
  let showNew = $state(false);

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
    } catch (e) {
      error = errText(e);
      entries = [];
    }
  }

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
    <span class="muted">Chọn nơi lưu file</span>
  </div>

  <div class="toolbar">
    <button onclick={up} disabled={!path}>← Lên</button>
    <button onclick={() => (path ? loadDir() : loadVolumes())}>↻</button>
    <button onclick={() => (path = null)}>Chọn ổ</button>
    <button onclick={pick}>Chọn thư mục…</button>
    <button onclick={() => (showNew = !showNew)} disabled={!path}>+ Thư mục</button>
  </div>

  {#if showNew}
    <div class="toolbar">
      <!-- svelte-ignore a11y_autofocus -->
      <input autofocus style="flex:1" placeholder="Tên thư mục mới" bind:value={newName} onkeydown={(e) => e.key === "Enter" && makeDir()} />
      <button class="primary" onclick={makeDir}>Tạo</button>
    </div>
  {/if}

  {#if path}
    <div class="crumbs">
      {#each crumbs as c, i}
        {#if i > 0}<span>›</span>{/if}
        <button onclick={() => (path = c.path)}>{c.name}</button>
      {/each}
    </div>
  {/if}

  <div class="list">
    {#if !path}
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
      {#each entries as e (e.path)}
        <!-- svelte-ignore a11y_click_events_have_key_events, a11y_no_static_element_interactions -->
        <div
          class="row"
          style="grid-template-columns:1fr 90px 120px;{e.is_dir ? '' : 'opacity:.55'}"
          ondblclick={() => e.is_dir && (path = e.path)}
          onclick={() => e.is_dir && (path = e.path)}
        >
          <span class="name">{e.is_dir ? "📁" : "📄"} {e.name}</span>
          <span class="muted" style="text-align:right">{e.is_dir ? "" : fmtBytes(e.size)}</span>
          <span class="muted">{fmtDate(e.modified)}</span>
        </div>
      {/each}
    {/if}
  </div>

  <div class="foot">
    {#if volume}
      <span>Trống {fmtBytes(volume.available)}</span>
      <span>{volume.file_system}</span>
      {#if fat32}<span class="warn">FAT32: file trên 4GB sẽ không ghi được</span>{/if}
    {:else}
      <span>{volumes.length} ổ</span>
    {/if}
  </div>
</section>
