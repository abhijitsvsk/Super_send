<script lang="ts">
  import Icon from "./Icon.svelte";
  import PairingPanel from "./PairingPanel.svelte";
  import { store } from "../lib/store.svelte";

  let nativeScanning = $state(false);
  let panelRef = $state<{ cancelNativeScan: () => Promise<void>; stopWebScanner: () => void } | null>(null);

  function close() {
    panelRef?.stopWebScanner();
    if (nativeScanning) {
      void panelRef?.cancelNativeScan();
    }
    store.pairingOpen = false;
  }
</script>

{#if store.pairingOpen}
  <!-- svelte-ignore a11y_click_events_have_key_events -->
  <!-- svelte-ignore a11y_no_static_element_interactions -->
  <div class="backdrop anim-modal-backdrop" class:scan-pass-through={nativeScanning} onclick={close}>
    <div
      class="modal anim-modal-card"
      class:scan-pass-through={nativeScanning}
      role="dialog"
      aria-modal="true"
      aria-label="Pair Device"
      tabindex="-1"
      onclick={(e) => e.stopPropagation()}
    >
      {#if !nativeScanning}
        <header>
          <div>
            <h2>Pair a Device</h2>
            <p>One-time pairing. Your devices remember each other forever.</p>
          </div>
          <button type="button" class="icon-btn" onclick={close} aria-label="Close pairing">
            <Icon name="close" size={18} />
          </button>
        </header>
      {/if}

      <PairingPanel
        bind:this={panelRef}
        active={store.pairingOpen}
        onPairedDone={close}
        onNativeScanChange={(v) => (nativeScanning = v)}
      />
    </div>
  </div>
{/if}

<style>
  .backdrop {
    position: fixed;
    inset: 0;
    background: var(--scrim);
    display: grid;
    place-items: center;
    padding: 16px;
    z-index: 40;
    backdrop-filter: blur(4px);
  }

  .backdrop.scan-pass-through {
    background: transparent !important;
    backdrop-filter: none !important;
    pointer-events: auto;
  }

  .modal.scan-pass-through {
    background: transparent !important;
    border: none !important;
    box-shadow: none !important;
    padding: 0 !important;
    max-width: none !important;
    max-height: none !important;
    overflow: visible !important;
  }

  .modal {
    width: 100%;
    max-width: 440px;
    background: var(--bg-surface);
    border: 1px solid var(--border-strong);
    border-radius: var(--radius-lg);
    box-shadow: var(--shadow-lg);
    padding: 18px;
    display: flex;
    flex-direction: column;
    gap: 14px;
    max-height: 92vh;
    overflow-y: auto;
  }

  header {
    display: flex;
    justify-content: space-between;
    align-items: flex-start;
    gap: 10px;
  }

  h2 {
    margin: 0;
    font-size: 18px;
    font-weight: 700;
    letter-spacing: -0.02em;
  }

  header p {
    margin: 3px 0 0;
    font-size: 12.5px;
    color: var(--ink-muted);
  }

  .icon-btn {
    width: 32px;
    height: 32px;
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
</style>
