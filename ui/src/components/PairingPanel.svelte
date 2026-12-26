<script lang="ts">
  import { untrack } from "svelte";
  import { renderSVG } from "uqr";
  import Icon from "./Icon.svelte";
  import { store } from "../lib/store.svelte";
  import { api } from "../lib/api";

  let {
    active = false,
    onPairedDone,
    onNativeScanChange,
  }: {
    active?: boolean;
    onPairedDone?: () => void;
    onNativeScanChange?: (scanning: boolean) => void;
  } = $props();

  let tab = $state<"show" | "enter">("show");
  let ticket = $state("");
  let qrSvg = $state("");
  let ticketCreatedAt = $state(0);
  let ticketConsumed = $state(false);
  let loadingTicket = $state(false);
  let lastSeenSasAt = $state(0);
  let lastSeenInvalidatedAt = $state(0);
  const TICKET_FRESH_MS = 9 * 60 * 1000;

  let pasteInput = $state("");
  let pairing = $state(false);
  let errorMsg = $state<string | null>(null);
  let shakeKey = $state(0);
  let pairedSas = $state<{ name: string; sas: string } | null>(null);
  let permDenied = $state(false);
  let nativeScanning = $state(false);
  let webScanning = $state(false);
  let videoEl = $state<HTMLVideoElement | null>(null);
  let canvasEl = $state<HTMLCanvasElement | null>(null);
  let mediaStream: MediaStream | null = null;
  let scanRaf: number | null = null;

  function setNativeScanning(val: boolean) {
    nativeScanning = val;
    onNativeScanChange?.(val);
    if (val) {
      document.documentElement.classList.add("qr-scan-active");
    } else {
      document.documentElement.classList.remove("qr-scan-active");
    }
  }

  $effect(() => {
    const isActive = active;
    if (isActive) {
      untrack(() => {
        const isExpired = ticketCreatedAt > 0 && Date.now() - ticketCreatedAt > TICKET_FRESH_MS;
        if ((!ticket || ticketConsumed || isExpired) && !loadingTicket) {
          void generateTicket();
        }
      });
    } else {
      untrack(() => {
        errorMsg = null;
        pairedSas = null;
        stopWebScanner();
        if (nativeScanning) {
          void cancelNativeScan();
        }
      });
    }
    return () => {
      untrack(() => {
        stopWebScanner();
        if (nativeScanning) {
          void cancelNativeScan();
        }
      });
    };
  });

  $effect(() => {
    const latest = store.lastPairedSas;
    if (latest && latest.at > lastSeenSasAt) {
      untrack(() => {
        lastSeenSasAt = latest.at;
        ticket = "";
        qrSvg = "";
        ticketConsumed = true;
        if (active) {
          pairedSas = { name: latest.name, sas: latest.sas };
        }
      });
    }
  });

  $effect(() => {
    const inv = store.pairingTicketInvalidatedAt;
    if (inv > lastSeenInvalidatedAt) {
      untrack(() => {
        lastSeenInvalidatedAt = inv;
        ticket = "";
        qrSvg = "";
        ticketConsumed = true;
        if (active && !pairedSas && tab === "show" && !loadingTicket) {
          void generateTicket();
        }
      });
    }
  });

  async function generateTicket() {
    loadingTicket = true;
    errorMsg = null;
    try {
      const encoded = await api.getPairingTicket();
      ticket = encoded;
      ticketCreatedAt = Date.now();
      ticketConsumed = false;
      qrSvg = renderSVG(encoded, {
        ecc: "L",
        border: 2,
        pixelSize: 6,
      });
    } catch (e) {
      errorMsg = `Could not create ticket: ${String(e)}`;
    } finally {
      loadingTicket = false;
    }
  }

  async function copyTicket() {
    if (!ticket) return;
    await api.copyText(ticket);
    store.toast("Pairing ticket copied", "success", 2000);
  }

  async function pasteFromClipboard() {
    const val = await api.pasteText();
    if (val) pasteInput = val.trim();
  }

  async function submitPair(rawTicket: string) {
    const clean = rawTicket.trim();
    if (!clean) {
      errorMsg = "Paste a pairing ticket first.";
      shakeKey += 1;
      return;
    }
    pairing = true;
    errorMsg = null;
    try {
      const res = await api.pairWithTicket(clean);
      pairedSas = { name: res.peer.display_name, sas: res.sas };
      pasteInput = "";
      await store.refreshPeers();
      await store.selectPeer(res.peer.node_id);
      store.toast(`Paired with ${res.peer.display_name}`, "success");
    } catch (e) {
      errorMsg = String(e);
      shakeKey += 1;
    } finally {
      pairing = false;
    }
  }

  export async function cancelNativeScan() {
    try {
      const mod = await import("@tauri-apps/plugin-barcode-scanner");
      await mod.cancel();
    } catch {
      // ignore
    } finally {
      setNativeScanning(false);
    }
  }

  export function stopWebScanner() {
    if (scanRaf !== null) {
      cancelAnimationFrame(scanRaf);
      scanRaf = null;
    }
    if (mediaStream) {
      mediaStream.getTracks().forEach((t) => t.stop());
      mediaStream = null;
    }
    webScanning = false;
  }

  async function startOfflineWebScanner(preserveNotice = false) {
    if (!preserveNotice) errorMsg = null;
    if (!navigator.mediaDevices?.getUserMedia) {
      errorMsg = "Camera unavailable in this view. Paste the ticket instead.";
      return;
    }
    try {
      const jsQR = (await import("jsqr")).default;
      mediaStream = await navigator.mediaDevices.getUserMedia({
        video: { facingMode: { ideal: "environment" } },
        audio: false,
      });
      webScanning = true;
      await new Promise((r) => requestAnimationFrame(() => r(null)));
      if (!videoEl || !canvasEl) {
        stopWebScanner();
        return;
      }
      videoEl.srcObject = mediaStream;
      await videoEl.play();
      const ctx = canvasEl.getContext("2d", { willReadFrequently: true });
      const tick = () => {
        if (!webScanning || !videoEl || !canvasEl || !ctx) return;
        if (videoEl.readyState >= videoEl.HAVE_ENOUGH_DATA) {
          canvasEl.width = videoEl.videoWidth;
          canvasEl.height = videoEl.videoHeight;
          ctx.drawImage(videoEl, 0, 0, canvasEl.width, canvasEl.height);
          const img = ctx.getImageData(0, 0, canvasEl.width, canvasEl.height);
          const decoded = jsQR(img.data, img.width, img.height);
          if (decoded?.data) {
            stopWebScanner();
            void submitPair(decoded.data);
            return;
          }
        }
        scanRaf = requestAnimationFrame(tick);
      };
      scanRaf = requestAnimationFrame(tick);
    } catch (e) {
      stopWebScanner();
      errorMsg = `Offline camera scanner unavailable: ${String(e)}. Use Paste Ticket instead.`;
    }
  }

  async function openCameraSettings() {
    try {
      const mod = await import("@tauri-apps/plugin-barcode-scanner");
      await mod.openAppSettings();
    } catch (e) {
      errorMsg = `Could not open app settings: ${String(e)}`;
    }
  }

  async function scanQr() {
    errorMsg = null;
    permDenied = false;
    try {
      const mod = await import("@tauri-apps/plugin-barcode-scanner");
      const perm = await mod.checkPermissions();
      if (perm !== "granted") {
        const req = await mod.requestPermissions();
        if (req !== "granted") {
          permDenied = true;
          errorMsg = "Camera permission is needed to scan QR codes.";
          return;
        }
      }
      setNativeScanning(true);
      const result = await mod.scan({ windowed: true, formats: [mod.Format.QRCode] });
      if (result?.content) {
        await submitPair(result.content);
      }
    } catch (e) {
      const msg = String(e);
      if (!msg.toLowerCase().includes("cancel")) {
        errorMsg = `Native scanner failed (${msg}). Starting offline scanner…`;
        setNativeScanning(false);
        await startOfflineWebScanner(true);
        return;
      }
    } finally {
      setNativeScanning(false);
    }
  }
