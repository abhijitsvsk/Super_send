import { invoke, convertFileSrc } from "@tauri-apps/api/core";
import { listen, type UnlistenFn } from "@tauri-apps/api/event";
import { open, save } from "@tauri-apps/plugin-dialog";
import { openUrl } from "@tauri-apps/plugin-opener";
import { readText, writeText } from "@tauri-apps/plugin-clipboard-manager";
import { isPreviewMode, mockApi } from "./mockApi";
import type {
  AppVersionInfo,
  AttachmentRecord,
  AutoAcceptPolicy,
  BatteryStatus,
  DesktopPrefs,
  DeviceInfo,
  ExportChatResult,
  FilterTab,
  ImportChatResult,
  InboxEvent,
  MessageRecord,
  MessageSnippet,
  OtaSidecarMetadata,
  PairResult,
  PeerAutoAcceptPolicy,
  PeerChatSummary,
  PeerDiagnostics,
  PeerRecord,
  PendingUpdateOffer,
  ReclaimSpaceResult,
  SharedItem,
  StorageSettings,
  StorageStats,
  SyncResult,
} from "./types";

const tauriApi = {
  engineReady: () => invoke<boolean>("engine_ready"),
  deviceInfo: () => invoke<DeviceInfo>("device_info"),
  renameDevice: (name: string) => invoke<string>("rename_device", { name }),
  renamePeer: (peerId: string, name: string) => invoke<void>("rename_peer", { peerId, name }),
  unpairPeer: (peerId: string) => invoke<void>("unpair_peer", { peerId }),
  isPeerOnline: (peerId: string) => invoke<boolean>("is_peer_online", { peerId }),
  pokeDiscovery: () => invoke<void>("poke_discovery"),
  diagnosePeer: (peerId: string) => invoke<PeerDiagnostics>("diagnose_peer", { peerId }),
  getPairingTicket: () => invoke<string>("get_pairing_ticket"),
  pairWithTicket: (ticket: string) => invoke<PairResult>("pair_with_ticket", { ticket }),
  respondPairingApproval: (requestId: string, approved: boolean) =>
    invoke<boolean>("respond_pairing_approval", { requestId, approved }),
  listPeers: () => invoke<PeerRecord[]>("list_peers"),
  listMessagesTab: (
    peerId: string,
    tab: FilterTab,
    limit = 200,
    beforeCreatedAt?: number | null,
    beforeId?: string | null,
  ) =>
    invoke<MessageRecord[]>("list_messages_tab", {
      peerId,
      tab,
      limit,
      beforeCreatedAt: beforeCreatedAt ?? null,
      beforeId: beforeId ?? null,
    }),
  getMessageSnippet: (messageId: string) =>
    invoke<MessageSnippet | null>("get_message_snippet", { messageId }),
  listSavedAttachments: (peerId: string) =>
    invoke<string[]>("list_saved_attachments", { peerId }),
  checkMissingAttachments: (peerId: string) =>
    invoke<string[]>("check_missing_attachments", { peerId }),
  searchMessagesTab: (peerId: string, query: string, tab: FilterTab, limit = 200) =>
    invoke<MessageRecord[]>("search_messages_tab", { peerId, query, tab, limit }),
  deleteMessage: (messageId: string) => invoke<void>("delete_message", { messageId }),
  sendText: (peerId: string, body: string, replyToId?: string | null) =>
    invoke<MessageRecord>("send_text", { peerId, body, replyToId: replyToId ?? null }),
  sendFile: (peerId: string, filePath: string, caption = "", replyToId?: string | null) =>
    invoke<MessageRecord>("send_file", {
      peerId,
      filePath,
      caption,
      replyToId: replyToId ?? null,
    }),
  syncPeer: (peerId: string) => invoke<SyncResult>("sync_peer", { peerId }),
  setPeerAddr: (peerId: string, addr: string) => invoke<void>("set_peer_addr", { peerId, addr }),
  downloadAttachment: (peerId: string, attachment: AttachmentRecord) =>
    invoke<string>("download_attachment", { peerId, attachment }),
  previewAttachment: (peerId: string, attachment: AttachmentRecord) =>
    invoke<string>("preview_attachment", { peerId, attachment }),
  cancelTransfer: (attachmentId: string) =>
    invoke<boolean>("cancel_transfer", { attachmentId }),
  getAutoAcceptPolicy: () => invoke<AutoAcceptPolicy>("get_auto_accept_policy"),
  setAutoAcceptPolicy: (policy: AutoAcceptPolicy) =>
    invoke<AutoAcceptPolicy>("set_auto_accept_policy", { policy }),
  getPeerAutoAcceptPolicy: (peerId: string) =>
    invoke<PeerAutoAcceptPolicy>("get_peer_auto_accept_policy", { peerId }),
  setPeerAutoAcceptPolicy: (peerId: string, policy: PeerAutoAcceptPolicy) =>
    invoke<PeerAutoAcceptPolicy>("set_peer_auto_accept_policy", { peerId, policy }),
  sendFolder: (
    peerId: string,
    folderPath: string,
    caption = "",
    replyToId?: string | null,
  ) =>
    invoke<MessageRecord>("send_folder", {
      peerId,
      folderPath,
      caption,
      replyToId: replyToId ?? null,
    }),
  getStorageStats: () => invoke<StorageStats>("get_storage_stats"),
  clearPreviewCache: () => invoke<number>("clear_preview_cache"),
  reclaimSpace: () => invoke<ReclaimSpaceResult>("reclaim_space"),
  getPeerSummaries: () => invoke<PeerChatSummary[]>("get_peer_summaries"),
  stagePastedImage: (bytes: number[], mimeType: string) =>
    invoke<string>("stage_pasted_image", { bytes, mimeType }),
  readClipboardFiles: () => invoke<string[]>("read_clipboard_files"),
  getBatteryStatus: () => invoke<BatteryStatus>("get_battery_status"),
  getChargingSync: () => invoke<boolean>("get_charging_sync"),
  setChargingSync: (enabled: boolean) => invoke<boolean>("set_charging_sync", { enabled }),
  takePendingOpenPeer: () => invoke<string | null>("take_pending_open_peer"),
  takePendingShares: () => invoke<SharedItem[]>("take_pending_shares"),
  stageContentUri: (uri: string) => invoke<SharedItem>("stage_content_uri", { uri }),
  listPendingUpdate: () => invoke<PendingUpdateOffer | null>("list_pending_update"),
  clearPendingUpdate: () => invoke<void>("clear_pending_update"),
  readOtaMetadata: (apkPath: string) =>
    invoke<OtaSidecarMetadata | null>("read_ota_metadata", { apkPath }),
  getAppVersion: () => invoke<AppVersionInfo>("get_app_version"),
  canInstallUpdates: () => invoke<boolean>("can_install_updates"),
  openInstallPermissionSettings: () => invoke<void>("open_install_permission_settings"),
  offerAndroidUpdate: (
    peerId: string,
    apkPath: string,
    versionName: string,
    versionCode: number,
    abi: string,
  ) =>
    invoke<string>("offer_android_update", {
      peerId,
      apkPath,
      versionName,
      versionCode,
      abi,
    }),
  installPendingUpdate: (
    peerId: string,
    blake3Hash: string,
    versionCode: number,
    expectedCertSha256: string | null,
  ) =>
    invoke<string>("install_pending_update", {
      peerId,
      blake3Hash,
      versionCode,
      expectedCertSha256,
    }),

  onEngineReady: (cb: () => void): Promise<UnlistenFn> => listen("engine-ready", cb),
  onEngineError: (cb: (msg: string) => void): Promise<UnlistenFn> =>
    listen<string>("engine-error", (ev) => cb(ev.payload)),
  onInboxEvent: (cb: (ev: InboxEvent) => void): Promise<UnlistenFn> =>
    listen<InboxEvent>("inbox-event", (ev) => cb(ev.payload)),
  onStorageWarning: (cb: (msg: string) => void): Promise<UnlistenFn> =>
    listen<string>("storage-warning", (ev) => cb(ev.payload)),
  onCliOpenFiles: (cb: (paths: string[]) => void): Promise<UnlistenFn> =>
    listen<string[]>("cli-open-files", (ev) => cb(ev.payload)),

  getStorageSettings: () => invoke<StorageSettings>("get_storage_settings"),
  setDownloadDir: (path: string) => invoke<StorageSettings>("set_download_dir", { path }),
  resetDownloadDir: () => invoke<StorageSettings>("reset_download_dir"),
  openDownloadDir: () => invoke<void>("open_download_dir"),
  pickAndroidSaveDir: () => invoke<StorageSettings>("pick_android_save_dir"),
  getTempCacheSize: () => invoke<number>("get_temp_cache_size"),
  clearTempCache: () => invoke<number>("clear_temp_cache"),
  openBatterySettings: () => invoke<void>("open_battery_settings"),
  getAndroidBackgroundListen: () => invoke<boolean>("get_android_background_listen"),
  setAndroidBackgroundListen: (enabled: boolean) =>
    invoke<boolean>("set_android_background_listen", { enabled }),
  getDesktopPrefs: () => invoke<DesktopPrefs>("get_desktop_prefs"),
  setDesktopPrefs: (
    minimizeToTray: boolean,
    desktopNotifications: boolean,
    hideNotificationText?: boolean,
  ) =>
    invoke<DesktopPrefs>("set_desktop_prefs", {
      minimizeToTray,
      desktopNotifications,
      hideNotificationText: hideNotificationText ?? null,
    }),
  getOnboardingDone: () => invoke<boolean>("get_onboarding_done"),
  completeOnboarding: () => invoke<void>("complete_onboarding"),
  shouldSkipOnboardingFlag: () => invoke<boolean>("should_skip_onboarding_flag"),
  exportChatHistory: (destPath?: string | null) =>
    invoke<ExportChatResult>("export_chat_history", { destPath: destPath ?? null }),
  importChatHistory: (srcPath: string) =>
    invoke<ImportChatResult>("import_chat_history", { srcPath }),

  pickFolder: async (): Promise<string | null> => {
    const picked = await open({ multiple: false, directory: true });
    return typeof picked === "string" ? picked : null;
  },

  pickExportJsonPath: async (): Promise<string | null> => {
    const picked = await save({
      defaultPath: "super-send-chats.json",
      filters: [{ name: "JSON Backup", extensions: ["json"] }],
    });
    return typeof picked === "string" ? picked : null;
  },

  pickImportJsonPath: async (): Promise<string | null> => {
    const picked = await open({
      multiple: false,
      directory: false,
      filters: [{ name: "JSON Backup", extensions: ["json"] }],
    });
    return typeof picked === "string" ? picked : null;
  },

  pickFiles: async (multiple = true): Promise<string[]> => {
    const picked = await open({ multiple, directory: false });
    if (!picked) return [];
    return Array.isArray(picked) ? picked : [picked];
  },

  pickApkFile: async (): Promise<string | null> => {
    const picked = await open({
      multiple: false,
      directory: false,
      filters: [{ name: "Android Package", extensions: ["apk"] }],
    });
    return typeof picked === "string" ? picked : null;
  },

  openLocalFile: (path: string, mimeType?: string | null) =>
    invoke<void>("open_received_file", { path, mimeType: mimeType ?? null }),
  shareLocalFile: (path: string, mimeType?: string | null) =>
    invoke<void>("share_received_file", { path, mimeType: mimeType ?? null }),
  openExternalUrl: (url: string) => openUrl(url),
  revealLocalFile: (path: string) => invoke<void>("reveal_received_file", { path }),

  copyText: async (text: string): Promise<void> => {
    try {
      await writeText(text);
    } catch {
      await navigator.clipboard.writeText(text);
    }
  },

  pasteText: async (): Promise<string> => {
    try {
      return (await readText()) ?? "";
    } catch {
      return (await navigator.clipboard.readText()) ?? "";
    }
  },

  filePreviewUrl: (path: string | null): string | null => {
    if (!path || path.startsWith("content://")) return null;
    try {
      return convertFileSrc(path);
    } catch {
      return null;
    }
  },

  thumbDataUrl: (bytes: number[] | null | undefined): string | null => {
    if (!bytes || bytes.length === 0) return null;
    let binary = "";
    const chunk = 0x8000;
    for (let i = 0; i < bytes.length; i += chunk) {
      binary += String.fromCharCode(...bytes.slice(i, i + chunk));
    }
    return `data:image/jpeg;base64,${btoa(binary)}`;
  },
};

export const api = isPreviewMode() ? (mockApi as typeof tauriApi) : tauriApi;
