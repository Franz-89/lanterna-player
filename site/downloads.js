/* Lanterna site: download buttons and cards on every page, filled from the GitHub releases list. */
/* Reads every release (not only /latest), keeps published app releases (tag vX.Y.Z, not a draft, not a
   pre-release, so the libmpv and speech-engine service builds are skipped) and, per platform, takes the
   newest release that carries that platform's file. A platform with no published file says so and links
   the releases page. The static HTML names no version and links the releases page (the no-script state). */
(function initDownload() {
  const API_URL = 'https://api.github.com/repos/Franz-89/lanterna-player/releases?per_page=50';
  const APP_TAG = /^v(\d+)\.(\d+)\.(\d+)$/;
  const ASSETS = {
    windows: /^Lanterna-Setup-\d+\.\d+\.\d+-x64\.exe$/,
    mac: /^Lanterna-\d+\.\d+\.\d+-macOS-universal\.dmg$/,
    'linux-x86_64': /^Lanterna-\d+\.\d+\.\d+-x86_64\.flatpak$/,
    'linux-aarch64': /^Lanterna-\d+\.\d+\.\d+-aarch64\.flatpak$/,
  };
  const NOT_YET = {
    mac: 'The first macOS build ships with the next release.',
    linux: 'The first Flatpak ships with the next release.',
  };
  const ua = navigator.userAgent || '';
  const mobile = /iPhone|iPad|iPod|Android/.test(ua);
  const platform = (navigator.userAgentData?.platform || navigator.platform || ua);
  const visitor = mobile ? null : /Win/.test(platform) ? 'windows' : /Mac/.test(platform) ? 'mac' : null;
  const mainBtns = [...document.querySelectorAll('[data-download-btn]')];
  const osBtns = [...document.querySelectorAll('[data-download-os]')];
  if (!osBtns.length && !mainBtns.length) return;

  const mb = a => (a.size ? `${(a.size / 1_000_000).toFixed(1)} MB` : '');
  const date = r => (r.published_at
    ? new Intl.DateTimeFormat('en-GB', { year: 'numeric', month: 'short', day: 'numeric' }).format(new Date(r.published_at))
    : '');
  const setText = (sel, text) => { const el = document.querySelector(sel); if (el && text) el.textContent = text; };
  const setLabel = (btn, text) => {
    const t = [...btn.childNodes].find(n => n.nodeType === 3 && n.textContent.trim());
    if (t) t.textContent = text;
  };
  const semver = r => APP_TAG.exec(r.tag_name || '').slice(1).map(Number);
  const newer = (a, b) => { const x = semver(a), y = semver(b); for (let i = 0; i < 3; i++) if (x[i] !== y[i]) return y[i] - x[i]; return 0; };

  fetch(API_URL, { headers: { Accept: 'application/vnd.github+json' } })
    .then(r => (r.ok ? r.json() : Promise.reject(new Error(`GitHub ${r.status}`))))
    .then(list => {
      if (!Array.isArray(list)) throw new Error('unexpected answer');
      const releases = list
        .filter(r => r && !r.draft && !r.prerelease && APP_TAG.test(r.tag_name || '') && Array.isArray(r.assets))
        .sort(newer);
      const found = {};
      for (const [key, re] of Object.entries(ASSETS)) {
        for (const rel of releases) {
          const asset = rel.assets.find(a => re.test(a.name || '') && a.browser_download_url);
          if (asset) { found[key] = { rel, asset }; break; }
        }
      }
      const link = (key, f) => osBtns.filter(b => b.dataset.downloadOs === key).forEach(b => { b.href = f.asset.browser_download_url; });

      for (const key of ['windows', 'mac']) {
        const f = found[key];
        if (f) {
          link(key, f);
          setText(`[data-dl-file="${key}"]`, f.asset.name);
          setText(`[data-dl-meta="${key}"]`, [`Version ${f.rel.tag_name.slice(1)}`, mb(f.asset), date(f.rel)].filter(Boolean).join(' · '));
        } else {
          setText(`[data-dl-meta="${key}"]`, NOT_YET[key] || 'Not published yet.');
          osBtns.filter(b => b.dataset.downloadOs === key).forEach(b => setLabel(b, 'See all releases'));
        }
      }

      const x64 = found['linux-x86_64'], arm = found['linux-aarch64'];
      if (x64 || arm) {
        const any = x64 || arm;
        setText('[data-dl-file="linux"]', any.asset.name);
        const sizes = [x64 && `x86_64 ${mb(x64.asset)}`, arm && `aarch64 ${mb(arm.asset)}`].filter(Boolean).join(', ');
        setText('[data-dl-meta="linux"]', [`Version ${any.rel.tag_name.slice(1)}`, sizes, date(any.rel)].filter(Boolean).join(' · '));
        setText('[data-dl-cmd]', `flatpak install --user ${any.asset.name}`);
      } else {
        setText('[data-dl-meta="linux"]', NOT_YET.linux);
      }
      // Each architecture's button links its own bundle; a missing bundle loses its button, and with
      // neither bundle published the first button stays on the releases page.
      for (const [key, f] of [['linux-x86_64', x64], ['linux-aarch64', arm]]) {
        const btns = osBtns.filter(b => b.dataset.downloadOs === key);
        if (f) link(key, f);
        else if (key === 'linux-x86_64' && !arm) btns.forEach(b => setLabel(b, 'See all releases'));
        else btns.forEach(b => b.remove());
      }

      // The main buttons download the visitor's own file at once when it exists (Windows or Mac);
      // everyone else, and a platform with no file yet, goes to the download cards.
      const own = visitor && found[visitor];
      if (own) mainBtns.forEach(b => { b.href = own.asset.browser_download_url; });
      document.documentElement.dataset.downloads = 'ready';
    })
    .catch(() => {
      for (const key of ['windows', 'mac', 'linux']) setText(`[data-dl-meta="${key}"]`, 'See the releases page for the current file.');
      document.documentElement.dataset.downloads = 'offline';
    });
})();
