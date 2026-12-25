<script lang="ts">
  import Icon from "./Icon.svelte";
  import PairingPanel from "./PairingPanel.svelte";
  import { store } from "../lib/store.svelte";
  import { api } from "../lib/api";

  let step = $state<1 | 2 | 3>(1);
  let nameDraft = $state("");
  let savingName = $state(false);
  let pickingFolder = $state(false);
  let nativeScanning = $state(false);

  $effect(() => {
    if (store.onboardingOpen) {
      if (!nameDraft && store.device?.display_name) {
        nameDraft = store.device.display_name;
      }
      if (!store.storageSettings) {
        void store.refreshStorageSettings();
      }
    } else {
      step = 1;
      nativeScanning = false;
    }
  });

  async function nextFromName() {
    const trimmed = nameDraft.trim();
    if (trimmed && trimmed !== store.device?.display_name) {
      savingName = true;
      try {
        await api.renameDevice(trimmed);
        await store.refreshDeviceInfo();
      } catch (e) {
        store.toast(`Could not rename device: ${String(e)}`, "error");
      } finally {
        savingName = false;
      }
    }
    step = 2;
  }

  async function chooseFolder() {
    pickingFolder = true;
    try {
      if (store.isAndroid) {
        const next = await api.pickAndroidSaveDir();
        store.storageSettings = next;
      } else {
        const picked = await api.pickFolder();
        if (picked) {
          const next = await api.setDownloadDir(picked);
          store.storageSettings = next;
        }
      }
    } catch (e) {
      store.toast(`Folder error: ${String(e)}`, "error", 4000);
    } finally {
      pickingFolder = false;
    }
  }

  async function resetFolder() {
    try {
      store.storageSettings = await api.resetDownloadDir();
    } catch (e) {
      store.toast(`Reset failed: ${String(e)}`, "error");
    }
  }

  async function openBattery() {
    try {
      await api.openBatterySettings();
    } catch (e) {
      store.toast(`Could not open battery settings: ${String(e)}`, "error");
    }
  }

  async function finish() {
    await store.finishOnboarding();
  }

  function handleKeydown(ev: KeyboardEvent) {
    if (ev.key === "Escape" && store.onboardingOpen && !nativeScanning) {
      void finish();
    }
  }
</script>

<svelte:window onkeydown={handleKeydown} />

