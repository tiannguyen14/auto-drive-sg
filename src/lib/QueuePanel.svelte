<script>
  import { onMount } from "svelte";
  import { api, on, fmtBytes, fmtSpeed, fmtEta, errText } from "./api.js";
  import { revealItemInDir } from "@tauri-apps/plugin-opener";

  let jobs = $state([]);
  let progress = $state({}); // file_id -> FileProgress
  let totalSpeed = $state(0);
  let scan = $state({}); // job_id -> {files, folders}
  let expanded = $state(null);
  let files = $state([]);
  let error = $state("");

  const STATUS = {
    scanning: ["Đang quét Drive", "accent"],
    active: ["Đang tải", "accent"],
    paused: ["Tạm dừng", "warn"],
    done: ["Xong", "ok"],
    failed: ["Có lỗi", "err"],
    canceled: ["Đã hủy", ""],
  };
  const FILE_STATUS = {
    queued: "Chờ",
    downloading: "Đang tải",
    verifying: "Kiểm tra md5",
    done: "Xong",
    skipped: "Bỏ qua",
    failed: "Lỗi",
    paused: "Tạm dừng",
    canceled: "Đã hủy",
  };

  async function refresh() {
    try {
      jobs = await api.listJobs();
      if (expanded != null) files = await api.jobFiles(expanded);
    } catch (e) {
      error = errText(e);
    }
  }

  onMount(() => {
    refresh();
    const subs = [
      on("jobs-changed", refresh),
      on("transfer-progress", (p) => {
        progress = Object.fromEntries(p.files.map((f) => [f.file_id, f]));
        totalSpeed = p.total_speed;
      }),
      on("scan-progress", (s) => (scan = { ...scan, [s.job_id]: s })),
    ];
    return () => subs.forEach((s) => s.then((un) => un()));
  });

  // Byte đã xong của job = số trong DB (không gồm file đang tải) + số trực tiếp của file đang tải.
  function liveDone(job) {
    let extra = 0;
    let speed = 0;
    for (const p of Object.values(progress)) {
      if (p.job_id !== job.id) continue;
      speed += p.speed;
      extra += p.received;
    }
    return { done: Math.min(job.total_bytes, job.done_bytes + extra), speed };
  }

  async function act(fn, id) {
    error = "";
    try {
      await fn(id);
    } catch (e) {
      error = errText(e);
    }
  }

  async function toggle(job) {
    if (expanded === job.id) {
      expanded = null;
      files = [];
    } else {
      expanded = job.id;
      files = await api.jobFiles(job.id);
    }
  }
</script>

