/**
 * The water of the Water look, seen from above. Nothing in it is a picture:
 *
 * 1. `RIPPLE`  a wave equation on a grid, pushed by the pointer and by pressed buttons.
 * 2. `SURFACE` the slope of the water: slow waves from all sides, plus those ripples.
 * 3. `CAUSTIC` a net of sunlight bent by that slope and laid on the floor. Where it bunches up, it is bright.
 * 4. `POOL`    the floor as seen through the surface, with the sky and the sun reflected in it.
 * 5. `DROPS`   buttons, knobs and fader caps as drops that bend whatever is under them.
 *
 * Lengths are CSS pixels, with y pointing down as in the page.
 */

/** Controls that are drawn as drops. In decks that are cut short they would show through the sticky rows. */
const DROPS = [
  '.app > header button:not(.plain)', '.app > header select', '.deck button:not(.plain, .x)', '.deck select', '.deck .num',
  '.mixer button', '.player button', '.waves button', '.knob .dial i', '.fader .cap',
].map((s) => `${s}:not(.popover *, .decks.cut *)`).join()

const WAVES = 26
const MAX_DROPS = 256
const FLOATS = 12
/** Pixels between the threads of the net of light, and how far the water reaches past the window. */
const NET = 4
/** Large windows get a coarser net and fewer pixels, so that the waveforms keep scrolling smoothly. */
const LIGHT_AREA = 1.3e6
const MOST_PIXELS = 2.4e6
const MARGIN = 120
const SPLASHES = 8

const HEAD = `#version 300 es
precision highp float; precision highp sampler2D;
uniform vec2 size;
/** Where a place in the window is on the map of slopes, which is larger. */
vec2 wide(vec2 p) { return (p + ${MARGIN}.) / (size + ${2 * MARGIN}.); }
`
const FULL = `${HEAD}
out vec2 p;
uniform float flip;
void main() {
  vec2 c = vec2(gl_VertexID & 1, gl_VertexID >> 1) * 2.;
  p = c * size;
  gl_Position = vec4((c * 2. - 1.) * vec2(1, flip), 0, 1);
}`

const RIPPLE = `${HEAD}
in vec2 p; out vec4 o;
uniform sampler2D last;
uniform vec4 splash[${SPLASHES}];
void main() {
  ivec2 at = ivec2(gl_FragCoord.xy), end = textureSize(last, 0) - 1;
  #define H(x, y) texelFetch(last, clamp(at + ivec2(x, y), ivec2(0), end), 0).r
  vec2 now = texelFetch(last, at, 0).rg;
  float around = (H(1,0) + H(-1,0) + H(0,1) + H(0,-1)) * .2 + (H(1,1) + H(-1,1) + H(1,-1) + H(-1,-1)) * .05 - now.r;
  float h = (now.r + (now.r - now.g) * .992 + around * .5) * .9985;
  for (int i = 0; i < ${SPLASHES}; i++) {
    float d = distance(p, splash[i].xy) / splash[i].z;
    // Pushes as much water up around as down in the middle.
    h -= splash[i].w * (1. - d * d) * exp(-d * d);
  }
  o = vec4(h, now.r, 0, 1);
}`

const SURFACE = `${HEAD}
in vec2 p; out vec4 o;
uniform sampler2D ripple;
uniform vec4 wave[${WAVES}];
uniform float time;
void main() {
  vec2 at = p / size * (size + ${2 * MARGIN}.) - ${MARGIN}.;
  // Bent a little, so that the waves do not show their straight crests.
  vec2 q = at + 26. * vec2(sin(at.y * .0071 + time * .21), sin(at.x * .0063 - time * .17));
  vec2 g = vec2(0);
  for (int i = 0; i < ${WAVES}; i++) g += wave[i].xy * wave[i].w * cos(dot(wave[i].xy, q) - wave[i].z);
  vec2 t = 1. / vec2(textureSize(ripple, 0)), uv = at / size;
  vec2 r = vec2(texture(ripple, uv + vec2(t.x, 0)).r - texture(ripple, uv - vec2(t.x, 0)).r,
                texture(ripple, uv + vec2(0, t.y)).r - texture(ripple, uv - vec2(0, t.y)).r) / (2. * t * size);
  o = vec4(g + r, 0, 1);
}`

