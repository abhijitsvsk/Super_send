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
  import runnerDark from "./assets/runner-dark.png";
  import runnerLight from "./assets/runner-light.png";

  let dragging = $state(false);
  const logoSrc = $derived(store.theme === "dark" ? runnerDark : runnerLight);

  onMount(() => {
    void store.init();

    let unlistenDrop: (() => void) | null = null;
    try {
      void getCurrentWebview()
        .onDragDropEvent((event) => {
          if (event.payload.type === "over" || event.payload.type === "enter") {
            dragging = true;
          } else if (event.payload.type === "leave") {
            dragging = false;
          } else if (event.payload.type === "drop") {
            dragging = false;
            const paths = event.payload.paths;
            if (paths && paths.length > 0 && store.ready) {
              void store.sendFilePaths(paths);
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
</style>
