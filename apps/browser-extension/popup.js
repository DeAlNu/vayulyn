const statusPill = document.getElementById("status-pill");
const toggleIntercept = document.getElementById("toggle-intercept");
const toggleSilent = document.getElementById("toggle-silent");
const toggleFloating = document.getElementById("toggle-floating");
const grabPageBtn = document.getElementById("grab-page-btn");
const quickUrlInput = document.getElementById("quick-url");
const sendBtn = document.getElementById("send-btn");
const feedback = document.getElementById("feedback");
const mediaList = document.getElementById("media-list");

let activeTabUrl = "";

chrome.runtime.sendMessage({ type: "GET_STATE" }, (state) => {
  if (!state) return;
  activeTabUrl = state.tabUrl || "";
  toggleIntercept.checked = Boolean(state.interceptEnabled);
  toggleSilent.checked = Boolean(state.silentMode);
  toggleFloating.checked = Boolean(state.floatingBtnEnabled);

  if (state.online) {
    statusPill.textContent = `Desktop v${state.version || "0.6"}`;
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
