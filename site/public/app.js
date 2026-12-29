// Everything that moves on the site. No dependencies. Without it the page still reads: images show, links work.
const still = globalThis.matchMedia?.("(prefers-reduced-motion: reduce)") ?? { matches: true };
const RAMP = " .:-=+*#%@";
const BLACK = "#0b0a09", SKIN = "#d9ceb6", RED = "#e4493a", DARKRED = "#a51d12", SOUL = "#86c3ff";
const $ = (selector, root = document) => root.querySelector(selector);
const $$ = (selector, root = document) => [...root.querySelectorAll(selector)];
const wait = (ms) => new Promise((done) => setTimeout(done, still.matches ? 0 : ms));
const hash = (x, y) => { const s = Math.sin(x * 127.1 + y * 311.7) * 43758.5453; return s - Math.floor(s); };

/** Runs `draw(seconds)` at `fps` while `element` is on screen; one frame only when motion is reduced. */
const animate = (element, fps, draw) => {
  let visible = false, last = -Infinity;
  const frame = (now) => {
    if (!visible || document.hidden) return;
    if (now - last >= 1000 / fps - 2) { last = now; draw(now / 1000); }
    if (!still.matches) requestAnimationFrame(frame);
  };
  const start = () => requestAnimationFrame((now) => { last = -Infinity; frame(now); });
  new IntersectionObserver(([entry]) => {
    if (entry.isIntersecting && !visible) { visible = true; start(); } else visible = entry.isIntersecting;
  }).observe(element);
  document.addEventListener("visibilitychange", () => { if (visible && !document.hidden) start(); });
  new ResizeObserver(() => { if (visible) { last = -Infinity; draw(performance.now() / 1000); } }).observe(element);
};

const fit = (canvas) => {
  const ratio = Math.min(devicePixelRatio, 2);
  const width = canvas.clientWidth, height = canvas.clientHeight;
  if (canvas.width !== Math.round(width * ratio) || canvas.height !== Math.round(height * ratio)) {
    canvas.width = Math.round(width * ratio);
    canvas.height = Math.round(height * ratio);
  }
  const ctx = canvas.getContext("2d");
  ctx.setTransform(ratio, 0, 0, ratio, 0, 0);
  return { ctx, width, height };
};

/* ---------- The fire: a sword in blue flames, drawn on the GPU as characters over a grid of readable text ---------- */

// The letters under the fire say what the app does, over and over, like the poems Hrabanus Maurus hid pictures in.
const POEM = "every record on the shelf is a name a label a number and a list of tracks "
  + "somewhere a stranger still has it on a disk with the tags half wrong "
  + "ask the network ask again tomorrow leave the radio edit where it is "
  + "write the artist write the title write the year keep the sleeve with the songs ";

const swordMask = () => {
  const canvas = Object.assign(document.createElement("canvas"), { width: 512, height: 512 });
  const ctx = canvas.getContext("2d");
  ctx.scale(0.5, 0.5); // drawn on the logo's own 1024 grid
  const shape = (color, ...points) => { ctx.fillStyle = color; ctx.beginPath(); points.forEach(([x, y]) => ctx.lineTo(x, y)); ctx.fill(); };
  // Red is steel, green is stone.
  const steel = (v) => `rgb(${v},0,0)`, stone = (v) => `rgb(0,${v},0)`;
  shape(steel(255), [512, 400], [548, 408], [486, 766], [430, 790]);
  shape(steel(95), [548, 408], [582, 416], [510, 766], [486, 766]);
  shape(steel(235), [576, 228], [594, 232], [560, 396], [532, 392]);
  shape(steel(120), [594, 232], [614, 236], [584, 400], [560, 396]);
  shape(steel(255), [450, 380], [590, 374], [644, 410], [640, 446], [560, 424], [450, 412]);
  shape(steel(110), [450, 400], [570, 408], [642, 432], [638, 452], [560, 430], [450, 416]);
  ctx.lineWidth = 24; ctx.strokeStyle = steel(255); ctx.beginPath(); ctx.arc(600, 196, 30, 0, 7); ctx.stroke();
  shape(stone(80), [120, 900], [250, 826], [330, 796], [400, 770], [512, 738], [610, 782], [700, 812], [780, 850], [900, 900]);
  shape(stone(210), [380, 800], [430, 764], [470, 770], [440, 806]);
  shape(stone(230), [468, 768], [515, 738], [566, 770], [540, 820], [470, 812]);
  shape(stone(170), [250, 830], [324, 798], [390, 816], [360, 860], [270, 866]);
  shape(stone(190), [566, 800], [640, 790], [690, 826], [640, 866], [570, 850]);
  shape(stone(130), [690, 836], [760, 842], [800, 876], [720, 884]);
  shape(stone(150), [400, 830], [520, 838], [500, 886], [390, 880]);
  return canvas;
};

const VERTEX = "attribute vec2 a;void main(){gl_Position=vec4(a,0.,1.);}";
const FRAGMENT = `precision highp float;
#define WIDE ${POEM.length}.
uniform vec2 res, cell, anchor, ping; uniform vec4 quiet, title; uniform float t, size, pingAge, power;
uniform sampler2D mask, atlas, text;
float h(vec2 p){ return fract(sin(dot(p, vec2(127.1, 311.7))) * 43758.5453); }
float n(vec2 p){ vec2 i = floor(p), f = fract(p); f = f*f*(3.-2.*f);
  return mix(mix(h(i), h(i+vec2(1,0)), f.x), mix(h(i+vec2(0,1)), h(i+vec2(1,1)), f.x), f.y); }
float fbm(vec2 p){ return n(p)*.55 + n(p*2.1+7.)*.3 + n(p*4.3+3.)*.15; }
// Glyph coverage: code is ASCII minus 32, the atlas is 16 x 6.
float glyph(float code, vec2 f){ vec2 c = vec2(mod(code, 16.), floor(code/16.)); return texture2D(atlas, (c + f) / vec2(16., 6.)).r; }
float ramp(float v){ return floor(texture2D(text, vec2((floor(clamp(v, 0., .999)*10.)+.5)/WIDE, .25)).r * 255. + .5); }
void main(){
  vec2 px = vec2(gl_FragCoord.x, res.y - gl_FragCoord.y), id = floor(px/cell), f = fract(px/cell);
  vec2 p = ((id+.5)*cell - anchor) / size;                 // x -.5….5, y -1…0 across the drawing
  float up = -p.y - .2;                                    // height above the coals
  vec4 m = (abs(p.x) < .5 && p.y > -1. && p.y < 0.) ? texture2D(mask, vec2(p.x+.5, p.y+1.)) : vec4(0.);

  // Tongues: narrow with height, pushed around by noise that travels up.
  float sway = (fbm(vec2(p.y*3. + t*.7, t*.3)) - .5) * .34 * clamp(up*2., 0., 1.);
  float x = abs(p.x + .02 + sway);
  float bed = .3*exp(-max(up, 0.)*5.);
  float lick = fbm(vec2((p.x + sway*.6)*12., p.y*3. + t*1.25)) + .4*fbm(vec2(p.x*30., p.y*7. + t*2.4));
  float reach = .33*(1. - up/(.8*power));
  float flame = (reach - x)/.34 + (lick - .68)*(1.7 + up*2.2) + bed + (h(id + floor(t*9.)) - .5)*.2;
  flame *= smoothstep(-.09, .03, up) * step(0., reach);
  float ember = step(.9965, h(vec2(id.x, floor(id.y + t*7.*(.6+h(vec2(id.x, 3.)))))))*step(x, .34)*step(0., up)*step(up, .95);

  vec3 color = vec3(.85,.81,.71); float code = 0., light = 0.;
  float glow = exp(-length(vec2(p.x, (up-.12)*.8))*3.4) * (.85 + .15*n(vec2(t*3., 1.)));
  if (m.r > .08 && !(flame > .55 && up < .1)) {
    code = ramp(.35 + m.r*.65); light = .35 + m.r*.65;
    color = mix(vec3(.93,.88,.78), vec3(.62,.82,1.), clamp(.75 - up*1.5, 0., .8));
  } else if (flame > .06 && m.g < .08) {
    code = ramp(flame*1.05); light = mix(.34, 1., smoothstep(.06, .5, flame));
    vec2 near = max(max(title.xy - px, px - title.zw), 0.) / cell.y;
    light *= mix(.42, 1., smoothstep(0., 5., length(near)));
    color = flame > .8 ? vec3(.9,.97,1.) : flame > .52 ? vec3(.53,.77,1.) : flame > .27 ? vec3(.2,.48,.93) : vec3(.13,.27,.66);
  } else if (m.g > .08) {
    code = ramp(.25 + m.g*.7); light = .22 + m.g*.4 + glow*.35; color = mix(vec3(.66,.6,.5), vec3(.5,.72,1.), glow);
  } else if (ember > 0.) {
    code = 10.; light = .9; color = vec3(.53,.77,1.);
  } else {
    vec2 at = vec2(mod(id.x + id.y*41., WIDE) + .5, 1.5) / vec2(WIDE, 2.);
    code = floor(texture2D(text, at).r * 255. + .5);
    // The page is lit by the fire and by nothing else. Light falls off with distance, comes through in slow
    // shafts, and smoke drifts across it, so the words surface near the flames and sink into the black.
    vec2 from = vec2(p.x + .02, up - .16);
    float r = length(from * vec2(1., .82));
    float shaft = fbm(vec2(atan(from.x, from.y)*4.5 + 9., t*.16));
    float smoke = fbm(p*3.1 + vec2(-t*.05, t*.09));
    float word = n(vec2(id.x*.16 + h(vec2(id.y, 5.))*60., id.y*3.7));
    float reach = r * (1.55 - shaft*.95);
    float lit = exp(-reach*reach*13.) * .5 + exp(-reach*4.6) * .34;
    lit *= smoothstep(.16, .72, smoke) * (.35 + word*1.05) * (.88 + .12*n(vec2(t*4., 2.)));
    float ash = .05 * smoothstep(.42, .8, smoke) * word;
    // A question sent out: a sharp front, then an afterglow that fades behind it.
    float ring = length((id+.5)*cell - ping) / cell.y - pingAge*30.;
    float wave = (ring > 0. ? exp(-ring*ring*.5) : exp(ring*.16)) * exp(-pingAge*1.25) * (.25 + word*.75);
    // Quiet behind the words of the page.
    vec2 off = max(max(quiet.xy - px, px - quiet.zw), 0.) / cell.y;
    float hush = smoothstep(0., 7., length(off));
    light = (lit + wave*.5) * mix(.12, 1., hush) + ash * hush;
    color = mix(vec3(.52,.42,.3), vec3(.24,.42,.86), smoothstep(.02, .2, lit + wave*.4));
    color = mix(color, vec3(.56,.76,1.), smoothstep(.2, .6, lit + wave*.35));
  }
  light *= smoothstep(0., 5., (res.y - px.y)/cell.y - .5);  // the page below is black too
  gl_FragColor = vec4(mix(vec3(.043,.039,.035), color, glyph(code, f)*light), 1.);
}`;

