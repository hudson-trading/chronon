/**
 * The light on the landing page (docs/index.md): a solar corona behind the
 * crest, drawn with WebGL, and gold dust that rises through it.
 *
 * Both draw twenty times a second, which is enough for light this soft, and
 * stop while the page is hidden. If the GPU cannot keep up, the corona loses
 * resolution, then stands still. Without WebGL, landing.css has a still one.
 */
(function () {
  "use strict";

  const BEAT = 50;                          // ms between two drawings
  const WINDOW = 24;                        // drawings between two looks at the speed
  const LATE = 75;                          // ms per drawing that count as too slow
  const SCALES = [1, .75, .55, .4];         // resolution, from best to worst
  const START = 20;                         // seconds; a good first picture
  const TAU = 2 * Math.PI;
  const RIM = .555;                         // radius of the dark disc, in crest widths

  /* The big streamers: axis and width in turns, length in crests, brightness. */
  const STREAMERS = [
    [.022, .050, .80, 1.3],
    [.090, .034, .46, .90],
    [.330, .034, .36, .80],
    [.425, .040, .66, 1.1],
    [.515, .046, .80, 1.2],
    [.600, .032, .46, .85],
    [.934, .032, .50, .95],
  ];

  const VERTEX = `
    attribute vec2 corner;
    void main() { gl_Position = vec4(corner, 0., 1.); }`;

  const FRAGMENT = `
    precision highp float;
    #define RIM ${RIM}
    #define COUNT ${STREAMERS.length}

    uniform vec2 size, centre;    // pixels
    uniform float crest, time;    // pixels, seconds
    uniform vec4 streamer[COUNT]; // axis, 1 / width, 1 / length, brightness
    uniform vec2 sway[COUNT];     // sine and cosine of its swing

    vec4 hash(vec4 i, vec4 j) {
      i = fract(i * .618 + .07);
      j = fract(j * .7549 + .21);
      vec4 u = fract((i + 1.3) * (j + 2.1) * 3.7);
      return fract((u + 1.7) * (i + j + 1.9) * 2.9);
    }

    /* Value noise that closes on itself: a in turns, with that many cells around. */
    float noise(float a, float cells, float y) {
      vec2 x = vec2(a * cells, y), i = floor(x), f = x - i;
      f *= f * (3. - 2. * f);
      vec2 k = floor(mod(vec2(i.x, i.x + 1.) + .5, cells));
      vec4 v = hash(k.xyxy, i.yyyy + vec4(0., 0., 1., 1.));
      v.xy = mix(v.xz, v.yw, f.x);
      return mix(v.x, v.y, f.y);
    }

    float ridge(float v) {
      v = 1. - abs(2. * v - 1.);
      return v * v * v;
    }

    /* Exposure, with a dither against banding. */
    vec4 film(vec3 c) {
      float grain = fract(52.98 * fract(dot(gl_FragCoord.xy, vec2(.06711, .00584))));
      return vec4(1. - exp(-c) + (grain - .5) / 255., 1.);
    }

    void main() {
      vec2 p = (gl_FragCoord.xy - centre) / crest;
      float r = length(p), pixel = 1. / crest, e = r - RIM;
      vec3 c = vec3(.031, .047, .082) + vec3(.038, .062, .135) * exp(-dot(p, p) * .35);

      /* The sky stays dark behind the words, and inside the disc. */
      float sky = 1. - smoothstep(.40, .88, -p.y) * (1. - smoothstep(1.8, 3.1, abs(p.x)));
      if (e < -.2 || sky < .003) {
        gl_FragColor = film(c * (e < 0. ? .42 : 1.));
        return;
      }

      float edge = smoothstep(-pixel, pixel, e), light = 0., flames = 0.;
      if (e > -pixel) {
        vec2 d = p / r;
        float o = max(e, 0.);
        float spread = pow(RIM / (RIM + o), 1.35), far = 1. - spread;

        /* Field lines leave the poles and lean over to the equator. */
        float a = atan(d.y, d.x) * .159155;
        a += far * (.05 * d.x * d.y + .009 * sin(a * 31.416 + o * 2. - time * .25));

        /* The streamers swing, more at the tip, and pull the threads along. */
        float thread = a, beams = 0.;
        vec2 lag = vec2(cos(o * 1.6), -sin(o * 1.6));
        for (int i = 0; i < COUNT; i++) {
          vec4 s = streamer[i];
          float off = fract(a - s.x - (.006 + .022 * far) * dot(sway[i], lag) + .5) - .5;
          float g = off * s.y;
          g = min(g * g, 40.);
          beams += s.w * exp(-g / (spread * spread) - o * s.z);
          thread += .8 * off * far / (1. + g * g);
        }

        float coarse = noise(thread, 34., o * .5 - time * .055);
        float middle = ridge(noise(thread, 83., o * .6 - time * .085));
        float fine = ridge(noise(thread, 150., o * .8 - time * .12));
        float threads = coarse * coarse * (.25 + 2. * middle + 1.2 * fine) + .3 * middle * fine;

        vec3 fall = exp(-o * vec3(1.8, 7.7, 24.));
        light = beams * (.17 + 1.7 * threads) + fall.x * (.03 + .22 * threads)
          + fall.y * (.2 + 2.2 * threads) + 2.3 * fall.z;
        light *= sky * (1. - exp((gl_FragCoord.y - size.y) * pixel / .07));

        /* A few short tongues of flame on the rim. */
        float u = min(o / (.008 + .055 * smoothstep(.70, .95, coarse)), 9.);
        flames = exp(-u * u) * smoothstep(.62, .80, coarse) * (.35 + middle + fine);
      }

      /* The bright bead wanders over the upper right of the rim. */
      float bead = .8168 + .3142 * sin(time * .010472);
      vec2 v = p - (RIM + .004) * vec2(cos(bead), sin(bead));
      float near = dot(v, v), glare = max(0., .0012 / (near + .0012) - .03);
      float w = min(abs(e - .003) / max(.0095, 1.3 * pixel), 9.);
      float line = exp(-w * w) * (2.6 + 3. * exp(-near * 9.));

      /* The glow covers the navy: gold added to it would turn grey. */
      c *= mix(.42, 1. / (1. + 2.5 * light), edge);
      c += (light * edge + .22 * (1. - edge) * exp(min(e, 0.) / .03)) * vec3(1.75, 1.15, .31);
      c += (line + 1.5 * flames * edge) * vec3(1.7, 1.25, .5);
      c += glare * (glare * 3. + .6) * vec3(1.6, 1.25, .6);
      gl_FragColor = film(c);
    }`;

  /* ---- Corona ---- */

  /* Calls onChange(true) once it can draw, and onChange(false) if it loses the GPU. */
  function createCorona(canvas, onChange) {
    const gl = canvas.getContext("webgl", {
      alpha: false, antialias: false, depth: false, stencil: false, powerPreference: "low-power",
    });
    const precision = gl && gl.getShaderPrecisionFormat(gl.FRAGMENT_SHADER, gl.HIGH_FLOAT);
    if (!precision || !precision.precision) return null;

    const rays = new Float32Array(STREAMERS.length * 4);
    const sway = new Float32Array(STREAMERS.length * 2);
    let uniforms = null, closed = false;

    function build() {
      const program = gl.createProgram();
      [[gl.VERTEX_SHADER, VERTEX], [gl.FRAGMENT_SHADER, FRAGMENT]].forEach(([type, source]) => {
        const shader = gl.createShader(type);
        gl.shaderSource(shader, source);
        gl.compileShader(shader);
        gl.attachShader(program, shader);
      });
      gl.linkProgram(program);

      /* Asking for the result blocks the page, so wait until there is one. */
      const parallel = gl.getExtension("KHR_parallel_shader_compile");
      (function finish() {
        if (closed || gl.isContextLost()) return;
        if (parallel && !gl.getProgramParameter(program, parallel.COMPLETION_STATUS_KHR)) {
          setTimeout(finish, 20);
          return;
        }
        if (!gl.getProgramParameter(program, gl.LINK_STATUS)) return;
        gl.useProgram(program);
        uniforms = {};
        ["size", "centre", "crest", "time", "streamer", "sway"].forEach((name) => {
          uniforms[name] = gl.getUniformLocation(program, name);
        });
        /* One triangle that covers the screen. */
        gl.bindBuffer(gl.ARRAY_BUFFER, gl.createBuffer());
        gl.bufferData(gl.ARRAY_BUFFER, new Float32Array([-1, -1, 3, -1, -1, 3]), gl.STATIC_DRAW);
        const corner = gl.getAttribLocation(program, "corner");
        gl.enableVertexAttribArray(corner);
        gl.vertexAttribPointer(corner, 2, gl.FLOAT, false, 0, 0);
        onChange(true);
      })();
    }

    canvas.addEventListener("webglcontextlost", (event) => {
      if (closed) return;
      event.preventDefault();
      uniforms = null;
      onChange(false);
    });
    canvas.addEventListener("webglcontextrestored", build);
    build();

    return {
      resize(box, scale) {
        if (!uniforms) return;
        /* A crest 360 pixels wide is as sharp as this light gets. */
        const budget = matchMedia("(pointer: coarse)").matches ? 3e5 : 1.4e6;
        const ratio = scale * Math.min(1, 360 / box.crest, Math.sqrt(budget / (box.width * box.height)));
        const width = Math.max(1, Math.round(box.width * ratio));
        const height = Math.max(1, Math.round(box.height * ratio));
        if (canvas.width !== width || canvas.height !== height) {
          canvas.width = width;
          canvas.height = height;
        }
        gl.viewport(0, 0, width, height);
        gl.uniform2f(uniforms.size, width, height);
        gl.uniform2f(uniforms.centre, box.x * ratio, height - box.y * ratio);
        gl.uniform1f(uniforms.crest, box.crest * ratio);
      },
      draw(time) {
        if (!uniforms) return;
        /* Each streamer swings and breathes in its own time. */
        STREAMERS.forEach(([axis, width, length, brightness], i) => {
          const phase = axis * 40, swing = time * .42 + phase;
          rays[4 * i] = axis;
          rays[4 * i + 1] = 1 / width;
          rays[4 * i + 2] = 1 / (length * (1 + .24 * Math.sin(time * .33 + phase * 1.7)));
          rays[4 * i + 3] = brightness * (1 + .22 * Math.sin(time * .47 + phase * 2.3));
          sway[2 * i] = Math.sin(swing);
          sway[2 * i + 1] = Math.cos(swing);
        });
        gl.uniform4fv(uniforms.streamer, rays);
        gl.uniform2fv(uniforms.sway, sway);
        gl.uniform1f(uniforms.time, time);
        gl.drawArrays(gl.TRIANGLES, 0, 3);
      },
      close() {
        closed = true;
        const context = gl.getExtension("WEBGL_lose_context");
        if (context) context.loseContext();
      },
    };
  }

  /* ---- Dust ---- */

  /* A speck and its halo. Copying one is much cheaper than drawing a path. */
  function createSpeck(colour) {
    const canvas = document.createElement("canvas");
    canvas.width = canvas.height = 48;
    const pen = canvas.getContext("2d");
    pen.fillStyle = colour;
    [[23, .13], [6.8, 1]].forEach(([radius, alpha]) => {
      pen.globalAlpha = alpha;
      pen.beginPath();
      pen.arc(24, 24, radius, 0, TAU);
      pen.fill();
    });
    return canvas;
  }

  function createDust(canvas) {
    const pen = canvas.getContext("2d");
    const specks = [createSpeck("#eccc65"), createSpeck("#fff6d6")];
    let box = null, density = 1, dust = [];

    /* None on the disc or behind the words. */
    function room(x, y) {
      let gap = Math.hypot(x - box.x, y - box.y) - box.crest * RIM;
      box.words.forEach((word) => {
        gap = Math.min(gap, Math.max(word.left - x, x - word.right, word.top - y, y - word.bottom));
      });
      return Math.max(0, Math.min(1, (gap - 10) / 40));
    }

    return {
      resize(next) {
        const moved = !box || box.width !== next.width || box.height !== next.height;
        box = next;
        if (!moved) return;
        density = Math.min(devicePixelRatio || 1, 1.25);
        canvas.width = Math.round(box.width * density);
        canvas.height = Math.round(box.height * density);
        dust = Array.from({ length: Math.min(220, Math.round(box.width * box.height / 7000)) }, () => {
          const depth = Math.random();
          return {
            x: Math.random() * box.width,
            y: Math.random() * box.height,
            size: 3 + 14 * depth * depth,
            speed: 5 + 18 * depth,
            alpha: .2 + .65 * depth,
            phase: Math.random() * TAU,
            speck: specks[Math.random() < .4 ? 1 : 0],
          };
        });
      },
      draw(time, elapsed) {
        if (!box) return;
        pen.setTransform(density, 0, 0, density, 0, 0);
        pen.clearRect(0, 0, box.width, box.height);
        dust.forEach((mote) => {
          mote.y -= mote.speed * elapsed;
          if (mote.y < -12) {
            mote.y = box.height + 12;
            mote.x = Math.random() * box.width;
          }
          const x = mote.x + 14 * Math.sin(time * .6 + mote.phase);
          const alpha = mote.alpha * (.55 + .45 * Math.sin(time * 1.4 + mote.phase * 3)) * room(x, mote.y);
          if (alpha < .02) return;
          pen.globalAlpha = alpha;
          pen.drawImage(mote.speck, x - mote.size / 2, mote.y - mote.size / 2, mote.size, mote.size);
        });
      },
    };
  }

  /* ---- Hero ---- */

  function light(hero) {
    const sky = hero.querySelector(".hero-sky");
    const crest = hero.querySelector(".hero-crest img");
    const words = hero.querySelectorAll(".hero-name, .hero-subtitle, .hero-kicker, .hero-actions");
    const still = matchMedia("(prefers-reduced-motion: reduce)");
    let box = null, lit = false, frozen = false, scale = 0;
    let time = START, last = 0, drawn = 0, spent = 0, timer = 0, raf = 0;

    const dust = createDust(hero.querySelector(".hero-dust"));
    const corona = createCorona(hero.querySelector(".hero-corona"), (ready) => {
      lit = ready;
      if (ready) resize();
      hero.classList.toggle("is-lit", ready);
      sync();
    });
    if (!corona) return () => {};

    /* Everything is placed from the corner of the sky. */
    function measure() {
      const from = sky.getBoundingClientRect(), disc = crest.getBoundingClientRect();
      if (!from.height || !disc.height) return;
      box = {
        width: from.width,
        height: from.height,
        x: disc.left + disc.width / 2 - from.left,
        y: disc.top + disc.height / 2 - from.top,
        crest: disc.width,
        words: Array.from(words, (word) => {
          const { left, right, top, bottom } = word.getBoundingClientRect();
          return { left: left - from.left, right: right - from.left, top: top - from.top, bottom: bottom - from.top };
        }),
      };
      resize();
    }

    function resize() {
      if (!box) return;
      corona.resize(box, SCALES[scale]);
      dust.resize(box);
      draw(0);
    }

    function draw(elapsed) {
      time += elapsed;
      corona.draw(time);
      dust.draw(time, elapsed);
    }

    function wait() {
      timer = setTimeout(() => { raf = requestAnimationFrame(beat); }, BEAT - performance.now() % BEAT);
    }

    function beat(now) {
      const gap = last ? now - last : 0;
      last = now;
      draw(Math.min(gap, 3 * BEAT) / 1000);
      watch(gap);
      if (!frozen) wait();
    }

    /* Drawing that the GPU cannot finish in time shows up as late frames. */
    function watch(gap) {
      if (!gap || gap > 1000) return;
      spent += gap;
      if (++drawn < WINDOW) return;
      const slow = spent > WINDOW * LATE;
      drawn = spent = 0;
      if (!slow) return;
      frozen = scale === SCALES.length - 1;
      scale = frozen ? 0 : scale + 1;
      resize();
    }

    function stop() {
      clearTimeout(timer);
      cancelAnimationFrame(raf);
      last = drawn = spent = 0;
    }

    function sync() {
      stop();
      if (lit && !frozen && !document.hidden && !still.matches) wait();
    }

    const observer = new ResizeObserver(measure);
    [sky, crest, ...words].forEach((el) => observer.observe(el));
    document.addEventListener("visibilitychange", sync);
    still.addEventListener("change", sync);

    return () => {
      stop();
      observer.disconnect();
      document.removeEventListener("visibilitychange", sync);
      still.removeEventListener("change", sync);
      corona.close();
    };
  }

  /* Instant navigation swaps the page without loading this file again. */
  let current = null, close = () => {};
  function init() {
    const hero = document.querySelector(".hero");
    if (hero === current) return;
    close();
    current = hero;
    close = hero ? light(hero) : () => {};
  }

  if (typeof document$ !== "undefined") document$.subscribe(init);
  else if (document.readyState === "loading") document.addEventListener("DOMContentLoaded", init);
  else init();
})();
