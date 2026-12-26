<script lang="ts">
  import { onMount } from "svelte";
  import { getCurrentWebview } from "@tauri-apps/api/webview";
  import Sidebar from "./components/Sidebar.svelte";
  import ChatHeader from "./components/ChatHeader.svelte";
  import FilterTabs from "./components/FilterTabs.svelte";
  import UpdateBanner from "./components/UpdateBanner.svelte";
  import MessageList from "./components/MessageList.svelte";
  import Composer from "./components/Composer.svelte";
  import PairingModal from "./components/PairingModal.svelte";
  import OnboardingModal from "./components/OnboardingModal.svelte";
  import SettingsDrawer from "./components/SettingsDrawer.svelte";
  import PeerProfileDrawer from "./components/PeerProfileDrawer.svelte";
  import ToastHost from "./components/ToastHost.svelte";
  import Icon from "./components/Icon.svelte";
  import { store } from "./lib/store.svelte";
  import { api } from "./lib/api";
  import runnerDark from "./assets/runner-dark.png";
  import runnerLight from "./assets/runner-light.png";

  let dragging = $state(false);
  let approvalSecsLeft = $state(0);
  const logoSrc = $derived(store.theme === "dark" ? runnerDark : runnerLight);

  $effect(() => {
    const req = store.pendingPairingApproval;
    if (!req) {
      approvalSecsLeft = 0;
      return;
    }
    const update = () => {
      approvalSecsLeft = Math.max(0, Math.ceil((req.expires_at - Date.now()) / 1000));
    };
    update();
    const t = setInterval(update, 500);
    return () => clearInterval(t);
  });

  onMount(() => {
    void store.init();

    let unlistenDrop: (() => void) | null = null;
    let unlistenCli: (() => void) | null = null;
    try {
      void api
        .onCliOpenFiles((paths) => {
          if (paths && paths.length > 0 && store.ready && store.activePeer) {
            store.stageFiles(paths);
          }
        })
        .then((fn) => {
          unlistenCli = fn;
        })
        .catch(() => {});
      void getCurrentWebview()
        .onDragDropEvent((event) => {
          if (event.payload.type === "over" || event.payload.type === "enter") {
            if (store.ready && store.activePeer) {
              dragging = true;
            }
          } else if (event.payload.type === "leave") {
            dragging = false;
          } else if (event.payload.type === "drop") {
            dragging = false;
            const paths = event.payload.paths;
            if (paths && paths.length > 0 && store.ready && store.activePeer) {
              store.stageFiles(paths);
            }
          }
        })
        .then((fn) => {
          unlistenDrop = fn;
        })
        .catch(() => {});
    } catch {
      // ignore on mobile webview
    }

    return () => {
      if (unlistenDrop) unlistenDrop();
      if (unlistenCli) unlistenCli();
      store.destroy();
    };
  });
</script>

