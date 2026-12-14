<script>
  import { onMount } from "svelte";
  import { api, on, fmtBytes, fmtSpeed, fmtEta, errText } from "./api.js";
  import { revealItemInDir, openUrl } from "@tauri-apps/plugin-opener";

  // Nhãn theo loại job.
  const KIND = {
    download: { icon: "↓", verb: "Đang tải về", scan: "Đang quét Drive", run: "Đang tải" },
    upload: { icon: "↑", verb: "Đang tải lên", scan: "Đang quét thư mục", run: "Đang tải lên" },
    copy: { icon: "⧉", verb: "Đang sao chép", scan: "Đang quét Drive", run: "Đang sao chép" },
  };
  const kindOf = (job) => KIND[job.kind] ?? KIND.download;
  const isDriveDest = (job) => job.kind === "upload" || job.kind === "copy";
  const driveUrl = (id) => (id === "root" ? "https://drive.google.com/drive/my-drive" : `https://drive.google.com/drive/folders/${id}`);

  let jobs = $state([]);
  let progress = $state({}); // file_id -> FileProgress
  let totalSpeed = $state(0);
  let jobSpeed = $state({}); // job_id -> tốc độ đã làm mượt (cửa sổ 5s)
  let showAllSources = $state({}); // job_id -> true khi mở hết danh sách nguồn
  const SOURCES_MAX = 6;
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
        jobSpeed = Object.fromEntries(p.jobs.map((j) => [j.job_id, j.speed]));
      }),
      on("scan-progress", (s) => (scan = { ...scan, [s.job_id]: s })),
    ];
    return () => subs.forEach((s) => s.then((un) => un()));
  });

  // Byte đã xong của job = số trong DB (không gồm file đang tải) + số trực tiếp của file đang tải.
  function liveDone(job) {
    let extra = 0;
    for (const p of Object.values(progress)) if (p.job_id === job.id) extra += p.received;
    return { done: Math.min(job.total_bytes, job.done_bytes + extra), speed: jobSpeed[job.id] ?? 0 };
  }

  function liveSource(job, src) {
    let extra = 0;
    for (const p of Object.values(progress)) if (p.job_id === job.id && p.source === src.name) extra += p.received;
    const done = Math.min(src.total_bytes, src.done_bytes + extra);
    const pct = src.total_bytes ? (done / src.total_bytes) * 100 : src.done_files === src.total_files ? 100 : 0;
    return { done, pct };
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
      {@const st = job.status === "active" ? [kindOf(job).verb, "accent"] : job.status === "scanning" ? [kindOf(job).scan, "accent"] : STATUS[job.status] ?? [job.status, ""]}
      <div class="job">
        <!-- svelte-ignore a11y_click_events_have_key_events, a11y_no_static_element_interactions -->
        <div class="job-main" onclick={() => toggle(job)}>
          <div class="job-title">
            <span class="caret">{expanded === job.id ? "▾" : "▸"}</span>
            <span class="kind" title={job.kind === "upload" ? "Tải lên Drive" : job.kind === "copy" ? "Sao chép trên Drive" : "Tải về máy"}>{kindOf(job).icon}</span>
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
              {#if job.status === "active"}
                <!-- Luôn giữ chỗ khi đang chạy để số không nhảy ra vào. -->
                <span class="stat speed"><b>{live.speed ? fmtSpeed(live.speed) : "—"}</b></span>
                <span class="stat eta"><i>còn</i> <b>{live.speed ? fmtEta(job.total_bytes - live.done, live.speed) : "—"}</b></span>
              {/if}
              {#if job.failed_files}<span class="stat err"><b>{job.failed_files}</b> lỗi</span>{/if}
            {/if}
          </div>

          {#if job.sources?.length > 1}
            {@const all = showAllSources[job.id]}
            <!-- svelte-ignore a11y_click_events_have_key_events, a11y_no_static_element_interactions -->
            <div class="sources" onclick={(e) => e.stopPropagation()}>
              {#each all ? job.sources : job.sources.slice(0, SOURCES_MAX) as src (src.name)}
                {@const ls = liveSource(job, src)}
                <div class="src" title={src.name}>
                  <span class="src-name">{src.total_files > 1 ? "📁" : "📄"} {src.name}</span>
                  <div class="bar mini {src.failed_files ? 'failed' : ls.pct >= 100 ? 'done' : ''}"><i style="width:{ls.pct}%"></i></div>
                  <span class="src-num">{src.total_files > 1 ? `${src.done_files}/${src.total_files}` : `${Math.floor(ls.pct)}%`}</span>
                </div>
              {/each}
              {#if job.sources.length > SOURCES_MAX}
                <button class="ghost more" onclick={() => (showAllSources = { ...showAllSources, [job.id]: !all })}>
                  {all ? "Thu gọn" : `+ ${job.sources.length - SOURCES_MAX} nguồn khác`}
                </button>
              {/if}
            </div>
          {/if}

          <div class="where">
            {#if isDriveDest(job)}
              <span class="dest" title="Thư mục trên Google Drive">☁ {job.dest_label ?? job.dest_root}</span>
            {:else}
              <span class="dest" title={job.dest_root}>📁 {job.dest_root}</span>
            {/if}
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
            {#if isDriveDest(job)}
              <button class="ghost" onclick={() => openUrl(driveUrl(job.dest_root))} title="Mở thư mục trên Google Drive">☁</button>
            {:else}
              <button class="ghost" onclick={() => revealItemInDir(job.dest_root)} title="Mở thư mục">📂</button>
            {/if}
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
                {p?.phase === "verifying" ? "Kiểm tra md5" : f.status === "downloading" ? kindOf(jobs.find((j) => j.id === f.job_id) ?? {}).run : FILE_STATUS[f.status] ?? f.status}{p?.speed ? ` ${fmtSpeed(p.speed)}` : ""}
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
  .kind { color: var(--accent); font-weight: 700; width: 14px; text-align: center; flex: none; }
  .job-title .name { font-weight: 600; overflow: hidden; text-overflow: ellipsis; white-space: nowrap; min-width: 0; }
  .job-title .badge { flex: none; }

  .progress { display: grid; grid-template-columns: 1fr 40px; gap: 10px; align-items: center; }
  .pct { font-size: 12px; text-align: right; font-variant-numeric: tabular-nums; color: var(--muted); }

  .stats { display: flex; flex-wrap: wrap; gap: 4px 22px; font-size: 13px; font-variant-numeric: tabular-nums; }
  .stat b { font-weight: 600; }
  .stat i { font-style: normal; color: var(--muted); margin-left: 3px; }
  .stat.speed b { color: var(--accent); display: inline-block; min-width: 72px; }
  .stat.eta b { display: inline-block; min-width: 56px; }

  .sources { display: grid; grid-template-columns: repeat(auto-fill, minmax(230px, 1fr)); gap: 4px 18px; cursor: default; }
  .src { display: grid; grid-template-columns: minmax(0, 1fr) 70px 48px; gap: 8px; align-items: center; font-size: 12px; }
  .src-name { overflow: hidden; text-overflow: ellipsis; white-space: nowrap; color: var(--muted); }
  .src-num { text-align: right; font-variant-numeric: tabular-nums; color: var(--muted); }
  .bar.mini { height: 3px; }
  .more { justify-self: start; padding: 1px 6px; font-size: 12px; }

  .where { display: flex; flex-direction: column; gap: 3px; font-size: 12px; color: var(--muted); min-width: 0; }
  .dest { word-break: break-all; line-height: 1.45; }
  .acct { overflow: hidden; text-overflow: ellipsis; white-space: nowrap; min-width: 0; }
  .acct { opacity: 0.8; }

  .job-actions { display: flex; gap: 6px; flex: none; padding-top: 1px; }
  .files { background: #16181c; border-bottom: 1px solid var(--line); max-height: 260px; overflow: auto; }
</style>
