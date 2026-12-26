<script lang="ts">
  import Icon from "./Icon.svelte";
  import OtaSender from "./OtaSender.svelte";
  import { store } from "../lib/store.svelte";
  import { api } from "../lib/api";
  import {
    deviceInitials,
    formatRelativeTime,
    platformLabel,
    shortNodeId,
  } from "../lib/format";
  import type { PeerAutoAcceptPolicy, PeerDiagnostics } from "../lib/types";

  const peer = $derived(
    store.profilePeerId
      ? (store.peers.find((p) => p.node_id === store.profilePeerId) ?? null)
      : null,
  );
  const online = $derived(peer ? Boolean(store.onlineMap[peer.node_id]) : false);

  let nameDraft = $state("");
  let addrDraft = $state("");
  let savingName = $state(false);
  let savingAddr = $state(false);
  let diagnosing = $state(false);
  let diag = $state<PeerDiagnostics | null>(null);
  let confirmUnpair = $state(false);
  let peerAutoAccept = $state<PeerAutoAcceptPolicy>("inherit");
  let savingPeerPolicy = $state(false);

  let lastPeerId = "";
  $effect(() => {
    if (peer && peer.node_id !== lastPeerId) {
      lastPeerId = peer.node_id;
      nameDraft = peer.display_name;
      addrDraft = peer.last_addrs[0] ?? "";
      diag = null;
      confirmUnpair = false;
      peerAutoAccept = "inherit";
      const pid = peer.node_id;
      void api
        .getPeerAutoAcceptPolicy(pid)
        .then((p) => {
          if (lastPeerId === pid) peerAutoAccept = p;
        })
        .catch(() => {});
    } else if (!peer) {
      lastPeerId = "";
      diag = null;
      confirmUnpair = false;
    }
  });

  async function changePeerAutoAccept(next: PeerAutoAcceptPolicy) {
    if (!peer) return;
    savingPeerPolicy = true;
    try {
      peerAutoAccept = await api.setPeerAutoAcceptPolicy(peer.node_id, next);
      store.toast(
        next === "inherit"
          ? "Using default auto-download setting"
          : `Auto-download for ${peer.display_name}: ${next}`,
        "success",
        2200,
      );
    } catch (e) {
      store.toast(`Could not save rule: ${String(e)}`, "error");
    } finally {
      savingPeerPolicy = false;
    }
  }

  async function saveName() {
    if (!peer) return;
    const trimmed = nameDraft.trim();
    if (!trimmed) return;
    savingName = true;
    try {
      await api.renamePeer(peer.node_id, trimmed);
      await store.refreshPeers();
      store.toast("Name saved", "success", 2000);
    } catch (e) {
      store.toast(`Rename failed: ${String(e)}`, "error");
    } finally {
      savingName = false;
    }
  }

  async function saveAddr() {
    if (!peer) return;
    const trimmed = addrDraft.trim();
    if (!trimmed) return;
    savingAddr = true;
    try {
      await api.setPeerAddr(peer.node_id, trimmed);
      await store.refreshPeers();
      store.toast("Address updated & synced", "success", 2200);
    } catch (e) {
      store.toast(`Invalid address: ${String(e)}`, "error", 4000);
    } finally {
      savingAddr = false;
    }
  }

  async function copyId() {
    if (!peer) return;
    await api.copyText(peer.node_id);
    store.toast("Device ID copied", "success", 1800);
  }

  async function runDiagnostics() {
    if (!peer) return;
    diagnosing = true;
    try {
      diag = await api.diagnosePeer(peer.node_id);
      if (diag.direct_connect_ok) {
        await store.refreshPeers();
      }
    } catch (e) {
      store.toast(`Diagnostics failed: ${String(e)}`, "error", 4000);
    } finally {
      diagnosing = false;
    }
  }

  async function jumpToTab(tab: "links" | "files" | "media") {
    if (!peer) return;
    await store.selectPeer(peer.node_id);
    await store.setTab(tab);
    store.closePeerProfile();
  }

  async function unpair() {
    if (!peer) return;
    const id = peer.node_id;
    try {
      await api.unpairPeer(id);
      store.closePeerProfile();
      if (store.activePeerId === id) {
        await store.selectPeer(null);
      }
      await store.refreshPeers();
      store.toast("Device unpaired", "success", 2200);
    } catch (e) {
      store.toast(`Unpair failed: ${String(e)}`, "error");
    }
  }

  function close() {
    store.closePeerProfile();
  }
</script>

