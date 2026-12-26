<script lang="ts">
  import Icon from "./Icon.svelte";
  import { store } from "../lib/store.svelte";
  import { api } from "../lib/api";
  import { deviceInitials, formatRelativeTime, platformLabel } from "../lib/format";

  const peer = $derived(store.activePeer);
  const online = $derived(peer ? Boolean(store.onlineMap[peer.node_id]) : false);
  const repairReason = $derived(peer ? store.repairNeededByPeer[peer.node_id] : null);

  let searchInput = $state<HTMLInputElement | null>(null);

  function toggleSearch() {
    store.searchOpen = !store.searchOpen;
    if (store.searchOpen) {
      requestAnimationFrame(() => searchInput?.focus());
    } else {
      store.setSearch("");
    }
  }

  async function syncNow() {
    if (!peer) return;
    try {
      await api.pokeDiscovery().catch(() => {});
      const res = await api.syncPeer(peer.node_id);
      await store.loadMessages();
      await store.refreshPeerStatuses(true);
      store.toast(
        `Sent ${res.sent} · Received ${res.received}`,
        "success",
        2400,
      );
    } catch {
      await store.refreshPeerStatuses(true);
      store.toast(`${peer.display_name} is offline — queued items will send automatically`, "info", 3200);
    }
  }
</script>

