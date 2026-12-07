// Vayulyn IDM-Style Floating "Download this video" Overlay
// Attaches a lightweight floating button near hovered <video> elements so users
// can send detected HLS/DASH streams or media pages to Vayulyn Desktop in 1 click.

(() => {
  let activeBtn = null;
  let activeVideo = null;
  let hideTimer = null;

  function ensureButton() {
    if (activeBtn) return activeBtn;
    const btn = document.createElement("button");
    btn.type = "button";
    btn.className = "vayulyn-float-btn";
    btn.style.display = "none";
    btn.innerHTML = '<span class="vayulyn-float-dot"></span><span class="vayulyn-float-label">Download with Vayulyn</span>';

    btn.addEventListener("mouseenter", () => {
      if (hideTimer) clearTimeout(hideTimer);
    });
    btn.addEventListener("mouseleave", () => {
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

      if (label) label.textContent = "Sending...";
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
              resp && resp.ok ? "Sent to Vayulyn!" : "Open Vayulyn Desktop";
          }
          setTimeout(() => {
            if (label) label.textContent = "Download with Vayulyn";
          }, 2200);
        }
      );
    });

    document.documentElement.appendChild(btn);
    activeBtn = btn;
    return btn;
  }

  function positionButton(video) {
    const rect = video.getBoundingClientRect();
    if (rect.width < 200 || rect.height < 120) return;
    const btn = ensureButton();
    btn.style.top = `${Math.max(8, rect.top + 10)}px`;
    btn.style.left = `${Math.max(8, Math.min(window.innerWidth - 190, rect.right - 185))}px`;
    btn.style.display = "inline-flex";
  }

  function scheduleHide() {
    if (hideTimer) clearTimeout(hideTimer);
    hideTimer = setTimeout(() => {
      if (activeBtn) activeBtn.style.display = "none";
    }, 650);
  }

  document.addEventListener(
    "mouseover",
    (e) => {
      const target = e.target;
      if (!(target instanceof Element)) return;
      const video = target.closest("video");
      if (video) {
        if (hideTimer) clearTimeout(hideTimer);
        activeVideo = video;
        positionButton(video);
      }
    },
    true
  );

  document.addEventListener(
    "mouseout",
    (e) => {
      const target = e.target;
      if (target instanceof Element && target.closest("video")) {
        scheduleHide();
      }
    },
    true
  );

  window.addEventListener(
    "scroll",
    () => {
      if (activeVideo && activeBtn && activeBtn.style.display !== "none") {
        positionButton(activeVideo);
      }
    },
    { passive: true }
  );
})();