/** How far light is moved on its way to the floor, in pixels for a slope of 1. */
const DEPTH = 150
/** The same for the eye. Less than is true, so that the floor stays calm enough to read on. */
const SEEN = 62

const CAUSTIC_V = `${HEAD}
in vec2 at;
uniform sampler2D surface;
out vec2 from; flat out vec3 tint;
void main() {
  vec2 p = at * (size + ${2 * MARGIN}.) - ${MARGIN}.;
  vec2 g = textureLod(surface, wide(p), 0.).xy;
  // Glass, water and rain all bend blue more than red.
  float bend = ${DEPTH}. * (1. + .035 * float(gl_InstanceID - 1));
  tint = vec3(gl_InstanceID == 0, gl_InstanceID == 1, gl_InstanceID == 2);
  from = p;
  // The sun stands to one side. Straight above, the eye would look back along its rays and see the lines swollen.
  gl_Position = vec4((p + vec2(52, 68) - g * bend) / size * 2. - 1., 0, 1);
}`
const CAUSTIC_F = `${HEAD}
in vec2 from; flat in vec3 tint; out vec4 o;
uniform float texels;
void main() {
  // The area of water whose light ends up in this one pixel.
  vec2 a = dFdx(from), b = dFdy(from);
  o = vec4(tint * min(abs(a.x * b.y - a.y * b.x) * texels, 12.), 1);
}`

const SCENE = `
uniform sampler2D surface, caustic;

float hash(vec2 p) { vec3 q = fract(vec3(p.xyx) * .1031); q += dot(q, q.yzx + 33.33); return fract((q.x + q.y) * q.z); }
float noise(vec2 p) {
  vec2 i = floor(p), f = fract(p); f = f * f * (3. - 2. * f);
  return mix(mix(hash(i), hash(i + vec2(1, 0)), f.x), mix(hash(i + vec2(0, 1)), hash(i + 1.), f.x), f.y);
}
vec3 light(vec2 p) {
  vec2 uv = p / size, e = 1.5 / size;
  // The sun is not a point, which softens its light a little.
  return texture(caustic, uv).rgb * .4 + .15 * (texture(caustic, uv + e * vec2(1, .4)).rgb + texture(caustic, uv + e * vec2(-.4, 1)).rgb
    + texture(caustic, uv - e * vec2(1, .4)).rgb + texture(caustic, uv - e * vec2(-.4, 1)).rgb);
}
vec3 ground(vec2 p) {
  float mottle = noise(p * .011) * .6 + noise(p * .034 + 9.) * .4, grain = noise(p * .55) * .6 + hash(floor(p)) * .4;
  vec3 plaster = mix(vec3(.80, .85, .83), vec3(.90, .92, .88), mottle) * (.965 + .07 * grain);
  // Red is lost first on the way down and up again; deeper water is bluer.
  float deep = .75 + .5 * noise(p * .0022 + 3.) + .35 * p.y / size.y;
  vec3 water = exp(-vec3(1.75, .19, .10) * deep);
  vec3 sun = light(p);
  // Bright lines spread within the water, as they do in a photograph.
  sun = pow(sun, vec3(1.25)); sun = sun / (1. + .13 * sun);
  return plaster * water * (vec3(.27, .40, .47) + vec3(.80, .68, .60) * sun);
}
vec3 sky(vec3 r) {
  return mix(vec3(.93, .97, 1.), vec3(.42, .66, .90), smoothstep(-.5, .7, r.y * .7 + r.x * .5 + .1));
}
vec3 film(vec3 c) { return pow(1. - exp(-max(c, 0.) * 1.25), vec3(1. / 2.2)); }
`

