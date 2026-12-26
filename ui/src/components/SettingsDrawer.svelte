<script lang="ts">
  import Icon from "./Icon.svelte";
  import OtaSender from "./OtaSender.svelte";
  import { store } from "../lib/store.svelte";
  import { api } from "../lib/api";
  import { formatBytes, platformLabel, shortNodeId } from "../lib/format";
  import { isPreviewMode } from "../lib/mockApi";

  let nameDraft = $state("");
  let savingName = $state(false);
  let pickingFolder = $state(false);
  let tempCacheBytes = $state(0);
  let clearingCache = $state(false);
  let reclaimingSpace = $state(false);
  let bgListenEnabled = $state(false);
  let togglingBgListen = $state(false);
  let togglingChargingSync = $state(false);
  let autostartEnabled = $state(false);
  let togglingAutostart = $state(false);
  let exportingChats = $state(false);
  let importingChats = $state(false);

  $effect(() => {
    if (store.settingsOpen) {
      nameDraft = store.device?.display_name ?? "";
      void store.refreshStorageSettings();
      if (store.isAndroid) {
        void api.getTempCacheSize().then((b) => (tempCacheBytes = b)).catch(() => {});
        void api.getAndroidBackgroundListen().then((on) => (bgListenEnabled = on)).catch(() => {});
        void store.refreshBatteryStatus();
      } else if (!isPreviewMode()) {
        void import("@tauri-apps/plugin-autostart")
          .then((m) => m.isEnabled())
          .then((on) => (autostartEnabled = on))
          .catch(() => {});
      }
    }
  });

  async function chooseSaveFolder() {
    pickingFolder = true;
    try {
      if (store.isAndroid) {
        store.storageSettings = await api.pickAndroidSaveDir();
        if (store.storageSettings.is_custom) {
          store.toast(`Saving new files to ${store.storageSettings.android_tree_label ?? "chosen folder"}`, "success", 2500);
        }
      } else {
        const picked = await api.pickFolder();
        if (picked) {
          store.storageSettings = await api.setDownloadDir(picked);
          store.toast("Save folder updated", "success", 2200);
        }
      }
    } catch (e) {
      store.toast(`Folder error: ${String(e)}`, "error", 4000);
    } finally {
      pickingFolder = false;
    }
  }

  async function resetSaveFolder() {
    try {
      store.storageSettings = await api.resetDownloadDir();
      store.toast("Save folder reset to default", "success", 2200);
    } catch (e) {
      store.toast(`Reset failed: ${String(e)}`, "error");
    }
  }

  async function openSaveFolder() {
    try {
      await api.openDownloadDir();
    } catch (e) {
      store.toast(`Could not open folder: ${String(e)}`, "error");
    }
  }

  async function changeAutoAccept(policy: "off" | "10mb" | "50mb" | "always") {
    try {
      store.autoAcceptPolicy = await api.setAutoAcceptPolicy(policy);
      store.toast("Download preference saved", "success", 2000);
    } catch (e) {
      store.toast(`Could not save preference: ${String(e)}`, "error");
    }
  }

  async function toggleChargingSync(next: boolean) {
    togglingChargingSync = true;
    try {
      store.chargingSync = await api.setChargingSync(next);
      store.toast(
        store.chargingSync
          ? "Will sync on Wi-Fi while charging"
          : "Charging sync turned off",
        "success",
        2400,
      );
    } catch (e) {
      store.toast(`Could not update charging sync: ${String(e)}`, "error");
    } finally {
      togglingChargingSync = false;
    }
  }

  async function clearCache() {
    clearingCache = true;
    try {
      let freed = await api.clearPreviewCache().catch(() => 0);
      if (store.isAndroid) {
        freed += await api.clearTempCache().catch(() => 0);
        tempCacheBytes = await api.getTempCacheSize().catch(() => 0);
      }
      store.storageStats = await api.getStorageStats().catch(() => store.storageStats);
      store.toast(`Cleared ${formatBytes(freed)} of temp files`, "success", 2500);
    } catch (e) {
      store.toast(`Clear failed: ${String(e)}`, "error");
    } finally {
      clearingCache = false;
    }
  }

  async function reclaimSpaceNow() {
    reclaimingSpace = true;
    try {
      const res = await api.reclaimSpace();
      store.storageStats = res.after;
      if (store.isAndroid) {
        tempCacheBytes = await api.getTempCacheSize().catch(() => tempCacheBytes);
      }
      store.toast(
        res.reclaimed_bytes > 0
          ? `Reclaimed ${formatBytes(res.reclaimed_bytes)}`
          : "Storage is already tidy",
        "success",
        2400,
      );
    } catch (e) {
      store.toast(`Cleanup failed: ${String(e)}`, "error");
    } finally {
      reclaimingSpace = false;
    }
  }

  async function toggleDesktopPref(
    key: "minimize_to_tray" | "desktop_notifications" | "hide_notification_text",
    value: boolean,
  ) {
    const nextTray = key === "minimize_to_tray" ? value : store.desktopPrefs.minimize_to_tray;
    const nextNotif = key === "desktop_notifications" ? value : store.desktopPrefs.desktop_notifications;
    const nextHide = key === "hide_notification_text" ? value : store.desktopPrefs.hide_notification_text;
    try {
      store.desktopPrefs = await api.setDesktopPrefs(nextTray, nextNotif, nextHide);
    } catch (e) {
      store.toast(`Could not save preference: ${String(e)}`, "error");
    }
  }

  async function toggleAutostart(next: boolean) {
    if (isPreviewMode()) {
      autostartEnabled = next;
      return;
    }
    togglingAutostart = true;
    try {
      const mod = await import("@tauri-apps/plugin-autostart");
      if (next) {
        await mod.enable();
      } else {
        await mod.disable();
      }
      autostartEnabled = await mod.isEnabled();
      store.toast(autostartEnabled ? "Will start automatically on sign-in" : "Autostart turned off", "success", 2200);
    } catch (e) {
      store.toast(`Autostart error: ${String(e)}`, "error");
    } finally {
      togglingAutostart = false;
    }
  }

  async function openBattery() {
    try {
      await api.openBatterySettings();
    } catch (e) {
      store.toast(`Could not open battery settings: ${String(e)}`, "error");
    }
  }

  async function toggleBgListen(next: boolean) {
    togglingBgListen = true;
    try {
      bgListenEnabled = await api.setAndroidBackgroundListen(next);
      store.toast(
        bgListenEnabled
          ? "Background listening enabled on local Wi-Fi"
          : "Background listening turned off",
        "success",
        2400,
      );
    } catch (e) {
      store.toast(`Could not update background mode: ${String(e)}`, "error");
    } finally {
      togglingBgListen = false;
    }
  }

  async function exportChats() {
    exportingChats = true;
    try {
      let destPath: string | null = null;
      if (!store.isAndroid) {
        destPath = await api.pickExportJsonPath();
        if (!destPath) return;
      }
      const res = await api.exportChatHistory(destPath);
      if (res.saved) {
        store.toast(`Exported ${res.count} messages to JSON`, "success", 2800);
      }
    } catch (e) {
      store.toast(`Export failed: ${String(e)}`, "error", 4000);
    } finally {
      exportingChats = false;
    }
  }

  async function importChats() {
    importingChats = true;
    try {
      const srcPath = await api.pickImportJsonPath();
      if (!srcPath) return;
      const res = await api.importChatHistory(srcPath);
      await store.refreshPeers();
      await store.loadMessages("replace");
      void store.refreshSummaries();
      store.toast(`Imported ${res.imported_count} new messages`, "success", 2800);
    } catch (e) {
      store.toast(`Import failed: ${String(e)}`, "error", 4000);
    } finally {
      importingChats = false;
    }
  }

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

        <!-- Save Location -->
        <section>
          <h3>Save Location</h3>
          <div class="storage-card">
            <div class="storage-path tabular">
              {#if store.isAndroid}
                {store.storageSettings?.android_tree_label ?? "App Downloads (default)"}
              {:else}
                {store.storageSettings?.download_dir ?? "Default Downloads/SuperSend"}
              {/if}
            </div>
            <div class="btn-wrap">
              <button type="button" class="btn-secondary" disabled={pickingFolder} onclick={chooseSaveFolder}>
                <Icon name="folder" size={14} />
                {pickingFolder ? "Opening…" : store.isAndroid ? "Choose Folder" : "Change Folder"}
              </button>
              {#if !store.isAndroid}
                <button type="button" class="btn-secondary" onclick={openSaveFolder}>
                  Open Folder
                </button>
              {/if}
              {#if store.storageSettings?.is_custom}
                <button type="button" class="btn-secondary" onclick={resetSaveFolder}>
                  Reset to Default
                </button>
              {/if}
            </div>
            <p class="muted">Changing folders only applies to new received files. Existing files stay where they are.</p>
            {#if store.storageSettings?.is_cross_drive && !store.isAndroid}
              <p class="warn-note">Cross-drive Windows save: files are saved here and a copy is kept inside app data.</p>
            {/if}
            <div class="policy-row">
              <label for="auto-download-select">Auto-download incoming files</label>
              <select
                id="auto-download-select"
                value={store.autoAcceptPolicy}
                onchange={(e) => void changeAutoAccept(e.currentTarget.value as "off" | "10mb" | "50mb" | "always")}
              >
                <option value="off">Off — ask me (recommended)</option>
                <option value="10mb">Under 10 MB</option>
                <option value="50mb">Under 50 MB</option>
                <option value="always">Always</option>
              </select>
            </div>
            <p class="muted tabular">
              App data store: {formatBytes(store.storageStats.blobs_bytes)} · Temp previews: {formatBytes(store.storageStats.preview_cache_bytes)} (auto-cleaned after 24h){#if store.isAndroid} · Staging/updates: {formatBytes(tempCacheBytes)}{/if}
            </p>
            <div class="field-row">
              {#if !store.isAndroid}
                <button type="button" class="btn-secondary" disabled={clearingCache} onclick={clearCache}>
                  {clearingCache ? "Clearing…" : `Clear Previews (${formatBytes(store.storageStats.preview_cache_bytes)})`}
                </button>
              {/if}
              <button type="button" class="btn-secondary" disabled={reclaimingSpace} onclick={() => void reclaimSpaceNow()}>
                {reclaimingSpace ? "Cleaning…" : "Reclaim Space"}
              </button>
            </div>
          </div>
        </section>

        <!-- Background & Notifications -->
        <section>
          <h3>{store.isAndroid ? "Battery & Background" : "Background & Notifications"}</h3>
          {#if store.isAndroid}
            <div class="stack-col">
              {#if store.batteryStatus}
                <div class="batt-status tabular">
                  <span>Battery Saver: <strong>{store.batteryStatus.powerSaveMode ? "ON" : "OFF"}</strong></span>
                  <span>· App: <strong>{store.batteryStatus.ignoringOptimizations ? "Unrestricted" : "Restricted"}</strong></span>
                </div>
              {/if}
              <p class="muted">
                <strong>Battery Safe (default):</strong> 0% background drain — queued messages arrive instantly when you open Super Send.
              </p>
              <label class="toggle-row">
                <span>Sync while charging on Wi-Fi (battery safe)</span>
                <input
                  type="checkbox"
                  checked={store.chargingSync}
                  disabled={togglingChargingSync}
                  onchange={(e) => void toggleChargingSync(e.currentTarget.checked)}
                />
              </label>
              <label class="toggle-row">
                <span>Stay connected in background (uses more battery)</span>
                <input
                  type="checkbox"
                  checked={bgListenEnabled}
                  disabled={togglingBgListen}
                  onchange={(e) => void toggleBgListen(e.currentTarget.checked)}
                />
              </label>
              <label class="toggle-row">
                <span>Hide message text in notifications</span>
                <input
                  type="checkbox"
                  checked={store.desktopPrefs.hide_notification_text}
                  onchange={(e) => void toggleDesktopPref("hide_notification_text", e.currentTarget.checked)}
                />
              </label>
              <button type="button" class="btn-secondary full-btn" onclick={openBattery}>
                <Icon name="shield" size={14} />
                Allow Unrestricted Battery
              </button>
              <button type="button" class="btn-secondary full-btn" disabled={clearingCache} onclick={clearCache}>
                {clearingCache
                  ? "Clearing…"
                  : `Clear Temp Cache (${formatBytes(store.storageStats.preview_cache_bytes + tempCacheBytes)})`}
              </button>
            </div>
          {:else}
            <div class="toggle-list">
              <label class="toggle-row">
                <span>Keep running in system tray when closed</span>
                <input
                  type="checkbox"
                  checked={store.desktopPrefs.minimize_to_tray}
                  onchange={(e) => void toggleDesktopPref("minimize_to_tray", e.currentTarget.checked)}
                />
              </label>
              <label class="toggle-row">
                <span>Desktop notifications when unfocused</span>
                <input
                  type="checkbox"
                  checked={store.desktopPrefs.desktop_notifications}
                  onchange={(e) => void toggleDesktopPref("desktop_notifications", e.currentTarget.checked)}
                />
              </label>
              <label class="toggle-row">
                <span>Hide message text in notifications</span>
                <input
                  type="checkbox"
                  checked={store.desktopPrefs.hide_notification_text}
                  onchange={(e) => void toggleDesktopPref("hide_notification_text", e.currentTarget.checked)}
                />
              </label>
              <label class="toggle-row">
                <span>Start with system (minimized)</span>
                <input
                  type="checkbox"
                  checked={autostartEnabled}
                  disabled={togglingAutostart}
                  onchange={(e) => void toggleAutostart(e.currentTarget.checked)}
                />
              </label>
            </div>
          {/if}
        </section>

        <!-- Backup & Export -->
        <section>
          <h3>Backup</h3>
          <div class="stack-col">
            <button type="button" class="btn-secondary full-btn" disabled={exportingChats} onclick={exportChats}>
              <Icon name="download" size={14} />
              {exportingChats ? "Exporting…" : "Export Chat History (.json)"}
            </button>
            {#if !store.isAndroid}
              <button type="button" class="btn-secondary full-btn" disabled={importingChats} onclick={importChats}>
                <Icon name="upload" size={14} />
                {importingChats ? "Importing…" : "Import Chat History (.json)"}
              </button>
            {/if}
          </div>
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
                <button
                  type="button"
                  class="peer-card peer-link"
                  onclick={() => store.openPeerProfile(peer.node_id)}
                >
                  <div class="peer-top">
                    <div>
                      <strong>{peer.display_name}</strong>
                      <span class="sub">{platformLabel(peer.device_kind)} · tap to view profile</span>
                    </div>
                    <span class="sub">›</span>
                  </div>
                </button>
              {/each}
            </div>
          {/if}
        </section>

        <!-- Desktop -> Phone Local OTA Update Sender -->
        {#if !store.isAndroid && store.peers.length > 0}
          <section>
            <h3>Send Phone App Update (Local Wi-Fi)</h3>
            <OtaSender />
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

  .field-row {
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

  .peer-link {
    width: 100%;
    text-align: left;
    transition: background var(--t-fast) ease, transform 110ms ease;
  }
  .peer-link:hover {
    background: var(--bg-hover);
    transform: translate(-1px, -1px);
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

  .btn-primary,
  .btn-secondary {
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

  .storage-card {
    padding: 10px;
    border-radius: var(--radius-sm);
    background: var(--bg-canvas);
    border: 1px solid var(--border);
    display: flex;
    flex-direction: column;
    gap: 8px;
  }

  .storage-path {
    font-size: 12px;
    font-weight: 600;
    word-break: break-all;
  }

  .btn-wrap {
    display: flex;
    flex-wrap: wrap;
    gap: 6px;
  }

  .policy-row {
    display: flex;
    flex-direction: column;
    gap: 4px;
    padding-top: 4px;
    border-top: 1px solid var(--border);
  }

  .policy-row label {
    font-size: 12px;
    font-weight: 600;
    color: var(--ink-secondary);
  }

  .batt-status {
    padding: 8px 10px;
    border-radius: var(--radius-sm);
    background: var(--bg-canvas);
    border: 1px solid var(--border);
    font-size: 12px;
    display: flex;
    flex-wrap: wrap;
    gap: 6px;
  }

  .warn-note {
    margin: 0;
    font-size: 11.5px;
    color: var(--accent);
  }

  .stack-col {
    display: flex;
    flex-direction: column;
    gap: 8px;
  }

  .full-btn {
    width: 100%;
  }

  .toggle-list {
    display: flex;
    flex-direction: column;
    gap: 6px;
  }

  .toggle-row {
    display: flex;
    align-items: center;
    justify-content: space-between;
    gap: 10px;
    padding: 8px 10px;
    border-radius: var(--radius-sm);
    background: var(--bg-canvas);
    border: 1px solid var(--border);
    font-size: 12.5px;
    cursor: pointer;
  }

  .toggle-row input[type="checkbox"] {
    flex: 0 0 auto;
    width: 16px;
    height: 16px;
    accent-color: var(--accent);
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