<header class="chat-header">
  <div class="left">
    <button
      type="button"
      class="icon-btn mobile-only"
      onclick={() => (store.mobileChatOpen = false)}
      aria-label="Back to chats"
    >
      <Icon name="back" size={20} />
    </button>

    {#if peer}
      <button
        type="button"
        class="profile-trigger"
        onclick={() => store.openPeerProfile(peer.node_id)}
        title="View device profile"
        aria-label={`View profile for ${peer.display_name}`}
      >
        <div class="avatar">
          <span>{deviceInitials(peer.display_name)}</span>
          <span class="dot" class:online></span>
        </div>

        <div class="meta">
          <div class="title-row">
            <h1>{store.activeTitle}</h1>
          </div>
          <p class="subtitle tabular">
            {#if online}
              <span class="status-online">Online</span> · {platformLabel(peer.device_kind)} · tap for info
            {:else}
              Offline · last seen {formatRelativeTime(peer.last_seen_at)} · tap for info
            {/if}
          </p>
        </div>
      </button>
    {:else}
      <div class="avatar">
        <Icon name="phone" size={16} />
      </div>

      <div class="meta">
        <div class="title-row">
          <h1>{store.activeTitle}</h1>
        </div>
        <p class="subtitle tabular">Pair a device to start chatting</p>
      </div>
    {/if}
  </div>

  <div class="right">
    {#if peer}
      <button
        type="button"
        class="icon-btn"
        onclick={syncNow}
        title="Sync with device"
        aria-label="Sync device"
      >
        <Icon name="refresh" size={17} />
      </button>
    {/if}
    <button
      type="button"
      class="icon-btn"
      class:active={store.searchOpen}
      onclick={toggleSearch}
      title="Search this chat"
      aria-label="Search messages"
    >
      <Icon name={store.searchOpen ? "close" : "search"} size={18} />
    </button>
  </div>
</header>

{#if peer && repairReason}
  <div class="repair-banner" role="alert">
    <div class="repair-copy">
      <Icon name="alert" size={16} />
      <span>
        <strong>Re-pair needed:</strong> {peer.display_name} no longer trusts this device.
      </span>
    </div>
    <button type="button" class="repair-btn" onclick={() => (store.pairingOpen = true)}>
      Re-pair Now
    </button>
  </div>
{/if}

{#if store.searchOpen}
  <div class="search-bar">
    <Icon name="search" size={15} class="search-icon" />
    <input
      bind:this={searchInput}
      type="search"
      placeholder="Search messages, links, or filenames…"
      value={store.searchQuery}
      oninput={(e) => store.setSearch((e.currentTarget as HTMLInputElement).value)}
      aria-label="Search messages input"
    />
    {#if store.searchQuery}
      <button
        type="button"
        class="clear-btn"
        onclick={() => store.setSearch("")}
        aria-label="Clear search"
      >
        <Icon name="close" size={14} />
      </button>
    {/if}
  </div>
{/if}

<style>
  .chat-header {
    height: 60px;
    padding: 0 14px;
    background: var(--bg-surface);
    border-bottom: 1px solid var(--border);
    display: flex;
    align-items: center;
    justify-content: space-between;
    gap: 10px;
    flex-shrink: 0;
  }

  .left {
    display: flex;
    align-items: center;
    gap: 10px;
    min-width: 0;
    flex: 1;
  }

  .profile-trigger {
    display: flex;
    align-items: center;
    gap: 10px;
    min-width: 0;
    flex: 1;
    border: none;
    background: transparent;
    padding: 4px 6px;
    margin-left: -6px;
    border-radius: var(--radius-sm);
    text-align: left;
    transition: background var(--t-fast) ease;
  }
  .profile-trigger:hover {
    background: var(--bg-hover);
  }

  .avatar {
    position: relative;
    width: 36px;
    height: 36px;
    border-radius: 50%;
    background: var(--bg-elevated);
    border: 1px solid var(--border-strong);
    display: grid;
    place-items: center;
    font-size: 12.5px;
    font-weight: 700;
    flex-shrink: 0;
  }
  .dot {
    position: absolute;
    right: -1px;
    bottom: -1px;
    width: 10px;
    height: 10px;
    border-radius: 50%;
    background: var(--ink-muted);
    border: 2px solid var(--bg-surface);
  }
  .dot.online {
    background: var(--status-online);
  }

  .meta {
    min-width: 0;
  }

  .title-row {
    display: flex;
    align-items: center;
    gap: 7px;
  }

  h1 {
    margin: 0;
    font-size: 15px;
    font-weight: 700;
    letter-spacing: -0.015em;
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;
  }

  .subtitle {
    margin: 1px 0 0;
    font-size: 11.5px;
    color: var(--ink-muted);
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;
  }

  .status-online {
    color: var(--status-online);
    font-weight: 600;
  }

  .right {
    display: flex;
    align-items: center;
    gap: 4px;
    flex-shrink: 0;
  }

  .icon-btn {
    width: 34px;
    height: 34px;
    border-radius: 9px;
    border: 1px solid transparent;
    background: transparent;
    color: var(--ink-secondary);
    display: grid;
    place-items: center;
    transition: background var(--t-fast) ease, color var(--t-fast) ease;
  }
  .icon-btn:hover,
  .icon-btn.active {
    background: var(--bg-hover);
    color: var(--ink);
  }

  .repair-banner {
    display: flex;
    align-items: center;
    justify-content: space-between;
    gap: 10px;
    padding: 9px 14px;
    background: var(--status-error-bg);
    border-bottom: 1.5px solid var(--status-error);
    color: var(--status-error);
    font-size: 12.5px;
    flex-wrap: wrap;
  }

  .repair-copy {
    display: flex;
    align-items: center;
    gap: 8px;
    min-width: 0;
  }

  .repair-btn {
    border: 1.5px solid var(--status-error);
    background: var(--bg-surface);
    color: var(--ink);
    font-weight: 700;
    font-size: 12px;
    padding: 5px 11px;
    border-radius: var(--radius-sm);
    white-space: nowrap;
  }

  .search-bar {
    display: flex;
    align-items: center;
    gap: 8px;
    padding: 8px 14px;
    background: var(--bg-surface);
    border-bottom: 1px solid var(--border);
    color: var(--ink-muted);
  }

  .search-bar input {
    flex: 1;
    border: none;
    background: transparent;
    color: var(--ink);
    font-size: 13.5px;
    outline: none;
  }
  .search-bar input::placeholder {
    color: var(--ink-muted);
  }

  .clear-btn {
    border: none;
    background: var(--bg-hover);
    color: var(--ink-secondary);
    width: 24px;
    height: 24px;
    border-radius: 50%;
    display: grid;
    place-items: center;
  }

  .mobile-only {
    display: none;
  }

  @media (max-width: 759px) {
    .mobile-only {
      display: grid;
    }
  }
</style>
