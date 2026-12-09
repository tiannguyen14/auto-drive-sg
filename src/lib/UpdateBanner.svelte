<script>
  import { upd, installUpdate } from "./updater.svelte.js";
  import { fmtBytes } from "./api.js";

  let showNotes = $state(false);
  const pct = $derived(upd.total ? Math.min(100, (upd.got / upd.total) * 100) : 0);
</script>

{#if upd.update && !upd.dismissed}
  <div class="upd">
    <div class="line">
      <span>🎉 Có bản mới <b>{upd.update.version}</b> <span class="muted">(đang dùng {upd.update.currentVersion})</span></span>
      {#if upd.update.body}
        <button class="ghost small" onclick={() => (showNotes = !showNotes)}>{showNotes ? "Ẩn" : "Có gì mới?"}</button>
      {/if}
      <span class="spacer"></span>
      {#if upd.installing}
        <span class="muted small">
          {upd.total ? `Đang tải ${fmtBytes(upd.got)} / ${fmtBytes(upd.total)}` : "Đang tải bản cập nhật…"}
        </span>
        <div class="bar" style="width:140px"><i style="width:{pct}%"></i></div>
      {:else}
        <button class="ghost" onclick={() => (upd.dismissed = true)}>Để sau</button>
        <button class="primary" onclick={installUpdate}>Cập nhật và khởi động lại</button>
      {/if}
    </div>
    {#if showNotes && upd.update.body}
      <pre class="notes">{upd.update.body}</pre>
    {/if}
  </div>
{/if}

<style>
  .upd { border: 1px solid rgba(255, 138, 31, 0.45); background: rgba(255, 138, 31, 0.08); border-radius: var(--radius); padding: 8px 12px; display: flex; flex-direction: column; gap: 6px; }
  .line { display: flex; align-items: center; gap: 10px; }
  .spacer { flex: 1; }
  .small { font-size: 12px; }
  button.small { padding: 2px 8px; }
  .notes { margin: 0; white-space: pre-wrap; font: inherit; font-size: 12px; color: var(--muted); max-height: 160px; overflow: auto; }
</style>
