import { api } from "./api";
import type {
  AppVersionInfo,
  AttachmentRecord,
  AutoAcceptPolicy,
  BatteryStatus,
  DesktopPrefs,
  DeviceInfo,
  FilterTab,
  InboxEvent,
  MessageRecord,
  PairingApprovalRequest,
  PeerChatSummary,
  PeerRecord,
  PendingUpdateOffer,
  SharedItem,
  StorageSettings,
  StorageStats,
  ThemeMode,
  ToastItem,
  TransferProgressState,
} from "./types";

const THEME_KEY = "supersend.theme";
const SIDEBAR_KEY = "supersend.sidebar_collapsed";

function loadInitialTheme(): ThemeMode {
  try {
    const saved = localStorage.getItem(THEME_KEY);
    if (saved === "light" || saved === "dark") return saved;
  } catch {
    // ignore storage failures
  }
  return "dark";
}

function loadInitialCollapsed(): boolean {
  try {
    return localStorage.getItem(SIDEBAR_KEY) === "1";
  } catch {
    return false;
  }
}

function safeDecodeFilename(raw: string): string {
  try {
    return decodeURIComponent(raw);
  } catch {
    return raw;
  }
}

class AppStore {
  ready = $state(false);
  startupError = $state<string | null>(null);

  device = $state<DeviceInfo | null>(null);
  appVersion = $state<AppVersionInfo | null>(null);
  storageSettings = $state<StorageSettings | null>(null);
  storageStats = $state<StorageStats>({ blobs_bytes: 0, preview_cache_bytes: 0 });
  autoAcceptPolicy = $state<AutoAcceptPolicy>("off");
  batteryStatus = $state<BatteryStatus | null>(null);
  chargingSync = $state(false);
  desktopPrefs = $state<DesktopPrefs>({
    minimize_to_tray: true,
    desktop_notifications: true,
  });

  peers = $state<PeerRecord[]>([]);
  summariesByPeer = $state<Record<string, PeerChatSummary>>({});
  unreadByPeer = $state<Record<string, number>>({});
  onlineMap = $state<Record<string, boolean>>({});
  repairNeededByPeer = $state<Record<string, string>>({});
  failedTransfers = $state<Record<string, string>>({});
  activePeerId = $state<string | null>(null);
  filterTab = $state<FilterTab>("all");
  searchQuery = $state("");
  searchOpen = $state(false);
  messages = $state<MessageRecord[]>([]);
  loadingMessages = $state(false);

  pendingShares = $state<SharedItem[]>([]);
  stagedFiles = $state<{ path: string; name: string; previewUrl?: string }[]>([]);
  pendingUpdate = $state<PendingUpdateOffer | null>(null);
  updateStatus = $state<string | null>(null);
  updateInstalling = $state(false);
  needsInstallPerm = $state(false);

  transfers = $state<Record<string, TransferProgressState>>({});
  replyTo = $state<MessageRecord | null>(null);

  theme = $state<ThemeMode>(loadInitialTheme());
  sidebarCollapsed = $state<boolean>(loadInitialCollapsed());
  mobileChatOpen = $state(false);

  onboardingOpen = $state(false);
  pairingOpen = $state(false);
  settingsOpen = $state(false);
  profilePeerId = $state<string | null>(null);
  pendingPairingApproval = $state<PairingApprovalRequest | null>(null);
  lastPairedSas = $state<{ node_id: string; name: string; sas: string; at: number } | null>(null);
  pairingTicketInvalidatedAt = $state(0);

  openPeerProfile(peerId: string) {
    this.settingsOpen = false;
    this.profilePeerId = peerId;
  }

  closePeerProfile() {
    this.profilePeerId = null;
  }

  toasts = $state<ToastItem[]>([]);
  private nextToastId = 1;
  private searchTimer: ReturnType<typeof setTimeout> | null = null;
  private onlineTimer: ReturnType<typeof setInterval> | null = null;
  private approvalTimer: ReturnType<typeof setTimeout> | null = null;
  private lastVisibilityRefreshAt = 0;
  private offlineBackoffByPeer: Record<string, { fails: number; nextCheckAt: number }> = {};
  private unlisteners: Array<() => void> = [];