const POOL = `${HEAD}
in vec2 p; out vec4 o;
${SCENE}
void main() {
  vec2 g = texture(surface, wide(p)).xy;
  vec3 c = ground(p - g * ${SEEN}.);
  vec3 n = normalize(vec3(-g * 1.6, 1.));
  float f = .02 + .98 * pow(1. - n.z, 5.);
  c = mix(c, sky(reflect(vec3(0, 0, -1), n)), f + .035);
  // Slopes that face the sky are paler than those that turn away from it.
  c *= 1. + dot(g, vec2(-.32, -.42));
  o = vec4(film(c), 1);
}`

const DROP_V = `${HEAD}
in vec2 at; in vec4 box; in vec4 kind; in vec4 dye;
out vec2 p; flat out vec4 b; flat out vec4 k; flat out vec4 d;
void main() {
  p = mix(box.xy - 14., box.xy + box.zw + 18., at);
  b = box; k = kind; d = dye;
  gl_Position = vec4((p / size * 2. - 1.) * vec2(1, -1), 0, 1);
}`
const DROP_F = `${HEAD}
in vec2 p; flat in vec4 b; flat in vec4 k; flat in vec4 d; out vec4 o;
${SCENE}
/** Distance to the edge of the drop, below 0 inside, and the way out. */
vec3 edge(vec2 at) {
  vec2 q = at - b.xy - b.zw * .5, a = abs(q) - b.zw * .5 + k.x, s = sign(q);
  vec2 m = max(a, 0.);
  float l = length(m);
  if (l > 0.) return vec3(l - k.x, s * m / l);
  return a.x > a.y ? vec3(a.x - k.x, s.x, 0) : vec3(a.y - k.x, 0, s.y);
}
float dome(vec2 at, float round) {
  float e = clamp(-edge(at).x / round, 0., 1.);
  return sqrt(1. - (1. - e) * (1. - e));
}
void main() {
  float press = k.y, shown = k.z, hover = k.w;
  float d0 = edge(p).x, inside = clamp(.5 - d0 / max(fwidth(d0), .5), 0., 1.);
  float low = min(b.z, b.w), round = min(low * .5, 15.);

  // The shadow lies away from the sun, and the drop throws a spot of light into it.
  float lift = mix(1., .45, press);
  float shade = edge(p - vec2(2.6, 4.2) * lift).x;
  float dark = .46 * (1. - smoothstep(-5., 7. * lift, shade)) * shown;
  float spot = exp(-pow((edge(p - vec2(1.4, 2.2)).x + .2) / 1.7, 2.)) * max(dot(edge(p).yz, vec2(.5, .8)), 0.) * .5 * shown;
  vec4 below = vec4(vec3(.95, 1., .97) * spot, dark * (1. - spot));
  if (inside <= 0.) { o = below; return; }

  vec2 g = texture(surface, wide(p)).xy;
  // Slope of the drop, taken over a whole pixel so that ridges stay soft.
  vec2 e = vec2(1.1, 0);
  vec2 up = vec2(dome(p + e.xy, round) - dome(p - e.xy, round), dome(p + e.yx, round) - dome(p - e.yx, round)) / 2.2 * round * .62;
  up = up * mix(1., .55, press) + g * .35;
  vec3 n = normalize(vec3(-up, 1.));

  // A drop is a lens: it shows what is under its other side.
  vec2 through = p + up * mix(15., 8., press) - g * ${SEEN}.;
  vec3 c = ground(through);
  // Text has to be read on it, so its middle is calmer and paler than the pool.
  float calm = smoothstep(0., .8, dome(p, round));
  c = mix(c, vec3(.42, .86, .90), .24 * calm);
  c *= 1.06 + .12 * hover - .10 * press;
  // Light enters at the sunny side and gathers on the other one.
  float side = dot(n.xy, normalize(vec2(-.6, -.8)));
  c *= 1. - .50 * smoothstep(.05, .8, side) * vec3(1.15, .95, .85);
  c += vec3(.78, .95, .92) * smoothstep(.08, .75, -side) * .62;
  // The colour of a lit button is dissolved in the water.
  vec3 ink = pow(d.rgb, vec3(2.2));
  c = mix(c, ink * (.42 + .75 * dot(c, vec3(.3, .5, .2))), d.a);

  float f = .02 + .98 * pow(1. - n.z, 4.);
  c = mix(c, sky(reflect(vec3(0, 0, -1), n)) * 1.1, f * .55);
  // Thin dark outline, where the light is turned back into the drop.
  c *= 1. - .50 * smoothstep(-1.8, 0., d0) * (.5 + .5 * smoothstep(-.4, .6, side));
  c = film(c);

  // The sun as a sharp glint, and a window of sky along the upper edge.
  float glint = smoothstep(.962, .985, dot(n, normalize(vec3(-.50, -.62, .95))));
  float pane = smoothstep(.12, .3, -n.y) * (1. - smoothstep(.42, .6, -n.y)) * smoothstep(-.35, .1, .3 - abs(n.x));
  c = mix(c, vec3(1), clamp(glint * .95 + pane * .30, 0., 1.) * mix(1., .6, press));

  float a = inside * shown;
  o = vec4(c * a, a) + below * (1. - a);
}`