{#if peer}
  <!-- svelte-ignore a11y_click_events_have_key_events -->
  <!-- svelte-ignore a11y_no_static_element_interactions -->
  <div class="backdrop anim-modal-backdrop" onclick={close}>
    <div
      class="drawer anim-drawer"
      role="dialog"
      aria-modal="true"
      aria-label="Device Profile"
      tabindex="-1"
      onclick={(e) => e.stopPropagation()}
    >
      <header>
        <div class="head-left">
          <button type="button" class="icon-btn" onclick={close} aria-label="Back">
            <Icon name="back" size={19} />
          </button>
          <h2>Device Info</h2>
        </div>
        <button type="button" class="icon-btn" onclick={close} aria-label="Close device info">
          <Icon name="close" size={18} />
        </button>
      </header>

      <div class="content">
        <!-- Hero Profile Card (WhatsApp-style) -->
        <section class="hero">
          <div class="hero-avatar">
            <span>{deviceInitials(peer.display_name)}</span>
            <span class="hero-dot" class:online aria-label={online ? "Online" : "Offline"}></span>
          </div>
          <h3 class="hero-name">{peer.display_name}</h3>
          <p class="hero-status tabular">
            <span class={online ? "online-txt" : ""}>{online ? "Online" : "Offline"}</span>
            · {platformLabel(peer.device_kind)}
            {#if !online}
              · last seen {formatRelativeTime(peer.last_seen_at)}
            {/if}
          </p>
        </section>

        <!-- Custom Name -->
        <section>
          <h4>Name</h4>
          <form
            class="field-row"
            onsubmit={(e) => {
              e.preventDefault();
              void saveName();
            }}
          >
            <input
              type="text"
              maxlength="64"
              bind:value={nameDraft}
              placeholder="Give this device a name"
              aria-label="Custom device name"
            />
            <button type="submit" class="btn-primary" disabled={savingName || !nameDraft.trim()}>
              Save
            </button>
          </form>
        </section>

        <!-- Quick Shared Shortcuts -->
        <section>
          <h4>Shared in Chat</h4>
          <div class="quick-grid">
            <button type="button" class="quick-tile" onclick={() => jumpToTab("links")}>
              <Icon name="link" size={17} />
              <span>Links</span>
            </button>
            <button type="button" class="quick-tile" onclick={() => jumpToTab("files")}>
              <Icon name="file" size={17} />
              <span>Files</span>
            </button>
            <button type="button" class="quick-tile" onclick={() => jumpToTab("media")}>
              <Icon name="image" size={17} />
              <span>Media</span>
            </button>
          </div>
        </section>

        <!-- Connection Details -->
        <section>
          <h4>Connection</h4>
          <dl class="kv tabular">
            <div>
              <dt>Device ID</dt>
              <dd class="id-cell">
                <span>{shortNodeId(peer.node_id)}</span>
                <button type="button" class="mini-copy" onclick={copyId} aria-label="Copy device ID">
                  <Icon name="copy" size={13} />
                </button>
              </dd>
            </div>
            <div>
              <dt>Encryption</dt>
              <dd>Direct QUIC · Ed25519</dd>
            </div>
            <div>
              <dt>Paired</dt>
              <dd>{peer.paired_at ? new Date(peer.paired_at).toLocaleDateString() : "Yes"}</dd>
            </div>
          </dl>

          <div class="addr-block">
            <label for="peer-auto-accept-select">Auto-download from this device</label>
            <select
              id="peer-auto-accept-select"
              value={peerAutoAccept}
              disabled={savingPeerPolicy}
              onchange={(e) => void changePeerAutoAccept(e.currentTarget.value as PeerAutoAcceptPolicy)}
            >
              <option value="inherit">Use global default</option>
              <option value="off">Off — ask me</option>
              <option value="10mb">Under 10 MB</option>
              <option value="50mb">Under 50 MB</option>
              <option value="always">Always</option>
            </select>
          </div>

          <div class="addr-block">
            <label for="peer-addr-input">Local IP:Port (manual fallback)</label>
            <div class="field-row">
              <input
                id="peer-addr-input"
                type="text"
                class="tabular"
                placeholder="192.168.1.10:42424"
                bind:value={addrDraft}
              />
              <button type="button" class="btn-secondary" disabled={savingAddr} onclick={saveAddr}>
                Sync
              </button>
            </div>
          </div>

          <div class="diag-block">
            <button
              type="button"
              class="btn-secondary full-btn"
              disabled={diagnosing}
              onclick={runDiagnostics}
            >
              <Icon name="refresh" size={14} />
              {diagnosing ? "Testing connection…" : "Test Connection"}
            </button>
            {#if diag}
              <div class="diag-card {diag.direct_connect_ok ? 'ok' : 'bad'} tabular">
                <strong>{diag.direct_connect_ok ? "Connected" : "Unreachable"}</strong>
                <p>{diag.summary}</p>
                <div class="diag-meta">
                  <span>Beacon: {diag.last_beacon_addr ?? (diag.beacon_listening ? "listening" : "busy")}</span>
                  <span>mDNS: {diag.mdns_active ? "on" : "off"}</span>
                  <span>Queued: {diag.queued_count}</span>
                </div>
                {#if diag.local_addrs.length}
                  <div class="diag-meta">
                    <span>This device: {diag.local_addrs[0]}</span>
                  </div>
                {/if}
              </div>
            {/if}
          </div>
        </section>

        <!-- Desktop -> Android Local OTA Update -->
        {#if !store.isAndroid && peer.device_kind.toLowerCase() === "android"}
          <section>
            <h4>Send App Update (Local Wi-Fi)</h4>
            <OtaSender fixedPeerId={peer.node_id} targetLabel={peer.display_name} />
          </section>
        {/if}

        <!-- Danger zone -->
        <section class="danger-zone">
          {#if confirmUnpair}
            <div class="confirm-box">
              <p>Unpair <strong>{peer.display_name}</strong>? You will need to pair once again to reconnect.</p>
              <div class="field-row">
                <button type="button" class="danger-btn" onclick={unpair}>
                  Yes, Unpair
                </button>
                <button type="button" class="ghost-btn" onclick={() => (confirmUnpair = false)}>
                  Cancel
                </button>
              </div>
            </div>
          {:else}
            <button type="button" class="ghost-btn danger-text full-btn" onclick={() => (confirmUnpair = true)}>
              <Icon name="trash" size={15} />
              Unpair Device
            </button>
          {/if}
        </section>
      </div>
    </div>
  </div>
{/if}

<style>
  .backdrop {
    position: fixed;
    inset: 0;
    background: var(--scrim);
    display: flex;
    justify-content: flex-end;
    z-index: 46;
    backdrop-filter: blur(3px);
  }

  .drawer {
    width: min(410px, 100vw);
    height: 100%;
    background: var(--bg-surface);
    border-left: 1px solid var(--border-strong);
    box-shadow: var(--shadow-lg);
    display: flex;
    flex-direction: column;
  }

  header {
    height: 60px;
    padding: 0 12px;
    border-bottom: 1px solid var(--border);
    display: flex;
    align-items: center;
    justify-content: space-between;
    flex-shrink: 0;
  }

  .head-left {
    display: flex;
    align-items: center;
    gap: 6px;
  }

  h2 {
    margin: 0;
    font-size: 17px;
    font-weight: 700;
  }

  .icon-btn {
    width: 34px;
    height: 34px;
    border-radius: 9px;
    border: none;
    background: transparent;
    color: var(--ink-muted);
    display: grid;
    place-items: center;
  }
  .icon-btn:hover {
    background: var(--bg-hover);
    color: var(--ink);
  }

  .content {
    flex: 1;
    overflow-y: auto;
    padding: 18px 16px 24px;
    display: flex;
    flex-direction: column;
    gap: 20px;
  }

  .hero {
    display: flex;
    flex-direction: column;
    align-items: center;
    text-align: center;
    padding: 10px 0 6px;
  }

  .hero-avatar {
    position: relative;
    width: 84px;
    height: 84px;
    border-radius: 50%;
    background: var(--bg-elevated);
    border: 2.5px solid var(--border-strong);
    box-shadow: var(--shadow-md);
    display: grid;
    place-items: center;
    font-size: 28px;
    font-weight: 700;
    font-family: var(--font-display);
    margin-bottom: 12px;
  }

  .hero-dot {
    position: absolute;
    right: 2px;
    bottom: 2px;
    width: 16px;
    height: 16px;
    border-radius: 50%;
    background: var(--ink-muted);
    border: 2.5px solid var(--bg-surface);
  }
  .hero-dot.online {
    background: var(--status-online);
  }

  .hero-name {
    margin: 0;
    font-size: 22px;
    font-weight: 700;
    letter-spacing: -0.01em;
    font-family: var(--font-display);
  }

  .hero-status {
    margin: 3px 0 0;
    font-size: 13px;
    color: var(--ink-muted);
  }
  .online-txt {
    color: var(--status-online);
    font-weight: 700;
  }

  section h4 {
    margin: 0 0 8px;
    font-size: 12px;
    font-weight: 700;
    text-transform: uppercase;
    letter-spacing: 0.06em;
    color: var(--ink-muted);
  }

  .field-row {
    display: flex;
    gap: 7px;
  }

  input,
  select {
    flex: 1;
    min-width: 0;
    padding: 8px 10px;
    border-radius: var(--radius-sm);
    border: 1.5px solid var(--border-strong);
    background: var(--bg-canvas);
    color: var(--ink);
    font-size: 13.5px;
  }

  .quick-grid {
    display: grid;
    grid-template-columns: repeat(3, 1fr);
    gap: 8px;
  }

  .quick-tile {
    display: flex;
    flex-direction: column;
    align-items: center;
    gap: 5px;
    padding: 12px 8px;
    border-radius: var(--radius-sm);
    border: 2px solid var(--border);
    background: var(--bg-canvas);
    color: var(--ink);
    font-size: 13px;
    font-weight: 600;
    box-shadow: var(--shadow-sm);
    transition: transform 110ms ease, box-shadow 110ms ease;
  }
  .quick-tile:hover {
    transform: translate(-1px, -1px);
    box-shadow: var(--shadow-md);
  }

  .kv {
    margin: 0;
    padding: 11px 12px;
    border-radius: var(--radius-sm);
    background: var(--bg-canvas);
    border: 2px solid var(--border);
    display: flex;
    flex-direction: column;
    gap: 7px;
    font-size: 13px;
  }
  .kv div {
    display: flex;
    justify-content: space-between;
    align-items: center;
    gap: 10px;
  }
  .kv dt {
    color: var(--ink-muted);
  }
  .kv dd {
    margin: 0;
    font-weight: 600;
    text-align: right;
  }

  .id-cell {
    display: inline-flex;
    align-items: center;
    gap: 6px;
  }

  .mini-copy {
    border: 1px solid var(--border);
    background: var(--bg-surface);
    color: var(--ink-secondary);
    width: 24px;
    height: 24px;
    border-radius: 6px;
    display: grid;
    place-items: center;
    padding: 0;
  }

  .addr-block {
    margin-top: 10px;
    display: flex;
    flex-direction: column;
    gap: 6px;
  }
  .addr-block label {
    font-size: 12px;
    color: var(--ink-muted);
  }

  .diag-block {
    margin-top: 10px;
    display: flex;
    flex-direction: column;
    gap: 8px;
  }

  .diag-card {
    padding: 10px 12px;
    border-radius: var(--radius-sm);
    border: 2px solid var(--border);
    background: var(--bg-canvas);
    font-size: 12.5px;
    display: flex;
    flex-direction: column;
    gap: 5px;
  }
  .diag-card.ok {
    border-color: var(--status-online);
  }
  .diag-card.bad {
    border-color: var(--status-error);
    background: var(--status-error-bg);
  }
  .diag-card p {
    margin: 0;
    line-height: 1.4;
    color: var(--ink-secondary);
  }
  .diag-meta {
    display: flex;
    flex-wrap: wrap;
    gap: 10px;
    font-size: 11.5px;
    color: var(--ink-muted);
  }

  .btn-primary,
  .btn-secondary,
  .danger-btn,
  .ghost-btn {
    display: inline-flex;
    align-items: center;
    justify-content: center;
    gap: 6px;
    border-radius: var(--radius-sm);
    font-size: 13px;
    font-weight: 600;
    padding: 8px 13px;
    flex-shrink: 0;
  }

  .btn-primary {
    border: 2px solid var(--border-strong);
    background: var(--accent);
    color: var(--accent-ink);
  }
  .btn-primary:disabled {
    opacity: 0.5;
    cursor: default;
  }
  .btn-secondary {
    border: 2px solid var(--border-strong);
    background: var(--bg-elevated);
    color: var(--ink);
  }
  .danger-btn {
    flex: 1;
    border: 2px solid var(--status-error);
    background: var(--status-error-bg);
    color: var(--status-error);
  }
  .ghost-btn {
    border: 2px solid var(--border);
    background: transparent;
    color: var(--ink-secondary);
  }
  .danger-text {
    color: var(--status-error);
    border-color: var(--status-error) !important;
  }
  .full-btn {
    width: 100%;
    padding: 10px 14px;
  }

  .danger-zone {
    margin-top: auto;
    padding-top: 10px;
    border-top: 2px dashed var(--border-soft);
  }
  .confirm-box {
    padding: 11px;
    border-radius: var(--radius-sm);
    border: 2px solid var(--status-error);
    background: var(--status-error-bg);
    display: flex;
    flex-direction: column;
    gap: 9px;
  }
  .confirm-box p {
    margin: 0;
    font-size: 13px;
    color: var(--ink);
  }

  .muted {
    margin: 0;
    font-size: 12.5px;
    color: var(--ink-muted);
  }

  @media (max-width: 759px) {
    .drawer {
      width: 100%;
      border-left: none;
    }
  }
</style>
