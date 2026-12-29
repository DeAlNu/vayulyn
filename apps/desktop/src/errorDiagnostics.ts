import type { Locale } from "./i18n";

export interface ErrorDiagnosis {
  code: string;
  title: string;
  explanation: string;
  fix: string;
  severity: "warn" | "danger";
  canOpenBrowser: boolean;
  canRetry: boolean;
}

export function translateError(
  rawMsg: string,
  locale: Locale
): ErrorDiagnosis {
  const lower = rawMsg.toLowerCase();
  const id = locale === "id";

  if (
    lower.includes("captcha") ||
    lower.includes("browser verification") ||
    lower.includes("cf-turnstile")
  ) {
    return {
      code: "CAPTCHA",
      title: id ? "Verifikasi Browser Diperlukan" : "Browser Verification Required",
      explanation: id
        ? "Host dilindungi oleh CAPTCHA/Cloudflare. Vayulyn tidak mem-bypass verifikasi ini demi keamanan."
        : "The host requires human verification (CAPTCHA / Cloudflare). Vayulyn does not bypass security checks.",
      fix: id
        ? "Buka link di browser, selesaikan verifikasi, klik 'Sync Site Session' di Vayulyn Extension, lalu Retry."
        : "Open the link in your browser, pass verification, click 'Sync Site Session' in the extension, then Retry.",
      severity: "warn",
      canOpenBrowser: true,
      canRetry: true,
    };
  }

  if (lower.includes("html page instead of binary")) {
    return {
      code: "HTML_GUARD",
      title: id ? "Server Mengirim Halaman HTML (Bukan File)" : "Unexpected HTML Response",
      explanation: id
        ? "Sesi kedaluwarsa atau batas kuota tercapai sehingga server mengirim HTML. File Anda dicegah agar tidak korup."
        : "Your session expired or a limit page was returned. Vayulyn blocked it to keep your file intact.",
      fix: id
        ? "Buka di browser, sinkronkan sesi via Extension atau gunakan Refresh Link."
        : "Open in browser, sync session via Extension, or use Refresh Link.",
      severity: "warn",
      canOpenBrowser: true,
      canRetry: true,
    };
  }

  if (
    lower.includes("link expired") ||
    lower.includes("401") ||
    lower.includes("403") ||
    lower.includes("410")
  ) {
    return {
      code: "LINK_EXPIRED",
      title: id ? "Token Link Kedaluwarsa (401/403/410)" : "Download Link Expired",
      explanation: id
        ? "URL bertoken sementara sudah tidak berlaku di server. Progres byte yang sudah terunduh tetap aman."
        : "The temporary signed URL is no longer valid. Your downloaded bytes are safely preserved.",
      fix: id
        ? "Klik 'Open in Browser' atau 'Refresh Link' untuk menempel URL baru tanpa mengulang dari 0%."
        : "Click 'Open in Browser' or 'Refresh Link' to supply a fresh URL and resume.",
      severity: "warn",
      canOpenBrowser: true,
      canRetry: true,
    };
  }

  if (lower.includes("insufficient disk space")) {
    return {
      code: "DISK_FULL",
      title: id ? "Ruang Penyimpanan Tidak Cukup" : "Insufficient Disk Space",
      explanation: id
        ? "Drive tujuan atau folder temp tidak memiliki cukup ruang kosong (+16 MiB margin aman)."
        : "The destination or temp drive lacks free space (including 16 MiB safety margin).",
      fix: id
        ? "Bebaskan ruang atau arahkan Download/Temp Folder ke drive D:\\ di Settings → Save To & Temp."
        : "Free disk space or move Download/Temp directories to another drive in Settings → Save To & Temp.",
      severity: "danger",
      canOpenBrowser: false,
      canRetry: false,
    };
  }

  if (lower.includes("429") || lower.includes("rate limit")) {
    return {
      code: "HTTP_429",
      title: id ? "Server Membatasi Kecepatan (HTTP 429)" : "Rate Limited by Server (HTTP 429)",
      explanation: id
        ? "Terlalu banyak koneksi paralel ke server ini dalam waktu singkat."
        : "Too many simultaneous requests were sent to this host.",
      fix: id
        ? "Turunkan koneksi khusus host ini di Settings → Connection → Per-Host Exceptions (mis. 2–4)."
        : "Add a lower connection limit for this host in Settings → Connection → Per-Host Exceptions (e.g. 2–4).",
      severity: "warn",
      canOpenBrowser: false,
      canRetry: true,
    };
  }

  if (lower.includes("stalled") || lower.includes("timed out") || lower.includes("timeout")) {
    return {
      code: "STALLED",
      title: id ? "Koneksi Macet / Timeout" : "Connection Stalled / Timed Out",
      explanation: id
        ? "Server berhenti mengirim data atau kecepatan jatuh di bawah 1 KiB/s melampaui batas waktu."
        : "The remote server stopped sending bytes or stalled below 1 KiB/s past the timeout window.",
      fix: id
        ? "Cek jaringan Anda lalu klik Retry. Auto-Reconnect Watcher juga akan mencoba ulang otomatis."
        : "Check your connection and click Retry. Auto-Reconnect Watcher will also retry automatically.",
      severity: "warn",
      canOpenBrowser: false,
      canRetry: true,
    };
  }

  if (lower.includes("checksum mismatch")) {
    return {
      code: "CHECKSUM",
      title: id ? "Checksum Tidak Cocok" : "Checksum Mismatch",
      explanation: id
        ? "Hash file hasil unduhan berbeda dari digest ekspektasi. File tidak difinalisasi agar tidak korup."
        : "Downloaded file digest did not match the expected checksum. Finalization was blocked.",
      fix: id
        ? "Gunakan aksi Redownload untuk mengunduh ulang file dari byte 0."
        : "Use Redownload to fetch a clean copy from byte 0.",
      severity: "danger",
      canOpenBrowser: false,
      canRetry: true,
    };
  }

  if (lower.includes("remote file changed") || lower.includes("etag")) {
    return {
      code: "REMOTE_CHANGED",
      title: id ? "File di Server Berubah" : "Remote File Changed",
      explanation: id
        ? "ETag atau ukuran file di server berubah sejak terakhir dijeda."
        : "The file's ETag or size on the server changed while paused.",
      fix: id
        ? "Klik Redownload agar file lama dan baru tidak tercampur."
        : "Click Redownload so old and new bytes are never mixed.",
      severity: "danger",
      canOpenBrowser: false,
      canRetry: false,
    };
  }

  if (lower.includes("size mismatch") || lower.includes("truncated")) {
    return {
      code: "TRUNCATED",
      title: id ? "Ukuran File Tidak Lengkap" : "Downloaded File Incomplete",
      explanation: id
        ? "Jumlah byte akhir di disk tidak sama dengan Content-Length dari server."
        : "Final byte count on disk does not match server Content-Length.",
      fix: id
        ? "Klik Resume atau Redownload untuk melengkapi file."
        : "Click Resume or Redownload to complete the transfer.",
      severity: "danger",
      canOpenBrowser: false,
      canRetry: true,
    };
  }

  if (lower.includes("404") || lower.includes("not found") || lower.includes("deleted")) {
    return {
      code: "NOT_FOUND",
      title: id ? "File Tidak Ditemukan (404)" : "File Not Found (404)",
      explanation: id
        ? "Link mati atau file sudah dihapus dari server hoster."
        : "The link is dead or the file has been removed from the server.",
      fix: id
        ? "Cari mirror atau link alternatif lain untuk file ini."
        : "Use an alternate mirror or updated download link.",
      severity: "danger",
      canOpenBrowser: true,
      canRetry: false,
    };
  }

  if (lower.includes("yt-dlp") || lower.includes("ffmpeg")) {
    return {
      code: "SIDECAR",
      title: id ? "Komponen Media Belum Terpasang" : "Media Sidecar Issue",
      explanation: rawMsg,
      fix: id
        ? "Buka Settings → Resilience & Sidecars lalu klik 1-Click Install untuk yt-dlp / FFmpeg."
        : "Open Settings → Resilience & Sidecars and click 1-Click Install for yt-dlp / FFmpeg.",
      severity: "warn",
      canOpenBrowser: false,
      canRetry: true,
    };
  }

  return {
    code: "NETWORK",
    title: id ? "Kesalahan Transfer" : "Transfer Error",
    explanation: rawMsg,
    fix: id
      ? "Klik Retry untuk melanjutkan dari byte terakhir, atau salin Diagnostic Report di tab Logs."
      : "Click Retry to resume from the last checkpoint, or copy a Diagnostic Report in Logs.",
    severity: "danger",
    canOpenBrowser: false,
    canRetry: true,
  };
}
