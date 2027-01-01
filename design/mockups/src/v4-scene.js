// The night: ridges, lanterns on posts, and string lights between them.
// A lantern is a server. Lit = a session is open. Dark glass = it answers. Broken = no reply.
// Everything is gradients, polylines and circles, so the app's painter can draw it.
function night(el,o){const W=o.w,H=o.h,id='n'+Math.random().toString(36).slice(2,7);let d='',s='';
 const T=o.dusk?{wire:'#8d96b8',wireLit:'#b07a2c',bead:'#fff1d2',st:'#5d688c',fill:'#eef0f8',holeOff:'#8a94b3',post:'#7f89ab',litFill:'#fff3dc',litSt:'#c77f16',litHole:'#e08a10',viaFill:'#fdf6ea',viaSt:'#b98a4a',mac:'#3c4563',macFill:'#f6f7fc'}:{wire:'#4a5470',wireLit:'#8a6a3c',bead:'#ffd48c',st:'#98a3c2',fill:'#161b2b',holeOff:'#68738f',post:'#5a6582',litFill:'#3a2810',litSt:'#ffd795',litHole:'#ffc35e',viaFill:'#211c1b',viaSt:'#d9c39d',mac:'#cdd5f0',macFill:'#131828'};
 const Y=(r,x)=>r.y+r.a*Math.sin(x/r.l+r.p)+r.a*.42*Math.sin(x/(r.l*.43)+r.p*2.3);
 d+=`<linearGradient id="${id}s" x1="0" y1="0" x2="0" y2="1">${(o.sky||['#0a0d17','#131a2d','#28304c']).map((c,i,a)=>`<stop offset="${i/(a.length-1)}" stop-color="${c}"/>`).join('')}</linearGradient><radialGradient id="${id}g"><stop offset="0" stop-color="#ffb547" stop-opacity=".62"/><stop offset=".18" stop-color="#ffab3d" stop-opacity=".27"/><stop offset=".5" stop-color="#f59a35" stop-opacity=".08"/><stop offset="1" stop-color="#f59a35" stop-opacity="0"/></radialGradient><radialGradient id="${id}p"><stop offset="0" stop-color="#ffc062" stop-opacity=".55"/><stop offset="1" stop-color="#ffb547" stop-opacity="0"/></radialGradient>`;
 s+=`<rect width="${W}" height="${H}" fill="url(#${id}s)"/>`;
 let seed=7;const R=()=>(seed=(seed*16807)%2147483647)/2147483647;for(let i=0;i<(o.stars??46);i++){s+=`<circle cx="${(R()*W).toFixed(1)}" cy="${(R()*H*(o.starH||.42)).toFixed(1)}" r="${(.5+R()*.7).toFixed(2)}" fill="#cfd8ff" opacity="${(.12+R()*.4).toFixed(2)}"/>`}
 const L={};(o.lamps||[]).forEach(l=>{const r=o.ridges[l.r];l.g=Y(r,l.x);l.h=l.h||64;l.y=l.g-l.h;L[l.id]=l});
 const shield=(x,y,k,st,fill,w,dash)=>`<path transform="translate(${x} ${y}) scale(${k})" d="M0-15C4.800-12.400 9.600-11.400 14.400-11V3C14.400 12.500 8.200 18.400 0 22-8.200 18.400-14.400 12.500-14.400 3V-11C-9.600-11.400-4.800-12.400 0-15z" fill="${fill}" stroke="${st}" stroke-width="${w/k}" stroke-linejoin="round" ${dash?`stroke-dasharray="${dash}"`:''}/>`;
 const hole=(x,y,k,c)=>`<g transform="translate(${x} ${y}) scale(${k})" fill="${c}"><circle cy="-.5" r="4.300"/><path d="M-1.900 2h3.800l1.500 7h-6.800z"/></g>`;
 const wire=(a,b,sag)=>{const mx=(a.x+b.x)/2,dy=Math.abs(a.y-b.y),my=(dy>90?(a.y+b.y)/2+dy*.16:Math.max(a.y,b.y))+sag;return t=>[(1-t)*(1-t)*a.x+2*(1-t)*t*mx+t*t*b.x,(1-t)*(1-t)*a.y+2*(1-t)*t*my+t*t*b.y]};
 const wires=()=>(o.wires||[]).map(w=>{const a=L[w[0]],b=L[w[1]],f=wire(a,b,w[3]||26),pts=[...Array(41)].map((_,i)=>f(i/40).map(v=>v.toFixed(1)).join(','));const live=w[2]==='lit';let q=`<polyline points="${pts.join(' ')}" fill="none" stroke="${live?T.wireLit:w[2]==='cut'?'#7a4b4b':T.wire}" stroke-width="1.300" ${w[2]==='cut'?'stroke-dasharray="3 7"':''}/>`;if(live){const len=Math.hypot(a.x-b.x,a.y-b.y),n=Math.round(len/(w[4]||21));for(let i=1;i<n;i++){const[x,y]=f(i/n);q+=`<circle cx="${x.toFixed(1)}" cy="${(y+3.500).toFixed(1)}" r="8" fill="url(#${id}p)"/><circle cx="${x.toFixed(1)}" cy="${(y+3.500).toFixed(1)}" r="1.900" fill="${T.bead}"/>`}}return q}).join('');
 o.ridges.forEach((r,k)=>{let p=`M0 ${H}`;for(let x=0;x<=W+8;x+=8)p+=`L${x} ${Y(r,x).toFixed(1)}`;p+=`L${W+8} ${H}z`;
  d+=`<linearGradient id="${id}r${k}" x1="0" y1="0" x2="0" y2="1"><stop offset="0" stop-color="${r.c[0]}"/><stop offset="1" stop-color="${r.c[1]}"/></linearGradient><clipPath id="${id}c${k}"><path d="${p}"/></clipPath>`;
  const ls=Object.values(L).filter(l=>l.r===k);
  ls.filter(l=>l.s==='lit'||l.s==='via').forEach(l=>{const q=l.glow||(l.s==='lit'?1:.5);s+=`<ellipse cx="${l.x}" cy="${l.y}" rx="${230*q}" ry="${200*q}" fill="url(#${id}g)"/>`});
  s+=`<path d="${p}" fill="url(#${id}r${k})"/>`;
  s+=`<g clip-path="url(#${id}c${k})">`+ls.filter(l=>l.s==='lit'||l.s==='via').map(l=>{const q=l.glow||(l.s==='lit'?1:.5);return`<ellipse cx="${l.x}" cy="${l.g+6}" rx="${190*q}" ry="${44*q}" fill="url(#${id}g)"/>`}).join('')+`</g>`;
  });
 Object.values(L).forEach(l=>{if(l.s==='mac')l.y=l.g-16-24*(l.z||1)});s+=wires();
 Object.values(L).sort((a,b)=>a.r-b.r).forEach(l=>{const z=l.z||1;if(l.s==='mac'){s+=`<g transform="translate(${l.x} ${l.g-16}) scale(${z})"><rect x="-17" y="-23" width="34" height="23" rx="3.500" fill="${T.macFill}" stroke="${T.mac}" stroke-width="2"/><path d="M-24 6h48" stroke="${T.mac}" stroke-width="2.600" stroke-linecap="round"/><rect x="-12" y="-18" width="24" height="13" rx="1.500" fill="#ffb547" opacity="${l.on===0?.0:.85}"/></g>`;return}
   s+=`<path d="M${l.x} ${l.y+14*z}V${l.g+3}" stroke="${l.s==='lit'?'#c39a5c':T.post}" stroke-width="2"/>`;
   if(l.s==='lit'||l.s==='via')s+=shield(l.x,l.y,z,l.s==='lit'?T.litSt:T.viaSt,l.s==='lit'?T.litFill:T.viaFill,2.200)+hole(l.x,l.y,z,T.litHole);
   else if(l.s==='off')s+=shield(l.x,l.y,z,'#d98176','#171a28',1.800,'3.500 3.500');
   else s+=shield(l.x,l.y,z,T.st,T.fill,1.800)+hole(l.x,l.y,z,T.holeOff)});
 el.innerHTML=`<svg width="${W}" height="${H}" viewBox="0 0 ${W} ${H}"><defs>${d}</defs>${s}</svg>`;
 Object.values(L).forEach(l=>{if(!l.name)return;const t=document.createElement('div');t.className='lb '+(l.s||'');t.style.cssText=`left:${l.x}px;top:${l.g+10}px`;t.innerHTML=`<b>${l.name}</b><span>${l.sub||''}</span>`;el.append(t)});
}
