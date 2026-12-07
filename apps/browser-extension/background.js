// Vayulyn MV3 Background Service Worker
// Features:
// 1. Context-Aware Download Interception (skips tiny assets & OS/browser auto-updaters).
// 2. Full Session Cookie + Referer + User-Agent bridging to Vayulyn Desktop.
// 3. Real-time HLS (.m3u8) and DASH (.mpd) media stream sniffer per tab.
// 4. Right-click "Download with Vayulyn" context menu.

const COMPANION_BASE = "http://127.0.0.1:47892";
const NATIVE_HOST_NAME = "io.github.dealnu.vayulyn";

// Modern exclusion patterns (OS/browser updaters, DRM CDM, tiny web notification audio)
const EXCLUDED_HOST_PATTERNS = [
  /\.download\.windowsupdate\.com$/i,
  /\.gvt1\.com$/i,
  /msedge\.b\.tlu\.dl\.delivery\.mp\.microsoft\.com$/i,
  /^web\.whatsapp\.com$/i,
];

const INTERCEPT_EXTENSIONS = new Set([
  "zip", "rar", "7z", "tar", "gz", "xz", "zst",
  "exe", "msi", "apk", "iso", "img", "dmg", "deb", "rpm", "appimage",
  "mp4", "mkv", "webm", "mov", "avi", "mp3", "flac", "wav",
  "pdf", "epub", "bin",
]);

// Per-tab sniffed HLS/DASH media streams: tabId -> Array<{ url, kind, seenAt }>
const tabMediaMap = new Map();

chrome.runtime.onInstalled.addListener(() => {
  chrome.storage.local.set({ interceptEnabled: true, minSizeBytes: 512 * 1024 });
  chrome.contextMenus.create({
    id: "vayulyn-download-link",
    title: "Download with Vayulyn",
    contexts: ["link", "video", "audio", "image"],
  });
});

