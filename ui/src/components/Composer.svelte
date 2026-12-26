<script lang="ts">
  import Icon from "./Icon.svelte";
  import { store } from "../lib/store.svelte";
  import { api } from "../lib/api";

  let text = $state("");
  let sending = $state(false);
  let textarea = $state<HTMLTextAreaElement | null>(null);
  let extraTargetIds = $state<string[]>([]);

  $effect(() => {
    const valid = new Set(store.peers.map((p) => p.node_id));
    const current = extraTargetIds;
    const next = current.filter((id) => valid.has(id) && id !== store.activePeerId);
    if (next.length !== current.length) {
      extraTargetIds = next;
    }
  });

  function toggleExtraTarget(peerId: string) {
    if (extraTargetIds.includes(peerId)) {
      extraTargetIds = extraTargetIds.filter((id) => id !== peerId);
    } else {
      extraTargetIds = [...extraTargetIds, peerId];
    }
  }

  async function sendClipboardNow() {
    if (!store.activePeerId || sending) return;
    sending = true;
    try {
      const files = await api.readClipboardFiles().catch(() => []);
      if (files.length > 0) {
        store.stageFiles(files);
        store.toast("Clipboard file staged — click Send to deliver", "info", 2200);
        textarea?.focus();
        return;
      }
      const clip = (await api.pasteText().catch(() => "")).trim();
      if (!clip) {
        store.toast("Clipboard is empty", "info", 1800);
        return;
      }
      const ok = await store.sendText(clip);
      if (ok) {
        store.toast("Clipboard sent", "success", 1800);
      }
    } finally {
      sending = false;
    }
  }

  async function attachFolder() {
    if (store.isAndroid) return;
    try {
      const dir = await api.pickFolder();
      if (!dir) return;
      sending = true;
      await store.sendFolderPath(dir, text.trim(), store.replyTo?.id ?? null);
      text = "";
      store.replyTo = null;
      if (textarea) textarea.style.height = "auto";
    } catch (e) {
      store.toast(`Folder send failed: ${String(e)}`, "error");
    } finally {
      sending = false;
    }
  }

  function autoSize() {
    if (!textarea) return;
    textarea.style.height = "auto";
    textarea.style.height = `${Math.min(textarea.scrollHeight, 140)}px`;
  }

  async function submit() {
    const body = text.trim();
    const staged = store.stagedFiles;
    if ((!body && staged.length === 0) || sending) return;
    sending = true;
    const replyId = store.replyTo?.id ?? null;
    if (staged.length > 0) {
      const paths = staged.map((f) => f.path);
      const targets =
        store.activePeerId && extraTargetIds.length > 0
          ? [store.activePeerId, ...extraTargetIds]
          : undefined;
      const { sentCount, failedPaths } = await store.sendFilePaths(paths, body, replyId, targets);
      const failedSet = new Set(failedPaths);
      for (const item of staged) {
        if (!failedSet.has(item.path)) {
          store.removeStagedFile(item.path);
        }
      }
      if (sentCount > 0) {
        text = "";
        extraTargetIds = [];
        store.replyTo = null;
        if (textarea) textarea.style.height = "auto";
      }
      sending = false;
      return;
    }
    const ok = await store.sendText(body);
    sending = false;
    if (ok) {
      text = "";
      if (textarea) textarea.style.height = "auto";
    }
  }

  function onKeyDown(e: KeyboardEvent) {
    if (store.isAndroid) return;
    if (e.key === "Enter" && !e.shiftKey) {
      e.preventDefault();
      void submit();
    }
  }

  let lastPasteAt = 0;

  async function tryPasteFilesFromOs(): Promise<boolean> {
    if (Date.now() - lastPasteAt < 400) return false;
    const paths = await api.readClipboardFiles().catch(() => []);
    if (paths.length === 0) return false;
    lastPasteAt = Date.now();
    store.stageFiles(paths);
    textarea?.focus();
    return true;
  }

  function onWindowKeyDown(e: KeyboardEvent) {
    if (store.isAndroid) return;
    if (!(e.ctrlKey || e.metaKey) || e.key.toLowerCase() !== "v") return;
    if (store.onboardingOpen || store.pairingOpen || store.settingsOpen || store.profilePeerId) return;
    const active = document.activeElement;
    if (active && active !== textarea && (active.tagName === "INPUT" || active.tagName === "TEXTAREA")) {
      return;
    }
    void tryPasteFilesFromOs();
  }

  async function onPaste(e: ClipboardEvent) {
    if (store.isAndroid) return;
    if (store.onboardingOpen || store.pairingOpen || store.settingsOpen || store.profilePeerId) return;
    const active = document.activeElement;
    if (active && active !== textarea && (active.tagName === "INPUT" || active.tagName === "TEXTAREA")) {
      return;
    }

    // 1. Check clipboard for copied screenshot/image bytes first.
    const items = e.clipboardData ? Array.from(e.clipboardData.items) : [];
    const imgItem = items.find((it) => it.kind === "file" && it.type.startsWith("image/"));
    if (imgItem) {
      const file = imgItem.getAsFile();
      if (file) {
        e.preventDefault();
        lastPasteAt = Date.now();
        try {
          const buf = await file.arrayBuffer();
          const stagedPath = await api.stagePastedImage(Array.from(new Uint8Array(buf)), file.type || "image/png");
          const previewUrl = URL.createObjectURL(file);
          store.stageFiles([stagedPath], { [stagedPath]: previewUrl });
          textarea?.focus();
        } catch (err) {
          store.toast(`Paste image failed: ${String(err)}`, "error");
        }
        return;
      }
    }

    // 2. Check native OS clipboard for files copied from Windows File Explorer (CF_HDROP).
    const plainText = e.clipboardData?.getData("text/plain") ?? "";
    if (!plainText) {
      if (await tryPasteFilesFromOs()) {
        e.preventDefault();
      }
    }
  }

  async function attachFiles() {
    try {
      const paths = await api.pickFiles(true);
      if (paths.length === 0) return;
      store.stageFiles(paths);
      textarea?.focus();
    } catch (e) {
      store.toast(`File picker error: ${String(e)}`, "error");
    }
  }
