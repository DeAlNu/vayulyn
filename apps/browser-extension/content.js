// Vayulyn IDM-Style Floating "Download with Vayulyn" Video Overlay (v0.6.0)
// Uses bounding-box coordinate hit-testing + play detection so it works reliably
// on YouTube, TikTok, Vimeo, Instagram, X, and all players with overlay <div>s!

(() => {
  let wrap = null;
  let activeVideo = null;
  let hideTimer = null;
  let dismissedForPage = false;
  let enabled = true;

  try {
    chrome.storage.local.get({ floatingBtnEnabled: true }, (res) => {
      enabled = Boolean(res.floatingBtnEnabled);
    });
    chrome.storage.onChanged.addListener((changes) => {
      if (changes.floatingBtnEnabled) {
        enabled = Boolean(changes.floatingBtnEnabled.newValue);
        if (!enabled && wrap) wrap.style.display = "none";
      }
    });
  } catch {
    // Extension context invalidated on reload
  }

  function ensureOverlay() {
    if (wrap) return wrap;
    const container = document.createElement("div");
    container.className = "vayulyn-float-wrap";
    container.style.display = "none";

    const btn = document.createElement("button");
    btn.type = "button";
    btn.className = "vayulyn-float-btn";
    btn.innerHTML =
      '<span class="vayulyn-float-dot"></span><span class="vayulyn-float-label">Download with Vayulyn</span>';

    const closeBtn = document.createElement("button");
    closeBtn.type = "button";
    closeBtn.className = "vayulyn-float-close";
    closeBtn.title = "Hide on this page";
    closeBtn.textContent = "×";
    closeBtn.addEventListener("click", (e) => {
      e.preventDefault();
      e.stopPropagation();
      dismissedForPage = true;
      container.style.display = "none";
    });

    container.addEventListener("mouseenter", () => {
      if (hideTimer) clearTimeout(hideTimer);
    });
    container.addEventListener("mouseleave", () => {
      scheduleHide();
    });

    btn.addEventListener("click", (e) => {
      e.preventDefault();
      e.stopPropagation();
      const label = btn.querySelector(".vayulyn-float-label");
      const videoSrc =
        activeVideo &&
        activeVideo.currentSrc &&
        /^https?:\/\//i.test(activeVideo.currentSrc)
          ? activeVideo.currentSrc
          : null;

      if (label) label.textContent = "Opening Vayulyn...";
      try {
        chrome.runtime.sendMessage(
          {
            type: "GRAB_PAGE_VIDEO",
            videoSrc,
            pageUrl: window.location.href,
            title: document.title || "video",
          },
          (resp) => {
            if (label) {
              label.textContent =
                resp && resp.ok
                  ? "Sent to Vayulyn!"
                  : "Start Vayulyn Desktop";
            }
            setTimeout(() => {
              if (label) label.textContent = "Download with Vayulyn";
            }, 2400);
          }
        );
      } catch {
        if (label) label.textContent = "Reload Tab";
      }
    });

    container.append(btn, closeBtn);
    document.documentElement.appendChild(container);
    wrap = container;
    return container;
  }

  function findVisibleVideos() {
    const videos = Array.from(document.querySelectorAll("video"));
    return videos.filter((v) => {
      const r = v.getBoundingClientRect();
      return (
        r.width >= 200 &&
        r.height >= 120 &&
        r.bottom > 0 &&
        r.top < window.innerHeight &&
        r.right > 0 &&
        r.left < window.innerWidth
      );
    });
  }

  function positionOverVideo(video) {
    if (!enabled || dismissedForPage) return;
    const rect = video.getBoundingClientRect();
    if (rect.width < 200 || rect.height < 120) return;
    const el = ensureOverlay();
    const top = Math.max(10, Math.min(window.innerHeight - 44, rect.top + 12));
    const left = Math.max(10, Math.min(window.innerWidth - 220, rect.right - 210));
    el.style.top = `${top}px`;
    el.style.left = `${left}px`;
    el.style.display = "inline-flex";
  }

  function scheduleHide() {
    if (hideTimer) clearTimeout(hideTimer);
    hideTimer = setTimeout(() => {
      if (wrap) wrap.style.display = "none";
    }, 1800);
  }

  // Coordinate-based hit testing bypasses transparent player overlay <div>s!
  let lastMoveTs = 0;
  document.addEventListener(
    "mousemove",
    (e) => {
      if (!enabled || dismissedForPage) return;
      const now = Date.now();
      if (now - lastMoveTs < 90) return;
      lastMoveTs = now;

      const x = e.clientX;
      const y = e.clientY;
      const videos = findVisibleVideos();
      for (const v of videos) {
        const r = v.getBoundingClientRect();
        if (x >= r.left && x <= r.right && y >= r.top && y <= r.bottom) {
          if (hideTimer) clearTimeout(hideTimer);
          activeVideo = v;
          positionOverVideo(v);
          return;
        }
      }
      if (wrap && wrap.style.display !== "none" && !wrap.matches(":hover")) {
        scheduleHide();
      }
    },
    { passive: true }
  );

  // Also auto-surface briefly when a video starts playing
  document.addEventListener(
    "play",
    (e) => {
      if (!enabled || dismissedForPage) return;
      if (e.target instanceof HTMLVideoElement) {
        activeVideo = e.target;
        positionOverVideo(e.target);
        scheduleHide();
      }
    },
    true
  );

  window.addEventListener(
    "scroll",
    () => {
      if (activeVideo && wrap && wrap.style.display !== "none") {
        positionOverVideo(activeVideo);
      }
    },
    { passive: true }
  );

  // JDownloader-Pro DOM Link Collector: extracts resolved absolute URLs from selection or full page
  chrome.runtime.onMessage.addListener((msg, _sender, sendResponse) => {
    if (msg.type !== "COLLECT_PAGE_LINKS") return false;
    const urls = new Set();

    const addResolved = (raw) => {
      if (!raw || typeof raw !== "string") return;
      try {
        const abs = new URL(raw, window.location.href).href;
        if (/^https?:\/\//i.test(abs)) urls.add(abs);
      } catch {
        // Ignore invalid relative URLs
      }
    };

    let rootNodes = [document];
    if (msg.selectionOnly) {
      const sel = window.getSelection();
      if (sel && sel.rangeCount > 0) {
        const frag = sel.getRangeAt(0).cloneContents();
        rootNodes = [frag];
      }
    }

    for (const root of rootNodes) {
      root.querySelectorAll?.("a[href]").forEach((el) => addResolved(el.getAttribute("href")));
      root.querySelectorAll?.("video[src], audio[src], source[src]").forEach((el) =>
        addResolved(el.getAttribute("src"))
      );
      root.querySelectorAll?.("[data-download-url], [data-url], [data-href]").forEach((el) => {
        addResolved(el.getAttribute("data-download-url"));
        addResolved(el.getAttribute("data-url"));
        addResolved(el.getAttribute("data-href"));
      });
    }

    sendResponse({ rawText: Array.from(urls).join("\n"), count: urls.size });
    return true;
  });
})();
