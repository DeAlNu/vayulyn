const statusPill = document.getElementById("status-pill");
const toggleIntercept = document.getElementById("toggle-intercept");
const toggleSilent = document.getElementById("toggle-silent");
const toggleFloating = document.getElementById("toggle-floating");
const sensitivitySlider = document.getElementById("sensitivity-slider");
const sensitivityBadge = document.getElementById("sensitivity-badge");
const sensitivityDesc = document.getElementById("sensitivity-desc");
const excludedDomainsInput = document.getElementById("excluded-domains");
const grabPageBtn = document.getElementById("grab-page-btn");
const grabLinksBtn = document.getElementById("grab-links-btn");
const syncSessionBtn = document.getElementById("sync-session-btn");
const quickUrlInput = document.getElementById("quick-url");
const sendBtn = document.getElementById("send-btn");
const feedback = document.getElementById("feedback");
const mediaList = document.getElementById("media-list");

let activeTabId = undefined;
let activeTabUrl = "";

function describeSensitivity(val) {
  const n = Number(val);
  if (n <= 0) {
    return {
      badge: "0% • Manual",
      desc: "Auto-interception paused. Use right-click menu or Floating Video Button.",
    };
  }
  if (n < 35) {
    return {
      badge: `${n}% • Rare`,
      desc: "Conservative: captures large files (>=5 MiB) or major archives/installers/videos only.",
    };
  }
  if (n < 75) {
    return {
      badge: `${n}% • Optimal`,
      desc: "Balanced default: captures common files & CDN links (>=50 KiB), skips web pages.",
    };
  }
  if (n < 95) {
    return {
      badge: `${n}% • Aggressive`,
      desc: "High detection: captures files >=5 KiB plus audio/video/document streams.",
    };
  }
  return {
    badge: `${n}% • Catch-All`,
    desc: "Maximum (0 B): intercepts EVERY browser download & sniffs all downloadable assets.",
  };
}

function updateSensitivityUI(val) {
  const info = describeSensitivity(val);
  sensitivityBadge.textContent = info.badge;
  sensitivityDesc.textContent = info.desc;
}

chrome.runtime.sendMessage({ type: "GET_STATE" }, (state) => {
  if (!state) return;
  activeTabId = state.tabId;
  activeTabUrl = state.tabUrl || "";
  toggleIntercept.checked = Boolean(state.interceptEnabled);
  toggleSilent.checked = Boolean(state.silentMode);
  toggleFloating.checked = Boolean(state.floatingBtnEnabled);
  const sens = Number.isFinite(state.sensitivity) ? state.sensitivity : 50;
  sensitivitySlider.value = String(sens);
  updateSensitivityUI(sens);
  excludedDomainsInput.value = state.excludedDomains || "";

  if (state.online) {
    statusPill.textContent = `Desktop v${state.version || "0.10.0"}`;
    statusPill.className = "pill online";
  } else {
    statusPill.textContent = "Desktop Offline";
    statusPill.className = "pill offline";
  }

  renderMedia(state.media || []);
});

toggleIntercept.addEventListener("change", () => {
  chrome.runtime.sendMessage({
    type: "UPDATE_SETTINGS",
    patch: { interceptEnabled: toggleIntercept.checked },
  });
});

toggleSilent.addEventListener("change", () => {
  chrome.runtime.sendMessage({
    type: "UPDATE_SETTINGS",
    patch: { silentMode: toggleSilent.checked },
  });
});

toggleFloating.addEventListener("change", () => {
  chrome.runtime.sendMessage({
    type: "UPDATE_SETTINGS",
    patch: { floatingBtnEnabled: toggleFloating.checked },
  });
});

sensitivitySlider.addEventListener("input", () => {
  const val = Number(sensitivitySlider.value);
  updateSensitivityUI(val);
  chrome.runtime.sendMessage({
    type: "UPDATE_SETTINGS",
    patch: { sensitivity: val },
  });
});