{#if store.onboardingOpen}
  <!-- svelte-ignore a11y_click_events_have_key_events -->
  <!-- svelte-ignore a11y_no_static_element_interactions -->
  <div class="onboarding-backdrop anim-modal-backdrop" class:scan-pass-through={nativeScanning}>
    <div
      class="card anim-modal-card"
      class:scan-pass-through={nativeScanning}
      role="dialog"
      aria-modal="true"
      aria-label="First-run setup"
      tabindex="-1"
      onclick={(e) => e.stopPropagation()}
    >
      {#if !nativeScanning}
        <header>
          <div class="step-meta">
            <span class="badge tabular">{step} / 3</span>
            <div class="dots" aria-hidden="true">
              <span class:active={step >= 1}></span>
              <span class:active={step >= 2}></span>
              <span class:active={step >= 3}></span>
            </div>
          </div>
          {#if step < 3}
            <button type="button" class="skip-link" onclick={finish}>Skip setup</button>
          {/if}
        </header>
      {/if}

      {#if step === 1}
        <section class="body">
          <h2>Name this device</h2>
          <p class="desc">This is how your other devices will see it inside chats. Zero accounts or cloud login.</p>
          <input
            type="text"
            maxlength="64"
            bind:value={nameDraft}
            placeholder="e.g. My Laptop or Phone"
            aria-label="Setup device name"
          />
        </section>
        <footer>
          <span></span>
          <button type="button" class="btn-primary" disabled={savingName} onclick={nextFromName}>
            {savingName ? "Saving…" : "Next"}
          </button>
        </footer>
      {:else if step === 2}
        <section class="body">
          <h2>Choose save folder</h2>
          <p class="desc">Pick where new files from Super Send will be saved. You can change this anytime in Settings.</p>
          <div class="folder-box">
            <div class="folder-path tabular">
              {#if store.isAndroid}
                {store.storageSettings?.android_tree_label ?? "App Downloads (default)"}
              {:else}
                {store.storageSettings?.download_dir ?? "Default Downloads/SuperSend"}
              {/if}
            </div>
            <div class="btn-row">
              <button type="button" class="btn-secondary" disabled={pickingFolder} onclick={chooseFolder}>
                <Icon name="folder" size={15} />
                {pickingFolder ? "Opening…" : "Choose Folder"}
              </button>
              {#if store.storageSettings?.is_custom}
                <button type="button" class="btn-secondary" onclick={resetFolder}>Reset</button>
              {/if}
            </div>
          </div>
          <p class="note">Changing it later only applies to new files.</p>
          {#if store.storageSettings?.is_cross_drive && !store.isAndroid}
            <p class="warn">Heads up: saving to a different Windows drive keeps a second copy inside app data.</p>
          {/if}
          {#if store.isAndroid}
            <button type="button" class="btn-secondary battery-btn" onclick={openBattery}>
              <Icon name="shield" size={15} />
              Allow Unrestricted Battery
            </button>
          {/if}
        </section>
        <footer>
          <button type="button" class="btn-secondary" onclick={() => (step = 1)}>Back</button>
          <button type="button" class="btn-primary" onclick={() => (step = 3)}>Next</button>
        </footer>
      {:else}
        <section class="body">
          {#if !nativeScanning}
            <h2>Pair your first device</h2>
            <p class="desc">Connect your phone and laptop once over local Wi-Fi or hotspot.</p>
          {/if}
          <PairingPanel
            active={store.onboardingOpen && step === 3}
            onPairedDone={finish}
            onNativeScanChange={(v) => (nativeScanning = v)}
          />
        </section>
        {#if !nativeScanning}
          <footer>
            <button type="button" class="btn-secondary" onclick={() => (step = 2)}>Back</button>
            <button type="button" class="btn-secondary" onclick={finish}>Skip</button>
          </footer>
        {/if}
      {/if}
    </div>
  </div>
{/if}

<style>
  .onboarding-backdrop {
    position: fixed;
    inset: 0;
    background: var(--scrim);
    display: grid;
    place-items: center;
    padding: 16px;
    z-index: 50;
    backdrop-filter: blur(4px);
  }

  .onboarding-backdrop.scan-pass-through {
    background: transparent !important;
    backdrop-filter: none !important;
    visibility: visible !important;
  }

  .card.scan-pass-through {
    background: transparent !important;
    border: none !important;
    box-shadow: none !important;
    padding: 0 !important;
    max-width: none !important;
    max-height: none !important;
    overflow: visible !important;
  }

  .card {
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
    align-items: center;
    justify-content: space-between;
  }

  .step-meta {
    display: flex;
    align-items: center;
    gap: 10px;
  }

  .badge {
    font-size: 11.5px;
    font-weight: 700;
    color: var(--ink-muted);
  }

  .dots {
    display: flex;
    gap: 5px;
  }
  .dots span {
    width: 18px;
    height: 4px;
    border-radius: 99px;
    background: var(--border-strong);
  }
  .dots span.active {
    background: var(--accent);
  }

  .skip-link {
    border: none;
    background: transparent;
    color: var(--ink-muted);
    font-size: 12.5px;
    font-weight: 600;
    padding: 4px 6px;
  }
  .skip-link:hover {
    color: var(--ink);
  }

  .body {
    display: flex;
    flex-direction: column;
    gap: 10px;
  }

  h2 {
    margin: 0;
    font-size: 19px;
    font-weight: 700;
    letter-spacing: -0.02em;
  }

  .desc {
    margin: 0;
    font-size: 13px;
    color: var(--ink-muted);
    line-height: 1.45;
  }

  input {
    width: 100%;
    padding: 10px 12px;
    border-radius: var(--radius-sm);
    border: 1px solid var(--border-strong);
    background: var(--bg-canvas);
    color: var(--ink);
    font-size: 14px;
  }

  .folder-box {
    padding: 10px;
    border-radius: var(--radius-sm);
    border: 1px solid var(--border);
    background: var(--bg-canvas);
    display: flex;
    flex-direction: column;
    gap: 8px;
  }

  .folder-path {
    font-size: 12.5px;
    font-weight: 600;
    word-break: break-all;
  }

  .note {
    margin: 0;
    font-size: 12px;
    color: var(--ink-muted);
  }

  .warn {
    margin: 0;
    font-size: 12px;
    color: var(--accent);
  }

  .battery-btn {
    width: 100%;
  }

  .btn-row {
    display: flex;
    gap: 8px;
  }

  footer {
    display: flex;
    justify-content: space-between;
    align-items: center;
    gap: 10px;
    padding-top: 6px;
    border-top: 1px solid var(--border);
  }

  .btn-primary,
  .btn-secondary {
    display: inline-flex;
    align-items: center;
    justify-content: center;
    gap: 6px;
    padding: 9px 14px;
    border-radius: var(--radius-sm);
    font-size: 13px;
    font-weight: 600;
  }

  .btn-primary {
    border: none;
    background: var(--accent);
    color: var(--accent-ink);
  }
  .btn-secondary {
    border: 1px solid var(--border-strong);
    background: var(--bg-elevated);
    color: var(--ink);
  }
</style>
