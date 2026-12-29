export type DownloadStatus =
  | "queued"
  | "probing"
  | "downloading"
  | "verifying"
  | "paused"
  | "completed"
  | "failed"
  | "link_expired";

export type SegmentStatus = "pending" | "active" | "completed";

export type ChecksumAlgorithm = "sha256" | "blake3";

export type FileCategory =
  | "videos"
  | "audio"
  | "archives"
  | "programs"
  | "documents"
  | "images"
  | "other";

export type DuplicatePolicy = "rename" | "skip" | "overwrite";

export interface ExpectedChecksum {
  algorithm: ChecksumAlgorithm;
  hex_digest: string;
}

export interface Segment {
  id: number;
  start: number;
  end: number;
  downloaded: number;
  status: SegmentStatus;
}

export interface DownloadRecord {
  id: string;
  url: string;
  final_url: string;
  referrer_page_url?: string | null;
  save_dir: string;
  filename: string;
  part_path: string;
  final_path: string;
  total_size?: number | null;
  downloaded_bytes: number;
  supports_range: boolean;
  etag?: string | null;
  last_modified?: string | null;
  content_type?: string | null;
  status: DownloadStatus;
  error_message?: string | null;
  headers: Record<string, string>;
  max_connections: number;
  speed_limit_bps?: number | null;
  expected_checksum?: ExpectedChecksum | null;
  verified_checksum?: string | null;
  created_at: string;
  updated_at: string;
}

export interface ProbeMetadata {
  final_url: string;
  filename: string;
  content_length?: number | null;
  supports_range: boolean;
  etag?: string | null;
  last_modified?: string | null;
  content_type?: string | null;
}

export interface DownloadProgress {
  download_id: string;
  downloaded_bytes: number;
  total_size?: number | null;
  speed_bps: number;
  raw_speed_bps?: number;
  avg_speed_bps?: number;
  peak_speed_bps?: number;
  elapsed_secs?: number;
  retry_count?: number;
  eta_secs?: number | null;
  active_connections: number;
  segments: Segment[];
}

export type DownloadEvent =
  | { type: "added"; record: DownloadRecord }
  | {
      type: "state_changed";
      download_id: string;
      status: DownloadStatus;
      error_message?: string | null;
    }
  | ({ type: "progress" } & DownloadProgress)
  | {
      type: "completed";
      download_id: string;
      final_path: string;
      verified_checksum?: string | null;
    }
  | { type: "removed"; download_id: string };

export interface AddDownloadPayload {
  url: string;
  save_dir?: string;
  filename?: string;
  referrer_page_url?: string;
  headers: Record<string, string>;
  max_connections?: number;
  speed_limit_bps?: number;
  expected_checksum?: ExpectedChecksum;
}

export interface EngineInfo {
  version: string;
  default_download_dir: string;
  temp_download_dir: string;
  database_path: string;
  log_file_path?: string;
  global_speed_limit_bps?: number | null;
  max_concurrent_downloads: number;
  default_max_connections: number;
  host_connection_limits: Record<string, number>;
  prefer_http1_for_segments: boolean;
  pre_download_on_dialog: boolean;
  min_split_kib: number;
  max_retries_per_segment: number;
  connect_timeout_secs: number;
  read_timeout_secs: number;
  auto_sort: boolean;
  auto_extract_zip: boolean;
  shutdown_on_complete: boolean;
  proxy_url?: string | null;
  close_to_tray: boolean;
  confirm_delete: boolean;
  prevent_sleep: boolean;
  auto_retry_on_reconnect: boolean;
  max_auto_reconnect_cycles: number;
}

export interface EngineSettingsPayload {
  default_download_dir?: string | null;
  temp_download_dir?: string | null;
  global_speed_limit_bps: number | null;
  max_concurrent_downloads: number;
  default_max_connections: number;
  host_connection_limits: Record<string, number>;
  prefer_http1_for_segments: boolean;
  pre_download_on_dialog: boolean;
  min_split_kib: number;
  max_retries_per_segment: number;
  connect_timeout_secs: number;
  read_timeout_secs: number;
  auto_sort: boolean;
  auto_extract_zip: boolean;
  shutdown_on_complete: boolean;
  proxy_url: string | null;
  close_to_tray: boolean;
  confirm_delete: boolean;
  prevent_sleep: boolean;
  auto_retry_on_reconnect: boolean;
  max_auto_reconnect_cycles: number;
}

export interface InterceptPayload {
  intercept_id?: string;
  url: string;
  filename?: string | null;
  referrer_page_url?: string | null;
  headers?: Record<string, string>;
}

export interface InterceptItem {
  interceptId: string;
  url: string;
  filename: string;
  saveDir: string;
  referrerPageUrl?: string;
  headers: Record<string, string>;
  downloadId?: string;
  prestarting: boolean;
  error?: string | null;
}

export interface DiskSpaceInfo {
  path: string;
  available_bytes: number;
  total_bytes: number;
}

export interface SystemHealthStatus {
  online: boolean;
  wake_lock_active: boolean;
  pending_auto_retries: number;
}

export interface DomainSession {
  host: string;
  headers: Record<string, string>;
  updated_at: string;
}

export interface SidecarStatus {
  ffmpeg_available: boolean;
  ytdlp_available: boolean;
  ffmpeg_path?: string | null;
  ytdlp_path?: string | null;
}

export interface MediaFormatOption {
  format_id: string;
  ext: string;
  resolution: string;
  note: string;
  filesize?: number | null;
  has_video: boolean;
  has_audio: boolean;
}

export interface PlaylistEntry {
  index: number;
  title: string;
  url: string;
  duration_secs?: number | null;
}

export interface MediaExtractInfo {
  title: string;
  uploader?: string | null;
  duration_secs?: number | null;
  thumbnail?: string | null;
  webpage_url: string;
  formats: MediaFormatOption[];
  playlist_entries?: PlaylistEntry[];
}

export interface GrabbedLink {
  url: string;
  guessed_filename: string;
  category: FileCategory;
  likely_downloadable: boolean;
  is_optional?: boolean;
  part_number?: number | null;
}

export interface GrabbedBatch {
  links: GrabbedLink[];
  suggested_package?: string | null;
  core_count: number;
  optional_count: number;
}

export interface VerifiedLink {
  url: string;
  online: boolean;
  filename: string;
  content_length?: number | null;
  supports_range: boolean;
  content_type?: string | null;
  category: FileCategory;
  resolved_url?: string | null;
  was_resolved?: boolean;
  needs_browser?: boolean;
  error?: string | null;
}

export interface BatchQueueItem {
  url: string;
  filename?: string | null;
  content_length?: number | null;
  supports_range?: boolean;
  referrer_page_url?: string | null;
}

export interface BatchQueuePayload {
  items: BatchQueueItem[];
  save_dir?: string;
  package_subfolder?: string;
  max_concurrent_downloads?: number;
  max_connections_per_file?: number;
  speed_limit_bps_per_file?: number;
  duplicate_policy?: DuplicatePolicy;
  headers?: Record<string, string>;
  start_immediately: boolean;
}

export type LogLevel = "DEBUG" | "INFO" | "WARN" | "ERROR";

export interface LogEntry {
  id: number;
  timestamp: string;
  level: LogLevel;
  component: string;
  message: string;
  details?: string | null;
}