  get isAndroid(): boolean {
    return this.device?.platform === "android";
  }

  get activePeer(): PeerRecord | null {
    if (!this.activePeerId) return null;
    return this.peers.find((p) => p.node_id === this.activePeerId) ?? null;
  }

  get activeTitle(): string {
    return this.activePeer?.display_name ?? "No Device Selected";
  }

  applyTheme(mode: ThemeMode) {
    this.theme = mode;
    document.documentElement.setAttribute("data-theme", mode);
    try {
      localStorage.setItem(THEME_KEY, mode);
    } catch {
      // ignore
    }
  }

  toggleTheme() {
    this.applyTheme(this.theme === "dark" ? "light" : "dark");
  }

  toggleSidebar() {
    this.sidebarCollapsed = !this.sidebarCollapsed;
    try {
      localStorage.setItem(SIDEBAR_KEY, this.sidebarCollapsed ? "1" : "0");
    } catch {
      // ignore
    }
  }

  toast(text: string, kind: ToastItem["kind"] = "info", durationMs = 3200) {
    const id = this.nextToastId++;
    this.toasts = [...this.toasts.slice(-3), { id, kind, text }];
    setTimeout(() => {
      this.toasts = this.toasts.filter((t) => t.id !== id);
    }, durationMs);
  }

  async init() {
    this.applyTheme(this.theme);

    const uReady = await api.onEngineReady(async () => {
      await this.hydrateAfterReady();
    });
    const uErr = await api.onEngineError((msg) => {
      this.startupError = msg;
    });
    const uEv = await api.onInboxEvent((ev) => {
      void this.handleInboxEvent(ev);
    });
    const uWarn = await api.onStorageWarning((msg) => {
      this.toast(msg, "error", 6000);
    });
    this.unlisteners.push(uReady, uErr, uEv, uWarn);

    window.addEventListener("localinbox-share", () => {
      void this.pullShares();
    });
    window.addEventListener("supersend-open-peer", (e: Event) => {
      const peerId = (e as CustomEvent<{ peerId?: string }>).detail?.peerId;
      if (peerId && this.ready) {
        void this.selectPeer(peerId);
      }
    });
    window.addEventListener("supersend-charging-sync", () => {
      if (!this.ready) return;
      void api.pokeDiscovery().catch(() => {});
      void this.refreshPeerStatuses();
    });
    window.addEventListener("supersend-update-status", (e: Event) => {
      const detail = (e as CustomEvent<{ status: string; message: string }>).detail;
      if (!detail) return;
      this.updateStatus = detail.message;
      if (detail.status === "success" || detail.status === "error" || detail.status === "aborted") {
        this.updateInstalling = false;
      }
      if (detail.status === "error") {
        this.toast(detail.message, "error", 5000);
      }
    });
    const recheckInstallPerm = () => {
      if (this.ready) {
        void api.pokeDiscovery().catch(() => {});
      }
      if (!this.needsInstallPerm || !this.pendingUpdate) return;
      void api
        .canInstallUpdates()
        .then((allowed) => {
          if (allowed) {
            this.needsInstallPerm = false;
            this.updateStatus = "Permission granted — tap Install Update.";
          }
        })
        .catch(() => {});
    };
    window.addEventListener("focus", recheckInstallPerm);
    document.addEventListener("visibilitychange", () => {
      if (document.visibilityState === "visible") {
        recheckInstallPerm();
        if (this.ready && Date.now() - this.lastVisibilityRefreshAt > 15000) {
          this.lastVisibilityRefreshAt = Date.now();
          void this.refreshPeerStatuses(true);
        }
      }
    });

    try {
      const isReady = await api.engineReady();
      if (isReady) {
        await this.hydrateAfterReady();
      }
    } catch (e) {
      this.startupError = String(e);
    }
  }