{#if !store.ready}
  <main class="splash" aria-busy="true">
    <div class="splash-mark">
      <img src={logoSrc} alt="" width="56" height="56" />
    </div>
    <h1>Super Send</h1>
    {#if store.startupError}
      <p class="splash-err">{store.startupError}</p>
    {:else}
      <p class="anim-pulse">Starting encrypted local engine…</p>
    {/if}
  </main>
{:else}
  <div class="shell" class:mobile-chat-open={store.mobileChatOpen} inert={store.onboardingOpen || store.pairingOpen || store.settingsOpen || Boolean(store.profilePeerId)}>
    <div class="pane-list">
      <Sidebar />
    </div>

    <main class="pane-chat">
      <UpdateBanner />
      {#if store.activePeer}
        <ChatHeader />
        <FilterTabs />
        <MessageList />
        <Composer />
      {:else}
        <div class="no-chat">
          <div class="no-chat-card">
            <div class="splash-mark">
              <img src={logoSrc} alt="" width="56" height="56" />
            </div>
            <h2>Pair a device to start chatting</h2>
            <p>
              Every conversation stays directly between your paired devices — just like a 1-on-1 chat, with zero cloud servers.
            </p>
            <button type="button" class="pair-cta" onclick={() => (store.pairingOpen = true)}>
              <Icon name="plus" size={16} strokeWidth={2.4} />
              Pair Device
            </button>
          </div>
        </div>
      {/if}
    </main>
  </div>

  {#if dragging}
    <div class="drop-overlay anim-modal-backdrop" aria-hidden="true">
      <div class="drop-card anim-modal-card">
        <Icon name="upload" size={28} />
        <strong>Drop files to send to {store.activeTitle}</strong>
        <span>Direct local transfer · zero cloud</span>
      </div>
    </div>
  {/if}

  <OnboardingModal />
  <PairingModal />
  <SettingsDrawer />
  <PeerProfileDrawer />
  <ToastHost />

  {#if store.pendingPairingApproval}
    <div class="approval-backdrop anim-modal-backdrop" role="presentation">
      <div
        class="approval-card anim-modal-card"
        role="alertdialog"
        aria-modal="true"
        aria-label="Approve pairing request"
      >
        <div class="approval-icon"><Icon name="shield" size={22} /></div>
        <h3>Approve {store.pendingPairingApproval.display_name} (SAS {store.pendingPairingApproval.sas})?</h3>
        <p class="approval-sub tabular">
          Confirm this 6-digit code matches the other screen before trusting it. Expires in {approvalSecsLeft}s.
        </p>
        <div class="approval-sas tabular">{store.pendingPairingApproval.sas}</div>
        <div class="approval-actions">
          <button
            type="button"
            class="approval-reject"
            onclick={() => void store.respondPairingApproval(false)}
          >
            Reject
          </button>
          <button
            type="button"
            class="approval-approve"
            onclick={() => void store.respondPairingApproval(true)}
          >
            Approve
          </button>
        </div>
      </div>
    </div>
  {/if}
{/if}

<style>
  .splash {
    width: 100%;
    height: 100%;
    display: flex;
    flex-direction: column;
    align-items: center;
    justify-content: center;
    gap: 10px;
    background: var(--bg-canvas);
    color: var(--ink);
  }
  .splash-mark {
    width: 72px;
    height: 72px;
    border-radius: 20px;
    background: var(--bg-elevated);
    border: 1px solid var(--border-strong);
    display: grid;
    place-items: center;
    box-shadow: var(--shadow-md);
    padding: 10px;
  }
  .splash-mark img {
    width: 100%;
    height: 100%;
    object-fit: contain;
    display: block;
  }
  .splash h1 {
    margin: 4px 0 0;
    font-size: 20px;
    font-weight: 700;
    letter-spacing: -0.02em;
  }
  .splash p {
    margin: 0;
    font-size: 13px;
    color: var(--ink-muted);
  }
  .splash-err {
    color: var(--status-error) !important;
    max-width: 340px;
    text-align: center;
  }

  .shell {
    width: 100%;
    height: 100%;
    display: flex;
    overflow: hidden;
    background: var(--bg-canvas);
  }

  .pane-list {
    height: 100%;
    flex-shrink: 0;
  }

  .pane-chat {
    flex: 1;
    min-width: 0;
    height: 100%;
    display: flex;
    flex-direction: column;
    overflow: hidden;
  }

  .no-chat {
    flex: 1;
    display: grid;
    place-items: center;
    padding: 24px;
    background-color: var(--bg-chat-pattern);
    background-image: radial-gradient(var(--bg-dot) 1px, transparent 1px);
    background-size: 20px 20px;
  }

  .no-chat-card {
    max-width: 380px;
    text-align: center;
    display: flex;
    flex-direction: column;
    align-items: center;
    gap: 10px;
  }

  .no-chat-card h2 {
    margin: 4px 0 0;
    font-size: 20px;
    font-weight: 700;
    letter-spacing: -0.02em;
  }

  .no-chat-card p {
    margin: 0 0 6px;
    font-size: 13.5px;
    color: var(--ink-muted);
    line-height: 1.5;
  }

  .pair-cta {
    display: inline-flex;
    align-items: center;
    gap: 7px;
    padding: 10px 18px;
    border-radius: var(--radius-sm);
    border: none;
    background: var(--accent);
    color: var(--accent-ink);
    font-weight: 600;
    font-size: 13.5px;
    box-shadow: var(--shadow-sm);
  }
  .pair-cta:hover {
    background: var(--accent-strong);
  }

  .drop-overlay {
    position: fixed;
    inset: 0;
    background: var(--scrim);
    display: grid;
    place-items: center;
    z-index: 55;
    pointer-events: none;
  }
  .drop-card {
    padding: 28px 34px;
    border-radius: var(--radius-lg);
    border: 2px dashed var(--accent);
    background: var(--bg-surface);
    color: var(--ink);
    display: flex;
    flex-direction: column;
    align-items: center;
    gap: 8px;
    box-shadow: var(--shadow-lg);
  }
  .drop-card span {
    font-size: 12.5px;
    color: var(--ink-muted);
  }

  @media (max-width: 759px) {
    .shell {
      position: relative;
      overflow: hidden;
    }
    .pane-list,
    .pane-chat {
      position: absolute;
      inset: 0;
      width: 100%;
      height: 100%;
      background: var(--bg-canvas);
      transition: transform var(--t-mid) var(--ease-spring), visibility var(--t-mid);
    }
    .pane-list {
      transform: translateX(0);
      z-index: 1;
    }
    .pane-chat {
      transform: translateX(100%);
      z-index: 2;
      visibility: hidden;
    }
    .shell.mobile-chat-open .pane-list {
      transform: translateX(-28%);
    }
    .shell.mobile-chat-open .pane-chat {
      transform: translateX(0);
      visibility: visible;
    }
  }

  .approval-backdrop {
    position: fixed;
    inset: 0;
    background: var(--scrim);
    display: grid;
    place-items: center;
    padding: 16px;
    z-index: 90;
    backdrop-filter: blur(4px);
  }

  .approval-card {
    width: 100%;
    max-width: 380px;
    background: var(--bg-surface);
    border: 1px solid var(--border-strong);
    border-radius: var(--radius-lg);
    box-shadow: var(--shadow-lg);
    padding: 20px;
    display: flex;
    flex-direction: column;
    align-items: center;
    text-align: center;
    gap: 10px;
  }

  .approval-icon {
    width: 44px;
    height: 44px;
    border-radius: 50%;
    background: var(--accent-soft);
    color: var(--accent);
    display: grid;
    place-items: center;
  }

  .approval-card h3 {
    margin: 0;
    font-size: 16px;
    font-weight: 700;
  }

  .approval-sub {
    margin: 0;
    font-size: 12.5px;
    color: var(--ink-muted);
    line-height: 1.45;
  }

  .approval-sas {
    font-size: 28px;
    font-weight: 800;
    letter-spacing: 0.22em;
    padding: 8px 16px;
    border-radius: var(--radius-md);
    background: var(--bg-elevated);
    border: 1px solid var(--border-strong);
    margin: 4px 0;
  }

  .approval-actions {
    width: 100%;
    display: grid;
    grid-template-columns: 1fr 1fr;
    gap: 10px;
    margin-top: 6px;
  }

  .approval-reject,
  .approval-approve {
    border: 1px solid var(--border-strong);
    border-radius: var(--radius-md);
    padding: 10px 14px;
    font-weight: 600;
    font-size: 13.5px;
    cursor: pointer;
  }

  .approval-reject {
    background: var(--bg-elevated);
    color: var(--ink);
  }

  .approval-approve {
    background: var(--accent);
    color: var(--accent-ink);
    border-color: transparent;
  }
</style>