chrome.contextMenus.onClicked.addListener(async (info, tab) => {
  if (info.menuItemId !== "vayulyn-download-link") return;
  const targetUrl = info.linkUrl || info.srcUrl;
  if (!targetUrl || !/^https?:\/\//i.test(targetUrl)) return;
  await dispatchToVayulyn(targetUrl, undefined, tab?.url);
});

// Sniff HLS (.m3u8) and DASH (.mpd) stream manifests
chrome.webRequest.onBeforeRequest.addListener(
  (details) => {
    if (details.tabId < 0) return;
    const url = details.url;
    const isHls = /\.m3u8(\?|$)/i.test(url);
    const isDash = /\.mpd(\?|$)/i.test(url);
    if (!isHls && !isDash) return;

    const list = tabMediaMap.get(details.tabId) || [];
    if (!list.some((item) => item.url === url)) {
      list.unshift({
        url,
        kind: isHls ? "HLS" : "DASH",
        seenAt: Date.now(),
      });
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

// Context-Aware Download Interception
chrome.downloads.onCreated.addListener(async (item) => {
  const url = item.finalUrl || item.url;
  if (!url || !/^https?:\/\//i.test(url)) return;

  const settings = await chrome.storage.local.get({
    interceptEnabled: true,
    minSizeBytes: 512 * 1024,
  });
  if (!settings.interceptEnabled) return;

  if (shouldExclude(url, item.totalBytes, settings.minSizeBytes)) return;

  const healthy = await isCompanionOnline();
  if (!healthy) return;

  const ok = await dispatchToVayulyn(url, item.filename || undefined, item.referrer || undefined);
  if (ok) {
    try {
      await chrome.downloads.cancel(item.id);
      await chrome.downloads.erase({ id: item.id });
    } catch {
      // Ignore race if browser already finished tiny redirect
    }
  }
});

function shouldExclude(rawUrl, totalBytes, minSizeBytes) {
  try {
    const parsed = new URL(rawUrl);
    if (EXCLUDED_HOST_PATTERNS.some((re) => re.test(parsed.hostname))) {
      return true;
    }
    if (typeof totalBytes === "number" && totalBytes > 0 && totalBytes < minSizeBytes) {
      return true;
    }
    const ext = parsed.pathname.split(".").pop()?.toLowerCase() || "";
    if (totalBytes === -1 && ext && !INTERCEPT_EXTENSIONS.has(ext)) {
      return true;
    }
  } catch {
    return true;
  }
  return false;
}

async function collectSessionHeaders(targetUrl, referrerUrl) {
  const headers = {
    "User-Agent": navigator.userAgent,
  };
  if (referrerUrl) {
    headers["Referer"] = referrerUrl;
  }
  try {
    const cookies = await chrome.cookies.getAll({ url: targetUrl });
    if (cookies.length > 0) {
      headers["Cookie"] = cookies.map((c) => `${c.name}=${c.value}`).join("; ");
    }
  } catch {
    // Proceed without cookies if restricted
  }
  return headers;
}

async function isCompanionOnline() {
  try {
    const res = await fetch(`${COMPANION_BASE}/api/v1/health`, {
      method: "GET",
      signal: AbortSignal.timeout(800),
    });
    return res.ok;
  } catch {
    return false;
  }
}

async function dispatchToVayulyn(url, filename, referrerPageUrl) {
  const headers = await collectSessionHeaders(url, referrerPageUrl);
  const payload = {
    url,
    filename,
    referrer_page_url: referrerPageUrl,
    headers,
  };

  try {
    const res = await fetch(`${COMPANION_BASE}/api/v1/enqueue`, {
      method: "POST",
      headers: { "Content-Type": "application/json" },
      body: JSON.stringify(payload),
    });
    if (res.ok) return true;
  } catch {
    // Fallback to stdio Native Messaging Host if configured
  }

  return new Promise((resolve) => {
    try {
      chrome.runtime.sendNativeMessage(
        NATIVE_HOST_NAME,
        { action: "enqueue", ...payload },
        (resp) => {
          resolve(Boolean(resp && resp.ok));
        }
      );
    } catch {
      resolve(false);
    }
  });
}

// Popup message bridge
chrome.runtime.onMessage.addListener((msg, _sender, sendResponse) => {
  if (msg.type === "GET_STATE") {
    Promise.all([
      isCompanionOnline(),
      chrome.storage.local.get({ interceptEnabled: true }),
      chrome.tabs.query({ active: true, currentWindow: true }),
    ]).then(([online, storage, tabs]) => {
      const tabId = tabs[0]?.id;
      const media = tabId !== undefined ? tabMediaMap.get(tabId) || [] : [];
      sendResponse({
        online,
        interceptEnabled: storage.interceptEnabled,
        tabUrl: tabs[0]?.url || "",
        media,
      });
    });
    return true;
  }

  if (msg.type === "SET_INTERCEPT") {
    chrome.storage.local.set({ interceptEnabled: Boolean(msg.enabled) }).then(() => {
      sendResponse({ ok: true });
    });
    return true;
  }

  if (msg.type === "SEND_URL") {
    dispatchToVayulyn(msg.url, undefined, msg.referrer).then((ok) => {
      sendResponse({ ok });
    });
    return true;
  }

  if (msg.type === "GRAB_PAGE_VIDEO") {
    const tabId = _sender.tab?.id;
    const sniffed = tabId !== undefined ? tabMediaMap.get(tabId) || [] : [];
    const targetUrl = sniffed[0]?.url || msg.videoSrc || msg.pageUrl;
    const isDirectOrStream = Boolean(sniffed[0]?.url || msg.videoSrc);

    const endpoint = isDirectOrStream ? "/api/v1/enqueue" : "/api/v1/media";
    collectSessionHeaders(targetUrl, msg.pageUrl).then(async (headers) => {
      try {
        const res = await fetch(`${COMPANION_BASE}${endpoint}`, {
          method: "POST",
          headers: { "Content-Type": "application/json" },
          body: JSON.stringify({
            url: targetUrl,
            referrer_page_url: msg.pageUrl,
            headers,
          }),
        });
        sendResponse({ ok: res.ok });
      } catch {
        sendResponse({ ok: false });
      }
    });
    return true;
  }
  return false;
});
