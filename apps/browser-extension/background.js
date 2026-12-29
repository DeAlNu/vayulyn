// Vayulyn MV3 Background Service Worker (v0.7.0)
// Features:
// 1. Auto-Detect Sensitivity Slider (0% Manual -> 50% Optimal Default -> 100% Catch-All).
// 2. Uses `chrome.downloads.onDeterminingFilename` so redirected URLs, filenames,
//    MIME types, and token-based links (GitHub, Drive, MediaFire, CDNs) are reliably captured.
// 3. Supports BOTH IDM-style Confirmation Dialog (default) and AB DM-style Silent Mode.
// 4. Full Session Cookie + Referer + User-Agent bridging + custom excluded domains.
// 5. Sniffs HLS (.m3u8), DASH (.mpd), video/audio streams + 1,000+ sites via yt-dlp.
// 6. JDownloader-Pro DOM/HTML Page & Selection LinkGrabber -> Vayulyn Batch Verifier.

const COMPANION_BASE = "http://127.0.0.1:47892";
const NATIVE_HOST_NAME = "io.github.dealnu.vayulyn";

const EXCLUDED_HOST_PATTERNS = [
  /\.download\.windowsupdate\.com$/i,
  /\.gvt1\.com$/i,
  /msedge\.b\.tlu\.dl\.delivery\.mp\.microsoft\.com$/i,
];

const CONSERVATIVE_EXTENSIONS = new Set([
  "zip", "rar", "7z", "tar", "gz", "xz", "bz2", "zst",
  "exe", "msi", "msix", "dmg", "pkg", "deb", "rpm", "appimage", "apk", "iso", "img",
  "mp4", "mkv", "webm", "mov", "avi", "flv", "ts",
  "mp3", "flac", "wav", "m4a", "ogg", "opus",
  "pdf", "epub", "docx", "xlsx", "pptx",
]);

const DEFAULT_EXCLUDED_EXTENSIONS = new Set([
  "html", "htm", "mhtml", "xhtml", "crx", "xpi", "css", "js", "mjs",
]);

const VIDEO_SITE_PATTERN =
  /(youtube\.com|youtu\.be|tiktok\.com|instagram\.com|vimeo\.com|twitch\.tv|x\.com|twitter\.com|facebook\.com|fb\.watch|dailymotion\.com|bilibili\.com|reddit\.com)/i;

// Per-tab sniffed streams/assets: tabId -> Array<{ url, kind, seenAt }>
const tabMediaMap = new Map();
// Prevent double-handling same download ID
const handledDownloadIds = new Set();
// Cached sensitivity for synchronous webRequest listener
let cachedSensitivity = 50;

function syncCachedSettings() {
  chrome.storage.local.get({ sensitivity: 50 }, (res) => {
    cachedSensitivity = Number.isFinite(res.sensitivity) ? Number(res.sensitivity) : 50;
  });
}

chrome.storage.onChanged.addListener((changes) => {
  if (changes.sensitivity) {
    cachedSensitivity = Number(changes.sensitivity.newValue ?? 50);
  }
});

function setupContextMenus() {
  chrome.contextMenus.removeAll(() => {
    chrome.contextMenus.create({
      id: "vayulyn-download-link",
      title: "Download with Vayulyn",
      contexts: ["link", "video", "audio", "image"],
    });
    chrome.contextMenus.create({
      id: "vayulyn-download-selection",
      title: "Grab Selected Links / HTML with Vayulyn (Batch)",
      contexts: ["selection"],
    });
    chrome.contextMenus.create({
      id: "vayulyn-grab-page-links",
      title: "Grab All Downloadable Links on Page (Batch)",
      contexts: ["page"],
    });
    chrome.contextMenus.create({
      id: "vayulyn-grab-page-video",
      title: "Grab Video on This Page with Vayulyn",
      contexts: ["page", "video"],
    });
    chrome.contextMenus.create({
      id: "vayulyn-sync-session",
      title: "Sync This Site's Session (Cookies) to Vayulyn",
      contexts: ["page"],
    });
  });
}

chrome.runtime.onInstalled.addListener(() => {
  chrome.storage.local.get(
    {
      interceptEnabled: true,
      silentMode: false,
      floatingBtnEnabled: true,
      sensitivity: 50,
      excludedDomains: "web.whatsapp.com",
    },
    (existing) => {
      chrome.storage.local.set(existing);
      cachedSensitivity = Number(existing.sensitivity ?? 50);
    }
  );
  setupContextMenus();
});