  destroy() {
    for (const u of this.unlisteners) u();
    this.unlisteners = [];
    if (this.onlineTimer) clearInterval(this.onlineTimer);
    if (this.searchTimer) clearTimeout(this.searchTimer);
    if (this.approvalTimer) clearTimeout(this.approvalTimer);
  }

  async respondPairingApproval(approved: boolean) {
    const req = this.pendingPairingApproval;
    if (!req) return;
    if (this.approvalTimer) {
      clearTimeout(this.approvalTimer);
      this.approvalTimer = null;
    }
    this.pendingPairingApproval = null;
    try {
      await api.respondPairingApproval(req.request_id, approved);
      if (!approved) {
        this.pairingTicketInvalidatedAt += 1;
        this.toast(`Rejected pairing from ${req.display_name}`, "info", 2400);
      }
    } catch (e) {
      this.toast(`Pairing response failed: ${String(e)}`, "error", 3500);
    }
  }

  private async hydrateAfterReady() {
    if (this.ready) return;
    try {
      const [
        info,
        peers,
        ver,
        updateOffer,
        storage,
        prefs,
        onboardingDone,
        skipFlag,
        drainedShares,
        autoPolicy,
        summaries,
        pendingOpenPeer,
      ] = await Promise.all([
        api.deviceInfo(),
        api.listPeers(),
        api.getAppVersion().catch(() => null),
        api.listPendingUpdate().catch(() => null),
        api.getStorageSettings().catch(() => null),
        api.getDesktopPrefs().catch(() => null),
        api.getOnboardingDone().catch(() => true),
        api.shouldSkipOnboardingFlag().catch(() => false),
        api.takePendingShares().catch((): SharedItem[] => []),
        api.getAutoAcceptPolicy().catch((): AutoAcceptPolicy => "off"),
        api.getPeerSummaries().catch((): PeerChatSummary[] => []),
        api.takePendingOpenPeer().catch(() => null),
      ]);
      this.device = info;
      this.peers = peers;
      this.appVersion = ver;
      this.autoAcceptPolicy = autoPolicy;
      if (updateOffer) this.pendingUpdate = updateOffer;
      if (storage) this.storageSettings = storage;
      if (prefs) this.desktopPrefs = prefs;
      if (summaries.length > 0) {
        const map: Record<string, PeerChatSummary> = {};
        for (const s of summaries) map[s.peer_id] = s;
        this.summariesByPeer = map;
      }
      if (drainedShares.length > 0) {
        this.pendingShares = [...this.pendingShares, ...drainedShares];
      }
      if (pendingOpenPeer && peers.some((p) => p.node_id === pendingOpenPeer)) {
        this.activePeerId = pendingOpenPeer;
        this.mobileChatOpen = true;
      } else if (!this.activePeerId && peers.length > 0) {
        this.activePeerId = peers[0].node_id;
      }

      if (peers.length > 0 && !onboardingDone) {
        void api.completeOnboarding().catch(() => {});
      } else if (
        !onboardingDone &&
        peers.length === 0 &&
        this.pendingShares.length === 0 &&
        !skipFlag
      ) {
        this.onboardingOpen = true;
      }

      this.ready = true;
      await this.loadMessages();
      await this.pullShares();
      void this.refreshPeerStatuses();

      if (this.onlineTimer) clearInterval(this.onlineTimer);
      this.onlineTimer = setInterval(() => {
        if (document.visibilityState === "hidden") return;
        void this.refreshPeerStatuses();
      }, 20000);
    } catch (e) {
      this.startupError = String(e);
    }
  }

  async refreshStorageSettings() {
    try {
      this.storageSettings = await api.getStorageSettings();
      this.storageStats = await api.getStorageStats();
    } catch {
      // ignore
    }
  }