type Program = { id: WebGLProgram; at: (name: string) => WebGLUniformLocation | null }
type Target = { tex: WebGLTexture; fbo: WebGLFramebuffer; w: number; h: number }
type Look = { dye: number[]; radius: number; shown: number; key: string; read: number }

/** Draws on `canvas` until the returned function is called. Throws if this computer cannot. */
export function pour(canvas: HTMLCanvasElement): () => void {
  const gl = canvas.getContext('webgl2', { alpha: false, antialias: false, powerPreference: 'low-power' })!
  if (!gl) throw new Error('WebGL 2 is missing')
  if (!gl.getExtension('EXT_color_buffer_float') && !gl.getExtension('EXT_color_buffer_half_float')) throw new Error('Float textures are missing')

  function program(vertex: string, fragment: string): Program {
    const id = gl.createProgram()
    for (const [type, text] of [[gl.VERTEX_SHADER, vertex], [gl.FRAGMENT_SHADER, fragment]] as const) {
      const s = gl.createShader(type)!
      gl.shaderSource(s, text)
      gl.compileShader(s)
      if (!gl.getShaderParameter(s, gl.COMPILE_STATUS) && !gl.isContextLost()) throw new Error(gl.getShaderInfoLog(s) ?? '')
      gl.attachShader(id, s)
    }
    ;['at', 'box', 'kind', 'dye'].forEach((name, i) => gl.bindAttribLocation(id, i, name))
    gl.linkProgram(id)
    if (!gl.getProgramParameter(id, gl.LINK_STATUS) && !gl.isContextLost()) throw new Error(gl.getProgramInfoLog(id) ?? '')
    const known = new Map<string, WebGLUniformLocation | null>()
    return { id, at: (name) => {
      if (!known.has(name)) known.set(name, gl.getUniformLocation(id, name))
      return known.get(name)!
    } }
  }
  function target(w: number, h: number): Target {
    const tex = gl.createTexture()
    gl.bindTexture(gl.TEXTURE_2D, tex)
    gl.texStorage2D(gl.TEXTURE_2D, 1, gl.RGBA16F, w, h)
    for (const k of [gl.TEXTURE_MIN_FILTER, gl.TEXTURE_MAG_FILTER]) gl.texParameteri(gl.TEXTURE_2D, k, gl.LINEAR)
    for (const k of [gl.TEXTURE_WRAP_S, gl.TEXTURE_WRAP_T]) gl.texParameteri(gl.TEXTURE_2D, k, gl.CLAMP_TO_EDGE)
    const fbo = gl.createFramebuffer()
    gl.bindFramebuffer(gl.FRAMEBUFFER, fbo)
    gl.framebufferTexture2D(gl.FRAMEBUFFER, gl.COLOR_ATTACHMENT0, gl.TEXTURE_2D, tex, 0)
    gl.clearColor(0, 0, 0, 1)
    gl.clear(gl.COLOR_BUFFER_BIT)
    return { tex, fbo, w, h }
  }
  const drop = (t: Target) => { gl.deleteTexture(t.tex); gl.deleteFramebuffer(t.fbo) }

  const ripple = program(FULL, RIPPLE)
  const surface = program(FULL, SURFACE)
  const caustic = program(CAUSTIC_V, CAUSTIC_F)
  const pool = program(FULL, POOL)
  const drops = program(DROP_V, DROP_F)

  // Waves from every side. The long ones carry the pattern and the short ones make it lively.
  // Seeded, so that the water looks as good on every start.
  let seed = 7
  const random = () => (seed = (seed * 16807) % 2147483647) / 2147483647
  const waves = Array.from({ length: WAVES }, (_, i) => {
    const length = 66 * 6 ** ((i + random() * 0.8) / WAVES)
    const angle = i * 2.39996 + random() * 0.7
    const k = (2 * Math.PI) / length
    // Real water of this size would hurry too much behind text.
    return { x: k * Math.cos(angle), y: k * Math.sin(angle), speed: 17 * Math.sqrt(k), phase: random() * 6.283, height: (0.037 / k) * Math.min(1, length / 150) }
  })

  const none = gl.createVertexArray()
  const square = gl.createVertexArray()
  gl.bindVertexArray(square)
  gl.bindBuffer(gl.ARRAY_BUFFER, gl.createBuffer())
  gl.bufferData(gl.ARRAY_BUFFER, new Float32Array([0, 0, 1, 0, 0, 1, 1, 1]), gl.STATIC_DRAW)
  gl.enableVertexAttribArray(0)
  gl.vertexAttribPointer(0, 2, gl.FLOAT, false, 0, 0)
  const list = new Float32Array(MAX_DROPS * FLOATS)
  const listBuffer = gl.createBuffer()
  gl.bindBuffer(gl.ARRAY_BUFFER, listBuffer)
  gl.bufferData(gl.ARRAY_BUFFER, list.byteLength, gl.DYNAMIC_DRAW)
  for (let i = 0; i < 3; i++) {
    gl.enableVertexAttribArray(i + 1)
    gl.vertexAttribPointer(i + 1, 4, gl.FLOAT, false, FLOATS * 4, i * 16)
    gl.vertexAttribDivisor(i + 1, 1)
  }
  const net = gl.createVertexArray()
  const netPoints = gl.createBuffer()
  const netOrder = gl.createBuffer()
  let threads = 0

  let width = 0
  let height = 0
  let targets: { ripples: [Target, Target]; surface: Target; caustic: Target } | undefined

  function fit() {
    width = Math.max(1, innerWidth)
    height = Math.max(1, innerHeight)
    const area = width * height
    const dpr = Math.min(devicePixelRatio, 1.5, Math.max(1, Math.sqrt(MOST_PIXELS / area)))
    const detail = Math.min(1, Math.sqrt(LIGHT_AREA / area))
    canvas.width = Math.round(width * dpr)
    canvas.height = Math.round(height * dpr)
    if (targets) [...targets.ripples, targets.surface, targets.caustic].forEach(drop)
    const part = (n: number) => [Math.ceil(width * n), Math.ceil(height * n)] as const
    targets = { ripples: [target(...part(0.25)), target(...part(0.25))], surface: target(Math.ceil((width + 2 * MARGIN) / 2), Math.ceil((height + 2 * MARGIN) / 2)), caustic: target(...part(detail)) }

    const cols = Math.ceil((width + 2 * MARGIN) * detail / NET)
    const rows = Math.ceil((height + 2 * MARGIN) * detail / NET)
    const points = new Float32Array((cols + 1) * (rows + 1) * 2)
    const order = new Uint32Array(cols * rows * 6)
    let n = 0
    for (let y = 0; y <= rows; y++) for (let x = 0; x <= cols; x++) { points[n++] = x / cols; points[n++] = y / rows }
    n = 0
    for (let y = 0; y < rows; y++) for (let x = 0; x < cols; x++) {
      const a = y * (cols + 1) + x
      const b = a + cols + 1
      order.set([a, a + 1, b, b, a + 1, b + 1], n)
      n += 6
    }
    threads = n
    gl.bindVertexArray(net)
    gl.bindBuffer(gl.ARRAY_BUFFER, netPoints)
    gl.bufferData(gl.ARRAY_BUFFER, points, gl.STATIC_DRAW)
    gl.enableVertexAttribArray(0)
    gl.vertexAttribPointer(0, 2, gl.FLOAT, false, 0, 0)
    gl.bindBuffer(gl.ELEMENT_ARRAY_BUFFER, netOrder)
    gl.bufferData(gl.ELEMENT_ARRAY_BUFFER, order, gl.STATIC_DRAW)
  }

  const still = matchMedia('(prefers-reduced-motion: reduce)')
  let splashes: number[][] = []
  let held: Element | null = null
  let over: Element | null = null
  let busyUntil = 0
  let lastMove = { x: 0, y: 0, t: 0 }
  function splash(x: number, y: number, r: number, force: number) {
    if (!still.matches && splashes.length < SPLASHES) splashes.push([x, y, r, force])
  }
  const under = (e: PointerEvent) => {
    const control = (e.target as Element | null)?.closest?.('button, select, .knob, .fader')
    return control ? (control.matches(DROPS) ? control : control.querySelector(DROPS)) : null
  }
  function down(e: PointerEvent) {
    held = under(e)
    busyUntil = Infinity
    splash(e.clientX, e.clientY, 15, held ? 3.4 : 2.4)
  }
  function up() {
    held = null
    busyUntil = performance.now() + 400
  }
  function move(e: PointerEvent) {
    over = under(e)
    const d = Math.hypot(e.clientX - lastMove.x, e.clientY - lastMove.y)
    if (d < 9) return
    // A pointer that comes from outside did not cut through the water on its way.
    if (e.timeStamp - lastMove.t < 120) splash(e.clientX, e.clientY, 10, Math.min(0.75, d * 0.022))
    lastMove = { x: e.clientX, y: e.clientY, t: e.timeStamp }
  }

  const looks = new WeakMap<Element, Look>()
  let found: Element[] = []
  let searched = -1e9
  const inkwell = document.createElement('canvas').getContext('2d', { willReadFrequently: true })!
  const inks = new Map<string, number[]>()
  /** Any CSS colour as numbers from 0 to 1. */
  function ink(css: string) {
    let c = inks.get(css)
    if (!c) {
      inkwell.clearRect(0, 0, 1, 1)
      inkwell.fillStyle = '#0000'
      inkwell.fillStyle = css
      inkwell.fillRect(0, 0, 1, 1)
      c = [...inkwell.getImageData(0, 0, 1, 1).data].map((v) => v / 255)
      if (inks.size > 200) inks.clear()
      inks.set(css, c)
    }
    return c
  }
  function look(el: Element, now: number): Look {
    const key = el.className + (el as HTMLButtonElement).disabled
    let l = looks.get(el)
    // Colours can also change through a parent, so they are read again now and then.
    if (l && l.key === key && now - l.read < 400) return l
    const css = getComputedStyle(el)
    const [r, g, b] = ink(css.getPropertyValue('--dye').trim() || '#0000')
    l = { dye: [r!, g!, b!, Number(css.getPropertyValue('--dyed')) || 0], radius: parseFloat(css.borderTopLeftRadius) || 0, shown: Number(css.getPropertyValue('--drop')) || 1, key, read: now }
    // `border-radius: 50%` is computed as a percentage.
    if (css.borderTopLeftRadius.endsWith('%')) l.radius = 1e4
    looks.set(el, l)
    return l
  }
  function collect(now: number) {
    if (now - searched > 200) {
      found = [...document.querySelectorAll(DROPS)].slice(0, MAX_DROPS)
      searched = now
    }
    let n = 0
    for (const el of found) {
      const r = el.getBoundingClientRect()
      if (!r.width || !r.height) continue
      const l = look(el, now)
      list.set([r.left, r.top, r.width, r.height, Math.min(l.radius, r.width / 2, r.height / 2), +(el === held), l.shown, +(el === over), ...l.dye], n * FLOATS)
      n++
    }
    return n
  }

  function begin(p: Program, to: Target | null, inputs: Record<string, Target> = {}) {
    gl.useProgram(p.id)
    gl.bindFramebuffer(gl.FRAMEBUFFER, to?.fbo ?? null)
    gl.viewport(0, 0, to?.w ?? canvas.width, to?.h ?? canvas.height)
    gl.uniform2f(p.at('size'), width, height)
    gl.uniform1f(p.at('flip'), to ? 1 : -1)
    Object.entries(inputs).forEach(([name, t], i) => {
      gl.activeTexture(gl.TEXTURE0 + i)
      gl.bindTexture(gl.TEXTURE_2D, t.tex)
      gl.uniform1i(p.at(name), i)
    })
  }

  let time = 40
  let last = 0
  let owed = 0
  let raf = 0
  function frame(now: number) {
    raf = requestAnimationFrame(frame)
    // Half the frames are enough for water, but not for a cap that follows the hand.
    if (now - last < (now < busyUntil ? 5 : 30)) return
    const dt = Math.min(0.1, (now - last) / 1000)
    last = now
    if (gl.isContextLost() || !targets) return
    if (width !== innerWidth || height !== innerHeight) fit()
    const t = targets
    if (!still.matches) {
      time += dt
      owed += dt * 60
    }

    gl.disable(gl.BLEND)
    gl.bindVertexArray(none)
    for (; owed >= 1; owed--) {
      begin(ripple, t.ripples[1], { last: t.ripples[0] })
      const s = new Float32Array(SPLASHES * 4).fill(1)
      for (let i = 0; i < SPLASHES; i++) s.set(splashes[i] ?? [0, 0, 1, 0], i * 4)
      splashes = []
      gl.uniform4fv(ripple.at('splash'), s)
      gl.drawArrays(gl.TRIANGLES, 0, 3)
      t.ripples.reverse()
    }

    begin(surface, t.surface, { ripple: t.ripples[0] })
    gl.uniform4fv(surface.at('wave'), waves.flatMap((w) => [w.x, w.y, (w.speed * time + w.phase) % (2 * Math.PI), w.height]))
    gl.uniform1f(surface.at('time'), time)
    gl.drawArrays(gl.TRIANGLES, 0, 3)

    begin(caustic, t.caustic, { surface: t.surface })
    gl.uniform1f(caustic.at('texels'), (t.caustic.w * t.caustic.h) / (width * height))
    gl.clear(gl.COLOR_BUFFER_BIT)
    gl.enable(gl.BLEND)
    gl.blendFunc(gl.ONE, gl.ONE)
    gl.bindVertexArray(net)
    gl.drawElementsInstanced(gl.TRIANGLES, threads, gl.UNSIGNED_INT, 0, 3)
    gl.disable(gl.BLEND)

    begin(pool, null, { surface: t.surface, caustic: t.caustic })
      gl.bindVertexArray(none)
    gl.drawArrays(gl.TRIANGLES, 0, 3)

    const n = collect(now)
    if (n) {
      begin(drops, null, { surface: t.surface, caustic: t.caustic })
      gl.enable(gl.BLEND)
      gl.blendFunc(gl.ONE, gl.ONE_MINUS_SRC_ALPHA)
      gl.bindVertexArray(square)
      gl.bindBuffer(gl.ARRAY_BUFFER, listBuffer)
      gl.bufferSubData(gl.ARRAY_BUFFER, 0, list, 0, n * FLOATS)
      gl.drawArraysInstanced(gl.TRIANGLE_STRIP, 0, 4, n)
    }
  }

  fit()
  const off = new AbortController()
  const on = { signal: off.signal, capture: true, passive: true }
  addEventListener('pointerdown', down, on)
  addEventListener('pointerup', up, on)
  addEventListener('pointercancel', up, on)
  addEventListener('blur', up, on)
  addEventListener('pointermove', move, on)
  raf = requestAnimationFrame(frame)
  return () => {
    off.abort()
    cancelAnimationFrame(raf)
    gl.getExtension('WEBGL_lose_context')?.loseContext()
  }
}
