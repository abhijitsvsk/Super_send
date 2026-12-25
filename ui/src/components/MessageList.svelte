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
  let lastCount = 0;

  $effect(() => {
    const count = store.messages.length;
    if (scroller && count !== lastCount) {
      lastCount = count;
      requestAnimationFrame(() => {
        if (scroller) scroller.scrollTop = scroller.scrollHeight;
      });
    }
  });

  function isMine(msg: MessageRecord): boolean {
    return Boolean(store.device && msg.sender_id === store.device.node_id);
  }

  function findReply(replyId: string | null): MessageRecord | null {
    if (!replyId) return null;
    return store.messages.find((m) => m.id === replyId) ?? null;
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
      {#each store.messages as msg, idx (msg.id)}
        {@const prev = idx > 0 ? store.messages[idx - 1] : null}
        {@const showDate = !prev || dateKey(prev.created_at) !== dateKey(msg.created_at)}
        {@const mine = isMine(msg)}
        {@const replyMsg = findReply(msg.reply_to_id)}

        {#if showDate}
          <div class="date-sep">
            <span>{formatDateHeading(msg.created_at)}</span>
          </div>
        {/if}

        <div class="msg-row" class:mine>
          <article class="bubble anim-bubble" class:mine>
            {#if replyMsg}
              <div class="reply-ref">
                <span class="reply-label">Replying to</span>
                <span class="reply-text">
                  {replyMsg.body || replyMsg.attachments[0]?.file_name || "Attachment"}
                </span>
              </div>
            {/if}

            {#if msg.attachments.length > 0}
              <div class="att-stack">
                {#each msg.attachments as att (att.id)}
                  {@const prog = store.transfers[att.id]}
                  {@const failedErr = store.failedTransfers[att.id]}
                  {@const isImg = isImageMime(att.mime_type, att.file_name)}
                  {@const localPreview = isImg && !brokenImages[att.id] ? api.filePreviewUrl(att.local_path) : null}
                  {@const preview = localPreview ?? (isImg ? api.thumbDataUrl(att.thumb_bytes) : null)}

                  {#if preview}
                    <button
                      type="button"
                      class="img-preview-btn"
                      onclick={() => openAtt(msg, att)}
                      title={`Open ${att.file_name}`}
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

                  <div class="file-card">
                    <div class="file-badge">{fileExtLabel(att.file_name)}</div>
                    <div class="file-meta">
                      <span class="file-name" title={att.file_name}>{att.file_name}</span>
                      <span class="file-sub tabular">
                        {formatBytes(att.size_bytes)}
                        {#if prog}
                          · {formatMbps(prog.speed_bps)}
                          · {prog.total_bytes > 0
                            ? `${Math.min(100, Math.round((prog.bytes_done / prog.total_bytes) * 100))}%`
                            : "…"}
                        {:else if failedErr}
                          · Failed
                        {:else if att.local_path}
                          · Saved
                        {:else}
                          · Not downloaded
                        {/if}
                      </span>
                    </div>
                    <div class="file-actions">
                      {#if prog}
                        <button
                          type="button"
                          class="chip-btn"
                          onclick={() => store.cancelTransfer(att.id)}
                          aria-label="Cancel download"
                        >
                          <Icon name="close" size={13} />
                          Cancel
                        </button>
                      {:else if att.local_path}
                        <button
                          type="button"
                          class="chip-btn"
                          onclick={() => openAtt(msg, att)}
                        >
                          <Icon name="external" size={13} />
                          Open
                        </button>
                        {#if !store.isAndroid}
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
                      {:else}
                        <button
                          type="button"
                          class="chip-btn"
                          onclick={() => openAtt(msg, att)}
                          title="Open using temporary preview (auto-clears in 24h)"
                        >
                          <Icon name="external" size={13} />
                          Open
                        </button>
                        <button
                          type="button"
                          class="chip-btn"
                          onclick={() => downloadAtt(msg, att)}
                          title={failedErr ? "Retry saving to your folder" : "Save permanently to your folder"}
                        >
                          <Icon name={failedErr ? "refresh" : "download"} size={13} />
                          {failedErr ? "Retry" : "Download"}
                        </button>
                      {/if}
                    </div>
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
            </footer>

            <div class="quick-actions" aria-label="Message actions">
              <button
                type="button"
                class="qa-btn"
                onclick={() => copyMsg(msg)}
                title="Copy"
                aria-label="Copy message"
              >
                <Icon name="copy" size={13} />
              </button>
              <button
                type="button"
                class="qa-btn"
                onclick={() => (store.replyTo = msg)}
                title="Reply"
                aria-label="Reply to message"
              >
                <Icon name="reply" size={13} />
              </button>
              <button
                type="button"
                class="qa-btn danger"
                onclick={() => store.deleteMessage(msg.id)}
                title="Delete"
                aria-label="Delete message"
              >
                <Icon name="trash" size={13} />
              </button>
            </div>
          </article>
        </div>
      {/each}
    </div>
  {/if}
</div>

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
    align-items: center;
    gap: 10px;
    padding: 9px 10px;
    border-radius: 10px;
    background: rgba(128, 136, 168, 0.08);
    border: 1px solid var(--border);
  }

  .file-badge {
    min-width: 42px;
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
  }

  .file-name {
    font-size: 13px;
    font-weight: 600;
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;
  }

  .file-sub {
    font-size: 11.5px;
    color: var(--ink-muted);
  }

  .file-actions {
    display: flex;
    align-items: center;
    gap: 4px;
    flex-shrink: 0;
  }

  .chip-btn {
    display: inline-flex;
    align-items: center;
    gap: 4px;
    border: 1px solid var(--accent-border);
    background: var(--accent-soft);
    color: var(--accent);
    font-size: 12px;
    font-weight: 600;
    padding: 5px 9px;
    border-radius: 8px;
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
  .bubble:focus-within .quick-actions {
    opacity: 1;
    transform: translateY(0);
    pointer-events: auto;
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
      max-width: 88%;
    }
    .timeline {
      padding: 12px 10px;
    }
  }
</style>
