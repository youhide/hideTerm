// hideTerm website: release links, OS detection and a little motion.
const REPO = "youhide/hideTerm";

const nav = document.querySelector(".nav");
const onScroll = () => nav.classList.toggle("scrolled", scrollY > 12);
addEventListener("scroll", onScroll, { passive: true });
onScroll();

// Fade sections in as they arrive.
const observer = new IntersectionObserver(
  (entries) => entries.forEach((e) => e.isIntersecting && (e.target.classList.add("in"), observer.unobserve(e.target))),
  { rootMargin: "0px 0px -8% 0px" },
);
document.querySelectorAll(".reveal").forEach((el) => observer.observe(el));

// The hero window straightens up as you scroll to it.
const tilt = document.querySelector("[data-tilt] .window");
if (tilt && !matchMedia("(prefers-reduced-motion: reduce)").matches) {
  const update = () => {
    const t = Math.min(1, scrollY / 420);
    tilt.style.transform = `rotateX(${14 * (1 - t)}deg) scale(${0.96 + 0.04 * t})`;
  };
  addEventListener("scroll", update, { passive: true });
  update();
}

// A light that follows the pointer over the feature cards.
document.querySelectorAll(".card").forEach((card) =>
  card.addEventListener("pointermove", (e) => {
    const r = card.getBoundingClientRect();
    card.style.setProperty("--mx", `${e.clientX - r.left}px`);
    card.style.setProperty("--my", `${e.clientY - r.top}px`);
  }),
);

// Dracula and Alucard side by side.
const themeImg = document.querySelector("[data-theme-img]");
document.querySelectorAll("[data-theme-shot]").forEach((button) =>
  button.addEventListener("click", () => {
    document.querySelectorAll("[data-theme-shot]").forEach((b) => b.setAttribute("aria-selected", b === button));
    const next = button.dataset.themeShot;
    if (themeImg.getAttribute("src") === next) return;
    themeImg.classList.add("fading");
    const img = new Image();
    img.onload = () => { themeImg.src = next; themeImg.classList.remove("fading"); };
    img.src = next;
  }),
);

// Which system is this?
function detectOS() {
  const p = (navigator.userAgentData?.platform || navigator.platform || navigator.userAgent).toLowerCase();
  if (p.includes("mac") || /iphone|ipad/.test(navigator.userAgent.toLowerCase())) return "mac";
  if (p.includes("win")) return "win";
  if (p.includes("linux") || p.includes("x11")) return "linux";
  return null;
}
const os = detectOS();
const osNames = { mac: "macOS", win: "Windows", linux: "Linux" };
if (os) {
  const card = document.querySelector(`.dl[data-os="${os}"]`);
  card?.classList.add("mine");
  document.querySelector("[data-primary-label]").textContent = `Download for ${osNames[os]}`;
  // The card links to the newest file already; the main button downloads it too.
  if (card) document.querySelector("[data-primary-download]").href = card.href;
}

// The links download the newest files without asking GitHub first; when it
// answers, they point at the versioned files instead, and the version shows.
const matchers = {
  dmg: (n) => n.endsWith(".dmg"),
  windows: (n) => n.endsWith("-windows-x86_64-setup.exe"),
  zip: (n) => n.includes("windows") && n.endsWith(".zip"),
  deb: (n) => n.endsWith(".deb") && n.includes("amd64"),
  rpm: (n) => n.endsWith(".x86_64.rpm"),
  appimage: (n) => n.endsWith("-x86_64.AppImage"),
  tar: (n) => n.includes("linux") && n.includes("x86_64") && n.endsWith(".tar.gz"),
};
const osAsset = { mac: "dmg", win: "windows", linux: "deb" };

fetch(`https://api.github.com/repos/${REPO}/releases/latest`)
  .then((r) => (r.ok ? r.json() : Promise.reject(r.status)))
  .then((release) => {
    const find = (kind) => release.assets.find((a) => matchers[kind](a.name))?.browser_download_url;
    // A release from before a package existed offers what it has instead.
    const fallback = { windows: "zip" };
    const pick = (kind) => find(kind) || (fallback[kind] && find(fallback[kind]));
    document.querySelectorAll("[data-asset]").forEach((el) => { const url = pick(el.dataset.asset); if (url) el.href = url; });
    document.querySelectorAll("[data-asset-link]").forEach((el) => {
      const url = find(el.dataset.assetLink);
      if (url) el.href = url;
    });
    const version = release.tag_name;
    document.querySelector("[data-release-label]").textContent = `hideTerm ${version} is out`;
    document.querySelector("[data-release-pill]").href = release.html_url;
    document.querySelector("[data-version-note]").textContent = `Version ${version.replace(/^v/, "")}, free and open source. Pick your system.`;
    const primary = os && pick(osAsset[os]);
    if (primary) document.querySelector("[data-primary-download]").href = primary;
  })
  .catch(() => {});

fetch(`https://api.github.com/repos/${REPO}`)
  .then((r) => (r.ok ? r.json() : Promise.reject()))
  .then((repo) => {
    if (!repo.stargazers_count) return;
    const el = document.querySelector("[data-stars]");
    el.textContent = `★ ${repo.stargazers_count.toLocaleString()}`;
    el.hidden = false;
  })
  .catch(() => {});
