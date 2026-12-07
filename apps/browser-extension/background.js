// Vayulyn MV3 Background Service Worker (v0.6.0)
// Fixes & Upgrades:
// 1. Uses `chrome.downloads.onDeterminingFilename` so redirected URLs, filenames,
//    MIME types, and token-based links (GitHub, Drive, MediaFire, CDNs) are always captured.
// 2. Supports BOTH IDM-style Confirmation Dialog (default) and AB DM-style Silent Mode.
// 3. Full Session Cookie + Referer + User-Agent bridging + Chrome Notifications feedback.
// 4. Sniffs HLS (.m3u8), DASH (.mpd), and direct video streams + 1,000+ sites via yt-dlp.
// 5. Right-click "Download Selected Links (Batch)" and "Grab Page Video".

const COMPANION_BASE = "http://127.0.0.1:47892";
const NATIVE_HOST_NAME = "io.github.dealnu.vayulyn";

const EXCLUDED_HOST_PATTERNS = [
  /\.download\.windowsupdate\.com$/i,
  /\.gvt1\.com$/i,
  /msedge\.b\.tlu\.dl\.delivery\.mp\.microsoft\.com$/i,
  /^web\.whatsapp\.com$/i,
];

const EXCLUDED_EXTENSIONS = new Set(["html", "htm", "mhtml", "xhtml", "crx", "xpi"]);

const VIDEO_SITE_PATTERN =
  /(youtube\.com|youtu\.be|tiktok\.com|instagram\.com|vimeo\.com|twitch\.tv|x\.com|twitter\.com|facebook\.com|fb\.watch|dailymotion\.com|bilibili\.com|reddit\.com)/i;

// Per-tab sniffed streams: tabId -> Array<{ url, kind, seenAt }>
const tabMediaMap = new Map();
// Prevent double-handling same download ID
const handledDownloadIds = new Set();

function setupContextMenus() {
  chrome.contextMenus.removeAll(() => {
    chrome.contextMenus.create({
      id: "vayulyn-download-link",
      title: "Download with Vayulyn",
      contexts: ["link", "video", "audio", "image"],
    });
    chrome.contextMenus.create({
      id: "vayulyn-download-selection",
      title: "Download Selected Links with Vayulyn (Batch)",
      contexts: ["selection"],
    });
    chrome.contextMenus.create({
      id: "vayulyn-grab-page-video",
      title: "Grab Video on This Page with Vayulyn",
      contexts: ["page", "video"],
    });
  });
}

chrome.runtime.onInstalled.addListener(() => {
  chrome.storage.local.get(
    {
      interceptEnabled: true,
      silentMode: false,
      floatingBtnEnabled: true,
      minSizeBytes: 50 * 1024,
    },
    (existing) => {
      chrome.storage.local.set(existing);
    }
  );
  setupContextMenus();
});

chrome.runtime.onStartup.addListener(() => {
  setupContextMenus();
});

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
    const text = info.selectionText || "";
    if (!text.trim()) return;
    const ok = await postCompanion("/api/v1/batch", { raw_text: text });
    notifyBrowser(
      ok ? "Opened in Vayulyn Batch LinkGrabber" : "Vayulyn Desktop Offline",
      ok ? "Review and queue your selected links in Vayulyn." : "Start Vayulyn Desktop first."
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

// Sniff HLS (.m3u8), DASH (.mpd), and direct video streams per tab
chrome.webRequest.onBeforeRequest.addListener(
  (details) => {
    if (details.tabId < 0) return;
    const url = details.url;
    if (!/^https?:\/\//i.test(url)) return;

    let kind = null;
    if (/\.m3u8(\?|$)/i.test(url)) kind = "HLS";
    else if (/\.mpd(\?|$)/i.test(url)) kind = "DASH";
    else if (
      (details.type === "media" || /\.(mp4|webm|mkv)(\?|$)/i.test(url)) &&
      !/googlevideo\.com\/videoplayback/i.test(url)
    ) {
      kind = "VIDEO";
    }

    if (!kind) return;

    const list = tabMediaMap.get(details.tabId) || [];
    if (!list.some((item) => item.url === url)) {
      list.unshift({ url, kind, seenAt: Date.now() });
      tabMediaMap.set(details.tabId, list.slice(0, 15));
      chrome.action.setBadgeText({
        tabId: details.tabId,
        text: String(list.length),
      });
      chrome.action.setBadgeBackgroundColor({
        tabId: details.tabId,
        color: "#06b6d4",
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
      if (!settings.interceptEnabled) {
        suggest();
        return;
      }

      if (shouldExcludeDownload(url, item.filename, item.fileSize, settings.minSizeBytes)) {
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

function shouldExcludeDownload(rawUrl, filename, fileSize, minSizeBytes) {
  try {
    const parsed = new URL(rawUrl);
    if (EXCLUDED_HOST_PATTERNS.some((re) => re.test(parsed.hostname))) {
      return true;
    }
    if (typeof fileSize === "number" && fileSize > 0 && fileSize < minSizeBytes) {
      return true;
    }
    const nameToCheck = (filename || parsed.pathname || "").toLowerCase();
    const ext = nameToCheck.includes(".") ? nameToCheck.split(".").pop() : "";
    if (ext && EXCLUDED_EXTENSIONS.has(ext)) {
      return true;
    }
  } catch {
    return true;
  }
  return false;
}

async function getSettings() {
  return chrome.storage.local.get({
    interceptEnabled: true,
    silentMode: false,
    floatingBtnEnabled: true,
    minSizeBytes: 50 * 1024,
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
    return { online: true, version: data.version || "0.6.0" };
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

async function dispatchIntercept({ url, filename, referrerPageUrl, silent }) {
  const headers = await collectSessionHeaders(url, referrerPageUrl);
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
        tabUrl,
        media,
      });
    });
    return true;
  }

  if (msg.type === "UPDATE_SETTINGS") {
    chrome.storage.local.set(msg.patch || {}).then(() => {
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