  async refreshSummaries() {
    try {
      const list = await api.getPeerSummaries();
      const map: Record<string, PeerChatSummary> = {};
      for (const s of list) map[s.peer_id] = s;
      this.summariesByPeer = map;
    } catch {
      // ignore
    }
  }

  async refreshBatteryStatus() {
    if (!this.isAndroid) return;
    try {
      const [status, chSync] = await Promise.all([
        api.getBatteryStatus(),
        api.getChargingSync(),
      ]);
      this.batteryStatus = status;
      this.chargingSync = chSync;
    } catch {
      // ignore
    }
  }

  async finishOnboarding() {
    this.onboardingOpen = false;
    await api.completeOnboarding().catch(() => {});
  }

  async refreshDeviceInfo() {
    try {
      this.device = await api.deviceInfo();
    } catch {
      // ignore
    }
  }

  async refreshPeers() {
    try {
      this.peers = await api.listPeers();
      if (!this.activePeerId && this.peers.length > 0) {
        this.activePeerId = this.peers[0].node_id;
        await this.loadMessages();
      } else if (
        this.activePeerId &&
        !this.peers.some((p) => p.node_id === this.activePeerId)
      ) {
        this.activePeerId = this.peers[0]?.node_id ?? null;
        await this.loadMessages();
      }
      void this.refreshPeerStatuses();
    } catch (e) {
      this.toast(`Could not load devices: ${String(e)}`, "error");
    }
  }

  async refreshPeerStatuses(force = false) {
    const now = Date.now();
    const list = [...this.peers];
    await Promise.all(
      list.map(async (p) => {
        const entry = this.offlineBackoffByPeer[p.node_id];
        if (!force && entry && now < entry.nextCheckAt) {
          return;
        }
        try {
          const online = await api.isPeerOnline(p.node_id);
          this.onlineMap = { ...this.onlineMap, [p.node_id]: online };
          if (online) {
            delete this.offlineBackoffByPeer[p.node_id];
          } else {
            const fails = (entry?.fails ?? 0) + 1;
            const delayMs = Math.min(20000 * 2 ** (fails - 1), 120000);
            this.offlineBackoffByPeer[p.node_id] = { fails, nextCheckAt: now + delayMs };
          }
        } catch {
          this.onlineMap = { ...this.onlineMap, [p.node_id]: false };
          const fails = (entry?.fails ?? 0) + 1;
          const delayMs = Math.min(20000 * 2 ** (fails - 1), 120000);
          this.offlineBackoffByPeer[p.node_id] = { fails, nextCheckAt: now + delayMs };
        }
      }),
    );
  }

  async selectPeer(peerId: string | null) {
    this.activePeerId = peerId;
    this.mobileChatOpen = Boolean(peerId);
    this.replyTo = null;
    if (peerId && this.unreadByPeer[peerId]) {
      const next = { ...this.unreadByPeer };
      delete next[peerId];
      this.unreadByPeer = next;
    }
    await this.loadMessages();
    if (peerId) {
      void api.syncPeer(peerId).catch(() => {});
    }
  }

  async setTab(tab: FilterTab) {
    if (this.filterTab === tab) return;
    this.filterTab = tab;
    await this.loadMessages();
  }

  setSearch(query: string) {
    this.searchQuery = query;
    if (this.searchTimer) clearTimeout(this.searchTimer);
    this.searchTimer = setTimeout(() => {
      void this.loadMessages();
    }, 120);
  }

  async loadMessages() {
    if (!this.ready) return;
    if (!this.activePeerId) {
      this.messages = [];
      return;
    }
    this.loadingMessages = true;
    try {
      const q = this.searchQuery.trim();
      const rows = q
        ? await api.searchMessagesTab(this.activePeerId, q, this.filterTab, 250)
        : await api.listMessagesTab(this.activePeerId, this.filterTab, 250);
      this.messages = rows;
    } catch (e) {
      this.toast(`Load failed: ${String(e)}`, "error");
    } finally {
      this.loadingMessages = false;
    }
  }