const lightFire = async (canvas) => {
  const gl = canvas.getContext("webgl", { antialias: false, alpha: false });
  if (!gl) return;
  await document.fonts.load("600 32px 'Plex Mono'");
  const program = gl.createProgram();
  for (const [type, source] of [[gl.VERTEX_SHADER, VERTEX], [gl.FRAGMENT_SHADER, FRAGMENT]]) {
    const shader = gl.createShader(type);
    gl.shaderSource(shader, source);
    gl.compileShader(shader);
    if (!gl.getShaderParameter(shader, gl.COMPILE_STATUS)) { console.error(gl.getShaderInfoLog(shader)); return; }
    gl.attachShader(program, shader);
  }
  gl.linkProgram(program);
  gl.useProgram(program);
  gl.bindBuffer(gl.ARRAY_BUFFER, gl.createBuffer());
  gl.bufferData(gl.ARRAY_BUFFER, new Float32Array([-1, -1, 3, -1, -1, 3]), gl.STATIC_DRAW);
  gl.enableVertexAttribArray(0);
  gl.bindAttribLocation(program, 0, "a");
  gl.vertexAttribPointer(gl.getAttribLocation(program, "a"), 2, gl.FLOAT, false, 0, 0);
  const uniform = Object.fromEntries(["res", "cell", "anchor", "ping", "t", "size", "pingAge", "power", "mask", "atlas", "text", "quiet", "title"].map((name) => [name, gl.getUniformLocation(program, name)]));

  const texture = (unit, filter, upload) => {
    gl.activeTexture(gl.TEXTURE0 + unit);
    gl.bindTexture(gl.TEXTURE_2D, gl.createTexture());
    for (const side of [gl.TEXTURE_WRAP_S, gl.TEXTURE_WRAP_T]) gl.texParameteri(gl.TEXTURE_2D, side, gl.CLAMP_TO_EDGE);
    for (const scale of [gl.TEXTURE_MIN_FILTER, gl.TEXTURE_MAG_FILTER]) gl.texParameteri(gl.TEXTURE_2D, scale, filter);
    upload();
  };
  texture(0, gl.LINEAR, () => gl.texImage2D(gl.TEXTURE_2D, 0, gl.RGBA, gl.RGBA, gl.UNSIGNED_BYTE, swordMask()));
  gl.uniform1i(uniform.mask, 0);

  const wide = POEM.length, codes = new Uint8Array(wide * 2);
  [...RAMP].forEach((char, i) => { codes[i] = char.charCodeAt(0) - 32; });
  for (let i = 0; i < wide; i += 1) codes[wide + i] = POEM.charCodeAt(i) - 32;
  gl.pixelStorei(gl.UNPACK_ALIGNMENT, 1);
  texture(2, gl.NEAREST, () => gl.texImage2D(gl.TEXTURE_2D, 0, gl.LUMINANCE, wide, 2, 0, gl.LUMINANCE, gl.UNSIGNED_BYTE, codes));
  gl.uniform1i(uniform.text, 2);

  const ratio = Math.min(devicePixelRatio, 2);
  let atlasFor = 0;
  const cutAtlas = (cw, ch) => {
    if (atlasFor === ch) return;
    atlasFor = ch;
    const sheet = Object.assign(document.createElement("canvas"), { width: cw * 16, height: ch * 6 });
    const ctx = sheet.getContext("2d");
    ctx.fillStyle = "#fff"; ctx.textAlign = "center"; ctx.textBaseline = "middle";
    ctx.font = `600 ${ch * 0.86}px "Plex Mono", monospace`;
    for (let i = 0; i < 96; i += 1) ctx.fillText(String.fromCharCode(32 + i), ((i % 16) + 0.5) * cw, (Math.floor(i / 16) + 0.54) * ch);
    texture(1, gl.LINEAR, () => gl.texImage2D(gl.TEXTURE_2D, 0, gl.RGBA, gl.RGBA, gl.UNSIGNED_BYTE, sheet));
    gl.uniform1i(uniform.atlas, 1);
  };

  const words = $(".hero-words p"), title = $(".hero-words h1");
  let ping = null, power = 1;
  const strike = (x, y) => { ping = { x: x * ratio, y: y * ratio, at: performance.now() / 1000 }; power = 1.28; };
  canvas.parentElement.addEventListener("pointerdown", (event) => {
    if (event.target.closest("a")) return;
    const box = canvas.getBoundingClientRect();
    strike(event.clientX - box.left, event.clientY - box.top);
  });

  animate(canvas, 30, (now) => {
    const width = canvas.clientWidth, height = canvas.clientHeight, narrow = width < 704;
    canvas.width = Math.round(width * ratio); canvas.height = Math.round(height * ratio);
    const cw = Math.round((narrow ? 7 : 9) * ratio), ch = Math.round((narrow ? 12 : 16) * ratio);
    cutAtlas(cw, ch);
    gl.viewport(0, 0, canvas.width, canvas.height);
    const size = narrow ? Math.min(width, height * 0.43) : Math.min(height * 1.08, width * 0.72);
    const x = narrow ? width * 0.5 : width * 0.755, y = narrow ? 52 + size * 0.98 : height * 0.5 + size * 0.52;
    // The fire asks the network by itself every few seconds; a click asks right away.
    if (!still.matches && (!ping || now - ping.at > 6)) { ping = { x: x * ratio, y: (y - size * 0.35) * ratio, at: now }; }
    power += (1 - power) * 0.03;
    gl.uniform2f(uniform.res, canvas.width, canvas.height);
    gl.uniform2f(uniform.cell, cw, ch);
    gl.uniform2f(uniform.anchor, x * ratio, y * ratio);
    gl.uniform1f(uniform.size, size * ratio);
    const box = canvas.getBoundingClientRect();
    for (const [name, element] of [["quiet", words], ["title", title]]) {
      const { left, top, right, bottom } = element.getBoundingClientRect();
      gl.uniform4f(uniform[name], ...[left - box.left, top - box.top, right - box.left, bottom - box.top].map((edge) => edge * ratio));
    }
    gl.uniform2f(uniform.ping, ping?.x ?? 0, ping?.y ?? 0);
    gl.uniform1f(uniform.pingAge, ping ? now - ping.at : 99);
    gl.uniform1f(uniform.power, power);
    gl.uniform1f(uniform.t, still.matches ? 4 : now % 1000);
    gl.drawArrays(gl.TRIANGLES, 0, 3);
  });
};