<section class="panel queue">
  <div class="panel-head">
    <h2>Hàng chờ</h2>
    <span class="badge">{jobs.filter((j) => j.status === "active" || j.status === "scanning").length} đang chạy</span>
    {#if totalSpeed}<span class="badge accent">{fmtSpeed(totalSpeed)}</span>{/if}
    {#if error}<span class="err" style="margin-left:auto">{error}</span>{/if}
  </div>
  <div class="list">
    {#if jobs.length === 0}
      <div class="empty">Chưa có tác vụ nào. Chọn file trên Drive, chọn thư mục trên máy rồi bấm Tải về.</div>
    {/if}
    {#each jobs as job (job.id)}
      {@const live = liveDone(job)}
      {@const pct = job.total_bytes ? (live.done / job.total_bytes) * 100 : job.status === "done" ? 100 : 0}
      {@const st = STATUS[job.status] ?? [job.status, ""]}
      <div class="job">
        <!-- svelte-ignore a11y_click_events_have_key_events, a11y_no_static_element_interactions -->
        <div class="job-main" onclick={() => toggle(job)}>
          <div class="job-title">
            <span class="caret">{expanded === job.id ? "▾" : "▸"}</span>
            <span class="name" title={job.title}>{job.title}</span>
            <span class="badge {st[1]}">{st[0]}</span>
          </div>

          <div class="progress">
            <div class="bar {job.status}"><i style="width:{pct}%"></i></div>
            <span class="pct">{job.status === "scanning" ? "" : `${Math.floor(pct)}%`}</span>
          </div>

          <div class="stats">
            {#if job.status === "scanning"}
              <span class="stat">Đã quét <b>{scan[job.id]?.files ?? 0}</b> file trong <b>{scan[job.id]?.folders ?? 0}</b> thư mục…</span>
            {:else}
              <span class="stat"><b>{job.done_files}</b><i>/{job.total_files} file</i></span>
              <span class="stat"><b>{fmtBytes(live.done)}</b><i>/ {fmtBytes(job.total_bytes)}</i></span>
              {#if live.speed}
                <span class="stat speed"><b>{fmtSpeed(live.speed)}</b></span>
                <span class="stat"><i>còn</i> <b>{fmtEta(job.total_bytes - live.done, live.speed)}</b></span>
              {/if}
              {#if job.failed_files}<span class="stat err"><b>{job.failed_files}</b> lỗi</span>{/if}
            {/if}
          </div>

          <div class="where">
            <span class="dest" title={job.dest_root}>📁 {job.dest_root}</span>
            <span class="acct" title="Tài khoản Google">👤 {job.account}</span>
          </div>
          {#if job.error}<div class={job.status === "active" || job.status === "done" ? "muted" : "warn"} style="font-size:12px">{job.error}</div>{/if}
        </div>
        <div class="job-actions">
          {#if job.status === "active"}
            <button onclick={() => act(api.pauseJob, job.id)}>Tạm dừng</button>
          {:else if job.status === "paused"}
            <button class="primary" onclick={() => act(api.resumeJob, job.id)}>Tiếp tục</button>
          {/if}
          {#if job.failed_files > 0 || job.status === "canceled"}
            <button onclick={() => act(api.retryFailed, job.id)}>Thử lại</button>
          {/if}
          {#if ["active", "paused", "scanning"].includes(job.status)}
            <button class="danger" onclick={() => act(api.cancelJob, job.id)}>Hủy</button>
          {:else}
            <button class="ghost" onclick={() => revealItemInDir(job.dest_root)} title="Mở thư mục">📂</button>
            <button class="ghost danger" onclick={() => act(api.removeJob, job.id)} title="Xóa khỏi danh sách">✕</button>
          {/if}
        </div>
      </div>
      {#if expanded === job.id}
        <div class="files">
          {#each files as f (f.id)}
            {@const p = progress[f.id]}
            {@const got = p ? p.received : f.status === "done" || f.status === "skipped" ? f.size : f.bytes_done}
            <div class="row" style="grid-template-columns:1fr 110px 120px 90px">
              <span class="name" title={f.rel_path}>{f.rel_path}</span>
              <div class="bar {f.status}"><i style="width:{f.size ? (got / f.size) * 100 : 100}%"></i></div>
              <span class="muted" style="text-align:right">{fmtBytes(got)} / {fmtBytes(f.size)}</span>
              <span class={f.status === "failed" ? "err" : f.status === "done" ? "ok" : "muted"} title={f.error ?? ""}>
                {p?.phase === "verifying" ? "Kiểm tra md5" : FILE_STATUS[f.status] ?? f.status}{p?.speed ? ` ${fmtSpeed(p.speed)}` : ""}
              </span>
            </div>
            {#if f.error && f.status === "failed"}
              <div class="err" style="padding:0 12px 6px 24px;font-size:12px">{f.error}</div>
            {/if}
          {/each}
        </div>
      {/if}
    {/each}
  </div>
</section>

<style>
  .queue { height: 100%; }
  .job { display: flex; gap: 16px; padding: 12px 14px; border-bottom: 1px solid var(--line); align-items: flex-start; }
  .job-main { flex: 1; min-width: 0; display: flex; flex-direction: column; gap: 7px; cursor: pointer; }
  .job-title { display: flex; gap: 8px; align-items: center; min-width: 0; }
  .caret { color: var(--muted); width: 10px; }
  .job-title .name { font-weight: 600; overflow: hidden; text-overflow: ellipsis; white-space: nowrap; min-width: 0; }
  .job-title .badge { flex: none; }

  .progress { display: grid; grid-template-columns: 1fr 40px; gap: 10px; align-items: center; }
  .pct { font-size: 12px; text-align: right; font-variant-numeric: tabular-nums; color: var(--muted); }

  .stats { display: flex; flex-wrap: wrap; gap: 4px 22px; font-size: 13px; font-variant-numeric: tabular-nums; }
  .stat b { font-weight: 600; }
  .stat i { font-style: normal; color: var(--muted); margin-left: 3px; }
  .stat.speed b { color: var(--accent); }

  .where { display: flex; flex-direction: column; gap: 3px; font-size: 12px; color: var(--muted); min-width: 0; }
  .dest { word-break: break-all; line-height: 1.45; }
  .acct { overflow: hidden; text-overflow: ellipsis; white-space: nowrap; min-width: 0; }
  .acct { opacity: 0.8; }

  .job-actions { display: flex; gap: 6px; flex: none; padding-top: 1px; }
  .files { background: #16181c; border-bottom: 1px solid var(--line); max-height: 260px; overflow: auto; }
</style>
