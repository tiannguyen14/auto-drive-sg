<script>
  // Hộp chọn thư mục đích trên Drive của mình (My Drive hoặc Shared drive).
  import { api, errText } from "./api.js";

  /** @type {{ email: string, heading: string, summary?: string, confirmLabel: string, onpick: (d: {id: string, label: string}) => void, onclose: () => void }} */
  let { email, heading, summary = "", confirmLabel, onpick, onclose } = $props();

  const ROOTS = [
    { id: "root", name: "My Drive" },
    { id: "drives", name: "Shared drives" },
  ];
  let stack = $state([ROOTS[0]]);
  let items = $state([]);
  let loading = $state(false);
  let error = $state("");
  let newName = $state("");
  let showNew = $state(false);
  let busy = $state(false);

  const current = $derived(stack[stack.length - 1]);
  // Danh sách Shared drives chưa phải thư mục, phải mở một drive trước.
  const pickable = $derived(current.id !== "drives");
  const label = $derived(stack.map((s) => s.name).join(" › "));

  async function load() {
    loading = true;
    error = "";
    try {
      const all = await api.driveList(email, current.id);
      items = all.filter((i) => i.is_folder);
    } catch (e) {
      error = errText(e);
      items = [];
    } finally {
      loading = false;
    }
  }

  $effect(() => {
    current;
    showNew = false;
    load();
  });

  async function makeDir() {
    if (!newName.trim()) return;
    busy = true;
    try {
      const f = await api.driveCreateFolder(email, current.id, newName.trim());
      newName = "";
      stack = [...stack, { id: f.id, name: f.name }];
    } catch (e) {
      error = errText(e);
    } finally {
      busy = false;
    }
  }

  async function confirm() {
    busy = true;
    error = "";
    try {
      await onpick({ id: current.id, label });
    } catch (e) {
      error = errText(e);
      busy = false;
    }
  }
</script>

<!-- svelte-ignore a11y_click_events_have_key_events, a11y_no_static_element_interactions -->
<div class="backdrop" onclick={onclose}>
  <div class="dialog panel" onclick={(e) => e.stopPropagation()}>
    <div class="panel-head">
      <h2>{heading}</h2>
      <button class="ghost" style="margin-left:auto" onclick={onclose}>✕</button>
    </div>
    {#if summary}<div class="summary muted">{summary}</div>{/if}

    <div class="toolbar">
      {#each ROOTS as r}
        <button class:primary={stack[0].id === r.id} onclick={() => (stack = [r])}>{r.name}</button>
      {/each}
      <span style="flex:1"></span>
      <button onclick={() => (showNew = !showNew)} disabled={!pickable}>+ Thư mục mới</button>
    </div>
    {#if showNew}
      <div class="toolbar">
        <!-- svelte-ignore a11y_autofocus -->
        <input autofocus style="flex:1" placeholder="Tên thư mục mới" bind:value={newName} onkeydown={(e) => e.key === "Enter" && makeDir()} />
        <button class="primary" onclick={makeDir} disabled={busy}>Tạo</button>
      </div>
    {/if}

    <div class="crumbs">
      {#each stack as s, i}
        {#if i > 0}<span>›</span>{/if}
        <button class:here={i === stack.length - 1} onclick={() => (stack = stack.slice(0, i + 1))}>{s.name}</button>
      {/each}
    </div>

    <div class="list">
      {#if loading}
        <div class="empty">Đang tải…</div>
      {:else if error}
        <div class="empty err">{error}</div>
      {:else if items.length === 0}
        <div class="empty">{pickable ? "Không có thư mục con. Có thể chọn luôn thư mục này." : "Không có Shared drive nào."}</div>
      {:else}
        {#each items as it (it.id)}
          <!-- svelte-ignore a11y_click_events_have_key_events, a11y_no_static_element_interactions -->
          <div class="row" style="grid-template-columns:1fr 16px;cursor:pointer" onclick={() => (stack = [...stack, { id: it.id, name: it.name }])}>
            <span class="name">📁 {it.name}</span>
            <span class="muted">›</span>
          </div>
        {/each}
      {/if}
    </div>

    <div class="foot dest">
      <span class="muted">Đến:</span>
      <b class="dest-label" title={label}>{pickable ? label : "chọn một Shared drive"}</b>
      <span style="flex:1"></span>
      <button onclick={onclose}>Hủy</button>
      <button class="primary" onclick={confirm} disabled={!pickable || busy}>{busy ? "Đang tạo…" : confirmLabel}</button>
    </div>
  </div>
</div>

<style>
  .backdrop { position: fixed; inset: 0; background: rgba(0, 0, 0, 0.55); display: grid; place-items: center; z-index: 10; }
  .dialog { width: 560px; max-width: calc(100vw - 32px); height: min(620px, calc(100vh - 60px)); }
  .summary { padding: 8px 14px 0; font-size: 12px; }
  .crumbs button.here { color: var(--text); font-weight: 600; }
  .dest { align-items: center; gap: 8px; font-size: 13px; color: var(--text); }
  .dest-label { overflow: hidden; text-overflow: ellipsis; white-space: nowrap; min-width: 0; }
</style>
