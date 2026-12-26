import type {
  AppVersionInfo,
  AttachmentRecord,
  DeviceInfo,
  FilterTab,
  InboxEvent,
  MessageRecord,
  PairResult,
  PeerDiagnostics,
  PeerRecord,
  PendingUpdateOffer,
  SharedItem,
} from "./types";

const NOW = Date.now();
const MIN = 60_000;
const HR = 3_600_000;

const ME_ID = "laptop-win-demo-001";

const MOCK_PEERS: PeerRecord[] = [
  {
    node_id: "phone-pixel-demo-002",
    display_name: "Pixel 8 · Android",
    device_kind: "android",
    trusted: true,
    last_addrs: ["192.168.1.42:42424"],
    last_sync_seq: 18,
    last_seen_at: NOW - 15_000,
    paired_at: NOW - 6 * 24 * HR,
  },
  {
    node_id: "laptop-fedora-demo-003",
    display_name: "ThinkPad · Fedora",
    device_kind: "linux",
    trusted: true,
    last_addrs: ["192.168.1.55:42424"],
    last_sync_seq: 9,
    last_seen_at: NOW - 42 * MIN,
    paired_at: NOW - 4 * 24 * HR,
  },
];

let mockMessages: MessageRecord[] = [
  {
    id: "m1",
    peer_id: "phone-pixel-demo-002",
    sender_id: "phone-pixel-demo-002",
    seq: 1,
    kind: "text",
    body: "Hey! Testing Super Send on 5 GHz hotspot — opened super fast.",
    reply_to_id: null,
    extracted_urls: [],
    created_at: NOW - 26 * HR,
    delivery_state: "delivered",
    attachments: [],
  },
  {
    id: "m2",
    peer_id: "phone-pixel-demo-002",
    sender_id: ME_ID,
    seq: 2,
    kind: "url",
    body: "Here's the repo link + release notes:\nhttps://github.com/abhijitsvsk/Super_send",
    reply_to_id: null,
    extracted_urls: ["https://github.com/abhijitsvsk/Super_send"],
    created_at: NOW - 25 * HR,
    delivery_state: "delivered",
    attachments: [],
  },
  {
    id: "m3",
    peer_id: "phone-pixel-demo-002",
    sender_id: "phone-pixel-demo-002",
    seq: 3,
    kind: "file",
    body: "Lecture notes for tomorrow",
    reply_to_id: null,
    extracted_urls: [],
    created_at: NOW - 58 * MIN,
    delivery_state: "delivered",
    attachments: [
      {
        id: "att-pdf-1",
        message_id: "m3",
        blake3_hash: "abc123",
        file_name: "OS_Chapter_4_Notes.pdf",
        mime_type: "application/pdf",
        size_bytes: 4_820_112,
        local_path: "C:/Downloads/SuperSend/OS_Chapter_4_Notes.pdf",
        thumb_bytes: null,
        created_at: NOW - 58 * MIN,
      },
    ],
  },
  {
    id: "m4",
    peer_id: "phone-pixel-demo-002",
    sender_id: ME_ID,
    seq: 4,
    kind: "code",
    body: "cargo test --workspace\npnpm --dir ui check\n.\\scripts\\release-android.ps1 -SkipBump",
    reply_to_id: "m3",
    extracted_urls: [],
    created_at: NOW - 34 * MIN,
    delivery_state: "delivered",
    attachments: [],
  },
  {
    id: "m5",
    peer_id: "phone-pixel-demo-002",
    sender_id: ME_ID,
    seq: 5,
    kind: "archive",
    body: "Sending the big project backup ZIP right now",
    reply_to_id: null,
    extracted_urls: [],
    created_at: NOW - 11 * MIN,
    delivery_state: "sending",
    attachments: [
      {
        id: "att-zip-live",
        message_id: "m5",
        blake3_hash: "zip999",
        file_name: "semester_backup_v3.zip",
        mime_type: "application/zip",
        size_bytes: 642_000_000,
        local_path: "C:/Downloads/SuperSend/semester_backup_v3.zip",
        thumb_bytes: null,
        created_at: NOW - 11 * MIN,
      },
    ],
  },
  {
    id: "m6",
    peer_id: "phone-pixel-demo-002",
    sender_id: "phone-pixel-demo-002",
    seq: 6,
    kind: "video",
    body: "Screen recording clip from phone",
    reply_to_id: null,
    extracted_urls: [],
    created_at: NOW - 4 * MIN,
    delivery_state: "delivered",
    attachments: [
      {
        id: "att-vid-1",
        message_id: "m6",
        blake3_hash: "vid444",
        file_name: "demo_clip_4k.mp4",
        mime_type: "video/mp4",
        size_bytes: 128_400_000,
        local_path: null,
        thumb_bytes: null,
        created_at: NOW - 4 * MIN,
      },
    ],
  },
  {
    id: "m7",
    peer_id: "phone-pixel-demo-002",
    sender_id: ME_ID,
    seq: 7,
    kind: "text",
    body: "Queued message example — sends automatically when Wi-Fi reconnects!",
    reply_to_id: null,
    extracted_urls: [],
    created_at: NOW - 1 * MIN,
    delivery_state: "queued",
    attachments: [],
  },
  {
    id: "m8",
    peer_id: "laptop-fedora-demo-003",
    sender_id: "laptop-fedora-demo-003",
    seq: 1,
    kind: "url",
    body: "Saved YouTube tutorial:\nhttps://youtu.be/dQw4w9WgXcQ",
    reply_to_id: null,
    extracted_urls: ["https://youtu.be/dQw4w9WgXcQ"],
    created_at: NOW - 3 * HR,
    delivery_state: "delivered",
    attachments: [],
  },
];