/* ---------- Illuminated initials: the letter stays solid, characters grow around it ---------- */

const FIELDS = {
  stars: (x, y, t, r) => (r > 0.86 ? 0.35 + 0.65 * Math.abs(Math.sin(t * 1.3 + r * 60)) : 0.04),
  vine: (x, y, t) => { const a = Math.sin(x * 7 + Math.sin(y * 5 + t * 0.5) * 1.6), b = Math.sin(y * 7 - Math.sin(x * 5 - t * 0.4) * 1.6); return Math.abs(a - b) < 0.42 ? 0.9 : a * b > 0.62 ? 0.55 : 0.05; },
  fire: (x, y, t, r) => Math.max(0, 0.62 + y * 0.55 + 0.4 * Math.sin(x * 9 + t * 2) * Math.sin(y * 6 + t * 4) - r * 0.25),
  rain: (x, y, t) => { const lane = Math.floor((x + 1) * 12); return ((y * 0.9 - t * (0.5 + hash(lane, 1) * 0.6) + hash(lane, 2) * 9) % 1 + 1) % 1 > 0.68 ? 0.7 : 0.05; },
  moon: (x, y, t) => (Math.hypot(x - 0.45, y + 0.45) < 0.42 && Math.hypot(x - 0.62, y + 0.55) > 0.36 ? 1 : y > 0.5 && Math.sin(y * 40 + Math.sin(x * 6 + t)) > 0.3 ? 0.55 : hash(Math.round(x * 20), Math.round(y * 20)) > 0.95 ? 0.6 : 0.03),
};

const illuminate = (heading) => {
  const words = heading.textContent;
  const canvas = Object.assign(document.createElement("canvas"), { className: "initial" });
  const letter = heading.dataset.initial, field = FIELDS[heading.dataset.field];
  const vellum = heading.closest(".vellum") !== null;
  const shown = Object.assign(document.createElement("span"), { ariaHidden: "true" });
  shown.append(canvas, words.slice(1));
  heading.replaceChildren(Object.assign(document.createElement("span"), { className: "vh", textContent: words }), shown);
  animate(canvas, 10, (t) => {
    const { ctx, width } = fit(canvas);
    const cells = 19, step = (width - 10) / cells;
    ctx.fillStyle = vellum ? DARKRED : RED;
    ctx.fillRect(0, 0, width, width);
    ctx.fillStyle = BLACK;
    ctx.fillRect(4, 4, width - 8, width - 8);
    ctx.fillStyle = heading.dataset.field === "fire" ? SOUL : "#d8a03c";
    ctx.font = `600 ${step * 1.35}px "Plex Mono", monospace`;
    ctx.textAlign = "center"; ctx.textBaseline = "middle";
    for (let r = 0; r < cells; r += 1) for (let c = 0; c < cells; c += 1) {
      const v = field((c / (cells - 1)) * 2 - 1, (r / (cells - 1)) * 2 - 1, still.matches ? 1 : t, hash(c, r));
      const glyph = RAMP[Math.min(9, Math.max(0, Math.round(v * 9)))];
      if (glyph !== " ") ctx.fillText(glyph, 5 + (c + 0.5) * step, 5 + (r + 0.5) * step);
    }
    ctx.font = `${width * 0.98}px "Jacquard 24"`;
    ctx.textBaseline = "alphabetic";
    ctx.textAlign = "left";
    const box = ctx.measureText(letter);
    const x = width / 2 - (box.actualBoundingBoxRight - box.actualBoundingBoxLeft) / 2, y = width / 2 + (box.actualBoundingBoxAscent - box.actualBoundingBoxDescent) / 2;
    ctx.lineJoin = "miter"; ctx.lineWidth = width * 0.075; ctx.strokeStyle = BLACK;
    ctx.strokeText(letter, x, y);
    ctx.fillStyle = SKIN;
    ctx.fillText(letter, x, y);
  });
};

/* ---------- Kindling a screenshot: it starts as characters, then burns through to the real image ---------- */

const kindle = (figure) => {
  const img = $("img", figure), canvas = $("canvas", figure);
  let cells = null, run = 0;
  const measure = () => {
    const { ctx, width, height } = fit(canvas);
    const cw = Math.max(6, width / 150), ch = cw * 1.75, cols = Math.ceil(width / cw), rows = Math.ceil(height / ch);
    const small = Object.assign(document.createElement("canvas"), { width: cols, height: rows });
    const pen = small.getContext("2d", { willReadFrequently: true });
    pen.imageSmoothingQuality = "high";
    // The image can be larger than its frame on phones, so sample it where it is actually drawn.
    pen.drawImage(img, (img.offsetLeft / cw), 0, img.offsetWidth / cw, img.offsetHeight / ch);
    cells = { ctx, width, height, cw, ch, cols, rows, data: pen.getImageData(0, 0, cols, rows).data };
  };
  const char = (c, r, glyph, color) => { cells.ctx.fillStyle = color; cells.ctx.fillText(glyph, c * cells.cw, (r + 0.8) * cells.ch); };
  const ash = () => {
    measure();
    const { ctx, width, height, cols, rows, data, ch } = cells;
    ctx.fillStyle = BLACK; ctx.fillRect(0, 0, width, height);
    ctx.font = `600 ${ch * 0.86}px "Plex Mono", monospace`;
    for (let r = 0; r < rows; r += 1) for (let c = 0; c < cols; c += 1) {
      const i = (r * cols + c) * 4, [red, green, blue] = [data[i], data[i + 1], data[i + 2]];
      const v = Math.min(1, Math.max(0, (Math.max(red, green, blue) - 26) / 150));
      const glyph = RAMP[Math.round(v * 9)];
      if (glyph !== " ") char(c, r, glyph, blue > red * 1.5 ? SOUL : red > blue * 1.6 ? "#d8a03c" : v > 0.5 ? SKIN : "#7d745f");
    }
  };
  const burn = async (quick = false) => {
    const mine = (run += 1), lit = quick ? 0 : 350, takes = quick ? 480 : 1500;
    await img.decode().catch(() => {});
    if (mine !== run) return;
    if (still.matches) { fit(canvas).ctx.clearRect(0, 0, canvas.width, canvas.height); return; }
    ash();
    const { ctx, height, cw, ch, cols, rows } = cells, started = performance.now() + lit;
    const edge = Array.from({ length: cols }, (_, c) => Math.sin(c * 0.16) * 3 + Math.sin(c * 0.43 + 2) * 2 + hash(c, 1) * 3);
    const frame = (now) => {
      if (mine !== run) return;
      const front = rows + 9 - Math.max(0, (now - started) / takes) * (rows + 26);
      for (let c = 0; c < cols; c += 1) {
        const top = Math.round(front + edge[c] + Math.sin(now / 90 + c) * 1.2);
        if (top > rows + 7) continue;
        ctx.clearRect(c * cw - 0.5, Math.max(0, top) * ch, cw + 1, height);
        for (let k = 0; k < 7; k += 1) if (top + k >= 0 && hash(c, k + Math.floor(now / 60)) > k / 8) char(c, top + k, RAMP[Math.max(2, 9 - k)], k < 1 ? "#eaf6ff" : k < 3 ? SOUL : k < 5 ? "#3a7fe8" : "#24489f");
      }
      if (front < -16) ctx.clearRect(0, 0, cells.width, height);
      else requestAnimationFrame(frame);
    };
    requestAnimationFrame(frame);
  };
  // Cover the image with its ASCII before it scrolls in; burn once a good part of it is visible.
  new IntersectionObserver(([entry], seen) => {
    if (!entry.isIntersecting) return;
    seen.disconnect();
    if (!still.matches) img.decode().then(() => { if (run === 0) ash(); }).catch(() => {});
  }, { rootMargin: "60% 0px" }).observe(figure);
  new IntersectionObserver(([entry], seen) => {
    if (!entry.isIntersecting) return;
    seen.disconnect();
    burn();
  }, { threshold: 0.35 }).observe(figure);
  return burn;
};

/**
 * A row of tabs that moves on by itself while it is on screen. The bar filling up on the current tab is the clock: a CSS
 * animation, so pausing it pauses everything, and with reduced motion it never starts. Picking a tab stops the show.
 */