</script>

<svelte:window onpaste={onPaste} onkeydown={onWindowKeyDown} />

<div class="composer-wrap">
  {#if store.pendingShares.length > 0}
    <div class="share-tray anim-bubble">
      <div class="share-head">
        <strong>Shared from another app ({store.pendingShares.length})</strong>
        <button type="button" class="link-btn" onclick={() => store.sendAllShares()}>
          Send all to {store.activeTitle}
        </button>
      </div>
      <div class="share-items">
        {#each store.pendingShares as item, idx (`${item.path ?? item.text ?? ""}-${idx}`)}
          <div class="share-chip">
            <Icon name={item.kind === "file" ? "file" : "link"} size={13} />
            <span class="share-label">
              {item.kind === "file" ? (item.fileName ?? "File") : (item.text ?? "Text")}
            </span>
            <button type="button" class="chip-send" onclick={() => store.sendSharedItem(idx)}>
              Send
            </button>
            <button
              type="button"
              class="chip-x"
              onclick={() => store.dismissShare(idx)}
              aria-label="Dismiss shared item"
            >
              <Icon name="close" size={12} />
            </button>
          </div>
        {/each}
      </div>
    </div>
  {/if}

  {#if store.stagedFiles.length > 0}
    <div class="staged-tray anim-bubble" aria-label="Draft attachments">
      <div class="share-head">
        <strong>
          {store.stagedFiles.length === 1
            ? "1 attachment ready"
            : `${store.stagedFiles.length} attachments ready`}
        </strong>
        <button type="button" class="link-btn" onclick={() => store.clearStagedFiles()}>
          Clear
        </button>
      </div>
      <div class="share-items">
        {#each store.stagedFiles as item (item.path)}
          <div class="share-chip staged-chip">
            {#if item.previewUrl}
              <img class="staged-thumb" src={item.previewUrl} alt={item.name} />
            {:else}
              <Icon name="file" size={14} />
            {/if}
            <span class="share-label" title={item.name}>{item.name}</span>
            <button
              type="button"
              class="chip-x"
              onclick={() => store.removeStagedFile(item.path)}
              aria-label={`Remove ${item.name}`}
            >
              <Icon name="close" size={12} />
            </button>
          </div>
        {/each}
      </div>
      {#if store.peers.length > 1 && store.activePeerId}
        <div class="multi-target-row" aria-label="Also send to">
          <span class="mt-label">Also send to:</span>
          {#each store.peers.filter((p) => p.node_id !== store.activePeerId) as other (other.node_id)}
            <button
              type="button"
              class="mt-chip"
              class:selected={extraTargetIds.includes(other.node_id)}
              onclick={() => toggleExtraTarget(other.node_id)}
            >
              {extraTargetIds.includes(other.node_id) ? "✓ " : "+ "}{other.display_name}
            </button>
          {/each}
        </div>
      {/if}
    </div>
  {/if}

  {#if store.replyTo}
    <div class="reply-bar anim-bubble">
      <div class="reply-copy">
        <span class="reply-title">Replying to</span>
        <span class="reply-snippet">
          {store.replyTo.body || store.replyTo.attachments[0]?.file_name || "Attachment"}
        </span>
      </div>
      <button
        type="button"
        class="icon-btn"
        onclick={() => (store.replyTo = null)}
        aria-label="Cancel reply"
      >
        <Icon name="close" size={15} />
      </button>
    </div>
  {/if}

  <form
    class="composer"
    onsubmit={(e) => {
      e.preventDefault();
      void submit();
    }}
  >
    <button
      type="button"
      class="icon-btn attach"
      onclick={attachFiles}
      title="Attach files"
      aria-label="Attach files"
    >
      <Icon name="paperclip" size={19} />
    </button>

    {#if !store.isAndroid}
      <button
        type="button"
        class="icon-btn attach"
        onclick={attachFolder}
        title="Send folder as ZIP"
        aria-label="Send folder"
      >
        <Icon name="folder" size={17} />
      </button>
    {/if}

    <button
      type="button"
      class="icon-btn attach"
      onclick={() => void sendClipboardNow()}
      title="Send clipboard"
      aria-label="Send clipboard"
      disabled={sending}
    >
      <Icon name="copy" size={16} />
    </button>

    <textarea
      bind:this={textarea}
      bind:value={text}
      oninput={autoSize}
      onkeydown={onKeyDown}
      rows="1"
      placeholder={store.stagedFiles.length > 0
        ? "Add a caption…"
        : store.isAndroid
          ? "Message…"
          : `Message ${store.activeTitle}…`}
      aria-label="Message input"
    ></textarea>

    <button
      type="submit"
      class="send-btn"
      disabled={sending || (!text.trim() && store.stagedFiles.length === 0)}
      aria-label="Send message"
      title="Send"
    >
      <Icon name="send" size={17} strokeWidth={2.1} />
    </button>
  </form>
</div>

<style>
  .composer-wrap {
    background: var(--bg-surface);
    border-top: 1px solid var(--border);
    padding: 8px 12px max(10px, env(safe-area-inset-bottom));
    flex-shrink: 0;
  }

  .share-tray {
    max-width: 820px;
    margin: 0 auto 8px;
    padding: 8px 10px;
    border-radius: var(--radius-sm);
    background: var(--accent-soft);
    border: 1px solid var(--accent-border);
  }

  .share-head {
    display: flex;
    align-items: center;
    justify-content: space-between;
    font-size: 12px;
    margin-bottom: 6px;
  }

  .link-btn {
    border: none;
    background: transparent;
    color: var(--accent);
    font-weight: 700;
    font-size: 12px;
    padding: 0;
  }

  .share-items {
    display: flex;
    flex-wrap: wrap;
    gap: 6px;
  }

  .share-chip {
    display: inline-flex;
    align-items: center;
    gap: 6px;
    padding: 4px 6px 4px 9px;
    border-radius: var(--radius-pill);
    background: var(--bg-surface);
    border: 1px solid var(--border-strong);
    max-width: 100%;
    font-size: 12px;
  }

  .share-label {
    max-width: 220px;
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;
  }

  .chip-send {
    border: none;
    background: var(--accent);
    color: var(--accent-ink);
    font-size: 11px;
    font-weight: 700;
    padding: 2px 8px;
    border-radius: var(--radius-pill);
  }

  .chip-x {
    border: none;
    background: transparent;
    color: var(--ink-muted);
    display: grid;
    place-items: center;
    padding: 2px;
  }

  .staged-tray {
    max-width: 820px;
    margin: 0 auto 8px;
    padding: 8px 10px;
    border-radius: var(--radius-sm);
    background: var(--bg-canvas);
    border: 1.5px dashed var(--accent-border);
  }

  .staged-chip {
    padding: 4px 6px 4px 6px;
  }

  .staged-thumb {
    width: 28px;
    height: 28px;
    border-radius: 6px;
    object-fit: cover;
    border: 1px solid var(--border-strong);
    flex-shrink: 0;
  }

  .multi-target-row {
    display: flex;
    flex-wrap: wrap;
    align-items: center;
    gap: 6px;
    margin-top: 8px;
    padding-top: 6px;
    border-top: 1px dashed var(--border);
  }
  .mt-label {
    font-size: 11px;
    color: var(--ink-muted);
    font-weight: 600;
  }
  .mt-chip {
    border: 1px solid var(--border-strong);
    background: var(--bg-surface);
    color: var(--ink-secondary);
    font-size: 11px;
    font-weight: 600;
    padding: 2px 9px;
    border-radius: var(--radius-pill);
  }
  .mt-chip.selected {
    background: var(--accent-soft);
    border-color: var(--accent);
    color: var(--accent);
  }

  .reply-bar {
    max-width: 820px;
    margin: 0 auto 8px;
    display: flex;
    align-items: center;
    justify-content: space-between;
    gap: 8px;
    padding: 6px 10px;
    border-left: 3px solid var(--accent);
    background: var(--bg-canvas);
    border-radius: 6px;
  }

  .reply-copy {
    display: flex;
    flex-direction: column;
    min-width: 0;
  }

  .reply-title {
    font-size: 11px;
    font-weight: 700;
    color: var(--accent);
  }

  .reply-snippet {
    font-size: 12.5px;
    color: var(--ink-secondary);
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;
  }

  .composer {
    max-width: 820px;
    margin: 0 auto;
    display: flex;
    align-items: flex-end;
    gap: 8px;
    padding: 6px 8px;
    border-radius: 16px;
    background: var(--bg-canvas);
    border: 1px solid var(--border-strong);
    transition: border-color var(--t-fast) ease;
  }
  .composer:focus-within {
    border-color: var(--accent);
  }

  textarea {
    flex: 1;
    border: none;
    background: transparent;
    resize: none;
    outline: none;
    padding: 7px 4px;
    max-height: 140px;
    font-size: 14px;
    line-height: 1.45;
    color: var(--ink);
  }
  textarea::placeholder {
    color: var(--ink-muted);
    white-space: nowrap;
    overflow: hidden;
    text-overflow: ellipsis;
  }

  .icon-btn {
    width: 36px;
    height: 36px;
    border-radius: 10px;
    border: none;
    background: transparent;
    color: var(--ink-secondary);
    display: grid;
    place-items: center;
    flex-shrink: 0;
    transition: background var(--t-fast) ease, color var(--t-fast) ease;
  }
  .icon-btn:hover {
    background: var(--bg-hover);
    color: var(--ink);
  }

  .send-btn {
    width: 36px;
    height: 36px;
    border-radius: 11px;
    border: none;
    background: var(--accent);
    color: var(--accent-ink);
    display: grid;
    place-items: center;
    flex-shrink: 0;
    transition: background var(--t-fast) ease, opacity var(--t-fast) ease;
  }
  .send-btn:hover:not(:disabled) {
    background: var(--accent-strong);
  }
  .send-btn:disabled {
    opacity: 0.4;
    cursor: default;
  }

  @media (max-width: 759px) {
    .composer-wrap {
      padding: 6px 8px max(8px, env(safe-area-inset-bottom));
    }
    .composer {
      gap: 4px;
      padding: 5px 6px;
    }
    .icon-btn,
    .send-btn {
      width: 32px;
      height: 32px;
    }
    textarea {
      padding: 6px 4px;
      min-width: 0;
    }
  }
</style>
