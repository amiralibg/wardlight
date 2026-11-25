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