const autoplay = (root, show) => {
  const buttons = $$("[role=tab]", root), pause = $(".pause", root);
  const set = (playing) => {
    root.classList.toggle("stopped", !playing);
    pause.textContent = playing ? "[ pause ]" : "[ play ]";
  };
  const pick = (index) => {
    for (const [i, each] of buttons.entries()) { each.ariaSelected = String(i === index); each.tabIndex = i === index ? 0 : -1; }
    show(buttons[index], index);
  };
  const current = () => buttons.findIndex((button) => button.ariaSelected === "true");
  buttons.forEach((button, i) => {
    button.addEventListener("click", () => { set(false); if (current() !== i) pick(i); });
    button.addEventListener("animationend", (event) => { if (event.pseudoElement === "::after") pick((current() + 1) % buttons.length); });
    button.addEventListener("keydown", (event) => {
      const next = { ArrowRight: i + 1, ArrowLeft: i - 1, Home: 0, End: buttons.length - 1 }[event.key];
      if (next === undefined) return;
      event.preventDefault();
      const target = (next + buttons.length) % buttons.length;
      buttons[target].focus();
      set(false);
      pick(target);
    });
  });
  pause.addEventListener("click", () => set(root.classList.contains("stopped")));
  new IntersectionObserver(([entry]) => root.classList.toggle("seen", entry.isIntersecting), { threshold: 0.35 }).observe(root);
};

const tabs = (viewer) => {
  const figure = $(".kindle", viewer), img = $("img", figure), burn = kindle(figure);
  const shot = (button) => `img/screens/${button.dataset.shot}.webp`;
  // The next screens are fetched once the first one shows, so a change never waits for the network.
  img.decode().then(() => { for (const button of $$("[role=tab]", viewer)) new Image().src = shot(button); }).catch(() => {});
  autoplay(viewer, (button) => {
    figure.ariaLabel = button.textContent;
    img.alt = button.dataset.alt;
    img.src = shot(button);
    burn(true);
  });
};

/* ---------- The four strips ---------- */

// Each returns [brightness, color] for a cell: x 0…1, y 0…1, seconds, column, row.
const SCENES = {
  // A shelf of spines; now and then one is pulled up and read.
  shelf: (x, y, t, c) => {
    const spine = Math.floor(c / 3), pulled = Math.floor(t / 1.6) * 7 % 23, mine = spine % 23 === pulled;
    const lift = mine ? Math.sin(((t / 1.6) % 1) * Math.PI) * 0.2 : 0, top = 0.24 + hash(spine, 4) * 0.12 - lift;
    if (y > 0.9) return [0.65, SKIN];
    if (c % 3 === 2 || y < top || y > 0.9 - lift) return [0, SKIN];
    return [mine ? 1 : 0.25 + hash(spine, 9) * 0.5, mine ? RED : SKIN];
  },
  // Rings go out from us; peers light up as a ring passes over them.
  radar: (x, y, t, c, r, aspect) => {
    const d = Math.hypot((x - 0.5) * aspect, y - 0.5), ring = (d - t * 0.42) % 0.62, near = Math.exp(-(((ring + 0.62) % 0.62) ** 2) * 160);
    if (d < 0.07) return [1, RED];
    if (hash(c, r) > 0.972) return [0.45 + near * 0.55, near > 0.35 ? SOUL : SKIN];
    return [near * 0.5, SKIN];
  },
  // Many streams bend into one, and the one ends in your machine.
  river: (x, y, t, c, r) => {
    const pull = Math.min(1, x * 1.25) ** 2 * (3 - 2 * Math.min(1, x * 1.25));
    for (let i = 0; i < 5; i += 1) {
      const lane = (0.12 + i * 0.19) * (1 - pull) + 0.5 * pull;
      if (Math.abs(y - lane) < 0.045 + pull * 0.05) {
        const flow = ((c * 0.09 - t * (0.9 + i * 0.13) + i * 0.4) % 1 + 1) % 1;
        return i === 3 && x < 0.62 ? [0.12, SKIN] : [flow, i === 1 ? SOUL : SKIN]; // one peer went quiet
      }
    }
    return [x > 0.955 ? 0.9 : 0, RED];
  },
  // Lines of a ledger being written, one after the other.
  file: (x, y, t, c, r) => {
    const line = Math.floor(r / 2), head = (t * 0.55) % 9, length = 0.42 + hash(line, 3) * 0.45, start = 0.08 + (line % 4 ? 0.07 : 0);
    if (r % 2 || line > head || x < start) return [0, SKIN];
    const written = line === Math.floor(head) ? start + (head % 1) * (length - start) : length;
    if (x > written) return [0, SKIN];
    return [written - x < 0.02 && line === Math.floor(head) ? 1 : 0.35 + hash(c, line) * 0.5, line % 4 ? SKIN : RED];
  },
};

const scene = (canvas) => {
  const field = SCENES[canvas.dataset.scene];
  animate(canvas, 14, (now) => {
    const { ctx, width, height } = fit(canvas), cw = 9, ch = 15, cols = Math.floor(width / cw), rows = Math.floor(height / ch);
    ctx.clearRect(0, 0, width, height);
    ctx.font = '600 14px "Plex Mono", monospace';
    ctx.textBaseline = "middle";
    const t = still.matches ? 3.4 : now % 3600;
    for (let r = 0; r < rows; r += 1) for (let c = 0; c < cols; c += 1) {
      const [v, color] = field(c / cols, r / rows, t, c, r, width / height);
      const glyph = RAMP[Math.min(9, Math.max(0, Math.round(v * 9)))];
      if (glyph === " ") continue;
      ctx.fillStyle = color;
      ctx.fillText(glyph, (width - cols * cw) / 2 + c * cw, (height - rows * ch) / 2 + (r + 0.5) * ch);
    }
  });
};

/* ---------- Auto: the app's folder ranking (crates/domain/src/search/rank.rs) on four records, one after the other ---------- */

const TIERS = ["wav", "flac", "alac", "mp3_320", "mp3_low", "other"];
const NAMES = { wav: "WAV", flac: "FLAC", mp3_320: "MP3 320", mp3_low: "MP3 192" };
const all = (count) => Array.from({ length: count }, (_, track) => track);
const NIGHT = [
  { title: "Kindling", artist: "Cinder Choir", tracks: 8, folders: [
    { peer: "nightbus", tier: "flac", holds: [1] },
    { peer: "tapehead71", tier: "mp3_low", holds: all(8) },
    { peer: "wax.cabinet", tier: "flac", holds: all(5) },
    { peer: "sidechain-sue", tier: "mp3_320", holds: all(8) },
  ] },
  { title: "Vespers", artist: "Hollow Parish", tracks: 5, folders: [{ peer: "wax.cabinet", tier: "flac", holds: all(5) }] },
  { title: "Blackdamp", artist: "Coalface", tracks: 7, folders: [{ peer: "tapehead71", tier: "mp3_low", holds: all(7) }] },
  { title: "Salt Suite", artist: "Low Tide Trio", tracks: 6, folders: [
    { peer: "crate.moth", tier: "flac", holds: all(6) },
    { peer: "sidechain-sue", tier: "mp3_320", holds: all(6) },
  ] },
];

/** Below the floor last, then most tracks, then best format. The app breaks further ties on checks and peer speed. */
export const rankFolders = (folders, floor) => folders
  .map((folder) => ({ ...folder, below: floor !== "any" && TIERS.indexOf(folder.tier) > TIERS.indexOf(floor) }))
  .sort((a, b) => a.below - b.below || b.holds.length - a.holds.length || TIERS.indexOf(a.tier) - TIERS.indexOf(b.tier));

/** What Auto queues: one folder if it holds everything, otherwise a mix; never from below the floor. */
export const planDownload = (ranked, tracks) => {
  const allowed = ranked.filter((folder) => !folder.below);
  const whole = allowed.find((folder) => folder.holds.length === tracks);
  return Array.from({ length: tracks }, (_, track) => whole ?? allowed.find((folder) => folder.holds.includes(track)) ?? null);
};

