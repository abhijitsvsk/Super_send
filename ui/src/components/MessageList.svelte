<script lang="ts">
  import Icon from "./Icon.svelte";
  import { store } from "../lib/store.svelte";
  import { api } from "../lib/api";
  import {
    dateKey,
    fileExtLabel,
    formatBytes,
    formatDateHeading,
    formatMbps,
    formatTime,
    isImageMime,
    looksLikeCode,
  } from "../lib/format";
  import type { AttachmentRecord, MessageRecord } from "../lib/types";

  let scroller = $state<HTMLDivElement | null>(null);
  let brokenImages = $state<Record<string, boolean>>({});
  let openMenuMsgId = $state<string | null>(null);
  let lightbox = $state<{ msg: MessageRecord; att: AttachmentRecord; url: string | null; isThumb: boolean; loading: boolean } | null>(null);
  let lbZoom = $state(1);
  let lbPortrait = $state(false);

  const chatImages = $derived.by(() => {
    const items: { msg: MessageRecord; att: AttachmentRecord }[] = [];
    for (const m of store.messages) {
      for (const a of m.attachments) {
        if (isImageMime(a.mime_type, a.file_name)) {
          items.push({ msg: m, att: a });
        }
      }
    }
    return items;
  });

  const lightboxIndex = $derived.by(() => {
    if (!lightbox) return -1;
    const id = lightbox.att.id;
    return chatImages.findIndex((x) => x.att.id === id);
  });

  function stepLightbox(delta: number) {
    if (!lightbox || chatImages.length < 2) return;
    const idx = lightboxIndex;
    if (idx < 0) return;
    const nextIdx = (idx + delta + chatImages.length) % chatImages.length;
    const next = chatImages[nextIdx];
    void openLightbox(next.msg, next.att);
  }

  function zoomLightbox(next: number) {
    lbZoom = Math.min(4, Math.max(1, Math.round(next * 100) / 100));
  }

  function onLightboxWheel(e: WheelEvent) {
    if (!lightbox) return;
    if (e.ctrlKey || e.metaKey) {
      e.preventDefault();
      zoomLightbox(lbZoom + (e.deltaY < 0 ? 0.25 : -0.25));
    }
  }
  let lastCount = 0;
  let lastTailId: string | null = null;
  let lastPeerId: string | null = null;
  let prevScrollHeight = 0;
  let prevScrollTop = 0;

  $effect(() => {
    const count = store.messages.length;
    const tailId = count > 0 ? store.messages[count - 1].id : null;
    const peerId = store.activePeerId;
    const op = store.lastListOp;
    const el = scroller;
    if (!el) return;

    const peerChanged = peerId !== lastPeerId;
    lastPeerId = peerId;

    if (peerChanged || op === "replace") {
      lastCount = count;
      lastTailId = tailId;
      requestAnimationFrame(() => {
        if (scroller) scroller.scrollTop = scroller.scrollHeight;
      });
      return;
    }

    if (op === "prepend") {
      lastCount = count;
      lastTailId = tailId;
      const oldH = prevScrollHeight;
      const oldT = prevScrollTop;
      requestAnimationFrame(() => {
        if (scroller) {
          scroller.scrollTop = oldT + (scroller.scrollHeight - oldH);
        }
      });
      return;
    }

    if (op === "delete") {
      lastCount = count;
      lastTailId = tailId;
      return;
    }

    if (count > lastCount || (op === "append" && tailId !== lastTailId)) {
      const distFromBottom = el.scrollHeight - el.scrollTop - el.clientHeight;
      const lastMsg = count > 0 ? store.messages[count - 1] : null;
      const mine = Boolean(lastMsg && store.device && lastMsg.sender_id === store.device.node_id);
      lastCount = count;
      lastTailId = tailId;
      if (mine || distFromBottom < 180) {
        requestAnimationFrame(() => {
          if (scroller) scroller.scrollTop = scroller.scrollHeight;
        });
      }
    } else {
      lastCount = count;
      lastTailId = tailId;
    }
  });

  $effect(() => {
    for (const m of store.messages) {
      if (m.reply_to_id && !store.messages.some((x) => x.id === m.reply_to_id) && !store.replySnippets[m.reply_to_id]) {
        void store.ensureReplySnippet(m.reply_to_id);
      }
    }
  });

  function isMine(msg: MessageRecord): boolean {
    return Boolean(store.device && msg.sender_id === store.device.node_id);
  }

  function findReplySnippet(replyId: string | null): string | null {
    if (!replyId) return null;
    const local = store.messages.find((m) => m.id === replyId);
    if (local) return local.body || local.attachments[0]?.file_name || "Attachment";
    const remote = store.replySnippets[replyId];
    if (remote) return remote.body || remote.file_name || "Attachment";
    return "Earlier message";
  }

  async function handleLoadOlder() {
    if (scroller) {
      prevScrollHeight = scroller.scrollHeight;
      prevScrollTop = scroller.scrollTop;
    }
    await store.loadOlderMessages();
  }

  async function openLightbox(msg: MessageRecord, att: AttachmentRecord) {
    lbZoom = 1;
    lbPortrait = false;
    const thumb = api.thumbDataUrl(att.thumb_bytes);
    lightbox = { msg, att, url: thumb, isThumb: Boolean(thumb), loading: true };
    const missing = !store.isAndroid && Boolean(store.missingAttachments[att.id]);
    if (att.local_path && !att.local_path.startsWith("content://")) {
      if (missing) {
        lightbox = { msg, att, url: thumb, isThumb: Boolean(thumb), loading: false };
        return;
      }
      const fullUrl = api.filePreviewUrl(att.local_path);
      if (fullUrl) {
        lightbox = { msg, att, url: fullUrl, isThumb: false, loading: false };
        return;
      }
    }
    if (att.local_path && att.local_path.startsWith("content://")) {
      lightbox = { msg, att, url: thumb, isThumb: Boolean(thumb), loading: false };
      return;
    }
    const previewPath = await store.previewAttachment(msg.peer_id, att);
    if (!lightbox || lightbox.att.id !== att.id) return;
    if (previewPath) {
      const fullUrl = api.filePreviewUrl(previewPath);
      if (fullUrl) {
        lightbox = { msg, att, url: fullUrl, isThumb: false, loading: false };
        return;
      }
    }
    lightbox = { msg, att, url: thumb, isThumb: Boolean(thumb), loading: false };
  }

  function closeLightbox() {
    lightbox = null;
    lbZoom = 1;
    lbPortrait = false;
  }

  async function shareAtt(att: AttachmentRecord) {
    if (!att.local_path) return;
    try {
      await api.shareLocalFile(att.local_path, att.mime_type);
    } catch (e) {
      store.toast(`Could not share file: ${String(e)}`, "error", 3500);
    }
  }

  async function openAtt(msg: MessageRecord, att: AttachmentRecord) {
    let targetPath = att.local_path;
    if (!targetPath) {
      // Open without saving permanently (auto-cleaned 24h preview cache).
      targetPath = await store.previewAttachment(msg.peer_id, att);
    }
    if (!targetPath) return;
    try {
      await api.openLocalFile(targetPath, att.mime_type);
    } catch (e) {
      store.toast(`Could not open file: ${String(e)}`, "error", 4000);
    }
  }

  async function downloadAtt(msg: MessageRecord, att: AttachmentRecord) {
    await store.downloadAttachment(msg.peer_id, att);
  }

  async function revealAtt(att: AttachmentRecord) {
    if (!att.local_path) return;
    try {
      await api.revealLocalFile(att.local_path);
    } catch (e) {
      store.toast(`Could not reveal file: ${String(e)}`, "error");
    }
  }

  async function copyMsg(msg: MessageRecord) {
    const content = msg.body || msg.extracted_urls[0] || msg.attachments[0]?.file_name || "";
    if (!content) return;
    await api.copyText(content);
    store.toast("Copied to clipboard", "success", 1800);
  }

  async function openUrlSafe(url: string) {
    try {
      await api.openExternalUrl(url);
    } catch (e) {
      store.toast(`Could not open link: ${String(e)}`, "error");
    }
  }

  function isAlbumCandidate(msg: MessageRecord): boolean {
    if (msg.body.trim().length > 0 || msg.reply_to_id) return false;
    if (msg.attachments.length !== 1) return false;
    const att = msg.attachments[0];
    return isImageMime(att.mime_type, att.file_name);
  }

  type TimelineEntry =
    | { kind: "single"; msg: MessageRecord; showDate: boolean }
    | { kind: "album"; msgs: MessageRecord[]; showDate: boolean };

  const timelineEntries = $derived.by((): TimelineEntry[] => {
    const out: TimelineEntry[] = [];
    const list = store.messages;
    let i = 0;
    while (i < list.length) {
      const msg = list[i];
      const prev = i > 0 ? list[i - 1] : null;
      const showDate = !prev || dateKey(prev.created_at) !== dateKey(msg.created_at);
      if (isAlbumCandidate(msg)) {
        const group: MessageRecord[] = [msg];
        let j = i + 1;
        while (j < list.length && group.length < 9) {
          const next = list[j];
          if (
            isAlbumCandidate(next) &&
            next.sender_id === msg.sender_id &&
            dateKey(next.created_at) === dateKey(msg.created_at) &&
            Math.abs(next.created_at - group[group.length - 1].created_at) <= 60_000
          ) {
            group.push(next);
            j += 1;
          } else {
            break;
          }
        }
        if (group.length >= 2) {
          out.push({ kind: "album", msgs: group, showDate });
          i = j;
          continue;
        }
      }
      out.push({ kind: "single", msg, showDate });
      i += 1;
    }
    return out;
  });

  function emptyStateCopy(): { title: string; desc: string } {
    if (store.searchQuery.trim()) {
      return {
        title: "No matches found",
        desc: `Nothing matched "${store.searchQuery.trim()}" in this view.`,
      };
    }
    switch (store.filterTab) {
      case "links":
        return { title: "No links yet", desc: "URLs you send will appear neatly here." };
      case "files":
        return { title: "No files yet", desc: "PDFs, docs, and ZIP archives appear here." };
      case "media":
        return { title: "No media yet", desc: "Photos and videos appear here." };
      default:
        return {
          title: `Start chatting with ${store.activeTitle}`,
          desc: "Messages, links, and files travel directly over your local Wi-Fi or hotspot.",
        };
    }
  }
