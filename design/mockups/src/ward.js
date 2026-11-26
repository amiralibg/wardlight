// <svg data-ticks="18/30" data-size="46">: a 30-tick countdown ring, lit ticks in the core color.
// <span class="pix" data-pix="8/8 ok">: a dither block meter.
addEventListener('DOMContentLoaded', () => {
  const light = document.documentElement.classList.contains('light');
  const core = light ? '#E8822A' : '#FFB547', off = light ? 'rgba(17,19,28,.14)' : 'rgba(255,255,255,.13)', ink = light ? '#5B6072' : '#9AA0B2';
  document.querySelectorAll('[data-ticks]').forEach(el => {
    const [lit, n] = el.dataset.ticks.split('/').map(Number), s = Number(el.dataset.size || 46), c = s / 2;
    const r1 = s * 0.36, r2 = s * 0.47, label = el.dataset.label ?? String(lit);
    let g = '';
    for (let i = 0; i < n; i++) {
      const a = (i / n) * Math.PI * 2 - Math.PI / 2;
      g += `<line x1="${c + Math.cos(a) * r1}" y1="${c + Math.sin(a) * r1}" x2="${c + Math.cos(a) * r2}" y2="${c + Math.sin(a) * r2}" stroke="${i < lit ? (el.dataset.color || core) : off}" stroke-width="${s > 80 ? 2.5 : 2}" stroke-linecap="round"/>`;
    }
    if (label) g += `<text x="${c}" y="${c + 4}" text-anchor="middle" font-family="Geist Mono" font-size="${s > 80 ? 16 : 11}" fill="${ink}">${label}</text>`;
    el.setAttribute('viewBox', `0 0 ${s} ${s}`);
    el.innerHTML = g;
  });
  document.querySelectorAll('[data-pix]').forEach(el => {
    const [frac, tone] = el.dataset.pix.split(' '), [on, n] = frac.split('/').map(Number);
    const w = el.dataset.w || 9, h = el.dataset.h || 9;
    el.innerHTML = Array.from({ length: n }, (_, i) => `<i class="dz ${i < on ? 'd-' + tone : 'off'}" style="width:${w}px;height:${h}px"></i>`).join('');
  });
});

// Shared chrome: <div data-chrome="passwords|keys|hosts|backups|settings"></div> before the body,
// and <div data-status></div> after it.
(function () {
  const NAV = [['passwords', 'key', 'Passwords', '⌘1'], ['keys', 'sshkey', 'SSH Keys', '⌘2'], ['hosts', 'server', 'SSH Hosts', '⌘3'], ['backups', 'archive', 'Backups', '⌘4'], ['settings', 'settings', 'Settings', '⌘,']];
  document.addEventListener('DOMContentLoaded', () => {}, { once: true });
  window.wardChrome = function () {
    document.querySelectorAll('[data-tb]').forEach(el => {
      el.outerHTML = `<div class="tb"><div class="lights"><span></span><span></span><span></span></div>
        <div class="tb-brand"><span data-mark></span><b>Wardlight</b><span class="crumb">/ ${el.dataset.tb}</span></div>
        <div class="tb-search"><i data-i="search" data-size="14"></i>Go to anything, run any action<kbd>⌘K</kbd></div>
        <div class="tb-right"><span class="key"><b>⌘L</b>lock</span></div></div>`;
    });
    document.querySelectorAll('[data-nav]').forEach(el => {
      el.outerHTML = NAV.map(([k, ic, label, sc]) => `<div class="nav${k === el.dataset.nav ? ' on' : ''}"><i data-i="${ic}"></i><span>${label}</span><span class="k">${sc}</span></div>`).join('');
    });
    document.querySelectorAll('[data-status]').forEach(el => {
      el.outerHTML = `<div class="status"><span class="ok">●</span><span>vault.ward · 31 items · saved 2m ago</span><span>backup 09:12</span><span class="grow"></span>${el.dataset.status || ''}<span>auto-lock 9:12</span></div>`;
    });
  };
})();