/** A record seen from above. Groove n lights up with `lit()[n]`, and once Auto is on the rim burns. */
const disc = (canvas, state) => {
  let heat = [], fire = 0;
  animate(canvas, 24, (now) => {
    const { ctx, width } = fit(canvas), cw = Math.max(5, width / 76), ch = cw * 1.7, cols = Math.floor(width / cw), rows = Math.floor(width / ch);
    const { lit, on } = state(), grooves = lit.length, ease = still.matches ? 1 : 0.16;
    ctx.clearRect(0, 0, width, width);
    ctx.font = `600 ${ch * 0.86}px "Plex Mono", monospace`;
    ctx.textBaseline = "middle";
    if (heat.length !== grooves) heat = lit.map(Number);
    heat = heat.map((h, i) => h + (Number(lit[i]) - h) * ease);
    fire += (Number(on) - fire) * ease * 0.5;
    const spin = still.matches ? 0.6 : now * 1.9, rim = 0.74;
    for (let r = 0; r < rows; r += 1) for (let c = 0; c < cols; c += 1) {
      const x = ((c + 0.5) / cols) * 2 - 1, y = ((r + 0.5) / rows) * 2 - 1, d = Math.hypot(x, y), a = Math.atan2(y, x);
      if (d < 0.035) continue;
      let v, color;
      if (d > rim) {
        // Flames lean up: tongues are longer on top, and their edge is noise that rises.
        const t = still.matches ? 2 : now, up = Math.max(0, -y / d), away = d - rim;
        const lick = 0.5 + 0.5 * Math.sin(a * 9 + Math.sin(t * 2.1 + a * 3) * 1.8) * Math.sin(a * 5 - t * 1.7);
        const reach = fire * (0.05 + 0.07 * lick + up * (0.05 + 0.12 * lick) + 0.03 * hash(c, r + Math.floor(t * 9)));
        v = 1.05 - away / Math.max(0.001, reach);
        if (v <= 0.06) continue;
        color = v > 0.8 ? "#eaf6ff" : v > 0.45 ? SOUL : v > 0.22 ? "#3a7fe8" : "#24489f";
      } else if (d < rim * 0.32) {
        v = d > rim * 0.29 ? 0.9 : Math.cos(a * 3 - spin * 3) > 0.1 ? 0.75 : 0.35; color = RED;
      } else {
        const shine = Math.abs(Math.cos(a - 0.7)) ** 14; // light stays put while the record turns
        const deep = ((rim - d) / (rim * 0.68)) * grooves, track = Math.min(grooves - 1, Math.floor(deep));
        const wave = hash(track, Math.floor(((a - spin + 60 * Math.PI) % (2 * Math.PI)) * (5 + (d / rim) * 14)));
        v = deep % 1 < 0.16 ? 0 : 0.14 + wave * 0.24 + shine * 0.4 + heat[track] * (0.3 + wave * 0.35);
        color = heat[track] > 0.5 ? "#e0bd68" : shine > 0.4 ? SKIN : "#7d745f";
      }
      const glyph = RAMP[Math.min(9, Math.round(v * 9))];
      if (glyph === " ") continue;
      ctx.fillStyle = color;
      ctx.fillText(glyph, c * cw, (r + 0.5) * ch);
    }
  });
};

/** What a record ends up as once Auto has been through it. */
export const outcome = (plan, record) => {
  const taken = plan.filter(Boolean), best = record.folders.toSorted((a, b) => TIERS.indexOf(a.tier) - TIERS.indexOf(b.tier))[0];
  if (taken.length === 0) return { waits: true, text: `only ${NAMES[best.tier]}, waits for you` };
  if (taken.length < record.tracks) return { waits: true, text: `${taken.length} of ${record.tracks} in ${NAMES[taken[0].tier]}, the rest waits for you` };
  return { waits: false, text: `filed in ${NAMES[taken[0].tier]}` };
};

const auto = (root) => {
  const lever = $("#lever"), list = $(".night", root), left = $("#left"), banner = $(".banner", root), radios = $$("input", root);
  const total = NIGHT.reduce((sum, record) => sum + record.tracks, 0);
  let run = 0, lit = Array(8).fill(false), yours = false;
  const rows = NIGHT.map(({ title, artist }) => {
    const row = document.createElement("li");
    row.innerHTML = `<b>${title}</b><span class="by">${artist}</span><span class="cells" aria-hidden="true"></span><span class="end"></span>`;
    list.append(row);
    return row;
  });
  const cells = (i, landed) => { $(".cells", rows[i]).innerHTML = all(NIGHT[i].tracks).map((track) => (landed.has(track) ? "█" : "<s>░</s>")).join(""); };
  const health = (missing, words = `${missing} tracks missing`) => {
    left.textContent = words;
    for (const bar of $$(".hp i", root)) bar.style.transform = `scaleX(${missing / total})`;
  };
  const on = () => lever.ariaChecked === "true";
  const reset = () => {
    run += 1;
    lit = Array(8).fill(false);
    banner.classList.remove("on");
    rows.forEach((row, i) => { row.className = ""; $(".end", row).textContent = "never hunted"; cells(i, new Set()); });
    health(total);
  };
  const flip = (next) => {
    lever.ariaChecked = String(next);
    $("i", lever).textContent = next ? "On. It hunts and downloads by itself." : "Off. Nothing happens until you ask.";
    root.classList.toggle("on", next);
    reset();
    return next ? work() : undefined;
  };
  const work = async () => {
    const mine = run, floor = radios.find((radio) => radio.checked).value;
    let missing = total, waiting = 0;
    await wait(600);
    for (const [i, record] of NIGHT.entries()) {
      if (mine !== run) return;
      const plan = planDownload(rankFolders(record.folders, floor), record.tracks), landed = new Set();
      rows[i].className = "now";
      $(".end", rows[i]).textContent = "hunting…";
      lit = Array(record.tracks).fill(false);
      await wait(650);
      for (const [track, folder] of plan.entries()) {
        if (mine !== run) return;
        if (!folder) continue;
        $(".end", rows[i]).textContent = `from ${folder.peer}`;
        landed.add(track);
        lit[track] = true;
        cells(i, landed);
        health((missing -= 1));
        await wait(150);
      }
      if (mine !== run) return;
      const { waits, text } = outcome(plan, record);
      waiting += waits;
      rows[i].className = waits ? "waits" : "filed";
      $(".end", rows[i]).textContent = text;
      await wait(500);
    }
    if (mine !== run) return;
    const filed = NIGHT.length - waiting;
    health(missing, missing ? `${missing} tracks wait for your call` : "nothing missing");
    $("span", banner).textContent = `${filed} ${filed === 1 ? "record" : "records"} filed`;
    banner.classList.add("on");
    await wait(2100);
    if (mine === run) banner.classList.remove("on");
  };
  root.addEventListener("change", () => { yours = true; flip(true); });
  lever.addEventListener("click", () => { yours = true; flip(!on()); });
  disc($("#disc"), () => ({ lit, on: on() }));
  flip(false);
  // It plays by itself, one floor after the other, until somebody touches it.
  let playing = false, visible = false;
  const play = async () => {
    if (playing || still.matches) return;
    playing = true;
    for (let round = 0; visible && !yours; round += 1) {
      radios[round % radios.length].checked = true;
      flip(false);
      await wait(900);
      if (yours) break;
      await flip(true);
      await wait(3200);
    }
    playing = false;
  };
  new IntersectionObserver(([entry]) => { visible = entry.isIntersecting; if (visible) play(); }, { threshold: 0.35 }).observe(root);
};

/* ---------- The gate: what a file goes through before Auto takes it (search/tracks.rs, search/check.rs, acquire.rs) ---------- */

export const sameLength = (file, discogs) => Math.abs(file - discogs) <= 5;
const clock = (seconds) => `${Math.floor(seconds / 60)}:${String(seconds % 60).padStart(2, "0")}`;
const KBPS = { mp3_320: 320, mp3_low: 192 };

/** The first reason to leave a file, in plain words, or null when it is the one. */
export const judge = (file, wanted, floor) => {
  if (!file.name.toLowerCase().includes(wanted.title.toLowerCase())) return "title";
  if (!sameLength(file.seconds, wanted.seconds)) return "length";
  if (KBPS[file.tier] && file.bytes * 8 < KBPS[file.tier] * 1000 * file.seconds * 0.78) return "fake";
  if (TIERS.indexOf(file.tier) > TIERS.indexOf(floor)) return "floor";
  return null;
};

const WANTED = { title: "Long Coal", seconds: 444 };
export const OFFERS = [
  { name: "05 Long Goodbye.mp3", tier: "mp3_320", seconds: 441, bytes: 17_600_000 },
  { name: "Long Coal (radio).mp3", tier: "mp3_320", seconds: 221, bytes: 8_800_000 },
  { name: "Long Coal [320 HQ].mp3", tier: "mp3_320", seconds: 444, bytes: 7_100_000 },
  { name: "05 long coal.mp3", tier: "mp3_low", seconds: 443, bytes: 10_600_000 },
  { name: "05 Long Coal.flac", tier: "flac", seconds: 446, bytes: 45_000_000 },
];
export const verdictOf = (offer) => judge(offer, WANTED, "mp3_320");
const STAMPS = { title: "Wrong track", length: "Wrong version", fake: "Fake", floor: "Too low", null: "Taken" };