</script>

{#if nativeScanning}
  <div class="native-scan-overlay" role="dialog" aria-modal="true" aria-label="Scanning QR Code">
    <div class="scan-reticle" aria-hidden="true"></div>
    <div class="scan-footer">
      <p>Point your camera at the QR code on the other device</p>
      <button type="button" class="btn-secondary" onclick={cancelNativeScan}>
        Cancel Scan
      </button>
    </div>
  </div>
{:else}
  <div class="mode-tabs" role="tablist">
    <button
      type="button"
      role="tab"
      aria-selected={tab === "show"}
      class:active={tab === "show"}
      onclick={() => (tab = "show")}
    >
      Show QR / Ticket
    </button>
    <button
      type="button"
      role="tab"
      aria-selected={tab === "enter"}
      class:active={tab === "enter"}
      onclick={() => (tab = "enter")}
    >
      Scan / Paste Ticket
    </button>
  </div>

  {#if pairedSas}
    <div class="sas-card anim-bubble">
      <div class="sas-icon"><Icon name="shield" size={22} /></div>
      <strong>Paired with {pairedSas.name}</strong>
      <p>Verify this 6-digit code matches on both screens:</p>
      <div class="sas-code tabular">{pairedSas.sas}</div>
      <button type="button" class="btn-primary" onclick={() => onPairedDone?.()}>Done</button>
    </div>
  {:else if tab === "show"}
    <div class="qr-panel">
      <div class="qr-box">
        {#if loadingTicket}
          <span class="anim-pulse">Generating ticket…</span>
        {:else if qrSvg}
          {@html qrSvg}
        {:else}
          <span>No ticket yet</span>
        {/if}
      </div>

      <p class="addr-hint tabular">
        {#if store.device?.local_addrs?.length}
          Local address: <strong>{store.device.local_addrs[0]}</strong>
        {:else}
          Connect both devices to the same Wi-Fi or hotspot
        {/if}
      </p>

      <div class="btn-row">
        <button type="button" class="btn-secondary" onclick={copyTicket} disabled={!ticket}>
          <Icon name="copy" size={15} />
          Copy Ticket
        </button>
        <button type="button" class="btn-secondary" onclick={generateTicket} disabled={loadingTicket}>
          <Icon name="refresh" size={15} />
          New Ticket
        </button>
      </div>
    </div>
  {:else}
    <div class="enter-panel">
      {#if webScanning}
        <div class="web-scan-box">
          <video bind:this={videoEl} playsinline muted></video>
          <canvas bind:this={canvasEl} class="hidden-canvas"></canvas>
          <button type="button" class="btn-secondary" onclick={stopWebScanner}>
            Cancel Offline Scan
          </button>
        </div>
      {:else if store.isAndroid}
        <button type="button" class="btn-primary scan-btn" onclick={scanQr}>
          <Icon name="camera" size={17} />
          Scan QR Code
        </button>
        <button type="button" class="btn-secondary" onclick={() => startOfflineWebScanner()}>
          Use Offline Camera Scanner
        </button>
        {#if permDenied}
          <button type="button" class="btn-secondary" onclick={openCameraSettings}>
            Open App Settings (Camera)
          </button>
        {/if}
        <div class="or-line"><span>or paste ticket</span></div>
      {/if}

      <textarea
        bind:value={pasteInput}
        rows="4"
        placeholder="localinbox://pair/…"
        aria-label="Pairing ticket input"
      ></textarea>

      <div class="btn-row">
        <button type="button" class="btn-secondary" onclick={pasteFromClipboard}>
          Paste Clipboard
        </button>
        <button
          type="button"
          class="btn-primary"
          disabled={pairing}
          onclick={() => submitPair(pasteInput)}
        >
          {pairing ? "Pairing…" : "Pair Now"}
        </button>
      </div>
    </div>
  {/if}

  {#if errorMsg}
    {#key shakeKey}
      <div class="error-box anim-shake" role="alert">
        <Icon name="alert" size={15} />
        <span>{errorMsg}</span>
      </div>
    {/key}
  {/if}
{/if}

<style>
  :global(html.qr-scan-active),
  :global(html.qr-scan-active body),
  :global(html.qr-scan-active #app),
  :global(html.qr-scan-active .shell),
  :global(html.qr-scan-active .pane-list),
  :global(html.qr-scan-active .pane-chat),
  :global(html.qr-scan-active .sidebar) {
    background: transparent !important;
  }
  :global(html.qr-scan-active .shell) {
    visibility: hidden !important;
  }
  :global(html.qr-scan-active .onboarding-backdrop:not(.scan-pass-through)) {
    visibility: hidden !important;
  }

  .native-scan-overlay {
    position: fixed;
    inset: 0;
    z-index: 70;
    background: transparent;
    display: flex;
    flex-direction: column;
    align-items: center;
    justify-content: space-between;
    padding: 48px 20px 32px;
    visibility: visible !important;
  }

  .scan-reticle {
    width: 240px;
    height: 240px;
    margin-top: 8vh;
    border: 3px solid #f7f4ec;
    border-radius: 18px;
    box-shadow: 0 0 0 9999px rgba(0, 0, 0, 0.35);
    pointer-events: none;
  }

  .scan-footer {
    display: flex;
    flex-direction: column;
    align-items: center;
    gap: 10px;
    background: rgba(18, 18, 22, 0.88);
    color: #f7f4ec;
    padding: 12px 16px;
    border-radius: var(--radius-md);
    width: 100%;
    max-width: 340px;
    text-align: center;
  }

  .scan-footer p {
    margin: 0;
    font-size: 13px;
  }

  .web-scan-box {
    display: flex;
    flex-direction: column;
    gap: 8px;
  }

  .web-scan-box video {
    width: 100%;
    max-height: 280px;
    border-radius: var(--radius-sm);
    background: #000;
    object-fit: cover;
  }

  .hidden-canvas {
    display: none;
  }

  .mode-tabs {
    display: grid;
    grid-template-columns: 1fr 1fr;
    background: var(--bg-canvas);
    border: 1px solid var(--border);
    border-radius: var(--radius-sm);
    padding: 3px;
    gap: 3px;
  }

  .mode-tabs button {
    border: none;
    background: transparent;
    padding: 7px 10px;
    border-radius: 7px;
    font-size: 12.5px;
    font-weight: 600;
    color: var(--ink-muted);
  }
  .mode-tabs button.active {
    background: var(--bg-surface);
    color: var(--ink);
    box-shadow: var(--shadow-sm);
  }

  .qr-panel {
    display: flex;
    flex-direction: column;
    align-items: center;
    gap: 12px;
  }

  .qr-box {
    width: 220px;
    height: 220px;
    border-radius: 14px;
    background: #ffffff;
    color: #111318;
    padding: 12px;
    display: grid;
    place-items: center;
    box-shadow: var(--shadow-sm);
  }
  .qr-box :global(svg) {
    width: 100%;
    height: 100%;
    display: block;
  }

  .addr-hint {
    margin: 0;
    font-size: 12px;
    color: var(--ink-muted);
    text-align: center;
  }
  .addr-hint strong {
    color: var(--ink);
  }

  .enter-panel {
    display: flex;
    flex-direction: column;
    gap: 10px;
  }

  .scan-btn {
    width: 100%;
    justify-content: center;
    padding: 11px 14px;
  }

  .or-line {
    text-align: center;
    font-size: 11.5px;
    color: var(--ink-muted);
    position: relative;
  }

  textarea {
    width: 100%;
    border-radius: var(--radius-sm);
    border: 1px solid var(--border-strong);
    background: var(--bg-canvas);
    padding: 10px;
    font-family: var(--font-mono);
    font-size: 12px;
    resize: vertical;
    color: var(--ink);
  }

  .btn-row {
    display: flex;
    gap: 8px;
    width: 100%;
  }

  .btn-primary,
  .btn-secondary {
    flex: 1;
    display: inline-flex;
    align-items: center;
    justify-content: center;
    gap: 6px;
    padding: 9px 12px;
    border-radius: var(--radius-sm);
    font-size: 13px;
    font-weight: 600;
  }

  .btn-primary {
    border: none;
    background: var(--accent);
    color: var(--accent-ink);
  }
  .btn-primary:hover:not(:disabled) {
    background: var(--accent-strong);
  }

  .btn-secondary {
    border: 1px solid var(--border-strong);
    background: var(--bg-elevated);
    color: var(--ink);
  }
  .btn-secondary:hover:not(:disabled) {
    background: var(--bg-hover);
  }

  .sas-card {
    text-align: center;
    padding: 18px 14px;
    border-radius: var(--radius-md);
    background: var(--accent-soft);
    border: 1px solid var(--accent-border);
    display: flex;
    flex-direction: column;
    align-items: center;
    gap: 8px;
  }
  .sas-icon {
    color: var(--accent);
  }
  .sas-card p {
    margin: 0;
    font-size: 12.5px;
    color: var(--ink-secondary);
  }
  .sas-code {
    font-family: var(--font-mono);
    font-size: 28px;
    font-weight: 700;
    letter-spacing: 0.14em;
    margin: 6px 0 10px;
    color: var(--ink);
  }

  .error-box {
    display: flex;
    align-items: flex-start;
    gap: 8px;
    padding: 9px 11px;
    border-radius: var(--radius-sm);
    background: var(--status-error-bg);
    color: var(--status-error);
    font-size: 12.5px;
  }
</style>
