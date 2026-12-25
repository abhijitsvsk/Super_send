<script lang="ts">
  import Icon from "./Icon.svelte";
  import { store } from "../lib/store.svelte";
  import { api } from "../lib/api";
  import { platformLabel, shortNodeId } from "../lib/format";

  let nameDraft = $state("");
  let savingName = $state(false);
  let peerAddrDrafts = $state<Record<string, string>>({});
  let confirmUnpair = $state<string | null>(null);

  // Desktop -> Android local OTA push state
  let otaPeerId = $state("");
  let otaApkPath = $state("");
  let otaVerName = $state("1.0.0");
  let otaVerCode = $state("1004");
  let otaAbi = $state("arm64-v8a");
  let otaSending = $state(false);

  $effect(() => {
    if (store.settingsOpen) {
      nameDraft = store.device?.display_name ?? "";
      const addrs: Record<string, string> = {};
      for (const p of store.peers) {
        addrs[p.node_id] = p.last_addrs[0] ?? "";
      }
      peerAddrDrafts = addrs;
      if (!otaPeerId) {
        const android = store.peers.find((p) => p.device_kind.toLowerCase() === "android");
        otaPeerId = android?.node_id ?? store.peers[0]?.node_id ?? "";
      }
    } else {
      confirmUnpair = null;
    }
  });

  async function saveDeviceName() {
    const trimmed = nameDraft.trim();
    if (!trimmed) return;
    savingName = true;
    try {
      await api.renameDevice(trimmed);
      await store.refreshDeviceInfo();
      store.toast("Device name updated", "success", 2000);
    } catch (e) {
      store.toast(`Rename failed: ${String(e)}`, "error");
    } finally {
      savingName = false;
    }
  }

  async function updateAddr(peerId: string) {
    const addr = (peerAddrDrafts[peerId] ?? "").trim();
    if (!addr) return;
    try {
      await api.setPeerAddr(peerId, addr);
      await api.syncPeer(peerId).catch(() => {});
      await store.refreshPeers();
      store.toast("Address updated & synced", "success", 2200);
    } catch (e) {
      store.toast(`Invalid address: ${String(e)}`, "error", 4000);
    }
  }

  async function unpair(peerId: string) {
    try {
      await api.unpairPeer(peerId);
      confirmUnpair = null;
      if (store.activePeerId === peerId) {
        await store.selectPeer(null);
      }
      await store.refreshPeers();
      store.toast("Device unpaired", "success", 2200);
    } catch (e) {
      store.toast(`Unpair failed: ${String(e)}`, "error");
    }
  }

  async function pickOtaApk() {
    try {
      const file = await api.pickApkFile();
      if (file) otaApkPath = file;
    } catch (e) {
      store.toast(`Picker error: ${String(e)}`, "error");
    }
  }

  async function sendOtaOffer() {
    const code = Number.parseInt(otaVerCode, 10);
    if (!otaPeerId || !otaApkPath || !Number.isFinite(code) || code <= 0) {
      store.toast("Select a phone, APK file, and valid version code.", "error");
      return;
    }
    otaSending = true;
    try {
      await api.offerAndroidUpdate(otaPeerId, otaApkPath, otaVerName.trim(), code, otaAbi);
      store.toast("Update offer sent to phone", "success", 3200);
    } catch (e) {
      store.toast(`OTA offer failed: ${String(e)}`, "error", 4500);
    } finally {
      otaSending = false;
    }
  }

  function close() {
    store.settingsOpen = false;
  }
</script>