/** Painted small and soft, two pixels per character, then read back as characters. `gape` opens the jaws. */
const serpent = (canvas, state) => {
  const small = document.createElement("canvas"), paint = small.getContext("2d", { willReadFrequently: true });
  let gape = 0.6, calm = 0, lunge = 0, meals = [];
  animate(canvas, 24, (now) => {
    const { ctx, width, height } = fit(canvas), t = still.matches ? 1.2 : now;
    const cw = Math.max(4.6, Math.min(7, width / 190)), ch = cw * 1.7, cols = Math.ceil(width / cw), rows = Math.floor(height / ch);
    const { right } = state(), ease = still.matches ? 1 : 0.16;
    lunge *= 0.86;
    gape += ((right ? 0 : lunge > 0.55 ? 1.5 : lunge > 0.12 ? 0 : 0.6) - gape) * (lunge > 0.12 ? 0.5 : ease);
    calm += ((right ? 1 : 0) - calm) * ease * 0.7;
    // Painting happens on the page's own scale, so shapes keep their proportions.
    small.width = cols * 2; small.height = rows * 2;
    paint.setTransform(2 / cw, 0, 0, 2 / ch, 0, 0);
    const u = height / 13, mid = height * 0.56, k = u * 1.3, narrow = width < 704;
    const nose = width * (narrow ? 0.86 : 0.5) + lunge * u * 4 - calm * u * 1.5, length = nose - k * 4.7;
    const spine = (x) => mid + Math.sin(x / (u * 3.1) - t * 1.9) * u * 2.5 * Math.min(1, (length - x) / (u * 9) + 0.12) * Math.min(1, 0.35 + x / (u * 8));
    // What it swallowed travels down the body as a lump.
    const eaten = meals.map((at) => (performance.now() - at) / 1000).filter((age) => age < 3.4);
    meals = meals.slice(meals.length - eaten.length);
    const lump = (x) => eaten.reduce((sum, age) => sum + Math.exp(-(((x - (length - age * width * 0.19)) / (u * 1.5)) ** 2)) * Math.max(0, 1 - age / 3.4), 0);
    const girth = (x) => u * 1.75 * Math.min(1, 0.06 + x / (u * 13)) * (1 - 0.22 * Math.max(0, 1 - (length - x) / (u * 4))) * (1 + lump(x) * 0.6);
    const blob = (x, y, r, v) => { paint.fillStyle = `rgb(${v},0,0)`; paint.beginPath(); paint.arc(x, y, r, 0, 7); paint.fill(); };
    const shape = (v, points) => { paint.fillStyle = `rgb(${v},0,0)`; paint.beginPath(); points.forEach(([x, y]) => paint.lineTo(x, y)); paint.fill(); };
    const step = u * 0.3;
    for (let x = 0; x < length; x += step) blob(x, spine(x), girth(x), 235);
    for (let x = 0; x < length; x += step) {
      blob(x, spine(x) + girth(x) * 0.06, girth(x) * 0.8, 60);
    }
    // Diamonds down the back, lighter belly under them.
    for (let x = u; x < length - u; x += u * 2.1) {
      const y = spine(x), g = girth(x), w = Math.min(u * 0.95, g * 0.8);
      shape(245, [[x - w, y - g * 0.12], [x, y - g * 0.72], [x + w, y - g * 0.12], [x, y + g * 0.42]]);
      if (g > u) shape(60, [[x - w * 0.4, y - g * 0.14], [x, y - g * 0.4], [x + w * 0.4, y - g * 0.14], [x, y + g * 0.1]]);
    }
    const y = spine(length), open = gape * 0.5 + (gape > 0.5 ? Math.sin(t * 5) * 0.05 : 0);
    const turn = (angle, points) => points.map(([a, b]) => [length + (a * Math.cos(angle) - b * Math.sin(angle)) * k, y + (a * Math.sin(angle) + b * Math.cos(angle)) * k]);
    const upper = -open * 0.75, lower = open * 0.9;
    if (Math.sin(t * 2.3) > 0.1 || gape > 0.5) shape(210, turn(Math.sin(t * 9) * 0.07, [[1, -0.1], [5.6, -0.14], [6.7, -0.8], [5.9, 0], [6.7, 0.65], [5.6, 0.14], [1, 0.12]]));
    shape(255, turn(lower, [[-1, 0.1], [1.2, 0.2], [4.3, 0.25], [4.2, 0.8], [2.4, 1.4], [0.4, 1.65], [-1.3, 1.4]]));
    shape(90, turn(lower, [[-0.6, 0.6], [1.2, 0.62], [3.5, 0.62], [2.2, 1], [0.4, 1.22], [-0.8, 1.05]]));
    shape(255, turn(upper, [[-1.5, 0.5], [-1.6, -1.2], [-0.2, -1.95], [1.7, -1.9], [3.2, -1.15], [4.7, -0.8], [4.8, 0.02], [2.2, 0.12]]));
    shape(70, turn(upper, [[-1, 0], [-1.1, -0.95], [0, -1.5], [1.4, -1.45], [2.9, -0.8], [4.2, -0.48], [4.2, -0.3], [2, -0.25]]));
    if (gape > 0.3) {
      for (const tooth of [2.5, 3.4, 4.35]) shape(255, turn(upper, [[tooth - 0.3, 0], [tooth + 0.3, 0], [tooth + 0.05, (tooth > 4 ? 1.5 : 1) * gape]]));
      for (const tooth of [2.2, 3.1, 4]) shape(255, turn(lower, [[tooth - 0.28, 0.3], [tooth + 0.28, 0.3], [tooth, -0.75 * gape]]));
    }
    const [eye] = turn(upper, [[1.35, -0.85]]);
    blob(eye[0], eye[1], k * 0.46, 255);
    blob(eye[0], eye[1], k * 0.16, 0);
    const pixels = paint.getImageData(0, 0, cols * 2, rows * 2).data;
    ctx.clearRect(0, 0, width, height);
    ctx.font = `600 ${ch * 0.86}px "Plex Mono", monospace`;
    ctx.textBaseline = "middle"; ctx.textAlign = "center";
    const front = (nose + u * 9) * (1 - calm); // the colour runs down the body from the head
    for (let r = 0; r < rows; r += 1) for (let c = 0; c < cols; c += 1) {
      const i = (r * 2 * cols * 2 + c * 2) * 4, below = i + cols * 2 * 4;
      const v = (pixels[i] + pixels[i + 4] + pixels[below] + pixels[below + 4]) / 1020;
      const glyph = RAMP[Math.min(9, Math.round(v * 9.4))];
      if (glyph === " ") continue;
      const x = (c + 0.5) * cw;
      ctx.fillStyle = x > front + (hash(c, r) - 0.5) * u * 5 ? "#1b4c9b" : x > length - u * 0.6 ? "#a51d12" : "#14110c";
      ctx.fillText(glyph, x, (r + 0.5) * ch);
    }
  });
  return () => { lunge = 1; meals.push(performance.now()); };
};

const gate = (root) => {
  const slip = $(".slip", root), stamp = $(".stamp", slip), wide = matchMedia("(min-width: 44.01rem)");
  let right = false, run = 0;
  const swallow = serpent($("canvas", root), () => ({ right }));
  const put = (index) => {
    const offer = OFFERS[index], verdict = verdictOf(offer);
    $(".name", slip).textContent = offer.name;
    $(".tier", slip).textContent = NAMES[offer.tier];
    $(".time", slip).textContent = clock(offer.seconds);
    $(".size", slip).textContent = `${(offer.bytes / 1e6).toFixed(1)} MB`;
    slip.dataset.caught = verdict ?? "none";
    stamp.textContent = STAMPS[verdict];
    return verdict;
  };
  const show = async (index) => {
    const mine = (run += 1), verdict = put(index);
    right = false;
    slip.classList.remove("judged");
    for (const old of slip.getAnimations()) old.cancel();
    if (still.matches) { slip.classList.add("judged"); right = verdict === null; return; }
    slip.animate([{ transform: wide.matches ? "translateX(40vw)" : "translateY(3rem)", opacity: 0 }, { transform: "none", opacity: 1 }], { duration: 520, easing: "cubic-bezier(.2,.8,.2,1)" });
    await wait(950);
    if (mine !== run) return;
    slip.classList.add("judged");
    if (verdict === null) { right = true; return; }
    // Long enough to read the stamp when it runs by itself; when somebody picked the step, the file stays on the table.
    await wait(1900);
    if (mine !== run || root.classList.contains("stopped")) return;
    swallow();
    slip.animate([{ transform: "none", opacity: 1 }, { transform: wide.matches ? "translateX(-34%) scale(.12)" : "translateY(-9rem) scale(.12)", opacity: 0 }], { duration: 260, easing: "cubic-bezier(.6,0,.9,.4)", fill: "forwards" });
  };
  autoplay(root, (_, index) => show(index));
  if (still.matches) show(0);
  else {
    put(0);
    new IntersectionObserver(([entry], seen) => { if (entry.isIntersecting) { seen.disconnect(); show(0); } }, { threshold: 0.35 }).observe(root);
  }
};