  async sendText(body: string): Promise<boolean> {
    const trimmed = body.trim();
    if (!trimmed || !this.activePeerId) return false;
    try {
      const replyId = this.replyTo?.id ?? null;
      await api.sendText(this.activePeerId, trimmed, replyId);
      this.replyTo = null;
      await this.loadMessages();
      void this.refreshSummaries();
      return true;
    } catch (e) {
      this.toast(`Send failed: ${String(e)}`, "error");
      return false;
    }
  }

  stageFiles(paths: string[], previewUrls: Record<string, string> = {}) {
    if (paths.length === 0) return;
    const existing = new Set(this.stagedFiles.map((f) => f.path));
    const additions: { path: string; name: string; previewUrl?: string }[] = [];
    for (const rawPath of paths) {
      if (!rawPath || existing.has(rawPath)) continue;
      existing.add(rawPath);
      const parts = rawPath.split(/[\\/]/);
      const rawName = parts[parts.length - 1] || rawPath;
      const name = rawPath.startsWith("content://") ? "Selected file" : safeDecodeFilename(rawName);
      additions.push({ path: rawPath, name, previewUrl: previewUrls[rawPath] });
    }
    if (additions.length > 0) {
      this.stagedFiles = [...this.stagedFiles, ...additions];
    }
  }

  removeStagedFile(path: string) {
    const target = this.stagedFiles.find((f) => f.path === path);
    if (target?.previewUrl?.startsWith("blob:")) {
      URL.revokeObjectURL(target.previewUrl);
    }
    this.stagedFiles = this.stagedFiles.filter((f) => f.path !== path);
  }

  clearStagedFiles() {
    for (const item of this.stagedFiles) {
      if (item.previewUrl?.startsWith("blob:")) {
        URL.revokeObjectURL(item.previewUrl);
      }
    }
    this.stagedFiles = [];
  }

  async sendFilePaths(paths: string[], caption = "") {
    if (!this.activePeerId) {
      this.toast("Pair a device first to send files.", "error");
      this.pairingOpen = true;
      return;
    }
    for (const rawPath of paths) {
      try {
        let localPath = rawPath;
        if (this.isAndroid && rawPath.startsWith("content://")) {
          const staged = await api.stageContentUri(rawPath);
          if (!staged.path) {
            this.toast("Could not read selected file", "error");
            continue;
          }
          localPath = staged.path;
        }
        const sent = await api.sendFile(this.activePeerId, localPath, caption);
        caption = "";
        await this.loadMessages();
        void this.refreshSummaries();
        if (sent.delivery_state === "queued" && !this.onlineMap[this.activePeerId]) {
          this.toast("Queued — will send automatically when device reconnects", "info", 2800);
        }
      } catch (e) {
        this.toast(`File send failed: ${String(e)}`, "error");
      }
    }
  }

  async deleteMessage(messageId: string) {
    try {
      await api.deleteMessage(messageId);
      this.messages = this.messages.filter((m) => m.id !== messageId);
      this.toast("Message deleted", "success", 2000);
    } catch (e) {
      this.toast(`Delete failed: ${String(e)}`, "error");
    }
  }

  async downloadAttachment(peerId: string, att: AttachmentRecord) {
    const nextFailed = { ...this.failedTransfers };
    delete nextFailed[att.id];
    this.failedTransfers = nextFailed;
    try {
      this.toast(`Downloading ${att.file_name}…`, "info", 2000);
      const savedPath = await api.downloadAttachment(peerId, att);
      await this.loadMessages();
      this.toast(`Saved ${att.file_name}`, "success", 2600);
      return savedPath;
    } catch (e) {
      const msg = String(e);
      if (!msg.toLowerCase().includes("cancel")) {
        this.failedTransfers = { ...this.failedTransfers, [att.id]: msg };
        this.toast(`Download failed: ${msg}`, "error", 4500);
      }
      return null;
    }
  }

