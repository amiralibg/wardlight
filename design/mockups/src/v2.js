// v2 generators: sigils, constellation meter, TOTP wick, dither bands.
const SIGIL_COLORS = ['#AEBBFF', '#7DD3C0', '#FFB547', '#F9A8D4', '#C4B5FD', '#93C5FD', '#FCA5A5', '#A7F3D0'];
function fnv(s) { let h = 2166136261; for (const c of s) { h ^= c.charCodeAt(0); h = Math.imul(h, 16777619) >>> 0; } return h; }
let uid = 0;
function sigil(key, letter, size) {
  const h = fnv(key), col = SIGIL_COLORS[h % 8], kind = (h >> 3) % 4, id = 'sg' + (uid++);
  const cut = [
    '<polygon points="32,6 32,32 6,32"/>',
    '<rect x="0" y="21" width="32" height="11"/>',
    '<circle cx="32" cy="32" r="17"/>',
    '<path d="M0 0h32v9H0z"/><circle cx="16" cy="9" r="3.5" fill="' + col + '"/>',
  ][kind];
  const notch = (h >> 5) % 2 ? '<circle cx="16" cy="0" r="3" fill="var(--bg)"/>' : '';
  return `<svg class="sigil" width="${size}" height="${size}" viewBox="0 0 32 32"><defs>
    <pattern id="${id}" width="2" height="2" patternUnits="userSpaceOnUse"><rect width="1" height="1" fill="#0B0D14" opacity=".55"/></pattern>
    <clipPath id="${id}c"><rect width="32" height="32" rx="9"/></clipPath></defs>
    <g clip-path="url(#${id}c)"><rect width="32" height="32" fill="${col}"/><g fill="url(#${id})">${cut}</g>${notch}</g>
    <text x="16" y="16.5" text-anchor="middle" dominant-baseline="central" font-family="Geist Mono, monospace" font-weight="600" font-size="14" fill="#0B0D14">${letter}</text></svg>`;
}
function constellation(lit) {
  const pts = [[4, 10], [22, 4], [40, 12], [58, 5], [76, 10]];
  let s = '<svg width="80" height="16" viewBox="0 0 80 16">';
  for (let i = 0; i < 4; i++) {
    const on = i < lit - 1;
    s += `<line x1="${pts[i][0]}" y1="${pts[i][1]}" x2="${pts[i + 1][0]}" y2="${pts[i + 1][1]}" stroke="${on ? 'var(--ok)' : 'var(--line2)'}" stroke-width="1.2" ${on ? '' : 'stroke-dasharray="2 2"'}/>`;
  }
  pts.forEach(([x, y], i) => {
    const on = i < lit, r = on ? 3.4 : 2.2;
    s += `<path d="M${x} ${y - r}L${x + r * .45} ${y - r * .45}L${x + r} ${y}L${x + r * .45} ${y + r * .45}L${x} ${y + r}L${x - r * .45} ${y + r * .45}L${x - r} ${y}L${x - r * .45} ${y - r * .45}Z" fill="${on ? 'var(--ok)' : 'var(--line2)'}"/>`;
  });
  return s + '</svg>';
}
function wick(total, left) { let s = ''; for (let i = 0; i < total; i++) s += `<i class="${i >= total - left ? 'lit' : ''}"></i>`; return s; }
function band(color, density) {
  const id = 'bd' + (uid++);
  const cells = density === 50 ? '<rect width="2" height="2"/><rect x="2" y="2" width="2" height="2"/>' : '<rect width="2" height="2"/>';
  return `<svg class="band" preserveAspectRatio="none" width="100%" height="100%"><defs><pattern id="${id}" width="4" height="4" patternUnits="userSpaceOnUse"><g fill="${color}">${cells}</g></pattern></defs><rect width="100%" height="100%" fill="url(#${id})"/></svg>`;
}
document.addEventListener('DOMContentLoaded', () => {
  document.querySelectorAll('[data-sigil]').forEach(el => { el.outerHTML = sigil(el.dataset.sigil, el.dataset.l, +(el.dataset.size || 32)); });
  document.querySelectorAll('[data-const]').forEach(el => { el.innerHTML = constellation(+el.dataset.const); });
  document.querySelectorAll('[data-wick]').forEach(el => { const [t, l] = el.dataset.wick.split('/'); el.innerHTML = wick(+t, +l); });
  document.querySelectorAll('[data-band]').forEach(el => { const [c, d] = el.dataset.band.split('/'); el.outerHTML = band(c, +d); });
});
