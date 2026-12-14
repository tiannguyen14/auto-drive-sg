<script>
  import { api, fmtBytes, fmtDate, errText } from "./api.js";

  /** @type {{ email: string|null, selected: any[], location?: any }} */
  let { email, selected = $bindable([]), location = $bindable(null) } = $props();

  const ROOTS = [
    { id: "root", name: "My Drive" },
    { id: "shared", name: "Được chia sẻ" },
    { id: "drives", name: "Shared drives" },
  ];

  let stack = $state([ROOTS[0]]);
  let items = $state([]);
  let loading = $state(false);
  let error = $state("");
  let link = $state("");
  let filter = $state("");
  let lastClicked = -1;

  const current = $derived(stack[stack.length - 1]);

  // Thư mục đang mở, dùng làm nơi đến khi tải lên. "Được chia sẻ"/"Shared drives" là danh sách, không phải thư mục.
  $effect(() => {
    const c = current;
    location =
      c && !c.file && c.id !== "shared" && c.id !== "drives"
        ? { id: c.id, label: stack.map((s) => s.name.replace(/^🔗 /, "")).join(" › ") }
        : null;
  });

  // Đổi tài khoản thì quay về My Drive.
  $effect(() => {
    email;
    stack = [ROOTS[0]];
  });
  const shown = $derived(
    filter ? items.filter((i) => i.name.toLowerCase().includes(filter.toLowerCase())) : items
  );
  const selIds = $derived(new Set(selected.map((s) => s.id)));
  const selBytes = $derived(selected.reduce((a, s) => a + (s.size ?? 0), 0));

  async function load() {
    if (!email || !current) {
      items = [];
      return;
    }
    if (current.file) {
      items = [current.file];
      selected = [current.file];
      return;
    }
    loading = true;
    error = "";
    try {
      items = await api.driveList(email, current.id);
    } catch (e) {
      error = errText(e);
      items = [];
    } finally {
      loading = false;
    }
  }

  $effect(() => {
    // Tải lại khi đổi tài khoản hoặc thư mục.
    email;
    current;
    selected = [];
    filter = "";
    load();
  });

  function openRoot(r) {
    stack = [r];
  }
  function open(item) {
    if (item.is_folder) stack = [...stack, { id: item.id, name: item.name }];
  }
  function goTo(i) {
    stack = stack.slice(0, i + 1);
  }

  function toggle(item, idx, ev) {
    if (item.is_google_doc) return;
    if (ev.shiftKey && lastClicked >= 0) {
      const [a, b] = [Math.min(lastClicked, idx), Math.max(lastClicked, idx)];
      const range = shown.slice(a, b + 1).filter((i) => !i.is_google_doc);
      const ids = new Set(selected.map((s) => s.id));
      selected = [...selected, ...range.filter((r) => !ids.has(r.id))];
    } else if (selIds.has(item.id)) {
      selected = selected.filter((s) => s.id !== item.id);
    } else {
      selected = [...selected, item];
    }
    lastClicked = idx;
  }

  // Chọn tất cả theo danh sách đang hiện (đã lọc), bỏ qua Google Docs.
  const pickable = $derived(shown.filter((i) => !i.is_google_doc));
  const allSelected = $derived(pickable.length > 0 && pickable.every((i) => selIds.has(i.id)));

  function toggleAll() {
    if (allSelected) {
      const drop = new Set(pickable.map((i) => i.id));
      selected = selected.filter((s) => !drop.has(s.id));
    } else {
      selected = [...selected, ...pickable.filter((i) => !selIds.has(i.id))];
    }
  }

  async function pasteLink() {
    if (!link.trim() || !email) return;
    error = "";
    try {
      const item = await api.driveResolveLink(email, link.trim());
      link = "";
      // Folder: mở như thư mục gốc. File lẻ: hiện riêng file đó, chọn sẵn.
      stack = item.is_folder
        ? [{ id: item.id, name: "🔗 " + item.name }]
        : [{ id: item.id, name: "🔗 " + item.name, file: item }];
    } catch (e) {
      error = errText(e);
    }
  }
</script>

<section class="panel">
  <div class="panel-head">
    <h2>Google Drive</h2>
    <span class="muted">{email ?? ""}</span>
  </div>

  <div class="toolbar">
    {#each ROOTS as r}
      <button class:primary={stack[0]?.id === r.id && stack[0]?.name === r.name} onclick={() => openRoot(r)}>{r.name}</button>
    {/each}
    <button class="ghost" onclick={load} disabled={!email || loading} title="Tải lại">↻</button>
  </div>

  <div class="toolbar">
    <input
      style="flex:1;min-width:160px"
      placeholder="Dán link Drive (file hoặc folder) rồi Enter"
      bind:value={link}
      onkeydown={(e) => e.key === "Enter" && pasteLink()}
      disabled={!email}
    />
    <input style="width:140px" placeholder="Lọc tên…" bind:value={filter} disabled={!email} />
    <button onclick={toggleAll} disabled={!pickable.length || loading} class:primary={allSelected}>
      {allSelected ? "Bỏ chọn tất cả" : filter ? `Chọn ${pickable.length} mục đã lọc` : "Chọn tất cả"}
    </button>
  </div>

  <div class="crumbs">
    {#each stack as s, i}
      {#if i > 0}<span>›</span>{/if}
      <button onclick={() => goTo(i)}>{s.name}</button>
    {/each}
  </div>

  <div class="list">
    {#if !email || !current}
      <div class="empty"></div>
    {:else if loading}
      <div class="empty">Đang tải danh sách…</div>
    {:else if error}
      <div class="empty err">{error}</div>
    {:else if shown.length === 0}
      <div class="empty">Thư mục trống.</div>
    {:else}
      <div class="row" style="grid-template-columns:22px 1fr 90px 120px;color:var(--muted);font-size:12px">
        <input type="checkbox" checked={allSelected} onchange={toggleAll} title="Chọn tất cả" />
        <span>Tên</span><span style="text-align:right">Dung lượng</span><span>Sửa đổi</span>
      </div>
      {#each shown as item, idx (item.id + idx)}
        <!-- svelte-ignore a11y_click_events_have_key_events, a11y_no_static_element_interactions -->
        <div
          class="row"
          class:sel={selIds.has(item.id)}
          style="grid-template-columns:22px 1fr 90px 120px;{item.is_google_doc ? 'opacity:.45' : ''}"
          onclick={(e) => toggle(item, idx, e)}
          ondblclick={() => open(item)}
          title={item.is_google_doc ? "Google Docs/Sheets/Slides không có file gốc để tải" : item.name}
        >
          <input type="checkbox" checked={selIds.has(item.id)} disabled={item.is_google_doc} onclick={(e) => e.stopPropagation()} onchange={(e) => toggle(item, idx, e)} />
          <span class="name">{item.is_folder ? "📁" : "🎞️"} {item.name}</span>
          <span class="muted" style="text-align:right">{item.is_folder ? "" : fmtBytes(item.size)}</span>
          <span class="muted">{fmtDate(item.modified_time)}</span>
        </div>
      {/each}
    {/if}
  </div>

  <div class="foot">
    <span>{shown.length} mục</span>
    <span>{selected.length} đã chọn{selBytes ? ` · ${fmtBytes(selBytes)}` : ""}</span>
    <span class="muted">Nhấp đúp để mở folder · Shift để chọn dải</span>
  </div>
</section>
