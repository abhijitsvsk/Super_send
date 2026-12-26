<script lang="ts">
  import Icon from "./Icon.svelte";
  import { store } from "../lib/store.svelte";
  import { deviceInitials, formatRelativeTime, platformLabel } from "../lib/format";
  import runnerDark from "../assets/runner-dark.png";
  import runnerLight from "../assets/runner-light.png";

  const isCollapsed = $derived(store.sidebarCollapsed);
  const logoSrc = $derived(store.theme === "dark" ? runnerDark : runnerLight);
</script>

<aside class="sidebar" class:collapsed={isCollapsed} aria-label="Chats and devices">
  <div class="sidebar-header">
    <div class="brand" title="Super Send">
      <div class="brand-mark" aria-hidden="true">
        <img src={logoSrc} alt="" width="28" height="28" />
      </div>
      {#if !isCollapsed}
        <div class="brand-copy">
          <span class="brand-name">Super Send</span>
          <span class="brand-sub">Local · Encrypted</span>
        </div>
      {/if}
    </div>

    <div class="header-actions">
      <button
        type="button"
        class="icon-btn desktop-only"
        onclick={() => store.toggleSidebar()}
        title={isCollapsed ? "Expand chats" : "Collapse chats"}
        aria-label={isCollapsed ? "Expand chats" : "Collapse chats"}
      >
        <Icon name={isCollapsed ? "panelExpand" : "panelCollapse"} size={18} />
      </button>
    </div>
  </div>

  <div class="chat-list" role="listbox" aria-label="Chats">
    {#if !isCollapsed}
      <div class="section-label">
        <span>Chats</span>
        <button
          type="button"
          class="mini-pair-btn"
          onclick={() => (store.pairingOpen = true)}
          aria-label="Pair Device"
        >
          <Icon name="plus" size={13} strokeWidth={2.4} />
          Pair
        </button>
      </div>
    {/if}

    {#if store.peers.length === 0}
      {#if !isCollapsed}
        <div class="empty-peers">
          <p>No paired devices yet.</p>
          <button type="button" class="primary-pair-btn" onclick={() => (store.pairingOpen = true)}>
            <Icon name="qr" size={15} />
            Pair Device
          </button>
        </div>
      {:else}
        <button
          type="button"
          class="rail-action"
          onclick={() => (store.pairingOpen = true)}
          title="Pair Device"
          aria-label="Pair Device"
        >
          <Icon name="qr" size={18} />
        </button>
      {/if}
    {:else}
      {#each store.sortedPeers as peer (peer.node_id)}
        {@const online = Boolean(store.onlineMap[peer.node_id])}
        {@const unread = store.unreadByPeer[peer.node_id] ?? 0}
        {@const summary = store.summariesByPeer[peer.node_id]}
        {@const needsRepair = Boolean(store.repairNeededByPeer[peer.node_id])}
        <button
          type="button"
          class="chat-row"
          class:active={store.activePeerId === peer.node_id}
          onclick={() => store.selectPeer(peer.node_id)}
          role="option"
          aria-selected={store.activePeerId === peer.node_id}
          title={peer.display_name}
        >
          <div class="avatar">
            <span>{deviceInitials(peer.display_name)}</span>
            <span
              class="presence-dot"
              class:online
              aria-label={online ? "Online" : "Offline"}
            ></span>
            {#if isCollapsed && (needsRepair || unread > 0)}
              <span
                class="rail-alert-dot"
                class:repair={needsRepair}
                aria-label={needsRepair ? "Needs re-pair" : `${unread} unread`}
              ></span>
            {/if}
          </div>
          {#if !isCollapsed}
            <div class="row-body">
              <div class="row-top">
                <span class="row-name">{peer.display_name}</span>
                <span class="row-meta tabular">
                  {#if needsRepair}
                    <span class="repair-pill">Re-pair</span>
                  {:else}
                    {online ? "Online" : formatRelativeTime(summary?.last_at ?? peer.last_seen_at)}
                  {/if}
                </span>
              </div>
              <div class="row-sub-row">
                <span class="row-sub">
                  {#if summary}
                    {summary.last_body || summary.last_file_name || summary.last_kind}
                  {:else}
                    {platformLabel(peer.device_kind)}
                    {#if peer.last_addrs[0]}
                      · {peer.last_addrs[0].split(":")[0]}
                    {/if}
                  {/if}
                </span>
                {#if unread > 0}
                  <span class="unread-badge tabular">{unread > 99 ? "99+" : unread}</span>
                {/if}
              </div>
            </div>
          {/if}
        </button>
      {/each}
    {/if}
  </div>

  <div class="sidebar-footer">
    {#if isCollapsed}
      <button
        type="button"
        class="rail-action"
        onclick={() => (store.pairingOpen = true)}
        title="Pair Device"
        aria-label="Pair Device"
      >
        <Icon name="plus" size={18} />
      </button>
      <button
        type="button"
        class="rail-action"
        onclick={() => store.toggleTheme()}
        title={store.theme === "dark" ? "Switch to light mode" : "Switch to dark mode"}
        aria-label="Toggle theme"
      >
        <Icon name={store.theme === "dark" ? "sun" : "moon"} size={18} />
      </button>
      <button
        type="button"
        class="rail-action"
        onclick={() => (store.settingsOpen = true)}
        title="Settings"
        aria-label="Settings"
      >
        <Icon name="settings" size={18} />
      </button>
    {:else}
      <button
        type="button"
        class="footer-btn"
        onclick={() => store.toggleTheme()}
        title={store.theme === "dark" ? "Switch to light mode" : "Switch to dark mode"}
      >
        <Icon name={store.theme === "dark" ? "sun" : "moon"} size={16} />
        <span>{store.theme === "dark" ? "Light" : "Dark"}</span>
      </button>
      <button
        type="button"
        class="footer-btn"
        onclick={() => (store.settingsOpen = true)}
        aria-label="Settings"
      >
        <Icon name="settings" size={16} />
        <span>Settings</span>
      </button>
    {/if}
  </div>
</aside>

<style>
  .sidebar {
    width: var(--sidebar-width);
    min-width: var(--sidebar-width);
    height: 100%;
    background: var(--bg-sidebar);
    border-right: 1px solid var(--border);
    display: flex;
    flex-direction: column;
    transition: width var(--t-mid) var(--ease-spring), min-width var(--t-mid) var(--ease-spring);
    overflow: hidden;
    z-index: 5;
  }

  .sidebar.collapsed {
    width: var(--sidebar-collapsed);
    min-width: var(--sidebar-collapsed);
  }

  .sidebar-header {
    height: 60px;
    padding: 0 12px;
    border-bottom: 1px solid var(--border);
    display: flex;
    align-items: center;
    justify-content: space-between;
    gap: 8px;
    flex-shrink: 0;
  }

  .sidebar.collapsed .sidebar-header {
    flex-direction: column;
    height: auto;
    padding: 12px 8px 10px;
    gap: 8px;
  }

  .brand {
    display: flex;
    align-items: center;
    gap: 10px;
    min-width: 0;
  }

  .brand-mark {
    width: 38px;
    height: 38px;
    border-radius: 10px;
    background: var(--bg-elevated);
    border: 1px solid var(--border-strong);
    display: grid;
    place-items: center;
    flex-shrink: 0;
    box-shadow: var(--shadow-sm);
    padding: 4px;
  }
  .brand-mark img {
    width: 100%;
    height: 100%;
    object-fit: contain;
    display: block;
  }

  .brand-copy {
    display: flex;
    flex-direction: column;
    min-width: 0;
  }

  .brand-name {
    font-weight: 700;
    font-size: 15px;
    letter-spacing: -0.015em;
    white-space: nowrap;
  }

  .brand-sub {
    font-size: 11px;
    color: var(--ink-muted);
    white-space: nowrap;
  }

  .icon-btn {
    width: 34px;
    height: 34px;
    border-radius: 9px;
    border: 1px solid transparent;
    background: transparent;
    color: var(--ink-muted);
    display: grid;
    place-items: center;
    transition: background var(--t-fast) ease, color var(--t-fast) ease;
  }
  .icon-btn:hover {
    background: var(--bg-hover);
    color: var(--ink);
  }

  .chat-list {
    flex: 1;
    overflow-y: auto;
    padding: 10px 8px;
    display: flex;
    flex-direction: column;
    gap: 3px;
  }

  .sidebar.collapsed .chat-list {
    align-items: center;
    padding: 10px 6px;
  }

  .section-label {
    display: flex;
    align-items: center;
    justify-content: space-between;
    padding: 14px 8px 6px;
    font-size: 11px;
    font-weight: 600;
    text-transform: uppercase;
    letter-spacing: 0.06em;
    color: var(--ink-muted);
  }

  .mini-pair-btn {
    display: inline-flex;
    align-items: center;
    gap: 4px;
    border: 1px solid var(--border);
    background: var(--bg-surface);
    color: var(--ink-secondary);
    font-size: 11px;
    font-weight: 600;
    padding: 3px 8px;
    border-radius: var(--radius-pill);
    text-transform: none;
    letter-spacing: 0;
    transition: border-color var(--t-fast) ease, color var(--t-fast) ease;
  }
  .mini-pair-btn:hover {
    border-color: var(--accent);
    color: var(--accent);
  }

  .chat-row {
    width: 100%;
    border: 1px solid transparent;
    background: transparent;
    border-radius: var(--radius-md);
    padding: 9px 10px;
    display: flex;
    align-items: center;
    gap: 11px;
    text-align: left;
    transition: background var(--t-fast) ease, border-color var(--t-fast) ease;
  }
  .sidebar.collapsed .chat-row {
    width: 48px;
    height: 48px;
    padding: 0;
    justify-content: center;
  }
  .chat-row:hover {
    background: var(--bg-hover);
  }
  .chat-row.active {
    background: var(--bg-active);
    border-color: var(--accent-border);
  }

  .avatar {
    position: relative;
    width: 40px;
    height: 40px;
    border-radius: 50%;
    background: var(--bg-elevated);
    border: 1px solid var(--border-strong);
    color: var(--ink);
    font-size: 13px;
    font-weight: 700;
    display: grid;
    place-items: center;
    flex-shrink: 0;
  }

  .presence-dot {
    position: absolute;
    right: -1px;
    bottom: -1px;
    width: 11px;
    height: 11px;
    border-radius: 50%;
    background: var(--ink-muted);
    border: 2px solid var(--bg-sidebar);
  }
  .presence-dot.online {
    background: var(--status-online);
  }

  .rail-alert-dot {
    position: absolute;
    right: -2px;
    top: -2px;
    width: 11px;
    height: 11px;
    border-radius: 50%;
    background: var(--accent);
    border: 2px solid var(--bg-sidebar);
  }
  .rail-alert-dot.repair {
    background: var(--status-error);
  }

  .row-body {
    flex: 1;
    min-width: 0;
  }

  .row-top {
    display: flex;
    align-items: center;
    justify-content: space-between;
    gap: 6px;
  }

  .row-name {
    font-weight: 600;
    font-size: 13.5px;
    color: var(--ink);
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;
  }

  .row-meta {
    font-size: 11px;
    color: var(--ink-muted);
    flex-shrink: 0;
  }

  .row-sub-row {
    display: flex;
    align-items: center;
    justify-content: space-between;
    gap: 6px;
    margin-top: 1px;
  }

  .row-sub {
    font-size: 12px;
    color: var(--ink-muted);
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;
    flex: 1;
    min-width: 0;
  }

  .unread-badge {
    min-width: 19px;
    height: 19px;
    padding: 0 5px;
    border-radius: 999px;
    background: var(--accent);
    color: var(--accent-ink);
    font-size: 11px;
    font-weight: 700;
    display: grid;
    place-items: center;
    flex-shrink: 0;
  }

  .repair-pill {
    font-size: 10.5px;
    font-weight: 700;
    color: var(--status-error);
  }

  .empty-peers {
    margin: 8px 6px;
    padding: 14px 12px;
    border-radius: var(--radius-md);
    border: 1px dashed var(--border-strong);
    text-align: center;
    color: var(--ink-muted);
    font-size: 12.5px;
  }
  .empty-peers p {
    margin: 0 0 10px;
  }

  .primary-pair-btn {
    display: inline-flex;
    align-items: center;
    justify-content: center;
    gap: 6px;
    width: 100%;
    padding: 8px 12px;
    border-radius: var(--radius-sm);
    border: none;
    background: var(--accent);
    color: var(--accent-ink);
    font-weight: 600;
    font-size: 13px;
    transition: background var(--t-fast) ease;
  }
  .primary-pair-btn:hover {
    background: var(--accent-strong);
  }

  .sidebar-footer {
    border-top: 1px solid var(--border);
    padding: 10px 8px;
    display: flex;
    gap: 6px;
    flex-shrink: 0;
  }
  .sidebar.collapsed .sidebar-footer {
    flex-direction: column;
    align-items: center;
    padding: 10px 6px;
  }

  .footer-btn {
    flex: 1;
    display: inline-flex;
    align-items: center;
    justify-content: center;
    gap: 6px;
    padding: 8px 10px;
    border-radius: var(--radius-sm);
    border: 1px solid var(--border);
    background: var(--bg-surface);
    color: var(--ink-secondary);
    font-size: 12.5px;
    font-weight: 600;
    transition: background var(--t-fast) ease, color var(--t-fast) ease, border-color var(--t-fast) ease;
  }
  .footer-btn:hover {
    background: var(--bg-hover);
    color: var(--ink);
    border-color: var(--border-strong);
  }

  .rail-action {
    width: 40px;
    height: 40px;
    border-radius: var(--radius-sm);
    border: 1px solid transparent;
    background: transparent;
    color: var(--ink-secondary);
    display: grid;
    place-items: center;
    transition: background var(--t-fast) ease, color var(--t-fast) ease;
  }
  .rail-action:hover {
    background: var(--bg-hover);
    color: var(--ink);
  }

  @media (max-width: 759px) {
    .sidebar {
      width: 100%;
      min-width: 100%;
      border-right: none;
    }
    .sidebar.collapsed {
      width: 100%;
      min-width: 100%;
    }
    .desktop-only {
      display: none;
    }
  }
</style>
