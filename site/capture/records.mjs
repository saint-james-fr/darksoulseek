// The sleeves of the made-up records in the demo and in the screenshots. The records are web/src/demo/records.json.
// No real artist, release or sleeve.
// `field(x, y)` is the sleeve: brightness from 0 to 1 over a -1…1 square (y down), drawn as characters by covers.mjs.
// `ink` is its one color. A field runs inside the page, so it can only use its arguments and Math.
import { readFileSync } from "node:fs";

const blue = "#79b8ff", ash = "#d6cfbf", ember = "#ee8a45", blood = "#d2544a", gold = "#dcb765", moss = "#94b58a";

const sleeves = {
  "kindling": { ink: blue, field: (x, y) => { const h = (0.82 - y) / 1.6; if (h < 0) return y < 0.9 ? 0.35 : 0; const w = 0.62 * Math.sqrt(Math.max(0, h)) * (1 - h) * 1.9; const d = Math.abs(x + 0.13 * Math.sin(h * 7)) / (w + 0.001); return h < 1 && d < 1 ? (1 - d * d) * (1.15 - h * 0.75) : 0; } },
  "salt-suite": { ink: ash, field: (x, y) => { const r = Math.hypot(x, y); return r < 0.13 ? 0 : r < 0.86 ? 0.25 + 0.65 * Math.abs(Math.cos(r * 17)) * (0.5 + 0.5 * Math.cos(Math.atan2(y, x) * 2 + 0.8)) : 0; } },
  "crow-road": { ink: blood, field: (x, y) => { if (y > 0.62) return 0.3 + 0.3 * Math.sin(x * 40) ** 2; const cross = (cx, cy, s) => (Math.abs(x - cx) < 0.075 * s && y > cy - 0.55 * s) || (Math.abs(y - cy + 0.22 * s) < 0.07 * s && Math.abs(x - cx) < 0.3 * s); return cross(-0.05, 0.1, 1.35) ? 1 : cross(-0.66, 0.42, 0.7) || cross(0.62, 0.36, 0.85) ? 0.55 : 0; } },
  "signal-loss": { ink: gold, field: (x, y) => { const r = Math.hypot(x, y) / 0.82; if (r > 1) return 0; const z = Math.sqrt(1 - r * r); return Math.max(0.12, (-x * 0.6 - y * 0.5 + z * 0.7) * (Math.sin(y * 34) > -0.55 ? 1 : 0.1)); } },
  "glaswerk": { ink: ash, field: (x, y) => [[-0.5, -0.1, 0.28], [-0.1, 0.12, 0.34], [0.38, -0.2, 0.3]].reduce((sum, [cx, cy, v]) => sum + (Math.abs(x - cx) < 0.32 && Math.abs(y - cy) < 0.62 ? v : 0), 0) },
  "kiln-gospel": { ink: ember, field: (x, y) => { const r = Math.hypot(x, y - 0.1), a = Math.atan2(y - 0.1, x); return r < 0.34 ? 1 : r < 0.42 ? 0 : Math.cos(a * 16) > 0 ? Math.max(0, 0.95 - r * 0.6) : 0.06; } },
  "monsoon-season": { ink: moss, field: (x, y) => { const roof = 0.42 + 0.3 * Math.abs(((x + 1.5) % 1) - 0.5) * 2 - 0.15; if (y > roof) return 0.5 + 0.45 * Math.cos(x * 30); const lane = Math.floor((x + y * 0.25) * 11); return (((y * 1.6 + lane * 0.37) % 1) + 1) % 1 < 0.42 && lane % 2 ? 0.55 : 0; } },
  "last-platform": { ink: blue, field: (x, y) => { const d = Math.max(Math.abs(x), Math.abs(y)); return d < 0.1 ? 1 : (Math.sin(3.4 / d) > 0 ? 0.85 : 0.12) * Math.min(1, 0.3 + d * 0.75); } },
  "mare-vazia": { ink: ash, field: (x, y) => (Math.hypot(x - 0.2, y + 0.35) < 0.36 ? 1 : y > 0.18 ? (Math.sin(y * 46 + Math.sin(x * 5)) > 0.1 ? (Math.abs(x - 0.2) < 0.4 - (y - 0.18) * 0.3 ? 0.85 : 0.3) : 0.05) : 0) },
  "dub-cartography": { ink: moss, field: (x, y) => { const h = Math.exp(-3 * ((x + 0.35) ** 2 + (y + 0.2) ** 2)) + 0.85 * Math.exp(-4 * ((x - 0.4) ** 2 + (y - 0.35) ** 2)); return Math.abs(((h * 8) % 1) - 0.5) < 0.2 ? 0.35 + h * 0.6 : 0.04; } },
  "small-engines": { ink: gold, field: (x, y) => { const gear = (cx, cy, s, n) => { const r = Math.hypot(x - cx, y - cy) / s, a = Math.atan2(y - cy, x - cx); return r > 0.32 && r < (Math.cos(a * n) > 0 ? 1 : 0.8); }; return gear(-0.25, -0.2, 0.62, 12) ? 0.85 : gear(0.5, 0.5, 0.4, 9) ? 0.45 : 0; } },
  "vespers": { ink: blue, field: (x, y) => { const r = y < 0 ? Math.hypot(x, y * 0.85) : Math.abs(x); return y > 0.9 || r > 0.8 ? 0 : Math.floor(r * 10) % 2 ? 0.12 : 1.05 - r; } },
  "blackdamp": { ink: ash, field: (x, y) => { const peak = (cx, top, s) => { const e = top + Math.abs(x - cx) * s; return y > e ? (x > cx ? 0.75 : 0.28) : null; }; return y > 0.8 ? 0 : (peak(0.35, 0, 1.3) ?? peak(-0.25, -0.62, 1.5) ?? 0); } },
  "dust-season": { ink: ember, field: (x, y) => { const u = ((((x + 1) * 1.5) % 1) - 0.5) * 2, v = ((((y + 1) * 1.5) % 1) - 0.5) * 2, d = Math.abs(u) + Math.abs(v); return d < 0.35 ? 1 : d < 0.6 ? 0.05 : d < 0.95 ? 0.6 : 0.1; } },
  "soft-geometry": { ink: gold, field: (x, y) => { const inside = Math.abs(x) / 0.6 + Math.abs(y) / 0.88 < 1; return inside ? (x > 0 ? (y > 0 ? 0.32 : 1) : y > 0 ? 0.75 : 0.5) : 0; } },
  "after-closing": { ink: blood, field: (x, y) => { if (y < -0.1) return Math.hypot(x, y + 0.1) < 0.62 ? 0.9 + y * 0.5 : 0; const z = 1 / (y + 0.16); return (Math.floor(x * z * 1.6 + 50) + Math.floor(z * 2.2)) % 2 ? 0.8 : 0.06; } },
  "harbour-lights": { ink: blue, field: (x,y)=>y>0.25?(Math.sin(y*50)>0?0.5*(1-Math.abs(x)*0.6):0.05):[-0.7,-0.35,0.05,0.4,0.75].some((c)=>Math.hypot(x-c,y-0.02+0.12*Math.sin(c*9))<0.13)?1:Math.max(0,0.45-Math.abs(y-0.05)*1.6) },
  "iron-psalm": { ink: ash, field: (x,y)=>{const a=Math.abs(x);if(a<0.07&&y>-0.9&&y<0.9)return 1;if(Math.abs(y+0.35)<0.07&&a<0.5)return 1;const r=Math.hypot(x,y+0.35);return r>0.56&&r<0.68?0.7:Math.cos(Math.atan2(y+0.35,x)*24)>0.75&&r>0.72&&r<1.15?0.4:0;} },
  "night-ferry": { ink: blue, field: (x,y)=>{const hull=y>0.1&&y<0.45&&Math.abs(x)<0.8-(y-0.1)*0.7;const deck=y>-0.15&&y<=0.1&&Math.abs(x)<0.5;return hull?0.85:deck?(Math.floor((x+1)*12)%2?1:0.3):y>=0.45?0.25+0.3*Math.sin(x*18+y*30):Math.hypot(x-0.55,y+0.6)<0.16?1:0.02;} },
  "paper-lanterns": { ink: ember, field: (x,y)=>{for(const[c,d,s]of[[-0.5,-0.3,0.34],[0.15,0.05,0.42],[0.65,-0.45,0.26]]){const r=Math.hypot((x-c)*1.15,y-d)/s;if(r<1)return Math.sin((y-d)/s*14)>0.2?1-r*0.3:0.45;if(Math.abs(x-c)<0.025&&y<d)return 0.35;}return 0;} },
  "concrete-birds": { ink: gold, field: (x,y)=>{const b=(cx,w,h)=>Math.abs(x-cx)<w&&y>h;const t=b(-0.55,0.24,-0.3)||b(0.05,0.28,-0.7)||b(0.62,0.22,-0.1);return t?(Math.floor((x+2)*14)%2&&Math.floor((y+2)*10)%2?1:0.3):0;} },
  "slow-orbit": { ink: ash, field: (x,y)=>{const r=Math.hypot(x,y),e=Math.hypot(x*0.75+y*0.35,(y*0.75-x*0.35)*2.7);if(r<0.36)return Math.max(0.15,0.75-x*1.1-y*0.7);return Math.abs(e-0.78)<0.05?0.8:Math.abs(e-0.6)<0.03?0.4:0;} },
  "cassava-road": { ink: ember, field: (x,y)=>{const w=(0.12+(y+1)*0.34);const c=0.25*Math.sin(y*3);return y<-0.45?(Math.hypot(x-0.35,y+0.62)<0.2?1:0.05):Math.abs(x-c)<w?(Math.abs(x-c)<0.03&&Math.sin(y*22)>0?1:0.35):Math.sin(x*28)*Math.sin(y*20)>0.35?0.7:0.12;} },
  "tilt": { ink: blood, field: (x,y)=>{const u=x*0.9+y*0.42,v=y*0.9-x*0.42;return Math.abs(u)<0.62&&Math.abs(v)<0.62?((Math.floor((u+1)*5)+Math.floor((v+1)*5))%2?1:0.12):0;} },
  "bone-china": { ink: moss, field: (x,y)=>{const bowl=y>-0.2&&y<0.5&&Math.abs(x+0.1)<0.55*Math.sqrt(Math.max(0,1-((y+0.2)/0.75)**2));const h=Math.hypot(x-0.5,y-0.02);return bowl?0.55+0.4*Math.sin(x*16)*Math.sin(y*16):h>0.16&&h<0.26&&x>0.4?0.9:y>0.52&&y<0.6&&Math.abs(x+0.1)<0.7?0.8:y<-0.3&&Math.abs(x+0.1+0.08*Math.sin(y*12))<0.05?0.45:0;} },
  "third-rail": { ink: gold, field: (x,y)=>{if(y<-0.35)return 0;const d=(y+0.4);for(const k of[-0.55,-0.12,0.55])if(Math.abs(x-k*d*1.25)<0.045+d*0.03)return k===0.55?1:0.8;return Math.sin(12/(d+0.12))>0.4&&Math.abs(x)<d*0.85?0.4:0.03;} },
};

const data = JSON.parse(readFileSync(new URL("../../web/src/demo/records.json", import.meta.url), "utf8"));
export const records = data.map((record) => ({ ...record, ...sleeves[record.slug] }));