let listeners: Array<(ev: InboxEvent) => void> = [];
let mockDeviceName = "Laptop · Windows";
let mockUpdate: PendingUpdateOffer | null = {
  peer_id: ME_ID,
  version_name: "1.0.1",
  version_code: 1005,
  size_bytes: 34_200_000,
  blake3_hash: "demo-hash",
  abi: "arm64-v8a",
  file_name: "SuperSend-arm64-v1.0.1.apk",
};

export function isPreviewMode(): boolean {
  if (typeof window === "undefined") return false;
  const hasTauri = "__TAURI_INTERNALS__" in window;
  const query = new URLSearchParams(window.location.search);
  return !hasTauri || query.get("preview") === "1";
}

function filterTab(rows: MessageRecord[], tab: FilterTab): MessageRecord[] {
  if (tab === "links") return rows.filter((m) => m.kind === "url" || m.extracted_urls.length > 0);
  if (tab === "files") return rows.filter((m) => m.kind === "file" || m.kind === "archive");
  if (tab === "media") return rows.filter((m) => m.kind === "image" || m.kind === "video");
  return rows;
}

export const mockApi = {
  engineReady: async () => true,
  deviceInfo: async (): Promise<DeviceInfo> => ({
    node_id: ME_ID,
    display_name: mockDeviceName,
    platform: "windows",
    version: "1.0.0",
    gateways: ["192.168.1.1"],
    local_addrs: ["192.168.1.21:42424"],
  }),
  renameDevice: async (name: string) => {
    mockDeviceName = name.trim() || mockDeviceName;
    return mockDeviceName;
  },
  renamePeer: async () => {},
  unpairPeer: async () => {},
  isPeerOnline: async (peerId: string) => peerId === "phone-pixel-demo-002",
  pokeDiscovery: async () => {},
  diagnosePeer: async (peerId: string): Promise<PeerDiagnostics> => ({
    peer_id: peerId,
    local_addrs: ["192.168.1.21:42424"],
    gateways: ["192.168.1.1"],
    cached_addrs: ["192.168.1.42:42424"],
    last_beacon_addr: "192.168.1.42:42424",
    beacon_listening: true,
    mdns_active: true,
    direct_connect_ok: true,
    connected_addr: "192.168.1.42:42424",
    queued_count: 0,
    summary: "Connected directly at 192.168.1.42:42424.",
  }),
  getPairingTicket: async () =>
    "localinbox://pair/eyJub2RlX2lkIjoibGFwdG9wLXdpbi1kZW1vLTAwMSIsImFkZHIiOiIxOTIuMTY4LjEuMjE6NDI0MjQiLCJub25jZSI6ImRlbW8xMjM0NTY3OCJ9",
  pairWithTicket: async (): Promise<PairResult> => ({
    peer: MOCK_PEERS[0],
    sas: "482-915",
  }),
  respondPairingApproval: async () => true,
  listPeers: async () => MOCK_PEERS,
  listMessagesTab: async (
    peerId: string,
    tab: FilterTab,
    limit = 200,
    beforeCreatedAt?: number | null,
    beforeId?: string | null,
  ) => {
    let rows = filterTab(
      mockMessages.filter((m) => m.peer_id === peerId),
      tab,
    );
    if (beforeCreatedAt != null) {
      rows = rows.filter(
        (m) =>
          m.created_at < beforeCreatedAt ||
          (m.created_at === beforeCreatedAt && (beforeId ? m.id < beforeId : false)),
      );
    }
    return rows.slice(-limit);
  },
  getMessageSnippet: async (messageId: string) => {
    const m = mockMessages.find((x) => x.id === messageId);
    if (!m) return null;
    return {
      kind: m.kind,
      body: m.body,
      file_name: m.attachments[0]?.file_name ?? null,
    };
  },
  listSavedAttachments: async () => [] as string[],
  checkMissingAttachments: async () => [] as string[],
  searchMessagesTab: async (peerId: string, query: string, tab: FilterTab) => {
    const q = query.trim().toLowerCase();
    return filterTab(
      mockMessages.filter(
        (m) =>
          m.peer_id === peerId &&
          (m.body.toLowerCase().includes(q) ||
            m.attachments.some((a) => a.file_name.toLowerCase().includes(q))),
      ),
      tab,
    );
  },
  deleteMessage: async (messageId: string) => {
    mockMessages = mockMessages.filter((m) => m.id !== messageId);
  },
  sendText: async (peerId: string, body: string, replyToId?: string | null) => {
    const msg: MessageRecord = {
      id: `mock-${Date.now()}`,
      peer_id: peerId,
      sender_id: ME_ID,
      seq: mockMessages.length + 1,
      kind: body.includes("http") ? "url" : "text",
      body,
      reply_to_id: replyToId ?? null,
      extracted_urls: body.match(/https?:\/\/\S+/g) ?? [],
      created_at: Date.now(),
      delivery_state: "delivered",
      attachments: [],
    };
    mockMessages = [...mockMessages, msg];
    return msg;
  },
  sendFile: async (peerId: string, filePath: string, caption = "", replyToId?: string | null) => {
    const name = filePath.split(/[\\/]/).pop() ?? "shared_file.pdf";
    const msg: MessageRecord = {
      id: `mock-file-${Date.now()}`,
      peer_id: peerId,
      sender_id: ME_ID,
      seq: mockMessages.length + 1,
      kind: "file",
      body: caption,
      reply_to_id: replyToId ?? null,
      extracted_urls: [],
      created_at: Date.now(),
      delivery_state: "delivered",
      attachments: [
        {
          id: `att-${Date.now()}`,
          message_id: `mock-file-${Date.now()}`,
          blake3_hash: "mock",
          file_name: name,
          mime_type: "application/octet-stream",
          size_bytes: 3_145_728,
          local_path: filePath,
          thumb_bytes: null,
          created_at: Date.now(),
        },
      ],
    };
    mockMessages = [...mockMessages, msg];
    return msg;
  },
  syncPeer: async () => ({ sent: 0, received: 0 }),
  setPeerAddr: async () => {},
  downloadAttachment: async (_peerId: string, att: AttachmentRecord) =>
    `C:/Downloads/SuperSend/${att.file_name}`,
  previewAttachment: async (_peerId: string, att: AttachmentRecord) =>
    `C:/Cache/preview_cache/${att.file_name}`,
  cancelTransfer: async () => true,
  getAutoAcceptPolicy: async () => "off" as const,
  setAutoAcceptPolicy: async (policy: "off" | "10mb" | "50mb" | "always") => policy,
  getPeerAutoAcceptPolicy: async () => "inherit" as const,
  setPeerAutoAcceptPolicy: async (
    _peerId: string,
    policy: "inherit" | "off" | "10mb" | "50mb" | "always",
  ) => policy,
  sendFolder: async (peerId: string, folderPath: string, caption = "", replyToId?: string | null) =>
    mockApi.sendFile(peerId, `${folderPath}.zip`, caption, replyToId),
  getStorageStats: async () => ({
    blobs_bytes: 24_117_248,
    preview_cache_bytes: 3_145_728,
  }),
  clearPreviewCache: async () => 3_145_728,
  reclaimSpace: async () => ({
    before: { blobs_bytes: 24_117_248, preview_cache_bytes: 3_145_728 },
    after: { blobs_bytes: 20_971_520, preview_cache_bytes: 0 },
    reclaimed_bytes: 6_291_456,
  }),
  getPeerSummaries: async () => [],
  stagePastedImage: async () => "C:/Temp/paste-preview.png",
  readClipboardFiles: async () => [] as string[],
  getBatteryStatus: async () => ({
    powerSaveMode: true,
    ignoringOptimizations: false,
    isCharging: false,
  }),
  getChargingSync: async () => false,
  setChargingSync: async (enabled: boolean) => enabled,
  takePendingOpenPeer: async () => null,
  takePendingShares: async (): Promise<SharedItem[]> => [],
  stageContentUri: async (uri: string): Promise<SharedItem> => ({
    kind: "file",
    text: null,
    path: uri,
    fileName: "picked_file.pdf",
    mimeType: "application/pdf",
  }),
  listPendingUpdate: async () => mockUpdate,
  clearPendingUpdate: async () => {
    mockUpdate = null;
  },
  readOtaMetadata: async () => null,
  getAppVersion: async (): Promise<AppVersionInfo> => ({
    versionName: "1.0.0",
    versionCode: 1012,
    abi: "x86_64",
    certSha256: "preview",
    updatesDir: null,
  }),
  canInstallUpdates: async () => true,
  openInstallPermissionSettings: async () => {},
  offerAndroidUpdate: async () => "ok",
  installPendingUpdate: async () => "preview",
  onEngineReady: async () => () => {},
  onEngineError: async () => () => {},
  onInboxEvent: async (cb: (ev: InboxEvent) => void) => {
    listeners.push(cb);
    // Push one lively live progress tick so the transfer bar looks realistic in preview!
    const t = setTimeout(() => {
      cb({
        event: "transfer_progress",
        transfer_id: "tx-demo",
        attachment_id: "att-zip-live",
        direction: "send",
        phase: "transferring",
        bytes_done: 410_000_000,
        total_bytes: 642_000_000,
        speed_bps: 23_000_000, // 184 Mbps
      });
    }, 350);
    return () => {
      clearTimeout(t);
      listeners = listeners.filter((fn) => fn !== cb);
    };
  },
  onStorageWarning: async () => () => {},
  onCliOpenFiles: async () => () => {},
  getStorageSettings: async () => ({
    download_dir: "C:/Downloads/SuperSend",
    default_download_dir: "C:/Downloads/SuperSend",
    is_custom: false,
    is_cross_drive: false,
    android_tree_uri: null,
    android_tree_label: null,
  }),
  setDownloadDir: async (path: string) => ({
    download_dir: path,
    default_download_dir: "C:/Downloads/SuperSend",
    is_custom: true,
    is_cross_drive: path.toUpperCase().startsWith("D:"),
    android_tree_uri: null,
    android_tree_label: null,
  }),
  resetDownloadDir: async () => ({
    download_dir: "C:/Downloads/SuperSend",
    default_download_dir: "C:/Downloads/SuperSend",
    is_custom: false,
    is_cross_drive: false,
    android_tree_uri: null,
    android_tree_label: null,
  }),
  openDownloadDir: async () => {},
  pickAndroidSaveDir: async () => ({
    download_dir: "/data/user/0/dev.localinbox.app/files/Download",
    default_download_dir: "/data/user/0/dev.localinbox.app/files/Download",
    is_custom: true,
    is_cross_drive: false,
    android_tree_uri: "content://com.android.externalstorage.documents/tree/primary%3ASuperSend",
    android_tree_label: "SuperSend",
  }),
  getTempCacheSize: async () => 12_582_912,
  clearTempCache: async () => 12_582_912,
  openBatterySettings: async () => {},
  getAndroidBackgroundListen: async () => false,
  setAndroidBackgroundListen: async (enabled: boolean) => enabled,
  getDesktopPrefs: async () => ({
    minimize_to_tray: true,
    desktop_notifications: true,
    hide_notification_text: false,
  }),
  setDesktopPrefs: async (
    minimize_to_tray: boolean,
    desktop_notifications: boolean,
    hide_notification_text?: boolean,
  ) => ({
    minimize_to_tray,
    desktop_notifications,
    hide_notification_text: hide_notification_text ?? false,
  }),
  getOnboardingDone: async () => {
    try {
      return new URLSearchParams(window.location.search).get("onboarding") !== "1";
    } catch {
      return true;
    }
  },
  completeOnboarding: async () => {},
  shouldSkipOnboardingFlag: async () => false,
  exportChatHistory: async () => ({
    saved: true,
    cancelled: false,
    count: mockMessages.length,
    path: "super-send-chats.json",
  }),
  importChatHistory: async () => ({ imported_count: 0 }),
  pickFolder: async () => "D:/SuperSend",
  pickExportJsonPath: async () => "C:/Documents/super-send-chats.json",
  pickImportJsonPath: async () => "C:/Documents/super-send-chats.json",
  pickFiles: async () => ["C:/Documents/project_slides.pptx"],
  pickApkFile: async () => "C:/Releases/SuperSend-arm64-v1.0.1.apk",
  openLocalFile: async () => {},
  shareLocalFile: async () => {},
  openExternalUrl: async (url: string) => {
    window.open(url, "_blank", "noopener,noreferrer");
  },
  revealLocalFile: async () => {},
  copyText: async (text: string) => {
    await navigator.clipboard?.writeText(text).catch(() => {});
  },
  pasteText: async () => (await navigator.clipboard?.readText().catch(() => "")) ?? "",
  filePreviewUrl: () => null,
  thumbDataUrl: () => null,
};