let excludeTimer = null;
excludedDomainsInput.addEventListener("input", () => {
  clearTimeout(excludeTimer);
  excludeTimer = setTimeout(() => {
    chrome.runtime.sendMessage({
      type: "UPDATE_SETTINGS",
      patch: { excludedDomains: excludedDomainsInput.value.trim() },
    });
  }, 300);
});

grabPageBtn.addEventListener("click", () => {
  if (!activeTabUrl || !/^https?:\/\//i.test(activeTabUrl)) {
    feedback.textContent = "Open an HTTP/HTTPS video page first.";
    return;
  }
  feedback.textContent = "Opening Video Grabber in Vayulyn...";
  chrome.runtime.sendMessage(
    { type: "GRAB_PAGE_VIDEO", pageUrl: activeTabUrl },
    (resp) => {
      feedback.textContent =
        resp && resp.ok
          ? "Opened in Vayulyn Desktop!"
          : "Start Vayulyn Desktop first.";
    }
  );
});

grabLinksBtn.addEventListener("click", () => {
  if (activeTabId === undefined) {
    feedback.textContent = "No active web tab detected.";
    return;
  }
  feedback.textContent = "Scanning page links...";
  chrome.runtime.sendMessage(
    { type: "GRAB_PAGE_LINKS", tabId: activeTabId, pageUrl: activeTabUrl },
    (resp) => {
      if (resp && resp.ok) {
        feedback.textContent = "Sent page links to Vayulyn Batch LinkGrabber!";
      } else if (resp && resp.reason === "no_links") {
        feedback.textContent = "No downloadable links found on this tab.";
      } else {
        feedback.textContent = "Start Vayulyn Desktop first.";
      }
    }
  );
});

syncSessionBtn.addEventListener("click", () => {
  if (!activeTabUrl || !/^https?:\/\//i.test(activeTabUrl)) {
    feedback.textContent = "Open the verified HTTP/HTTPS site tab first.";
    return;
  }
  feedback.textContent = "Syncing browser session cookies...";
  chrome.runtime.sendMessage(
    { type: "SYNC_SITE_SESSION", url: activeTabUrl },
    (resp) => {
      if (resp && resp.ok) {
        feedback.textContent = `Synced ${resp.cookieCount} cookie(s) for ${resp.host}!`;
      } else {
        feedback.textContent = "Start Vayulyn Desktop first.";
      }
    }
  );
});

sendBtn.addEventListener("click", () => {
  const url = quickUrlInput.value.trim();
  if (!url) return;
  feedback.textContent = "Sending to Vayulyn...";
  chrome.runtime.sendMessage(
    { type: "SEND_URL", url, referrer: activeTabUrl },
    (resp) => {
      if (resp && resp.ok) {
        feedback.textContent = "Opened in Vayulyn Desktop!";
        quickUrlInput.value = "";
      } else {
        feedback.textContent = "Start Vayulyn Desktop first.";
      }
    }
  );
});

function renderMedia(items) {
  if (!items.length) {
    mediaList.innerHTML =
      '<div class="empty">No streams detected on this tab yet.</div>';
    return;
  }
  mediaList.innerHTML = "";
  for (const item of items) {
    const row = document.createElement("div");
    row.className = "media-item";

    const badge = document.createElement("span");
    badge.className = "badge";
    badge.textContent = item.kind;

    const urlSpan = document.createElement("span");
    urlSpan.className = "media-url";
    urlSpan.textContent = item.url;
    urlSpan.title = item.url;

    const btn = document.createElement("button");
    btn.className = "btn-primary";
    btn.textContent = "Grab";
    btn.addEventListener("click", () => {
      chrome.runtime.sendMessage(
        { type: "SEND_URL", url: item.url, referrer: activeTabUrl },
        (resp) => {
          btn.textContent = resp && resp.ok ? "Sent!" : "Offline";
        }
      );
    });

    row.append(badge, urlSpan, btn);
    mediaList.appendChild(row);
  }
}