  async previewAttachment(peerId: string, att: AttachmentRecord) {
    const nextFailed = { ...this.failedTransfers };
    delete nextFailed[att.id];
    this.failedTransfers = nextFailed;
    try {
      return await api.previewAttachment(peerId, att);
    } catch (e) {
      const msg = String(e);
      if (!msg.toLowerCase().includes("cancel")) {
        this.failedTransfers = { ...this.failedTransfers, [att.id]: msg };
        this.toast(`Preview failed: ${msg}`, "error", 4000);
      }
      return null;
    }
  }

  async cancelTransfer(attachmentId: string) {
    try {
      await api.cancelTransfer(attachmentId);
    } catch {
      // ignore
    }
  }

  async pullShares() {
    try {
      const items = await api.takePendingShares();
      if (items.length > 0) {
        this.pendingShares = [...this.pendingShares, ...items];
        // Defer onboarding (without marking onboarding_done) so cold ACTION_SEND file shares aren't blocked.
        if (this.onboardingOpen) {
          this.onboardingOpen = false;
        }
      }
    } catch {
      // ignore on desktop
    }
  }

  dismissShare(index: number) {
    this.pendingShares = this.pendingShares.filter((_, i) => i !== index);
  }

  async sendSharedItem(index: number) {
    const item = this.pendingShares[index];
    if (!item) return;
    this.dismissShare(index);
    if (item.kind === "file" && item.path) {
      await this.sendFilePaths([item.path]);
    } else if (item.text) {
      await this.sendText(item.text);
    }
  }

  async sendAllShares() {
    const items = [...this.pendingShares];
    this.pendingShares = [];
    for (const item of items) {
      if (item.kind === "file" && item.path) {
        await this.sendFilePaths([item.path]);
      } else if (item.text) {
        await this.sendText(item.text);
      }
    }
  }

  async installUpdate() {
    const offer = this.pendingUpdate;
    if (!offer || this.updateInstalling) return;
    this.updateInstalling = true;
    this.needsInstallPerm = false;
    this.updateStatus = `Downloading ${offer.version_name}…`;
    try {
      const allowed = await api.canInstallUpdates();
      if (!allowed) {
        this.needsInstallPerm = true;
        this.updateInstalling = false;
        this.updateStatus = "Allow app installs once in Android Settings, then tap Install again.";
        return;
      }
      const cert = this.appVersion?.certSha256 ?? null;
      await api.installPendingUpdate(
        offer.peer_id,
        offer.blake3_hash,
        offer.version_code,
        cert,
      );
      this.updateStatus = "Confirm update in Android prompt…";
    } catch (e) {
      const msg = String(e);
      if (msg.includes("PERMISSION_REQUIRED")) {
        this.needsInstallPerm = true;
        this.updateStatus = "Allow app installs once in Android Settings, then tap Install again.";
      } else {
        this.updateStatus = `Update failed: ${msg}`;
        this.toast(`Update failed: ${msg}`, "error", 5000);
      }
      this.updateInstalling = false;
    }
  }

  async dismissUpdate() {
    this.pendingUpdate = null;
    this.updateStatus = null;
    await api.clearPendingUpdate().catch(() => {});
  }