/* ---------- The ruins ---------- */

const RUINS = [
  // [before, after, kind]
  ["Hollow Parish - Vespers/", "Hollow Parish - Vespers/", "dir"],
  ["├── Track01.flac", "├── Matins.flac"],
  ["├── 02_lauds_(vinyl rip).flac", "├── Lauds.flac"],
  ["├── Prime.flac    [title: Track 3]", "├── Prime.flac    [title: Prime]"],
  ["├── A4.flac", "├── Vespers.flac"],
  ["├── Vespers.mp3", ""],
  ["└── compline-FINAL.flac", "└── Compline.flac"],
];

/** How solid the wall is at a cell: 0 is sky. The keep, two towers, a curtain wall and a gate, all in units of height. */
const wall = (x, y) => {
  const crown = (left, right, top, tooth = 0.045) => x >= left && x <= right && y >= top + (Math.floor((x - left) / tooth) % 2 ? 0.05 : 0);
  const gateway = Math.abs(x) < 0.085 && y > 0.72 && (y > 0.8 || Math.hypot(x, y - 0.8) < 0.085);
  if (gateway) return Math.floor(x * 60) % 2 ? 0.5 : 0.12;
  if (crown(-0.17, 0.17, 0.2)) return 0.8;
  for (const side of [-1, 1]) {
    const tower = x * side;
    if (tower > 0.44 && tower < 0.66 && crown(side > 0 ? 0.42 : -0.68, side > 0 ? 0.68 : -0.42, 0.36, 0.04)) return 0.95;
    if (tower > 1.02 && tower < 1.2 && y >= 0.52 + (Math.floor(tower / 0.04) % 2 ? 0.05 : 0)) return 0.85;
  }
  return crown(-1.2, 1.2, 0.62) ? 0.6 : 0;
};
const WINDOWS = [[0, 0.36], [-0.08, 0.5], [0.08, 0.5], [-0.55, 0.5], [0.55, 0.5], [-0.55, 0.66], [0.55, 0.66], [-1.11, 0.66], [1.11, 0.66]];

/** The castle: bricks go missing from the top down when the folder is a ruin, and come back as it is repaired. */
const castle = (canvas, whole) => {
  const ruin = 0.36;
  let built = ruin;
  animate(canvas, 20, (now) => {
    const { ctx, width, height } = fit(canvas), cw = Math.max(5, Math.min(8, width / 130)), ch = cw * 1.7, cols = Math.floor(width / cw), rows = Math.floor(height / ch);
    const aim = whole() ? 1 : ruin;
    built = still.matches ? aim : built + Math.max(-0.04, Math.min(0.014, aim - built));
    ctx.clearRect(0, 0, width, height);
    ctx.font = `600 ${ch * 0.86}px "Plex Mono", monospace`;
    ctx.textBaseline = "middle";
    const t = still.matches ? 1 : now, put = (glyph, color, c, r) => { ctx.fillStyle = color; ctx.fillText(glyph, c * cw, (r + 0.5) * ch); };
    const scale = Math.min(1, width / (height * 2.5));
    for (let r = 0; r < rows; r += 1) for (let c = 0; c < cols; c += 1) {
      const x = (((c + 0.5) * cw - width / 2) / height) / scale, y = 1 - (1 - (r + 0.5) / rows) / scale, noise = hash(c, r);
      const v = y > 0.965 ? 0 : wall(x, y);
      // Bricks are laid in courses: each one arrives whole, lower courses first.
      const course = Math.floor(r / 3), brick = Math.floor((c + (course % 2) * 3) / 6), laid = built * 1.35 > (1 - y) * 0.95 + hash(brick, course) * 0.35;
      const edge = !laid && built * 1.35 + 0.05 > (1 - y) * 0.95 + hash(brick, course) * 0.35;
      if (y > 0.965) { put(noise > 0.5 ? "=" : "-", "#6d6554", c, r); continue; }
      if (v && laid) {
        const lamp = WINDOWS.some(([wx, wy]) => Math.abs(x - wx) < 0.014 && Math.abs(y - wy) < 0.04);
        if (lamp) { put(built > 0.9 ? "@" : ":", built > 0.9 ? (hash(c, Math.floor(t * 3)) > 0.3 ? SOUL : "#eaf6ff") : "#4a443a", c, r); continue; }
        const mortar = r % 3 === 2 || (c + (course % 2) * 3) % 6 === 5;
        put(mortar ? "." : RAMP[Math.min(9, Math.round(v * 6 + noise * 3))], mortar ? "#6d6554" : v > 0.7 ? SKIN : "#a89e88", c, r);
      } else if (edge && v && whole()) put(RAMP[3 + Math.floor(noise * 6)], SOUL, c, r);
      else if (built < 0.8 && y > 0.9 && Math.abs(x) < 1.35 && noise > 0.45 + built * 0.6) put(noise > 0.75 ? "%" : "o", RED, c, r); // rubble
      else if (y < 0.5 && noise > 0.992) put(hash(c, r + Math.floor(t * 0.7)) > 0.4 ? "." : "+", "#6d6554", c, r); // night sky
    }
    // The flag goes up last.
    if (built > 0.96) for (let r = 0; r < 5; r += 1) {
      const top = Math.round((1 - (1 - 0.2) * scale) * rows) - 5 + r, middle = Math.round(cols / 2);
      put("|", SKIN, middle, top);
      if (r < 3) for (let c = 1; c < 11 - r; c += 1) if (Math.sin(c * 0.7 - t * 5) * 0.8 + 1 > r * 0.4) put("#", RED, middle + c, top + Math.round(Math.sin(c * 0.6 - t * 5) * 0.5));
    }
  });
};

const ruins = (tree, button) => {
  const lines = RUINS.map(([, , kind]) => { const line = document.createElement("span"); if (kind) line.className = "dir"; return line; });
  const note = Object.assign(document.createElement("span"), { className: "dim" });
  tree.append(...lines.flatMap((line) => [line, "\n"]), "\n", note);
  let fixed = false, run = 0, yours = false;
  castle($("#castle"), () => fixed);
  const settle = () => {
    lines.forEach((line, i) => { line.textContent = RUINS[i][fixed ? 1 : 0]; if (i) { line.classList.toggle("bad", !fixed); line.classList.toggle("good", fixed); } });
    note.textContent = fixed ? "5 of 5 tracks agree with Discogs" : "4 wrong names, 1 wrong tag, 1 double";
  };
  const turn = async () => {
    const mine = (run += 1);
    fixed = !fixed;
    button.ariaPressed = String(fixed);
    button.textContent = fixed ? "Ruin it again" : "Repair it";
    const [from, to] = fixed ? [0, 1] : [1, 0];
    // Each line breaks into noise, then settles, top to bottom.
    for (let frame = 0; !still.matches && frame < 34; frame += 1) {
      if (mine !== run) return;
      lines.forEach((line, i) => {
        const a = RUINS[i][from], b = RUINS[i][to], k = (frame - i * 1.8) / 16;
        if (k < 0 || a === b) return;
        const size = Math.round(a.length + (b.length - a.length) * Math.min(1, k));
        line.textContent = k >= 1 ? b : Array.from({ length: size }, (_, c) => (c < 4 && i ? (b || a)[c] ?? " " : c / size < k * 1.15 - 0.15 ? b[c] ?? "" : RAMP[1 + Math.floor(Math.random() * 9)])).join("");
        line.classList.toggle("bad", !fixed && k > 0.5); line.classList.toggle("good", fixed && k > 0.3);
      });
      await wait(36);
    }
    if (mine === run) settle();
  };
  button.addEventListener("click", () => { yours = true; turn(); });
  settle();
  // It repairs itself when it comes on screen, falls and rises again, until somebody takes the button.
  let playing = false, visible = false;
  const play = async () => {
    if (playing || still.matches) return;
    playing = true;
    await wait(900);
    while (visible && !yours) { turn(); await wait(fixed ? 7500 : 2600); }
    playing = false;
  };
  new IntersectionObserver(([entry]) => { visible = entry.isIntersecting; if (visible) play(); }, { threshold: 0.4 }).observe(tree.closest(".restored"));
};