{#if store.settingsOpen}
  <!-- svelte-ignore a11y_click_events_have_key_events -->
  <!-- svelte-ignore a11y_no_static_element_interactions -->
  <div class="backdrop anim-modal-backdrop" onclick={close}>
    <div
      class="drawer anim-drawer"
      role="dialog"
      aria-modal="true"
      aria-label="Settings"
      tabindex="-1"
      onclick={(e) => e.stopPropagation()}
    >
      <header>
        <h2>Settings</h2>
        <button type="button" class="icon-btn" onclick={close} aria-label="Close settings">
          <Icon name="close" size={18} />
        </button>
      </header>

      <div class="content">
        <!-- Appearance -->
        <section>
          <h3>Appearance</h3>
          <div class="theme-toggle" role="radiogroup" aria-label="Color theme">
            <button
              type="button"
              role="radio"
              aria-checked={store.theme === "dark"}
              class:active={store.theme === "dark"}
              onclick={() => store.applyTheme("dark")}
            >
              <Icon name="moon" size={15} />
              Dark
            </button>
            <button
              type="button"
              role="radio"
              aria-checked={store.theme === "light"}
              class:active={store.theme === "light"}
              onclick={() => store.applyTheme("light")}
            >
              <Icon name="sun" size={15} />
              Light
            </button>
          </div>
        </section>

        <!-- This Device -->
        <section>
          <h3>This Device</h3>
          <div class="field-row">
            <input
              type="text"
              bind:value={nameDraft}
              maxlength="64"
              placeholder="Device name"
              aria-label="Device name"
            />
            <button type="button" class="btn-primary" disabled={savingName} onclick={saveDeviceName}>
              Save
            </button>
          </div>

          {#if store.device}
            <dl class="kv tabular">
              <div>
                <dt>ID</dt>
                <dd>{shortNodeId(store.device.node_id)}</dd>
              </div>
              <div>
                <dt>Local Address</dt>
                <dd>{store.device.local_addrs[0] ?? "Not detected"}</dd>
              </div>
              <div>
                <dt>Version</dt>
                <dd>
                  v{store.appVersion?.versionName ?? store.device.version}
                  {#if store.appVersion?.versionCode}
                    ({store.appVersion.versionCode})
                  {/if}
                </dd>
              </div>
            </dl>
          {/if}
        </section>

        <!-- Paired Devices -->
        <section>
          <div class="sec-head">
            <h3>Paired Devices</h3>
            <button
              type="button"
              class="link-btn"
              onclick={() => {
                store.settingsOpen = false;
                store.pairingOpen = true;
              }}
            >
              + Pair New
            </button>
          </div>

          {#if store.peers.length === 0}
            <p class="muted">No devices paired yet.</p>
          {:else}
            <div class="peer-list">
              {#each store.peers as peer (peer.node_id)}
                <div class="peer-card">
                  <div class="peer-top">
                    <div>
                      <strong>{peer.display_name}</strong>
                      <span class="sub">{platformLabel(peer.device_kind)}</span>
                    </div>
                    {#if confirmUnpair === peer.node_id}
                      <div class="confirm-row">
                        <button type="button" class="danger-btn" onclick={() => unpair(peer.node_id)}>
                          Remove
                        </button>
                        <button type="button" class="ghost-btn" onclick={() => (confirmUnpair = null)}>
                          Cancel
                        </button>
                      </div>
                    {:else}
                      <button
                        type="button"
                        class="ghost-btn danger-text"
                        onclick={() => (confirmUnpair = peer.node_id)}
                      >
                        Unpair
                      </button>
                    {/if}
                  </div>
                  <div class="addr-row">
                    <input
                      type="text"
                      class="tabular"
                      placeholder="192.168.1.10:42424"
                      bind:value={peerAddrDrafts[peer.node_id]}
                      aria-label={`Address for ${peer.display_name}`}
                    />
                    <button type="button" class="btn-secondary" onclick={() => updateAddr(peer.node_id)}>
                      Update
                    </button>
                  </div>
                </div>
              {/each}
            </div>
          {/if}
        </section>

        <!-- Desktop -> Phone Local OTA Update Sender -->
        {#if !store.isAndroid && store.peers.length > 0}
          <section>
            <h3>Send Phone App Update (Local Wi-Fi)</h3>
            <p class="muted">Push a signed Android APK directly to your phone with zero internet.</p>
            <div class="ota-form">
              <select bind:value={otaPeerId} aria-label="Target phone">
                {#each store.peers as peer (peer.node_id)}
                  <option value={peer.node_id}>{peer.display_name}</option>
                {/each}
              </select>
              <div class="addr-row">
                <input
                  type="text"
                  placeholder="Select .apk file…"
                  bind:value={otaApkPath}
                  readonly
                />
                <button type="button" class="btn-secondary" onclick={pickOtaApk}>
                  Browse
                </button>
              </div>
              <div class="grid-3">
                <input type="text" bind:value={otaVerName} placeholder="1.0.0" aria-label="Version name" />
                <input type="text" class="tabular" bind:value={otaVerCode} placeholder="1004" aria-label="Version code" />
                <select bind:value={otaAbi} aria-label="ABI">
                  <option value="arm64-v8a">arm64-v8a</option>
                  <option value="universal">universal</option>
                </select>
              </div>
              <button type="button" class="btn-primary" disabled={otaSending} onclick={sendOtaOffer}>
                <Icon name="upload" size={15} />
                {otaSending ? "Sending offer…" : "Send Update to Phone"}
              </button>
            </div>
          </section>
        {/if}

        <section class="about">
          <p><strong>Super Send</strong> · Local-only encrypted inbox & file transfer.</p>
          <p class="muted">Zero cloud servers · Direct QUIC (BBR3) · SQLite WAL + FTS5 · Apache-2.0</p>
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
    z-index: 45;
    backdrop-filter: blur(3px);
  }

  .drawer {
    width: min(400px, 100vw);
    height: 100%;
    background: var(--bg-surface);
    border-left: 1px solid var(--border-strong);
    box-shadow: var(--shadow-lg);
    display: flex;
    flex-direction: column;
  }

  header {
    height: 60px;
    padding: 0 16px;
    border-bottom: 1px solid var(--border);
    display: flex;
    align-items: center;
    justify-content: space-between;
    flex-shrink: 0;
  }

  h2 {
    margin: 0;
    font-size: 17px;
    font-weight: 700;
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

  .content {
    flex: 1;
    overflow-y: auto;
    padding: 16px;
    display: flex;
    flex-direction: column;
    gap: 20px;
  }

  section h3 {
    margin: 0 0 8px;
    font-size: 12px;
    font-weight: 700;
    text-transform: uppercase;
    letter-spacing: 0.06em;
    color: var(--ink-muted);
  }

  .sec-head {
    display: flex;
    align-items: center;
    justify-content: space-between;
    margin-bottom: 8px;
  }
  .sec-head h3 {
    margin: 0;
  }

  .link-btn {
    border: none;
    background: transparent;
    color: var(--accent);
    font-size: 12px;
    font-weight: 700;
    padding: 0;
  }

  .theme-toggle {
    display: grid;
    grid-template-columns: 1fr 1fr;
    gap: 4px;
    padding: 3px;
    background: var(--bg-canvas);
    border: 1px solid var(--border);
    border-radius: var(--radius-sm);
  }

  .theme-toggle button {
    display: inline-flex;
    align-items: center;
    justify-content: center;
    gap: 6px;
    padding: 8px;
    border: 1px solid transparent;
    border-radius: 7px;
    background: transparent;
    color: var(--ink-muted);
    font-weight: 600;
    font-size: 13px;
  }
  .theme-toggle button.active {
    background: var(--accent-soft);
    color: var(--accent);
    border: 1px solid var(--accent-border);
  }

  .field-row,
  .addr-row {
    display: flex;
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

  .kv {
    margin: 10px 0 0;
    padding: 10px;
    border-radius: var(--radius-sm);
    background: var(--bg-canvas);
    border: 1px solid var(--border);
    display: flex;
    flex-direction: column;
    gap: 6px;
    font-size: 12.5px;
  }
  .kv div {
    display: flex;
    justify-content: space-between;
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

  .peer-list {
    display: flex;
    flex-direction: column;
    gap: 8px;
  }

  .peer-card {
    padding: 10px;
    border-radius: var(--radius-sm);
    background: var(--bg-canvas);
    border: 1px solid var(--border);
    display: flex;
    flex-direction: column;
    gap: 8px;
  }

  .peer-top {
    display: flex;
    justify-content: space-between;
    align-items: center;
    gap: 8px;
  }
  .peer-top strong {
    display: block;
    font-size: 13.5px;
  }
  .sub {
    font-size: 11.5px;
    color: var(--ink-muted);
  }

  .confirm-row {
    display: flex;
    gap: 4px;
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
    font-size: 12.5px;
    font-weight: 600;
    padding: 7px 11px;
    flex-shrink: 0;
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
  .danger-btn {
    border: none;
    background: var(--status-error);
    color: #ffffff;
  }
  .ghost-btn {
    border: 1px solid var(--border);
    background: transparent;
    color: var(--ink-secondary);
  }
  .danger-text {
    color: var(--status-error);
  }

  .ota-form {
    display: flex;
    flex-direction: column;
    gap: 8px;
    margin-top: 8px;
  }

  .grid-3 {
    display: grid;
    grid-template-columns: 1fr 1fr 1.1fr;
    gap: 6px;
  }

  .muted {
    margin: 0;
    font-size: 12px;
    color: var(--ink-muted);
  }

  .about {
    margin-top: auto;
    padding-top: 12px;
    border-top: 1px solid var(--border);
    font-size: 12px;
  }
  .about p {
    margin: 0 0 4px;
  }

  @media (max-width: 759px) {
    .drawer {
      width: 100%;
      border-left: none;
    }
  }
</style>
