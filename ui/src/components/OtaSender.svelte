<script lang="ts">
  import Icon from "./Icon.svelte";
  import { store } from "../lib/store.svelte";
  import { api } from "../lib/api";

  let {
    fixedPeerId = null,
    targetLabel = null,
  }: {
    fixedPeerId?: string | null;
    targetLabel?: string | null;
  } = $props();

  let selectedPeerId = $state("");
  let apkPath = $state("");
  let verName = $state("1.0.0");
  let verCode = $state("1010");
  let abi = $state("arm64-v8a");
  let sending = $state(false);
  let loadedMeta = $state(false);

  const effectivePeerId = $derived(fixedPeerId ?? selectedPeerId);

  $effect(() => {
    if (fixedPeerId) return;
    if (selectedPeerId && !store.peers.some((p) => p.node_id === selectedPeerId)) {
      selectedPeerId = "";
    }
    if (!selectedPeerId && store.peers.length > 0) {
      const android = store.peers.find((p) => p.device_kind.toLowerCase() === "android");
      selectedPeerId = android?.node_id ?? store.peers[0]?.node_id ?? "";
    }
  });

  async function pickApk() {
    try {
      const file = await api.pickApkFile();
      if (!file) return;
      apkPath = file;
      loadedMeta = false;
      const meta = await api.readOtaMetadata(file).catch(() => null);
      if (meta) {
        if (meta.version_name) verName = meta.version_name;
        if (meta.version_code > 0) verCode = String(meta.version_code);
        if (meta.abi === "arm64-v8a" || meta.abi === "universal") abi = meta.abi;
        loadedMeta = true;
      }
    } catch (e) {
      store.toast(`Picker error: ${String(e)}`, "error");
    }
  }

  async function sendOffer() {
    const code = Number.parseInt(verCode, 10);
    if (!effectivePeerId || !apkPath || !Number.isFinite(code) || code <= 0) {
      store.toast("Select a phone, APK file, and valid version code.", "error");
      return;
    }
    sending = true;
    try {
      await api.offerAndroidUpdate(effectivePeerId, apkPath, verName.trim(), code, abi);
      store.toast("Update offer sent to phone", "success", 3200);
    } catch (e) {
      const msg = String(e);
      if (msg.toLowerCase().includes("connect") || msg.toLowerCase().includes("timed out")) {
        store.toast("Phone offline — update saved and will auto-offer on reconnect", "info", 4200);
      } else {
        store.toast(`OTA offer failed: ${msg}`, "error", 4500);
      }
    } finally {
      sending = false;
    }
  }
</script>

<div class="ota-form">
  {#if targetLabel}
    <p class="muted">Push a signed APK straight to {targetLabel} with zero internet.</p>
  {:else}
    <p class="muted">Push a signed Android APK directly to your phone with zero internet.</p>
  {/if}

  {#if !fixedPeerId}
    <select bind:value={selectedPeerId} aria-label="Target phone">
      {#each store.peers as peer (peer.node_id)}
        <option value={peer.node_id}>{peer.display_name}</option>
      {/each}
    </select>
  {/if}

  <div class="addr-row">
    <input type="text" placeholder="Select .apk file…" bind:value={apkPath} readonly />
    <button type="button" class="btn-secondary" onclick={pickApk}>Browse</button>
  </div>

  {#if loadedMeta}
    <p class="meta-hint">Auto-filled from release metadata sidecar (.json).</p>
  {/if}

  <div class="grid-3">
    <input type="text" bind:value={verName} placeholder="1.0.0" aria-label="Version name" />
    <input type="text" class="tabular" bind:value={verCode} placeholder="1010" aria-label="Version code" />
    <select bind:value={abi} aria-label="ABI">
      <option value="arm64-v8a">arm64-v8a</option>
      <option value="universal">universal</option>
    </select>
  </div>

  <button type="button" class="btn-primary" disabled={sending} onclick={sendOffer}>
    <Icon name="upload" size={15} />
    {sending ? "Sending offer…" : "Send Update to Phone"}
  </button>
</div>

<style>
  .ota-form {
    display: flex;
    flex-direction: column;
    gap: 8px;
    margin-top: 4px;
  }

  .muted {
    margin: 0;
    font-size: 12.5px;
    color: var(--ink-muted);
  }

  .meta-hint {
    margin: 0;
    font-size: 11.5px;
    color: var(--accent);
    font-weight: 600;
  }

  .addr-row {
    display: flex;
    gap: 6px;
  }

  .grid-3 {
    display: grid;
    grid-template-columns: 1fr 1fr 1.1fr;
    gap: 6px;
  }

  input,
  select {
    flex: 1;
    min-width: 0;
    padding: 8px 10px;
    border-radius: var(--radius-sm);
    border: 1px solid var(--border-strong);
    background: var(--bg-canvas);
    color: var(--ink);
    font-size: 13px;
  }

  .btn-primary,
  .btn-secondary {
    display: inline-flex;
    align-items: center;
    justify-content: center;
    gap: 6px;
    border-radius: var(--radius-sm);
    font-size: 12.5px;
    font-weight: 600;
    padding: 8px 12px;
    flex-shrink: 0;
  }

  .btn-primary {
    border: none;
    background: var(--accent);
    color: var(--accent-ink);
  }
  .btn-primary:disabled {
    opacity: 0.5;
    cursor: default;
  }
  .btn-secondary {
    border: 1px solid var(--border-strong);
    background: var(--bg-elevated);
    color: var(--ink);
  }
</style>