/* ---------- The open source: this very script, being written, cut and rewritten, one real commit after the other ---------- */

const COMMITS = [
  "fix(filing): file a download only once it is whole",
  "feat(manual): let the user download a folder the matcher refuses",
  "fix(slskd): cancel the download itself, not its batch",
  "feat(library): sort by when a download last finished",
  "fix(web): fit the mobile navigation drawer on one screen",
  "fix(library): split Never hunted and Incomplete tabs",
];

const scriptorium = async (canvas) => {
  const source = await fetch(import.meta.url).then((answer) => answer.text(), () => "");
  const lines = source.split("\n").filter((line) => line.trim().length > 6 && line.length < 130);
  if (lines.length < 80) return;
  let next = Math.floor(lines.length * 0.3), pages = [], started = 0, turn = 0, edit = null, wide = 0;
  const take = () => lines[(next += 1) % lines.length];
  const plan = (rows) => {
    // One commit: a few lines go in one page, and as many or more come in their place.
    const page = turn % pages.length, at = 2 + Math.floor(hash(turn, 3) * (rows - 9)), cut = 1 + Math.floor(hash(turn, 5) * 3);
    return { page, at, cut, add: Array.from({ length: cut + Math.floor(hash(turn, 7) * 3) }, take), message: COMMITS[turn % COMMITS.length] };
  };
  animate(canvas, 30, (now) => {
    const { ctx, width, height } = fit(canvas), size = width < 704 ? 11 : 13, cw = size * 0.6, ch = Math.round(size * 1.5);
    const foot = ch * 5, rows = Math.floor((height - foot) / ch), columns = width < 704 ? 1 : width < 1200 ? 2 : 3, gap = cw * 5, span = Math.floor((width - gap * (columns - 1)) / columns / cw);
    if (wide !== columns * 1000 + rows) { wide = columns * 1000 + rows; pages = Array.from({ length: columns }, () => Array.from({ length: rows }, take)); edit = null; }
    if (!edit) { edit = plan(rows); started = now; }
    const age = still.matches ? 9 : now - started, { page, at, cut, add, message } = edit;
    ctx.clearRect(0, 0, width, height);
    ctx.font = `400 ${size}px "Plex Mono", monospace`;
    ctx.textBaseline = "middle"; ctx.textAlign = "left";
    // 0–0.8 s the old lines burn, then the new ones are typed, then the commit is sealed.
    const burnt = Math.min(1, age / 0.8), typed = Math.max(0, age - 0.8) * 85, whole = add.reduce((sum, line) => sum + Math.min(span, line.length), 0);
    const sealed = Math.max(0, typed - whole) / 85, push = Math.max(0, Math.min(1, (age - 0.55) / 0.35)) * (add.length - cut);
    pages.forEach((text, p) => {
      const left = p * (span * cw + gap), mine = p === page;
      const draw = (line, y, color, shown = span) => { ctx.fillStyle = color; ctx.fillText(line.slice(0, Math.min(span, shown)), left, y * ch + ch / 2); };
      text.forEach((line, i) => {
        if (mine && i >= at && i < at + cut) {
          if (burnt >= 1) return;
          const out = [...line.slice(0, span)].map((each, c) => (each === " " || hash(c, i) < burnt * 1.2 - 0.1 ? " " : hash(c + Math.floor(now * 14), i) < burnt * 1.6 ? RAMP[1 + Math.floor(hash(c, i + now) * 8)] : each)).join("");
          return draw(out, i, DARKRED);
        }
        const y = i + (mine && i >= at + cut ? push : 0);
        if (y < rows) draw(line, y, line.trimStart().startsWith("//") || line.trimStart().startsWith("/*") ? "#7a6d54" : "#3f3727");
      });
      if (!mine || age < 0.8) return;
      let budget = typed;
      add.forEach((line, i) => {
        if (budget <= 0 || at + i >= rows) return;
        const long = Math.min(span, line.length), shown = Math.min(long, Math.floor(budget));
        draw(line, at + i, sealed > 1.4 ? "#3f3727" : "#1b4c9b", shown);
        if (budget < long || (i === add.length - 1 && sealed < 0.6 && Math.floor(now * 4) % 2)) { ctx.fillStyle = DARKRED; ctx.fillRect(left + shown * cw, (at + i) * ch + 1, cw, ch - 3); }
        budget -= long;
      });
    });
    // The branch under the pages: a knot for each commit, and the newest one says what it did.
    const y = height - ch * 2.4, step = width < 704 ? 46 : 92, slide = Math.min(1, sealed / 0.45), tip = Math.min(width * 0.34, step * 6);
    ctx.font = `600 ${size + 2}px "Plex Mono", monospace`;
    ctx.fillStyle = "#14110c";
    for (let x = 0; x < tip; x += cw * 1.2) ctx.fillText("-", x, y);
    for (let i = 0; i * step < tip + step; i += 1) {
      const x = tip - (i + slide - 1) * step;
      if (x > tip + 1 || x < 0) continue;
      ctx.fillStyle = i === 0 ? "#1b4c9b" : "#14110c";
      ctx.fillText(i === 0 ? "@" : hash(turn - i, 11) > 0.7 ? "#" : "o", x - cw / 2, y);
    }
    if (sealed > 0) {
      ctx.fillStyle = "#1b4c9b";
      const said = message.slice(0, Math.floor(sealed * 70));
      if (width < 704) ctx.fillText(said.slice(0, Math.floor(width / ((size + 2) * 0.6))), 0, y + ch * 1.4);
      else ctx.fillText(said, tip + cw * 3, y);
    }
    if (sealed > 2.2 && !still.matches) {
      pages[page].splice(at, cut, ...add);
      while (pages[page].length < rows) pages[page].push(take());
      pages[page].length = rows;
      turn += 1; edit = null;
    }
  });
};

/* ---------- Page views for GoatCounter (dashboard at /stats): no cookie, nothing stored in the browser ---------- */

const count = () => {
  if (location.hostname !== "darksoulseek.maxencerobinet.fr" || navigator.webdriver) return;
  navigator.sendBeacon(`/stats/count?${new URLSearchParams({ p: location.pathname, r: document.referrer, s: String(screen.width), rnd: Math.random().toString(36).slice(2) })}`);
};

/* ---------- Docs ---------- */

const copyable = (root) => {
  for (const pre of $$("pre.code", root)) {
    const button = Object.assign(document.createElement("button"), { type: "button", textContent: "Copy" });
    button.addEventListener("click", async () => {
      await navigator.clipboard.writeText($("code", pre).textContent);
      button.textContent = "Copied";
      setTimeout(() => { button.textContent = "Copy"; }, 1600);
    });
    const wrap = Object.assign(document.createElement("div"), { className: "copy" });
    pre.replaceWith(wrap);
    wrap.append(pre, button);
  }
};

const docs = (article) => {
  copyable(article);
  const links = new Map($$(".toc a").map((link) => [link.hash.slice(1), link]));
  const mark = () => {
    const current = $$("h2[id]", article).findLast((heading) => heading.getBoundingClientRect().top < innerHeight * 0.3);
    for (const [id, link] of links) link.toggleAttribute("aria-current", id === current?.id);
  };
  addEventListener("scroll", mark, { passive: true });
  mark();
};

if (globalThis.document) {
  count();
  const fire = $("#fire");
  if (fire) lightFire(fire);
  $$(".viewer").forEach(tabs);
  $$(".kindle").filter((figure) => !figure.closest(".viewer")).forEach(kindle);
  if ($(".arena")) auto($(".arena"));
  if ($("#gate")) gate($("#gate"));
  if ($("#tree")) ruins($("#tree"), $("#repair"));
  if ($("#install")) copyable($("#install"));
  if ($(".docs article")) docs($(".docs article"));
  Promise.all(["40px 'Jacquard 24'", "600 14px 'Plex Mono'"].map((font) => document.fonts.load(font))).then(() => {
    $$("h2[data-initial]").forEach(illuminate);
    $$("canvas[data-scene]").forEach(scene);
    if ($("#code")) scriptorium($("#code"));
  });
}