chrome.runtime.onStartup.addListener(() => {
  syncCachedSettings();
  setupContextMenus();
});

syncCachedSettings();

async function collectDomLinksFromTab(tabId, selectionOnly) {
  if (tabId === undefined || tabId < 0) return "";
  try {
    const resp = await chrome.tabs.sendMessage(tabId, {
      type: "COLLECT_PAGE_LINKS",
      selectionOnly: Boolean(selectionOnly),
    });
    return resp && typeof resp.rawText === "string" ? resp.rawText : "";
  } catch {
    return "";
  }
}

chrome.contextMenus.onClicked.addListener(async (info, tab) => {
  if (info.menuItemId === "vayulyn-download-link") {
    const targetUrl = info.linkUrl || info.srcUrl;
    if (!targetUrl || !/^https?:\/\//i.test(targetUrl)) return;
    const settings = await getSettings();
    const ok = await dispatchIntercept({
      url: targetUrl,
      referrerPageUrl: tab?.url,
      silent: settings.silentMode,
    });
    notifyBrowser(
      ok ? "Sent to Vayulyn" : "Vayulyn Desktop Offline",
      ok ? targetUrl : "Start Vayulyn Desktop to capture downloads."
    );
    return;
  }

  if (info.menuItemId === "vayulyn-download-selection") {
    const domLinks = await collectDomLinksFromTab(tab?.id, true);
    const combined = [domLinks, info.selectionText || ""].filter(Boolean).join("\n");
    if (!combined.trim()) return;
    if (tab?.url && /^https?:\/\//i.test(tab.url)) {
      void syncDomainSessionToCompanion(tab.url, tab.url);
    }
    const ok = await postCompanion("/api/v1/batch", { raw_text: combined });
    notifyBrowser(
      ok ? "Opened in Vayulyn Batch LinkGrabber" : "Vayulyn Desktop Offline",
      ok ? "Verify & select links in Vayulyn Desktop." : "Start Vayulyn Desktop first."
    );
    return;
  }

  if (info.menuItemId === "vayulyn-grab-page-links") {
    const domLinks = await collectDomLinksFromTab(tab?.id, false);
    if (!domLinks.trim()) {
      notifyBrowser("No Links Found", "No downloadable links detected on this page.");
      return;
    }
    if (tab?.url && /^https?:\/\//i.test(tab.url)) {
      void syncDomainSessionToCompanion(tab.url, tab.url);
    }
    const ok = await postCompanion("/api/v1/batch", { raw_text: domLinks });
    notifyBrowser(
      ok ? "Page Links Sent to Vayulyn" : "Vayulyn Desktop Offline",
      ok ? "Click Verify All Links in Vayulyn to inspect." : "Start Vayulyn Desktop first."
    );
    return;
  }

  if (info.menuItemId === "vayulyn-sync-session") {
    const pageUrl = tab?.url || info.pageUrl;
    if (!pageUrl || !/^https?:\/\//i.test(pageUrl)) return;
    const res = await syncDomainSessionToCompanion(pageUrl, pageUrl);
    notifyBrowser(
      res.ok ? "Session Synced to Vayulyn" : "Vayulyn Desktop Offline",
      res.ok
        ? `Synced ${res.cookieCount} cookie(s) for ${res.host}.`
        : "Start Vayulyn Desktop first."
    );
    return;
  }

  if (info.menuItemId === "vayulyn-grab-page-video") {
    const pageUrl = tab?.url || info.pageUrl;
    if (!pageUrl || !/^https?:\/\//i.test(pageUrl)) return;
    const ok = await postCompanion("/api/v1/media", {
      url: pageUrl,
      referrer_page_url: pageUrl,
      headers: await collectSessionHeaders(pageUrl, pageUrl),
    });
    notifyBrowser(
      ok ? "Opening Video Grabber in Vayulyn" : "Vayulyn Desktop Offline",
      ok ? "Fetching available qualities..." : "Start Vayulyn Desktop first."
    );
  }
});

// Sniff HLS (.m3u8), DASH (.mpd), direct video/audio, and (at high sensitivity) downloadable assets
chrome.webRequest.onBeforeRequest.addListener(
  (details) => {
    if (details.tabId < 0) return;
    const url = details.url;
    if (!/^https?:\/\//i.test(url)) return;
    if (cachedSensitivity <= 0) return;

    let kind = null;
    if (/\.m3u8(\?|$)/i.test(url)) kind = "HLS";
    else if (/\.mpd(\?|$)/i.test(url)) kind = "DASH";
    else if (
      (details.type === "media" || /\.(mp4|webm|mkv|mov)(\?|$)/i.test(url)) &&
      !/googlevideo\.com\/videoplayback/i.test(url)
    ) {
      kind = "VIDEO";
    } else if (
      cachedSensitivity >= 65 &&
      /\.(mp3|m4a|flac|ogg|opus|wav|aac)(\?|$)/i.test(url)
    ) {
      kind = "AUDIO";
    } else if (
      cachedSensitivity >= 90 &&
      /\.(zip|rar|7z|pdf|exe|msi|iso|apk|dmg|tar\.gz)(\?|$)/i.test(url)
    ) {
      kind = "FILE";
    }

    if (!kind) return;

    const list = tabMediaMap.get(details.tabId) || [];
    if (!list.some((item) => item.url === url)) {
      list.unshift({ url, kind, seenAt: Date.now() });
      tabMediaMap.set(details.tabId, list.slice(0, 25));
      chrome.action.setBadgeText({
        tabId: details.tabId,
        text: String(list.length),
      });
      chrome.action.setBadgeBackgroundColor({
        tabId: details.tabId,
        color: "#2563eb",
      });
    }
  },
  { urls: ["<all_urls>"] }
);

chrome.tabs.onRemoved.addListener((tabId) => {
  tabMediaMap.delete(tabId);
});

chrome.tabs.onUpdated.addListener((tabId, changeInfo) => {
  if (changeInfo.status === "loading") {
    tabMediaMap.delete(tabId);
    chrome.action.setBadgeText({ tabId, text: "" });
  }
});

// Primary Download Interception via onDeterminingFilename (has finalUrl, filename, mime & fileSize!)
chrome.downloads.onDeterminingFilename.addListener((item, suggest) => {
  const url = item.finalUrl || item.url;
  if (!url || !/^https?:\/\//i.test(url) || handledDownloadIds.has(item.id)) {
    suggest();
    return;
  }

  handledDownloadIds.add(item.id);
  setTimeout(() => handledDownloadIds.delete(item.id), 30_000);

  (async () => {
    try {
      const settings = await getSettings();
      const sensitivity = Number(settings.sensitivity ?? 50);
      if (!settings.interceptEnabled || sensitivity <= 0) {
        suggest();
        return;
      }

      if (
        shouldExcludeDownload(
          url,
          item.filename,
          item.fileSize,
          sensitivity,
          settings.excludedDomains || ""
        )
      ) {
        suggest();
        return;
      }

      const health = await checkCompanionHealth();
      if (!health.online) {
        suggest();
        return;
      }

      const ok = await dispatchIntercept({
        url,
        filename: item.filename || undefined,
        referrerPageUrl: item.referrer || undefined,
        silent: settings.silentMode,
      });

      if (ok) {
        try {
          await chrome.downloads.cancel(item.id);
          await chrome.downloads.erase({ id: item.id });
        } catch {
          // Ignore if already canceled
        }
        notifyBrowser(
          settings.silentMode ? "Downloading in Vayulyn" : "Confirm Download in Vayulyn",
          item.filename || url
        );
      } else {
        suggest();
      }
    } catch {
      suggest();
    }
  })();

  // Return true to indicate we will handle `suggest` asynchronously.
  return true;
});

function shouldExcludeDownload(rawUrl, filename, fileSize, sensitivity, excludedDomainsRaw) {
  try {
    const parsed = new URL(rawUrl);
    const host = parsed.hostname.toLowerCase();

    if (EXCLUDED_HOST_PATTERNS.some((re) => re.test(host))) {
      return true;
    }

    const customExcluded = String(excludedDomainsRaw || "")
      .split(/[\s,;]+/)
      .map((d) => d.trim().toLowerCase())
      .filter(Boolean);
    if (customExcluded.some((d) => host === d || host.endsWith(`.${d}`))) {
      return true;
    }

    const nameToCheck = (filename || parsed.pathname || "").toLowerCase();
    const cleanName = nameToCheck.split("?")[0].split("#")[0];
    const ext = cleanName.includes(".") ? cleanName.split(".").pop() : "";
    const knownSize = typeof fileSize === "number" && fileSize > 0 ? fileSize : null;

    // 100% Maximum Sensitivity: catch literally everything downloadable (0 B threshold)
    if (sensitivity >= 95) {
      return false;
    }

    // 75% - 94% Aggressive: 5 KiB threshold, only skip browser extension packages (.crx/.xpi)
    if (sensitivity >= 75) {
      if (knownSize !== null && knownSize < 5 * 1024) return true;
      if (ext === "crx" || ext === "xpi") return true;
      return false;
    }

    // 35% - 74% Optimal Default (50%): 50 KiB threshold, skip web pages/scripts
    if (sensitivity >= 35) {
      if (knownSize !== null && knownSize < 50 * 1024) return true;
      if (ext && DEFAULT_EXCLUDED_EXTENSIONS.has(ext)) return true;
      return false;
    }

    // 1% - 34% Conservative / Rare: only >= 5 MiB OR classic downloadable extensions
    if (knownSize !== null && knownSize >= 5 * 1024 * 1024) {
      return false;
    }
    if (ext && CONSERVATIVE_EXTENSIONS.has(ext)) {
      if (knownSize !== null && knownSize < 256 * 1024) return true;
      return false;
    }
    return true;
  } catch {
    return true;
  }
}

async function getSettings() {
  return chrome.storage.local.get({
    interceptEnabled: true,
    silentMode: false,
    floatingBtnEnabled: true,
    sensitivity: 50,
    excludedDomains: "web.whatsapp.com",
  });
}

async function collectSessionHeaders(targetUrl, referrerUrl) {
  const headers = {
    "User-Agent": navigator.userAgent,
  };
  if (referrerUrl && /^https?:\/\//i.test(referrerUrl)) {
    headers["Referer"] = referrerUrl;
  }
  try {
    const cookies = await chrome.cookies.getAll({ url: targetUrl });
    if (cookies.length > 0) {
      headers["Cookie"] = cookies.map((c) => `${c.name}=${c.value}`).join("; ");
    }
  } catch {
    // Proceed without cookies if browser restricts them
  }
  return headers;
}

async function checkCompanionHealth() {
  try {
    const res = await fetch(`${COMPANION_BASE}/api/v1/health`, {
      method: "GET",
      signal: AbortSignal.timeout(1000),
    });
    if (!res.ok) return { online: false, version: null };
    const data = await res.json();
    return { online: true, version: data.version || "0.7.0" };
  } catch {
    return { online: false, version: null };
  }
}

async function postCompanion(path, bodyObj) {
  try {
    const res = await fetch(`${COMPANION_BASE}${path}`, {
      method: "POST",
      headers: { "Content-Type": "application/json" },
      body: JSON.stringify(bodyObj),
      signal: AbortSignal.timeout(4000),
    });
    return res.ok;
  } catch {
    return false;
  }
}

async function syncDomainSessionToCompanion(targetUrl, referrerUrl) {
  try {
    const parsed = new URL(targetUrl);
    const host = parsed.hostname.toLowerCase();
    const cookies = await chrome.cookies.getAll({ url: targetUrl });
    const headers = {
      "User-Agent": navigator.userAgent,
    };
    if (referrerUrl && /^https?:\/\//i.test(referrerUrl)) {
      headers["Referer"] = referrerUrl;
    }
    if (cookies.length > 0) {
      headers["Cookie"] = cookies.map((c) => `${c.name}=${c.value}`).join("; ");
    }
    const ok = await postCompanion("/api/v1/session", {
      host,
      url: targetUrl,
      headers,
      cookie_count: cookies.length,
    });
    return { ok, host, cookieCount: cookies.length };
  } catch {
    return { ok: false, host: "", cookieCount: 0 };
  }
}

async function dispatchIntercept({ url, filename, referrerPageUrl, silent }) {
  const headers = await collectSessionHeaders(url, referrerPageUrl);
  // Keep domain session cache warm whenever an authenticated/verified browser download passes through.
  if (headers["Cookie"]) {
    void postCompanion("/api/v1/session", {
      host: new URL(url).hostname.toLowerCase(),
      url,
      headers,
      cookie_count: headers["Cookie"].split(";").length,
    });
  }
  const payload = {
    url,
    filename,
    referrer_page_url: referrerPageUrl,
    headers,
    silent: Boolean(silent),
  };

  const ok = await postCompanion("/api/v1/intercept", payload);
  if (ok) return true;

  // Fallback to stdio Native Messaging Host if registered
  return new Promise((resolve) => {
    try {
      chrome.runtime.sendNativeMessage(
        NATIVE_HOST_NAME,
        { action: "enqueue", ...payload },
        (resp) => resolve(Boolean(resp && resp.ok))
      );
    } catch {
      resolve(false);
    }
  });
}

function notifyBrowser(title, message) {
  try {
    chrome.notifications.create({
      type: "basic",
      iconUrl: "data:image/png;base64,iVBORw0KGgoAAAANSUhEUgAAAAEAAAABCAYAAAAfFcSJAAAADUlEQVR42mNk+M9QDwADhgGAWjR9awAAAABJRU5ErkJggg==",
      title,
      message: String(message || "").slice(0, 140),
    });
  } catch {
    // Non-fatal
  }
}

// Message handler for Popup & Content Script
chrome.runtime.onMessage.addListener((msg, sender, sendResponse) => {
  if (msg.type === "GET_STATE") {
    Promise.all([
      checkCompanionHealth(),
      getSettings(),
      chrome.tabs.query({ active: true, currentWindow: true }),
    ]).then(([health, settings, tabs]) => {
      const tabId = tabs[0]?.id;
      const tabUrl = tabs[0]?.url || "";
      const media = tabId !== undefined ? tabMediaMap.get(tabId) || [] : [];
      sendResponse({
        online: health.online,
        version: health.version,
        interceptEnabled: settings.interceptEnabled,
        silentMode: settings.silentMode,
        floatingBtnEnabled: settings.floatingBtnEnabled,
        sensitivity: Number(settings.sensitivity ?? 50),
        excludedDomains: settings.excludedDomains || "",
        tabId,
        tabUrl,
        media,
      });
    });
    return true;
  }

  if (msg.type === "UPDATE_SETTINGS") {
    chrome.storage.local.set(msg.patch || {}).then(() => {
      if (msg.patch && msg.patch.sensitivity !== undefined) {
        cachedSensitivity = Number(msg.patch.sensitivity);
      }
      sendResponse({ ok: true });
    });
    return true;
  }

  if (msg.type === "SEND_URL") {
    getSettings().then(async (settings) => {
      const ok = await dispatchIntercept({
        url: msg.url,
        referrerPageUrl: msg.referrer,
        silent: settings.silentMode,
      });
      sendResponse({ ok });
    });
    return true;
  }

  if (msg.type === "GRAB_PAGE_LINKS") {
    (async () => {
      const domLinks = await collectDomLinksFromTab(msg.tabId, false);
      if (!domLinks.trim()) {
        sendResponse({ ok: false, reason: "no_links" });
        return;
      }
      if (msg.pageUrl && /^https?:\/\//i.test(msg.pageUrl)) {
        void syncDomainSessionToCompanion(msg.pageUrl, msg.pageUrl);
      }
      const ok = await postCompanion("/api/v1/batch", { raw_text: domLinks });
      sendResponse({ ok });
    })();
    return true;
  }

  if (msg.type === "SYNC_SITE_SESSION") {
    (async () => {
      const res = await syncDomainSessionToCompanion(msg.url, msg.url);
      sendResponse(res);
    })();
    return true;
  }

  if (msg.type === "GRAB_PAGE_VIDEO") {
    const tabId = sender.tab?.id;
    const pageUrl = msg.pageUrl || sender.tab?.url || "";
    const sniffed = tabId !== undefined ? tabMediaMap.get(tabId) || [] : [];

    // On major video platforms (YouTube, TikTok, Vimeo, IG, X, etc.), ALWAYS route
    // the page URL to Vayulyn's yt-dlp Video Grabber so full 1080p/4K/MP3 qualities work!
    const useYtdlpMedia =
      VIDEO_SITE_PATTERN.test(pageUrl) ||
      (!sniffed[0]?.url && !msg.videoSrc);

    (async () => {
      if (useYtdlpMedia) {
        const headers = await collectSessionHeaders(pageUrl, pageUrl);
        const ok = await postCompanion("/api/v1/media", {
          url: pageUrl,
          referrer_page_url: pageUrl,
          headers,
        });
        sendResponse({ ok, mode: "media" });
      } else {
        const targetUrl = sniffed[0]?.url || msg.videoSrc;
        const ok = await dispatchIntercept({
          url: targetUrl,
          referrerPageUrl: pageUrl,
          silent: false,
        });
        sendResponse({ ok, mode: "stream" });
      }
    })();
    return true;
  }

  return false;
});