  private async handleInboxEvent(ev: InboxEvent) {
    switch (ev.event) {
      case "pairing_approval_required": {
        if (this.approvalTimer) clearTimeout(this.approvalTimer);
        const ttlMs = Math.max(5, ev.expires_in_secs) * 1000;
        this.pendingPairingApproval = {
          request_id: ev.request_id,
          node_id: ev.node_id,
          display_name: ev.display_name,
          device_kind: ev.device_kind,
          sas: ev.sas,
          expires_at: Date.now() + ttlMs,
        };
        this.approvalTimer = setTimeout(() => {
          if (this.pendingPairingApproval?.request_id === ev.request_id) {
            this.pendingPairingApproval = null;
            this.pairingTicketInvalidatedAt += 1;
          }
          this.approvalTimer = null;
        }, ttlMs);
        break;
      }
      case "peer_paired": {
        const nextRepair = { ...this.repairNeededByPeer };
        delete nextRepair[ev.node_id];
        this.repairNeededByPeer = nextRepair;
        delete this.offlineBackoffByPeer[ev.node_id];
        if (this.pendingPairingApproval?.node_id === ev.node_id) {
          if (this.approvalTimer) {
            clearTimeout(this.approvalTimer);
            this.approvalTimer = null;
          }
          this.pendingPairingApproval = null;
        }
        if (ev.sas) {
          this.lastPairedSas = {
            node_id: ev.node_id,
            name: ev.display_name,
            sas: ev.sas,
            at: Date.now(),
          };
        }
        this.pairingTicketInvalidatedAt += 1;
        this.toast(`Paired with ${ev.display_name}`, "success");
        await this.refreshPeers();
        break;
      }
      case "peer_online":
        delete this.offlineBackoffByPeer[ev.node_id];
        this.onlineMap = { ...this.onlineMap, [ev.node_id]: true };
        break;
      case "peer_needs_repair":
        this.repairNeededByPeer = {
          ...this.repairNeededByPeer,
          [ev.peer_id]: ev.reason || "The other device forgot this pairing.",
        };
        this.onlineMap = { ...this.onlineMap, [ev.peer_id]: false };
        this.toast(`${ev.peer_name} needs re-pairing`, "error", 4500);
        break;
      case "message_received":
        delete this.offlineBackoffByPeer[ev.peer_id];
        this.onlineMap = { ...this.onlineMap, [ev.peer_id]: true };
        if (ev.peer_id === this.activePeerId) {
          await this.loadMessages();
        } else {
          this.unreadByPeer = {
            ...this.unreadByPeer,
            [ev.peer_id]: (this.unreadByPeer[ev.peer_id] ?? 0) + 1,
          };
          const p = this.peers.find((x) => x.node_id === ev.peer_id);
          this.toast(`New message from ${p?.display_name ?? "paired device"}`, "info", 2600);
        }
        void this.refreshSummaries();
        break;
      case "message_delivered":
        if (ev.peer_id === this.activePeerId) {
          this.messages = this.messages.map((m) =>
            m.id === ev.message_id ? { ...m, delivery_state: "delivered" } : m,
          );
        }
        break;
      case "transfer_progress":
        this.transfers = {
          ...this.transfers,
          [ev.attachment_id]: {
            transfer_id: ev.transfer_id,
            attachment_id: ev.attachment_id,
            direction: ev.direction,
            phase: ev.phase,
            bytes_done: ev.bytes_done,
            total_bytes: ev.total_bytes,
            speed_bps: ev.speed_bps,
          },
        };
        break;
      case "transfer_completed": {
        const next = { ...this.transfers };
        delete next[ev.attachment_id];
        this.transfers = next;
        if (ev.local_path && !ev.attachment_id.startsWith("update:")) {
          await this.loadMessages();
          this.toast(`Transfer complete (${ev.avg_mbps.toFixed(1)} Mbps)`, "success", 2400);
        }
        break;
      }
      case "transfer_cancelled": {
        const next = { ...this.transfers };
        delete next[ev.attachment_id];
        this.transfers = next;
        this.toast("Download cancelled", "info", 1800);
        break;
      }
      case "peer_downloaded_file":
        // Outgoing pull completed cleanly on peer's end — no fake 0.0 Mbps toast.
        break;
      case "transfer_failed":
        this.toast(`Transfer failed: ${ev.error}`, "error", 4500);
        break;
      case "update_available":
        this.pendingUpdate = {
          peer_id: ev.peer_id,
          version_name: ev.version_name,
          version_code: ev.version_code,
          size_bytes: ev.size_bytes,
          blake3_hash: ev.blake3_hash,
          abi: ev.abi,
          file_name: ev.file_name,
        };
        this.updateStatus = null;
        this.toast(`Update ${ev.version_name} ready from paired laptop`, "info", 4000);
        break;
    }
  }
}

export const store = new AppStore();
