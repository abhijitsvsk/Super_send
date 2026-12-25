import { invoke, convertFileSrc } from "@tauri-apps/api/core";
import { listen, type UnlistenFn } from "@tauri-apps/api/event";
import { open } from "@tauri-apps/plugin-dialog";
import { openPath, openUrl, revealItemInDir } from "@tauri-apps/plugin-opener";
import { readText, writeText } from "@tauri-apps/plugin-clipboard-manager";
import { isPreviewMode, mockApi } from "./mockApi";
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
  listPeers: () => invoke<PeerRecord[]>("list_peers"),
  listMessagesTab: (peerId: string, tab: FilterTab, limit = 200) =>
    invoke<MessageRecord[]>("list_messages_tab", { peerId, tab, limit }),
  searchMessagesTab: (peerId: string, query: string, tab: FilterTab, limit = 200) =>
    invoke<MessageRecord[]>("search_messages_tab", { peerId, query, tab, limit }),
  deleteMessage: (messageId: string) => invoke<void>("delete_message", { messageId }),
  sendText: (peerId: string, body: string, replyToId?: string | null) =>
    invoke<MessageRecord>("send_text", { peerId, body, replyToId: replyToId ?? null }),
  sendFile: (peerId: string, filePath: string, caption = "") =>
    invoke<MessageRecord>("send_file", { peerId, filePath, caption }),
  syncPeer: (peerId: string) => invoke<void>("sync_peer", { peerId }),
  setPeerAddr: (peerId: string, addr: string) => invoke<void>("set_peer_addr", { peerId, addr }),
  downloadAttachment: (peerId: string, attachment: AttachmentRecord) =>
    invoke<string>("download_attachment", { peerId, attachment }),
  takePendingShares: () => invoke<SharedItem[]>("take_pending_shares"),
  stageContentUri: (uri: string) => invoke<SharedItem>("stage_content_uri", { uri }),
  listPendingUpdate: () => invoke<PendingUpdateOffer | null>("list_pending_update"),
  clearPendingUpdate: () => invoke<void>("clear_pending_update"),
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

  openLocalFile: (path: string) => openPath(path),
  openExternalUrl: (url: string) => openUrl(url),
  revealLocalFile: (path: string) => revealItemInDir(path),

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
    if (!path) return null;
    try {
      return convertFileSrc(path);
    } catch {
      return null;
    }
  },
};

export const api = isPreviewMode() ? (mockApi as typeof tauriApi) : tauriApi;