</script>

<svelte:window
  onkeydown={(e) => {
    if (e.key === "Escape") {
      if (lightbox) closeLightbox();
      if (openMenuMsgId) openMenuMsgId = null;
    } else if (lightbox) {
      if (e.key === "ArrowLeft") stepLightbox(-1);
      else if (e.key === "ArrowRight") stepLightbox(1);
      else if (e.key === "+" || e.key === "=") zoomLightbox(lbZoom + 0.5);
      else if (e.key === "-") zoomLightbox(lbZoom - 0.5);
      else if (e.key === "0") zoomLightbox(1);
    }
  }}
  onclick={() => {
    if (openMenuMsgId) openMenuMsgId = null;
  }}
/>

<div class="timeline" bind:this={scroller}>
  {#if store.messages.length === 0 && !store.loadingMessages}
    {@const empty = emptyStateCopy()}
    <div class="empty">
      <div class="empty-icon">
        <Icon
          name={store.filterTab === "links"
            ? "link"
            : store.filterTab === "files"
              ? "file"
              : store.filterTab === "media"
                ? "image"
                : "bookmark"}
          size={24}
        />
      </div>
      <h2>{empty.title}</h2>
      <p>{empty.desc}</p>
    </div>
  {:else}
    <div class="messages-inner">
      {#if store.hasMoreMessages}
        <div class="load-older-wrap">
          <button
            type="button"
            class="load-older-btn"
            disabled={store.loadingOlder}
            onclick={() => void handleLoadOlder()}
          >
            {store.loadingOlder ? "Loading older messages…" : "Load older messages"}
          </button>
        </div>
      {/if}

      {#each timelineEntries as entry (entry.kind === "album" ? `album-${entry.msgs[0].id}` : entry.msg.id)}
        {@const msg = entry.kind === "album" ? entry.msgs[0] : entry.msg}
        {@const showDate = entry.showDate}
        {@const mine = isMine(msg)}
        {@const replyText = entry.kind === "single" ? findReplySnippet(msg.reply_to_id) : null}

        {#if showDate}
          <div class="date-sep">
            <span>{formatDateHeading(msg.created_at)}</span>
          </div>
        {/if}

        {#if entry.kind === "album"}
          <div class="msg-row" class:mine>
            <article class="bubble anim-bubble album-bubble" class:mine>
              <div class="album-grid count-{Math.min(entry.msgs.length, 4)}">
                {#each entry.msgs as am (am.id)}
                  {@const att = am.attachments[0]}
                  {@const preview = !brokenImages[att.id] ? api.thumbDataUrl(att.thumb_bytes) : null}
                  <button
                    type="button"
                    class="album-tile"
                    onclick={() => void openLightbox(am, att)}
                    title={att.file_name}
                  >
                    {#if preview}
                      <img
                        src={preview}
                        alt={att.file_name}
                        loading="lazy"
                        onerror={() => {
                          brokenImages = { ...brokenImages, [att.id]: true };
                        }}
                      />
                    {:else}
                      <div class="album-placeholder">
                        <Icon name="image" size={18} />
                        <span>{att.file_name}</span>
                      </div>
                    {/if}
                  </button>
                {/each}
              </div>
              <div class="bubble-meta tabular">
                <span>{entry.msgs.length} photos · {formatTime(entry.msgs[entry.msgs.length - 1].created_at)}</span>
              </div>
            </article>
          </div>
        {:else}

        <div class="msg-row" class:mine>
          <article class="bubble anim-bubble" class:mine class:menu-open={openMenuMsgId === msg.id}>
            {#if replyText}
              <div class="reply-ref">
                <span class="reply-label">Replying to</span>
                <span class="reply-text">{replyText}</span>
              </div>
            {/if}

            {#if msg.attachments.length > 0}
              <div class="att-stack">
                {#each msg.attachments as att (att.id)}
                  {@const prog = store.transfers[att.id]}
                  {@const failedErr = store.failedTransfers[att.id]}
                  {@const savedOnPeer = Boolean(store.savedAttachments[att.id])}
                  {@const sourceMissing = !store.isAndroid && Boolean(store.missingAttachments[att.id])}
                  {@const isImg = isImageMime(att.mime_type, att.file_name)}
                  {@const preview = isImg && !brokenImages[att.id] ? api.thumbDataUrl(att.thumb_bytes) : null}

                  {#if preview}
                    <button
                      type="button"
                      class="img-preview-btn"
                      onclick={() => void openLightbox(msg, att)}
                      title={`View ${att.file_name}`}
                    >
                      <img
                        src={preview}
                        alt={att.file_name}
                        loading="lazy"
                        onerror={() => {
                          brokenImages = { ...brokenImages, [att.id]: true };
                        }}
                      />
                    </button>
                  {/if}

                  <div class="file-card" class:compact-only={!(prog && prog.direction !== "send") && !(att.local_path && !sourceMissing) && mine}>
                    <div class="file-top">
                      <div class="file-badge">{fileExtLabel(att.file_name)}</div>
                      <div class="file-meta">
                        <span class="file-name" title={att.file_name}>{att.file_name}</span>
                        <span class="file-sub tabular">
                          {formatBytes(att.size_bytes)}
                          {#if prog}
                            · {prog.direction === "send" ? "Sending" : "Downloading"}
                            · {formatMbps(prog.speed_bps)}
                            · {prog.total_bytes > 0
                              ? `${Math.min(100, Math.round((prog.bytes_done / prog.total_bytes) * 100))}%`
                              : "…"}
                          {:else if failedErr}
                            · Failed
                          {:else if mine && savedOnPeer}
                            · <span class="saved-peer">Saved on {store.activePeer?.device_kind.toLowerCase() === "android" ? "Phone" : store.activeTitle}</span>{#if sourceMissing} · <span class="missing-badge">Source missing</span>{/if}
                          {:else if sourceMissing}
                            · <span class="missing-badge">Source missing</span>
                          {:else if att.local_path}
                            · Saved
                          {:else if !mine}
                            · Not downloaded
                          {/if}
                        </span>
                      </div>
                    </div>
                    {#if (prog && prog.direction !== "send") || (att.local_path && !sourceMissing) || !mine}
                      <div class="file-actions">
                        {#if prog && prog.direction !== "send"}
                          <button
                            type="button"
                            class="chip-btn"
                            onclick={() => store.cancelTransfer(att.id)}
                            aria-label="Cancel download"
                          >
                            <Icon name="close" size={13} />
                            Cancel
                          </button>
                        {:else if att.local_path && !sourceMissing}
                          <button
                            type="button"
                            class="chip-btn"
                            onclick={() => (isImg ? void openLightbox(msg, att) : void openAtt(msg, att))}
                          >
                            <Icon name="external" size={13} />
                            Open
                          </button>
                          {#if store.isAndroid}
                            <button
                              type="button"
                              class="chip-icon"
                              onclick={() => void shareAtt(att)}
                              title="Share"
                              aria-label="Share file"
                            >
                              <Icon name="share" size={14} />
                            </button>
                          {:else}
                            <button
                              type="button"
                              class="chip-icon"
                              onclick={() => revealAtt(att)}
                              title="Show in folder"
                              aria-label="Show in folder"
                            >
                              <Icon name="folder" size={14} />
                            </button>
                          {/if}
                        {:else if !mine}
                          <button
                            type="button"
                            class="chip-btn"
                            onclick={() => (isImg ? void openLightbox(msg, att) : void openAtt(msg, att))}
                            title="Open using temporary preview (auto-clears in 24h)"
                          >
                            <Icon name="external" size={13} />
                            Open
                          </button>
                          <button
                            type="button"
                            class="chip-btn primary-chip"
                            onclick={() => downloadAtt(msg, att)}
                            title={failedErr ? "Retry saving to your folder" : "Save permanently to your folder"}
                          >
                            <Icon name={failedErr ? "refresh" : "download"} size={13} />
                            {failedErr ? "Retry" : "Download"}
                          </button>
                        {/if}
                      </div>
                    {/if}
                  </div>

                  {#if prog && prog.total_bytes > 0}
                    <div class="progress-track" role="progressbar">
                      <div
                        class="progress-fill"
                        style="width: {Math.min(100, Math.round((prog.bytes_done / prog.total_bytes) * 100))}%;"
                      ></div>
                    </div>
                  {/if}
                {/each}
              </div>
            {/if}

            {#if msg.body}
              {#if looksLikeCode(msg.body)}
                <pre class="code-body"><code>{msg.body}</code></pre>
              {:else}
                <p class="text-body">{msg.body}</p>
              {/if}
            {/if}

            {#if msg.extracted_urls.length > 0}
              <div class="url-cards">
                {#each msg.extracted_urls as url (url)}
                  <div class="url-card">
                    <Icon name="link" size={14} class="url-icon" />
                    <button
                      type="button"
                      class="url-link"
                      onclick={() => openUrlSafe(url)}
                      title={url}
                    >
                      {url}
                    </button>
                    <button
                      type="button"
                      class="chip-icon"
                      onclick={async () => {
                        await api.copyText(url);
                        store.toast("Link copied", "success", 1600);
                      }}
                      title="Copy link"
                      aria-label="Copy link"
                    >
                      <Icon name="copy" size={13} />
                    </button>
                  </div>
                {/each}
              </div>
            {/if}

            <footer class="bubble-meta tabular">
              <span class="time">{formatTime(msg.created_at)}</span>
              {#if mine}
                <span
                  class="state"
                  class:delivered={msg.delivery_state === "delivered"}
                  class:queued={msg.delivery_state === "queued" || msg.delivery_state === "sending"}
                  class:failed={msg.delivery_state === "failed"}
                  title={msg.delivery_state}
                >
                  {#if msg.delivery_state === "delivered"}
                    <Icon name="checkDouble" size={13} strokeWidth={2.2} />
                  {:else if msg.delivery_state === "failed"}
                    <Icon name="alert" size={12} strokeWidth={2.2} />
                  {:else}
                    <Icon name="clock" size={12} strokeWidth={2.2} />
                  {/if}
                  <span class="sr-only">{msg.delivery_state}</span>
                </span>
              {/if}
              <span class="meta-label">
                {mine ? "You" : store.activeTitle} · {msg.kind} · {msg.delivery_state}
              </span>
              <button
                type="button"
                class="meta-more-btn"
                onclick={(e) => {
                  e.stopPropagation();
                  openMenuMsgId = openMenuMsgId === msg.id ? null : msg.id;
                }}
                aria-label="Message actions"
                title="Actions"
              >
                <Icon name="more" size={13} />
              </button>
            </footer>

            <!-- svelte-ignore a11y_click_events_have_key_events -->
            <!-- svelte-ignore a11y_no_static_element_interactions -->
            <div class="quick-actions" aria-label="Message actions" onclick={(e) => e.stopPropagation()}>
              <button
                type="button"
                class="qa-btn"
                onclick={() => {
                  openMenuMsgId = null;
                  void copyMsg(msg);
                }}
                title="Copy"
                aria-label="Copy message"
              >
                <Icon name="copy" size={13} />
              </button>
              <button
                type="button"
                class="qa-btn"
                onclick={() => {
                  openMenuMsgId = null;
                  store.replyTo = msg;
                }}
                title="Reply"
                aria-label="Reply to message"
              >
                <Icon name="reply" size={13} />
              </button>
              <button
                type="button"
                class="qa-btn danger"
                onclick={() => {
                  openMenuMsgId = null;
                  void store.deleteMessage(msg.id);
                }}
                title="Delete"
                aria-label="Delete message"
              >
                <Icon name="trash" size={13} />
              </button>
            </div>
          </article>
        </div>
        {/if}
      {/each}
    </div>
  {/if}
</div>

{#if lightbox}
  <!-- svelte-ignore a11y_click_events_have_key_events -->
  <!-- svelte-ignore a11y_no_static_element_interactions -->
  <div class="lightbox-backdrop anim-modal-backdrop" onclick={closeLightbox} onwheel={onLightboxWheel}>
    <div class="lightbox-bar" onclick={(e) => e.stopPropagation()}>
      <div class="lightbox-meta">
        <strong title={lightbox.att.file_name}>{lightbox.att.file_name}</strong>
        <span class="tabular">
          {formatBytes(lightbox.att.size_bytes)}{#if chatImages.length > 1 && lightboxIndex >= 0} · {lightboxIndex + 1} / {chatImages.length}{/if}
        </span>
      </div>
      <div class="lightbox-actions">
        {#if !store.isAndroid}
          <div class="lb-zoom-group" aria-label="Zoom controls">
            <button
              type="button"
              class="lb-tool-btn"
              disabled={lbZoom <= 1}
              onclick={() => zoomLightbox(lbZoom - 0.5)}
              title="Zoom out (-)"
              aria-label="Zoom out"
            >
              −
            </button>
            <button
              type="button"
              class="lb-tool-btn lb-zoom-readout tabular"
              onclick={() => zoomLightbox(1)}
              title="Fit to screen (0)"
            >
              {lbZoom === 1 ? "Fit" : `${Math.round(lbZoom * 100)}%`}
            </button>
            <button
              type="button"
              class="lb-tool-btn"
              disabled={lbZoom >= 4}
              onclick={() => zoomLightbox(lbZoom + 0.5)}
              title="Zoom in (+)"
              aria-label="Zoom in"
            >
              +
            </button>
          </div>
        {/if}
        {#if !lightbox.att.local_path}
          <button
            type="button"
            class="lb-pill-btn"
            onclick={() => lightbox && void downloadAtt(lightbox.msg, lightbox.att)}
          >
            <Icon name="download" size={14} />
            Save
          </button>
        {:else}
          {#if store.isAndroid}
            <button
              type="button"
              class="lb-pill-btn"
              onclick={() => lightbox && void shareAtt(lightbox.att)}
            >
              <Icon name="share" size={14} />
              Share
            </button>
          {/if}
          <button
            type="button"
            class="lb-pill-btn"
            onclick={() => lightbox && void openAtt(lightbox.msg, lightbox.att)}
          >
            <Icon name="external" size={14} />
            Open
          </button>
        {/if}
        <button type="button" class="lb-close" onclick={closeLightbox} aria-label="Close viewer" title="Close (Esc)">
          <Icon name="close" size={18} />
        </button>
      </div>
    </div>
    <div class="lightbox-stage" class:zoomed={lbZoom > 1} onclick={closeLightbox}>
      {#if chatImages.length > 1 && lbZoom === 1}
        <button
          type="button"
          class="lb-nav prev"
          onclick={(e) => {
            e.stopPropagation();
            stepLightbox(-1);
          }}
          aria-label="Previous image"
          title="Previous (←)"
        >
          <Icon name="back" size={20} />
        </button>
      {/if}

      {#if lightbox.url}
        <!-- svelte-ignore a11y_no_noninteractive_element_interactions -->
        <img
          src={lightbox.url}
          alt={lightbox.att.file_name}
          class:is-thumb={lightbox.isThumb && lbZoom === 1}
          class:zoomed={lbZoom > 1}
          style={lbZoom > 1
            ? lbPortrait
              ? `height: ${lbZoom * 100}%; width: auto; max-width: none; max-height: none;`
              : `width: ${lbZoom * 100}%; height: auto; max-width: none; max-height: none;`
            : ""}
          onload={(e) => {
            const img = e.currentTarget as HTMLImageElement;
            lbPortrait = img.naturalHeight > img.naturalWidth;
          }}
          onclick={(e) => e.stopPropagation()}
          ondblclick={(e) => {
            e.stopPropagation();
            zoomLightbox(lbZoom > 1 ? 1 : 2);
          }}
          onerror={() => {
            if (!lightbox) return;
            const thumb = api.thumbDataUrl(lightbox.att.thumb_bytes);
            if (thumb && lightbox.url !== thumb) {
              lightbox = { ...lightbox, url: thumb, isThumb: true, loading: false };
            } else {
              lightbox = { ...lightbox, url: null, isThumb: false, loading: false };
            }
          }}
        />
      {:else}
        <p class="lb-empty">Preview unavailable</p>
      {/if}

      {#if chatImages.length > 1 && lbZoom === 1}
        <button
          type="button"
          class="lb-nav next"
          onclick={(e) => {
            e.stopPropagation();
            stepLightbox(1);
          }}
          aria-label="Next image"
          title="Next (→)"
        >
          <Icon name="back" size={20} />
        </button>
      {/if}

      {#if lightbox.loading}
        <span class="lb-loading">Loading full resolution…</span>
      {:else if lightbox.isThumb && lightbox.url}
        <span class="lb-loading">Thumbnail preview · reconnect {store.activeTitle} or tap Save for full quality</span>
      {/if}
    </div>
  </div>
{/if}

<style>
  .timeline {
    flex: 1;
    overflow-y: auto;
    padding: 18px 16px;
    background-color: var(--bg-chat-pattern);
    background-image: radial-gradient(var(--bg-dot) 1px, transparent 1px);
    background-size: 20px 20px;
    display: flex;
    flex-direction: column;
  }

  .messages-inner {
    max-width: 820px;
    width: 100%;
    margin: 0 auto;
    display: flex;
    flex-direction: column;
    gap: 8px;
  }

  .empty {
    margin: auto;
    max-width: 340px;
    text-align: center;
    padding: 28px 20px;
    color: var(--ink-muted);
  }

  .empty-icon {
    width: 52px;
    height: 52px;
    border-radius: 16px;
    background: var(--accent-soft);
    border: 1px solid var(--accent-border);
    color: var(--accent);
    display: grid;
    place-items: center;
    margin: 0 auto 14px;
  }

  .empty h2 {
    margin: 0 0 6px;
    font-size: 16px;
    font-weight: 700;
    color: var(--ink);
  }

  .empty p {
    margin: 0;
    font-size: 13px;
    line-height: 1.5;
  }

  .date-sep {
    display: flex;
    justify-content: center;
    margin: 10px 0 4px;
  }

  .date-sep span {
    font-size: 11px;
    font-weight: 600;
    color: var(--ink-muted);
    background: var(--bg-surface);
    border: 1px solid var(--border);
    border-radius: var(--radius-pill);
    padding: 3px 11px;
  }

  .msg-row {
    display: flex;
    justify-content: flex-start;
  }
  .msg-row.mine {
    justify-content: flex-end;
  }

  .bubble {
    position: relative;
    max-width: min(76%, 560px);
    min-width: 120px;
    padding: 10px 12px 8px;
    border-radius: var(--radius-md);
    border-top-left-radius: 4px;
    background: var(--bubble-in);
    border: 1px solid var(--bubble-in-border);
    box-shadow: var(--shadow-sm);
    word-break: break-word;
  }
  .bubble.mine {
    border-top-left-radius: var(--radius-md);
    border-top-right-radius: 4px;
    background: var(--bubble-out);
    border-color: var(--bubble-out-border);
  }

  .reply-ref {
    display: flex;
    flex-direction: column;
    padding: 5px 9px;
    margin-bottom: 7px;
    border-left: 3px solid var(--accent);
    background: rgba(128, 128, 160, 0.08);
    border-radius: 6px;
    font-size: 12px;
  }
  .reply-label {
    font-size: 10.5px;
    font-weight: 700;
    color: var(--accent);
  }
  .reply-text {
    color: var(--ink-secondary);
    white-space: nowrap;
    overflow: hidden;
    text-overflow: ellipsis;
  }

  .text-body {
    margin: 0;
    font-size: 14px;
    line-height: 1.48;
    white-space: pre-wrap;
    color: var(--ink);
  }

  .code-body {
    margin: 0;
    padding: 9px 11px;
    border-radius: 8px;
    background: rgba(0, 0, 0, 0.24);
    border: 1px solid var(--border);
    font-family: var(--font-mono);
    font-size: 12.5px;
    line-height: 1.5;
    overflow-x: auto;
    white-space: pre;
    color: var(--ink);
  }

  .album-bubble {
    padding: 6px;
  }
  .album-grid {
    display: grid;
    grid-template-columns: repeat(2, minmax(110px, 150px));
    gap: 4px;
    border-radius: 10px;
    overflow: hidden;
  }
  .album-grid.count-3 {
    grid-template-columns: repeat(3, minmax(84px, 108px));
  }
  .album-tile {
    padding: 0;
    border: 1px solid var(--border);
    border-radius: 8px;
    overflow: hidden;
    background: var(--bg-canvas);
    aspect-ratio: 1 / 1;
    display: block;
  }
  .album-tile img {
    width: 100%;
    height: 100%;
    object-fit: cover;
    display: block;
  }
  .album-placeholder {
    width: 100%;
    height: 100%;
    display: flex;
    flex-direction: column;
    align-items: center;
    justify-content: center;
    gap: 4px;
    padding: 6px;
    color: var(--ink-muted);
    font-size: 10.5px;
    text-align: center;
  }
  .album-placeholder span {
    max-width: 100%;
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;
  }

  .att-stack {
    display: flex;
    flex-direction: column;
    gap: 6px;
    margin-bottom: 6px;
  }

  .img-preview-btn {
    border: 1px solid var(--border);
    border-radius: 10px;
    overflow: hidden;
    padding: 0;
    background: var(--bg-canvas);
    display: block;
    max-width: 340px;
  }
  .img-preview-btn img {
    display: block;
    width: 100%;
    max-height: 260px;
    object-fit: cover;
  }

  .file-card {
    display: flex;
    flex-direction: column;
    gap: 8px;
    padding: 8px 10px;
    border-radius: 10px;
    background: rgba(128, 136, 168, 0.08);
    border: 1px solid var(--border);
    min-width: 0;
  }
  .file-card.compact-only {
    gap: 0;
  }

  .file-top {
    display: flex;
    align-items: center;
    gap: 10px;
    min-width: 0;
  }

  .file-badge {
    min-width: 40px;
    height: 36px;
    padding: 0 6px;
    border-radius: 8px;
    background: var(--accent-soft);
    border: 1px solid var(--accent-border);
    color: var(--accent);
    font-family: var(--font-mono);
    font-size: 10.5px;
    font-weight: 700;
    display: grid;
    place-items: center;
    flex-shrink: 0;
  }

  .file-meta {
    flex: 1;
    min-width: 0;
    display: flex;
    flex-direction: column;
    gap: 2px;
  }

  .file-name {
    font-size: 13.5px;
    font-weight: 600;
    line-height: 1.28;
    overflow: hidden;
    text-overflow: ellipsis;
    display: -webkit-box;
    -webkit-line-clamp: 2;
    line-clamp: 2;
    -webkit-box-orient: vertical;
    word-break: break-word;
  }

  .file-sub {
    font-size: 11.5px;
    line-height: 1.25;
    color: var(--ink-muted);
    white-space: nowrap;
    overflow: hidden;
    text-overflow: ellipsis;
  }

  .file-actions {
    display: flex;
    align-items: center;
    flex-wrap: wrap;
    gap: 6px;
    border-top: 1px dashed var(--border-soft);
    padding-top: 7px;
  }

  .chip-btn {
    display: inline-flex;
    align-items: center;
    justify-content: center;
    gap: 5px;
    border: 1px solid var(--accent-border);
    background: var(--accent-soft);
    color: var(--accent);
    font-size: 12px;
    font-weight: 600;
    padding: 4px 11px;
    border-radius: 8px;
    white-space: nowrap;
  }
  .chip-btn.primary-chip {
    background: var(--accent);
    color: var(--accent-ink);
  }
  .chip-btn:hover {
    background: var(--accent);
    color: var(--accent-ink);
  }

  .chip-icon {
    width: 28px;
    height: 28px;
    border-radius: 8px;
    border: 1px solid var(--border);
    background: transparent;
    color: var(--ink-secondary);
    display: grid;
    place-items: center;
  }
  .chip-icon:hover {
    background: var(--bg-hover);
    color: var(--ink);
  }

  .progress-track {
    height: 4px;
    border-radius: 999px;
    background: var(--border);
    overflow: hidden;
  }
  .progress-fill {
    height: 100%;
    background: var(--accent);
    transition: width 120ms linear;
  }

  .url-cards {
    margin-top: 7px;
    display: flex;
    flex-direction: column;
    gap: 5px;
  }

  .url-card {
    display: flex;
    align-items: center;
    gap: 7px;
    padding: 6px 8px;
    border-radius: 8px;
    background: rgba(128, 136, 168, 0.08);
    border: 1px solid var(--border);
    color: var(--accent);
  }

  .url-link {
    flex: 1;
    min-width: 0;
    border: none;
    background: transparent;
    color: var(--accent);
    text-align: left;
    font-size: 12.5px;
    font-weight: 500;
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;
    text-decoration: underline;
    text-underline-offset: 2px;
    padding: 0;
  }

  .bubble-meta {
    margin-top: 5px;
    display: flex;
    align-items: center;
    justify-content: flex-end;
    gap: 5px;
    font-size: 10.5px;
    color: var(--ink-muted);
  }

  .meta-label {
    display: none;
  }

  .state {
    display: inline-flex;
    align-items: center;
  }
  .state.delivered {
    color: var(--status-online);
  }
  .state.queued {
    color: var(--status-queued);
  }
  .state.failed {
    color: var(--status-error);
  }

  .quick-actions {
    position: absolute;
    top: -12px;
    right: 8px;
    display: inline-flex;
    gap: 2px;
    padding: 2px;
    border-radius: 8px;
    background: var(--bg-elevated);
    border: 1px solid var(--border-strong);
    box-shadow: var(--shadow-sm);
    opacity: 0;
    transform: translateY(2px);
    pointer-events: none;
    transition: opacity var(--t-fast) ease, transform var(--t-fast) ease;
  }
  .bubble:hover .quick-actions,
  .bubble:focus-within .quick-actions,
  .bubble.menu-open .quick-actions {
    opacity: 1;
    transform: translateY(0);
    pointer-events: auto;
    z-index: 10;
  }
  .bubble.menu-open {
    z-index: 5;
  }

  .meta-more-btn {
    border: none;
    background: transparent;
    color: var(--ink-muted);
    padding: 0 2px;
    display: none;
    place-items: center;
    border-radius: 4px;
  }
  @media (hover: none), (pointer: coarse), (max-width: 759px) {
    .meta-more-btn {
      display: inline-grid;
      min-width: 30px;
      min-height: 28px;
      padding: 4px 6px;
    }
    .quick-actions {
      gap: 4px;
      padding: 4px;
      top: auto;
      bottom: 30px;
      right: 6px;
    }
    .qa-btn {
      width: 34px;
      height: 34px;
    }
  }

  .load-older-wrap {
    display: flex;
    justify-content: center;
    margin-bottom: 6px;
  }
  .load-older-btn {
    border: 1px solid var(--border-strong);
    background: var(--bg-surface);
    color: var(--ink-secondary);
    font-size: 12px;
    font-weight: 600;
    padding: 6px 14px;
    border-radius: var(--radius-pill);
  }
  .load-older-btn:hover:not(:disabled) {
    border-color: var(--accent);
    color: var(--accent);
  }

  .saved-peer {
    color: var(--status-online);
    font-weight: 600;
  }
  .missing-badge {
    color: var(--status-error);
    font-weight: 600;
  }

  .lightbox-backdrop {
    position: fixed;
    inset: 0;
    background: rgba(8, 10, 14, 0.94);
    z-index: 85;
    display: flex;
    flex-direction: column;
    overflow: hidden;
    backdrop-filter: blur(8px);
  }
  .lightbox-bar {
    flex-shrink: 0;
    display: flex;
    align-items: center;
    justify-content: space-between;
    gap: 12px;
    padding: max(10px, env(safe-area-inset-top)) 16px 10px;
    background: rgba(8, 10, 14, 0.65);
    border-bottom: 1px solid rgba(255, 255, 255, 0.08);
    color: #fff;
    z-index: 2;
  }
  .lightbox-meta {
    min-width: 0;
    display: flex;
    flex-direction: column;
  }
  .lightbox-meta strong {
    font-size: 13.5px;
    white-space: nowrap;
    overflow: hidden;
    text-overflow: ellipsis;
  }
  .lightbox-meta span {
    font-size: 11.5px;
    opacity: 0.72;
  }
  .lightbox-actions {
    display: flex;
    align-items: center;
    gap: 8px;
    flex-shrink: 0;
  }
  .lb-zoom-group {
    display: inline-flex;
    align-items: center;
    border-radius: 999px;
    border: 1px solid rgba(255, 255, 255, 0.22);
    background: rgba(255, 255, 255, 0.06);
    overflow: hidden;
  }
  .lb-tool-btn {
    border: none;
    background: transparent;
    color: #fff;
    height: 30px;
    min-width: 30px;
    padding: 0 8px;
    font-size: 14px;
    font-weight: 600;
  }
  .lb-tool-btn:hover:not(:disabled) {
    background: rgba(255, 255, 255, 0.14);
  }
  .lb-tool-btn:disabled {
    opacity: 0.35;
  }
  .lb-zoom-readout {
    font-size: 11.5px;
    min-width: 44px;
    border-left: 1px solid rgba(255, 255, 255, 0.14);
    border-right: 1px solid rgba(255, 255, 255, 0.14);
  }
  .lb-pill-btn {
    display: inline-flex;
    align-items: center;
    gap: 5px;
    height: 32px;
    padding: 0 12px;
    border-radius: 999px;
    border: 1px solid rgba(255, 255, 255, 0.26);
    background: rgba(255, 255, 255, 0.1);
    color: #fff;
    font-size: 12.5px;
    font-weight: 600;
    white-space: nowrap;
  }
  .lb-pill-btn:hover {
    background: rgba(255, 255, 255, 0.2);
  }
  .lb-close {
    width: 32px;
    height: 32px;
    border-radius: 50%;
    border: 1px solid rgba(255, 255, 255, 0.25);
    background: rgba(255, 255, 255, 0.1);
    color: #fff;
    display: grid;
    place-items: center;
  }
  .lb-close:hover {
    background: rgba(255, 255, 255, 0.22);
  }
  .lightbox-stage {
    flex: 1;
    min-height: 0;
    min-width: 0;
    width: 100%;
    display: flex;
    align-items: center;
    justify-content: center;
    overflow: hidden;
    padding: 16px 56px max(18px, env(safe-area-inset-bottom));
    position: relative;
  }
  .lightbox-stage.zoomed {
    overflow: auto;
    align-items: flex-start;
    justify-content: flex-start;
    padding: 16px;
  }
  .lightbox-stage img {
    max-width: 100%;
    max-height: 100%;
    width: auto;
    height: auto;
    object-fit: contain;
    border-radius: 6px;
    box-shadow: 0 12px 40px rgba(0, 0, 0, 0.55);
    cursor: zoom-in;
    user-select: none;
  }
  .lightbox-stage img.is-thumb {
    width: 100%;
    height: 100%;
    max-width: 100%;
    max-height: 100%;
    object-fit: contain;
  }
  .lightbox-stage img.zoomed {
    cursor: zoom-out;
    margin: auto;
  }
  .lb-nav {
    position: absolute;
    top: 50%;
    transform: translateY(-50%);
    width: 40px;
    height: 40px;
    border-radius: 50%;
    border: 1px solid rgba(255, 255, 255, 0.24);
    background: rgba(16, 18, 24, 0.72);
    color: #fff;
    display: grid;
    place-items: center;
    z-index: 2;
  }
  .lb-nav:hover {
    background: rgba(255, 255, 255, 0.2);
  }
  .lb-nav.prev {
    left: 12px;
  }
  .lb-nav.next {
    right: 12px;
    transform: translateY(-50%) rotate(180deg);
  }
  @media (max-width: 759px) {
    .lightbox-stage {
      padding: 10px 10px max(14px, env(safe-area-inset-bottom));
    }
    .lb-nav {
      display: none;
    }
  }
  .lb-empty {
    color: rgba(255, 255, 255, 0.75);
    font-size: 14px;
  }
  .lb-loading {
    position: absolute;
    bottom: 24px;
    padding: 5px 12px;
    border-radius: 999px;
    background: rgba(0, 0, 0, 0.65);
    color: #fff;
    font-size: 12px;
  }

  .qa-btn {
    width: 24px;
    height: 24px;
    border: none;
    border-radius: 6px;
    background: transparent;
    color: var(--ink-secondary);
    display: grid;
    place-items: center;
  }
  .qa-btn:hover {
    background: var(--bg-hover);
    color: var(--ink);
  }
  .qa-btn.danger:hover {
    background: var(--status-error-bg);
    color: var(--status-error);
  }

  @media (max-width: 759px) {
    .bubble {
      max-width: 90%;
      padding: 8px 10px 6px;
    }
    .timeline {
      padding: 10px 10px;
    }
    .file-card {
      padding: 7px 8px;
      gap: 7px;
    }
    .file-actions .chip-btn {
      flex: 1;
      padding: 6px 10px;
    }
  }
</style>
