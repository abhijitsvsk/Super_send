export type FilterTab = "all" | "links" | "files" | "media";
export type ThemeMode = "dark" | "light";

export interface DeviceInfo {
  node_id: string;
  display_name: string;
  platform: "android" | "windows" | "linux" | "macos" | "other";
  version: string;
  gateways: string[];
  local_addrs: string[];
}

export interface PeerRecord {
  node_id: string;
  display_name: string;
  device_kind: string;
  trusted: boolean;
  last_addrs: string[];
  last_sync_seq: number;
  last_seen_at: number;
  paired_at: number | null;
}

export interface AttachmentRecord {
  id: string;
  message_id: string;
  blake3_hash: string;
  file_name: string;
  mime_type: string;
  size_bytes: number;
  local_path: string | null;
  thumb_bytes: number[] | null;
  created_at: number;
}

export interface MessageRecord {
  id: string;
  peer_id: string;
  sender_id: string;
  seq: number;
  kind: "text" | "url" | "code" | "file" | "image" | "video" | "archive" | string;
  body: string;
  reply_to_id: string | null;
  extracted_urls: string[];
  created_at: number;
  delivery_state: "queued" | "sending" | "delivered" | "failed" | string;
  attachments: AttachmentRecord[];
}

export interface SharedItem {
  kind: "text" | "file" | string;
  text: string | null;
  path: string | null;
  fileName: string | null;
  mimeType: string | null;
}

export interface AppVersionInfo {
  versionName: string;
  versionCode: number;
  abi: string;
  certSha256: string | null;
  updatesDir: string | null;
}

export interface PendingUpdateOffer {
  peer_id: string;
  version_name: string;
  version_code: number;
  size_bytes: number;
  blake3_hash: string;
  abi: string;
  file_name: string;
}

export interface TransferProgressState {
  transfer_id: string;
  attachment_id: string;
  direction: string;
  phase: string;
  bytes_done: number;
  total_bytes: number;
  speed_bps: number;
}

export interface PeerDiagnostics {
  peer_id: string;
  local_addrs: string[];
  gateways: string[];
  cached_addrs: string[];
  last_beacon_addr: string | null;
  beacon_listening: boolean;
  mdns_active: boolean;
  direct_connect_ok: boolean;
  connected_addr: string | null;
  queued_count: number;
  summary: string;
}

export type InboxEvent =
  | {
      event: "pairing_approval_required";
      request_id: string;
      node_id: string;
      display_name: string;
      device_kind: string;
      sas: string;
      expires_in_secs: number;
    }
  | { event: "peer_paired"; node_id: string; display_name: string; sas?: string | null }
  | { event: "peer_renamed"; node_id: string; display_name: string }
  | { event: "peer_online"; node_id: string; display_name: string }
  | { event: "peer_needs_repair"; peer_id: string; peer_name: string; reason: string }
  | { event: "message_received"; message_id: string; peer_id: string; kind: string }
  | { event: "message_delivered"; message_id: string; peer_id: string }
  | ({ event: "transfer_progress" } & TransferProgressState)
  | {
      event: "transfer_completed";
      transfer_id: string;
      attachment_id: string;
      local_path: string;
      bytes_total: number;
      elapsed_ms: number;
      avg_mbps: number;
    }
  | { event: "transfer_failed"; transfer_id: string; attachment_id: string; error: string }
  | { event: "transfer_cancelled"; transfer_id: string; attachment_id: string }
  | {
      event: "transfer_saved_on_peer";
      peer_id: string;
      attachment_id: string;
      blake3_hash: string;
    }
  | { event: "peer_downloaded_file"; peer_id: string; blake3_hash: string }
  | ({ event: "update_available" } & PendingUpdateOffer);

export interface ToastItem {
  id: number;
  kind: "info" | "success" | "error";
  text: string;
  actionLabel?: string;
  onAction?: () => void;
}

export interface PairResult {
  peer: PeerRecord;
  sas: string;
}

export interface SyncResult {
  sent: number;
  received: number;
}

export interface PairingApprovalRequest {
  request_id: string;
  node_id: string;
  display_name: string;
  device_kind: string;
  sas: string;
  expires_at: number;
}

export interface StorageSettings {
  download_dir: string;
  default_download_dir: string;
  is_custom: boolean;
  is_cross_drive: boolean;
  android_tree_uri: string | null;
  android_tree_label: string | null;
}

export interface DesktopPrefs {
  minimize_to_tray: boolean;
  desktop_notifications: boolean;
  hide_notification_text: boolean;
}

export interface MessageSnippet {
  kind: string;
  body: string;
  file_name: string | null;
}

export interface ImportChatResult {
  imported_count: number;
}

export interface OtaSidecarMetadata {
  version_name: string;
  version_code: number;
  abi: string;
  file_name: string | null;
  size_bytes: number | null;
}

export interface ExportChatResult {
  saved: boolean;
  cancelled: boolean;
  count: number;
  path: string | null;
}

export type AutoAcceptPolicy = "off" | "10mb" | "50mb" | "always";
export type PeerAutoAcceptPolicy = "inherit" | AutoAcceptPolicy;

export interface ReclaimSpaceResult {
  before: StorageStats;
  after: StorageStats;
  reclaimed_bytes: number;
}

export interface StorageStats {
  blobs_bytes: number;
  preview_cache_bytes: number;
}

export interface BatteryStatus {
  powerSaveMode: boolean;
  ignoringOptimizations: boolean;
  isCharging: boolean;
}

export interface PeerChatSummary {
  peer_id: string;
  last_body: string;
  last_kind: string;
  last_file_name: string | null;
  last_at: number;
}
