<script lang="ts">
  // The scan screen: the pig searches the files that come by. Moving or shooting turns it into a
  // minigame (it has nothing to do with the scan): walk the pig with WASD, the arrows or the right mouse button, hold the mouse (or Space) to shoot.
  import { getCurrentWebview } from "@tauri-apps/api/webview";
  import { gameKey } from "$lib/gamekey";
  import { onMount } from "svelte";
  import { api } from "$lib/api";
  import { count, ownerIcon } from "$lib/format";
  import { t } from "$lib/prefs.svelte";
  import Pig from "$lib/Pig.svelte";

  interface Sort {
    img: HTMLImageElement;
    name: string;
    hp: number;
  }
  /** Some arrive tougher: armoured, quick, or a giant that breaks into small ones. */
  type Tough = "" | "armour" | "quick" | "giant";
  interface Enemy {
    x: number;
    y: number;
    vx: number;
    vy: number;
    v: number;
    r: number;
    hp: number;
    max: number;
    hit: number;
    spin: number;
    tough: Tough;
    kind: Sort;
  }
  type Power = "triple" | "rapid" | "shield" | "freeze" | "bomb" | "heart";
  interface Spark {
    x: number;
    y: number;
    vx: number;
    vy: number;
    life: number;
    max: number;
    size: number;
    color: string;
  }

  const TINT: Record<Tough, string> = { "": "#ff6b9a", armour: "#9fb4c8", quick: "#4ade80", giant: "#fbbf24" };
  const POWER: Record<Power, { color: string; name: string; secs: number; path: string }> = {
    triple: { color: "#60a5fa", name: "Triple shot", secs: 9, path: "M-7 6 0 -7 7 6M0 -7V7" },
    rapid: { color: "#fb923c", name: "Rapid fire", secs: 8, path: "M2 -8 -5 1H0L-2 8 5 -1H0Z" },
    shield: { color: "#2dd4bf", name: "Shield", secs: 10, path: "M0 -8 7 -5V0C7 4 3 7 0 8 -3 7 -7 4 -7 0V-5Z" },
    freeze: { color: "#a5f3fc", name: "Freeze", secs: 5, path: "M0 -8V8M-7 -4 7 4M-7 4 7 -4" },
    bomb: { color: "#f87171", name: "Boom", secs: 0, path: "M-5 2A5.500 5.500 0 1 0 6 2 5.500 5.500 0 1 0 -5 2M3 -4 6 -8" },
    heart: { color: "#ff6b9a", name: "Extra life", secs: 0, path: "M0 7C-9 0 -7 -7 -3 -7 -1 -7 0 -5 0 -4 0 -5 1 -7 3 -7 7 -7 9 0 0 7Z" },
  };
  const FILES: [string, number][] = [["txt", 1], ["pdf", 1], ["png", 1], ["mp3", 1], ["zip", 2], ["mp4", 2], ["iso", 2]];
  const LIVES = 5;
  const PIG = 30;
  const calm = matchMedia("(prefers-reduced-motion: reduce)").matches;

  /** `playing`: a round is on or just ended, so the page leaves it up when the scan is done. */
  let { playing = $bindable(false) }: { playing?: boolean } = $props();
  let canvas: HTMLCanvasElement;
  let w = $state(600);
  let h = $state(320);
  let score = $state(0);
  let lives = $state(LIVES);
  let wave = $state(1);
  let combo = $state(0);
  let phase = $state<"wait" | "on" | "over">("wait");
  let best = $state(Number(localStorage.getItem("gameBest") ?? 0));
  let record = $state(false);
  let active = $state<{ id: Power; left: number }[]>([]);

  const image = (src: string) => Object.assign(new Image(), { src });
  const face = image("/logo.svg");
  let kinds: Sort[] = FILES.map(([e, hp]) => ({ img: image(`http://icon.localhost/ext/${e}`), name: e, hp }));

  // Not shown in the page, so plain variables: they change every frame.
  let pig = { x: 0, y: 0, vx: 0, vy: 0, hurt: 0, kick: 0 };
  let aim = { x: 0, y: 0 };
  let firing = false;
  /** The right button walks the pig to the pointer. */
  let walking = false;
  const keys = new Set<string>();
  /** The same keys as Windows sees them, for when the page is not told. */
  let held = new Set<string>();
  let enemies: Enemy[] = [];
  let shots: { x: number; y: number; vx: number; vy: number; life: number }[] = [];
  let sparks: Spark[] = [];
  let rings: { x: number; y: number; r: number; life: number; color: string }[] = [];
  let drops: { x: number; y: number; id: Power; life: number }[] = [];
  let words: { x: number; y: number; text: string; life: number; color: string; big: boolean }[] = [];
  let left: Partial<Record<Power, number>> = {};
  let time = 0;
  let next = 0;
  let reload = 0;
  let shake = 0;
  let kills = 0;
  let comboLeft = 0;

  onMount(() => {
    api.gameApps().then(
      (apps) => (kinds = [...kinds, ...apps.sort(() => Math.random() - 0.5).slice(0, 40).map((o) => ({ img: image(ownerIcon(o)), name: o.name, hp: 3 }))]),
      () => {},
    );
    let last = performance.now();
    let frame = requestAnimationFrame(function tick(now) {
      // A hidden window pauses: no jump when it comes back.
      const dt = Math.min(0.05, (now - last) / 1000);
      last = now;
      if (phase === "on") step(dt);
      else if (phase === "wait" && !calm) idle(dt);
      fade(dt);
      draw();
      frame = requestAnimationFrame(tick);
    });
    const ask = setInterval(async () => {
      held = new Set(busy() ? [] : await api.gameKeys().catch(() => []));
      // Space may be pressing a button.
      if (phase === "wait" && [...held].some((k) => k !== "Space")) start();
    }, 30);
    return () => {
      clearInterval(ask);
      cancelAnimationFrame(frame);
      playing = false;
    };
  });

  /** Nobody plays: files come to the pig, which looks at each and lets it go. */
  function idle(dt: number) {
    time += dt;
    [pig.x, pig.y] = [w / 2, h / 2];
    if ((next -= dt) <= 0) {
      spawn();
      next = rand(0.5, 1.1);
    }
    enemies = enemies.filter((e) => {
      const d = Math.hypot(pig.x - e.x, pig.y - e.y);
      if (d < 64) {
        rings.push({ x: e.x, y: e.y, r: e.r, life: 0.8, color: TINT[""] });
        burst(e.x, e.y, 5, TINT[""], 110);
        return false;
      }
      e.x += ((pig.x - e.x) / d) * e.v * 3 * dt;
      e.y += ((pig.y - e.y) / d) * e.v * 3 * dt;
      return true;
    });
  }

  function start() {
    pig = { x: w / 2, y: h / 2, vx: 0, vy: 0, hurt: 0, kick: 0 };
    // The files on their way stay: the round begins with them.
    enemies = phase === "wait" ? enemies.filter((e) => Math.hypot(pig.x - e.x, pig.y - e.y) > 130) : [];
    shots = [];
    sparks = [];
    rings = [];
    drops = [];
    words = [];
    left = {};
    score = kills = combo = comboLeft = time = reload = 0;
    lives = LIVES;
    wave = 1;
    next = 0.5;
    record = false;
    phase = "on";
    playing = true;
    focus();
    say(w / 2, h / 2 - 80, t("Wave {n}", { n: 1 }), "#ffffff", true);
  }

  /** Coming back from the tray or another window, Windows can leave the keyboard with the frame and not the page. */
  function focus() {
    canvas.focus();
    // Only then: it takes the focus away for a moment, which lets go of the keys held.
    if (!document.hasFocus()) getCurrentWebview().setFocus().catch(() => {});
  }

  const rand = (a: number, b: number) => a + Math.random() * (b - a);
  const say = (x: number, y: number, text: string, color: string, big = false) => words.push({ x, y, text, life: big ? 1.6 : 0.8, color, big });

  function spawn(kind = kinds[Math.floor(Math.random() * kinds.length)], at?: { x: number; y: number }, small = false) {
    const angle = Math.random() * Math.PI * 2;
    const far = Math.hypot(w, h) / 2 + 40;
    const roll = Math.random();
    const chance = Math.min(0.4, 0.06 + wave * 0.03);
    const tough: Tough = small || roll > chance ? "" : roll < chance * 0.25 ? "giant" : roll < chance * 0.6 ? "armour" : "quick";
    const hp = small ? 1 : tough === "giant" ? kind.hp * 4 + 6 : tough === "armour" ? kind.hp * 3 + 2 : kind.hp + Math.floor(wave / 4);
    enemies.push({
      x: at ? at.x + rand(-20, 20) : w / 2 + Math.cos(angle) * far,
      y: at ? at.y + rand(-20, 20) : h / 2 + Math.sin(angle) * far,
      vx: 0,
      vy: 0,
      // A bigger window is a longer way: the same time to arrive.
      v: Math.max(1, far / 450) * (rand(48, 72) + wave * 5) * (tough === "giant" ? 0.55 : tough === "armour" ? 0.75 : tough === "quick" ? 1.9 : 1) / (0.8 + kind.hp * 0.2),
      r: small ? 12 : tough === "giant" ? 40 : tough === "quick" ? 15 : 15 + kind.hp * 3,
      hp,
      max: hp,
      hit: 0,
      spin: Math.random() * 6,
      tough,
      kind,
    });
  }

  function burst(x: number, y: number, n: number, color: string, speed = 200) {
    for (let i = 0; i < n; i++) {
      const a = Math.random() * Math.PI * 2;
      const s = rand(0.2, 1) * speed;
      const life = rand(0.3, 0.75);
      sparks.push({ x, y, vx: Math.cos(a) * s, vy: Math.sin(a) * s, life, max: life, size: rand(1.5, 4.5), color });
    }
  }

  function kill(e: Enemy) {
    const color = TINT[e.tough];
    combo++;
    comboLeft = 2.2;
    const points = e.max * 10 * Math.min(8, 1 + Math.floor(combo / 5));
    score += points;
    kills++;
    burst(e.x, e.y, 10 + e.r * 0.6, color, 160 + e.r * 5);
    rings.push({ x: e.x, y: e.y, r: e.r, life: 1, color });
    say(e.x, e.y - e.r, `+${points}`, color);
    if (e.tough) shake = Math.max(shake, 0.4);
    if (e.tough === "giant") for (let i = 0; i < 4; i++) spawn(e.kind, e, true);
    // Tough ones pay better.
    if (Math.random() < (e.tough ? 0.45 : 0.07)) {
      const ids = (Object.keys(POWER) as Power[]).filter((p) => p !== "heart" || lives < LIVES);
      drops.push({ x: e.x, y: e.y, id: ids[Math.floor(Math.random() * ids.length)], life: 9 });
    }
    if (kills >= wave * 12) {
      kills = 0;
      wave++;
      say(w / 2, h / 2 - 80, t("Wave {n}", { n: wave }), "#ffffff", true);
    }
  }

  function take(id: Power) {
    const p = POWER[id];
    say(pig.x, pig.y - 46, t(p.name), p.color);
    rings.push({ x: pig.x, y: pig.y, r: PIG, life: 1, color: p.color });
    if (id === "heart") lives = Math.min(LIVES, lives + 1);
    else if (id === "bomb") {
      shake = 1;
      rings.push({ x: pig.x, y: pig.y, r: 160, life: 1.4, color: p.color });
      // The small ones a giant leaves behind survive it.
      for (const e of [...enemies]) if ((e.hp -= 12) <= 0) kill(e);
      enemies = enemies.filter((e) => e.hp > 0);
    } else left[id] = p.secs;
  }

  function shoot(tx: number, ty: number) {
    const a = Math.atan2(ty - pig.y, tx - pig.x);
    for (const off of left.triple ? [-0.2, 0, 0.2] : [0]) {
      const x = pig.x + Math.cos(a) * 34;
      const y = pig.y + Math.sin(a) * 34;
      shots.push({ x, y, vx: Math.cos(a + off) * 760, vy: Math.sin(a + off) * 760, life: 1.4 });
    }
    burst(pig.x + Math.cos(a) * 36, pig.y + Math.sin(a) * 36, 2, "#ffd6e4", 90);
    pig.kick = 1;
    pig.vx -= Math.cos(a) * 14;
    pig.vy -= Math.sin(a) * 14;
    reload = left.rapid ? 0.065 : 0.15;
  }

  function step(dt: number) {
    time += dt;
    next -= dt;
    reload -= dt;
    if ((comboLeft -= dt) <= 0) combo = 0;
    for (const id of Object.keys(left) as Power[]) if ((left[id]! -= dt) <= 0) delete left[id];
    active = (Object.entries(left) as [Power, number][]).map(([id, l]) => ({ id, left: l / POWER[id].secs }));
    if (next <= 0) {
      spawn();
      next = Math.max(0.22, 1 - wave * 0.07) * rand(0.6, 1.3);
    }

    const down = (...k: string[]) => (k.some((x) => keys.has(x) || held.has(x)) ? 1 : 0);
    let ax = down("KeyD", "ArrowRight") - down("KeyA", "ArrowLeft");
    let ay = down("KeyS", "ArrowDown") - down("KeyW", "ArrowUp");
    if (walking && !ax && !ay && Math.hypot(aim.x - pig.x, aim.y - pig.y) > 12) [ax, ay] = [aim.x - pig.x, aim.y - pig.y];
    const len = Math.hypot(ax, ay) || 1;
    pig.vx += (ax / len) * 2100 * dt;
    pig.vy += (ay / len) * 2100 * dt;
    const drag = Math.exp(-7 * dt);
    pig.vx *= drag;
    pig.vy *= drag;
    pig.x = Math.min(w - PIG, Math.max(PIG, pig.x + pig.vx * dt));
    pig.y = Math.min(h - PIG, Math.max(PIG, pig.y + pig.vy * dt));
    pig.hurt = Math.max(0, pig.hurt - dt);
    pig.kick = Math.max(0, pig.kick - dt * 9);

    if (reload <= 0) {
      if (firing) shoot(aim.x, aim.y);
      else if ((keys.has("Space") || held.has("Space")) && enemies.length) {
        // The keyboard aims by itself at the nearest.
        const near = enemies.reduce((a, b) => (Math.hypot(a.x - pig.x, a.y - pig.y) < Math.hypot(b.x - pig.x, b.y - pig.y) ? a : b));
        shoot(near.x, near.y);
      }
    }

    const pace = left.freeze ? 0.25 : 1;
    for (const e of enemies) {
      const dx = pig.x - e.x;
      const dy = pig.y - e.y;
      const d = Math.hypot(dx, dy) || 1;
      const sway = e.tough === "quick" ? Math.sin(time * 5 + e.spin) * 0.8 : 0;
      e.vx += ((dx / d - (dy / d) * sway) * e.v - e.vx) * Math.min(1, dt * 4);
      e.vy += ((dy / d + (dx / d) * sway) * e.v - e.vy) * Math.min(1, dt * 4);
      e.x += e.vx * dt * pace;
      e.y += e.vy * dt * pace;
      e.hit = Math.max(0, e.hit - dt * 7);
      if (d < PIG * 0.85 + e.r * 0.8) {
        if (left.shield) {
          e.hp -= 3;
          e.vx = (-dx / d) * 420;
          e.vy = (-dy / d) * 420;
          e.hit = 1;
          if (e.hp <= 0) kill(e);
        } else if (!pig.hurt) {
          lives--;
          combo = 0;
          pig.hurt = 1.2;
          shake = 1;
          burst(pig.x, pig.y, 26, "#f87171", 300);
          // Room to recover: everything near is thrown back.
          for (const o of enemies) {
            const od = Math.hypot(o.x - pig.x, o.y - pig.y) || 1;
            if (od < 170) {
              o.vx = ((o.x - pig.x) / od) * 520;
              o.vy = ((o.y - pig.y) / od) * 520;
            }
          }
        }
      }
    }

    for (const s of shots) {
      s.x += s.vx * dt;
      s.y += s.vy * dt;
      s.life -= dt;
      const e = enemies.find((e) => e.hp > 0 && Math.hypot(e.x - s.x, e.y - s.y) < e.r + 5);
      if (!e) continue;
      s.life = 0;
      e.hp--;
      e.hit = 1;
      e.vx += s.vx * 0.12 / (e.r / 18);
      e.vy += s.vy * 0.12 / (e.r / 18);
      burst(s.x, s.y, 3, e.tough === "armour" ? "#ffffff" : TINT[e.tough], 130);
      if (e.hp <= 0) kill(e);
    }
    shots = shots.filter((s) => s.life > 0);
    enemies = enemies.filter((e) => e.hp > 0);
    for (const d of drops) {
      d.life -= dt;
      const dist = Math.hypot(pig.x - d.x, pig.y - d.y);
      if (dist < 110) {
        d.x += ((pig.x - d.x) / dist) * 260 * dt;
        d.y += ((pig.y - d.y) / dist) * 260 * dt;
      }
      if (dist < PIG + 14) {
        d.life = 0;
        take(d.id);
      }
    }
    drops = drops.filter((d) => d.life > 0);

    if (lives <= 0) {
      phase = "over";
      firing = false;
      burst(pig.x, pig.y, 80, "#ff6b9a", 480);
      rings.push({ x: pig.x, y: pig.y, r: 120, life: 1.5, color: "#ff6b9a" });
      record = score > best;
      best = Math.max(best, score);
      localStorage.setItem("gameBest", String(best));
    }
  }

  /** Effects keep going on the end screen. */
  function fade(dt: number) {
    shake = Math.max(0, shake - dt * 2.5);
    for (const s of sparks) {
      s.x += s.vx * dt;
      s.y += s.vy * dt;
      s.vx *= 1 - dt * 3;
      s.vy *= 1 - dt * 3;
      s.life -= dt;
    }
    sparks = sparks.filter((s) => s.life > 0).slice(-500);
    rings.forEach((r) => (r.life -= dt * 2.4));
    rings = rings.filter((r) => r.life > 0);
    words.forEach((o) => ((o.life -= dt), (o.y -= dt * (o.big ? 10 : 36))));
    words = words.filter((o) => o.life > 0);
  }

  // ---- Drawing ----
  const glows = new Map<string, HTMLCanvasElement>();
  /** A soft light, drawn once per colour: canvas shadows are too slow for this many. */
  function glow(color: string) {
    let g = glows.get(color);
    if (!g) {
      g = document.createElement("canvas");
      g.width = g.height = 64;
      const c = g.getContext("2d")!;
      const grad = c.createRadialGradient(32, 32, 0, 32, 32, 32);
      grad.addColorStop(0, color);
      grad.addColorStop(0.35, color + "55");
      grad.addColorStop(1, color + "00");
      c.fillStyle = grad;
      c.fillRect(0, 0, 64, 64);
      glows.set(color, g);
    }
    return g;
  }

  function draw() {
    const c = canvas?.getContext("2d");
    if (!c) return;
    const ratio = devicePixelRatio || 1;
    if (canvas.width !== Math.round(w * ratio) || canvas.height !== Math.round(h * ratio)) {
      canvas.width = Math.round(w * ratio);
      canvas.height = Math.round(h * ratio);
    }
    c.setTransform(ratio, 0, 0, ratio, 0, 0);
    const back = c.createRadialGradient(w / 2, h / 2, 40, w / 2, h / 2, Math.hypot(w, h) / 1.7);
    back.addColorStop(0, left.freeze ? "#17303a" : "#261a24");
    back.addColorStop(1, "#0b090c");
    c.globalAlpha = 1;
    c.fillStyle = back;
    c.fillRect(0, 0, w, h);
    if (!calm) c.translate(rand(-1, 1) * shake * 9, rand(-1, 1) * shake * 9);

    // The floor slides a little against the pig.
    const gap = 46;
    const ox = -((pig.x * 0.25) % gap);
    const oy = -((pig.y * 0.25) % gap);
    c.fillStyle = "#ffffff";
    c.globalAlpha = 0.07;
    for (let x = ox - gap; x < w + gap; x += gap) for (let y = oy - gap; y < h + gap; y += gap) c.fillRect(x, y, 2, 2);

    const light = (x: number, y: number, r: number, color: string, alpha: number) => {
      c.globalAlpha = alpha;
      c.drawImage(glow(color), x - r, y - r, r * 2, r * 2);
    };

    c.globalCompositeOperation = "lighter";
    for (const r of rings) {
      c.globalAlpha = Math.min(1, r.life) * 0.8;
      c.strokeStyle = r.color;
      c.lineWidth = 4 * Math.min(1, r.life);
      c.beginPath();
      c.arc(r.x, r.y, r.r + (1.5 - Math.min(1.5, r.life)) * r.r * 1.6, 0, Math.PI * 2);
      c.stroke();
    }
    for (const d of drops) light(d.x, d.y, 44 + Math.sin(time * 5) * 4, POWER[d.id].color, d.life < 2.5 && Math.sin(time * 18) > 0 ? 0.2 : 0.7);
    for (const e of enemies) light(e.x, e.y, e.r * (e.tough ? 2.7 : 2), TINT[e.tough], e.tough ? 0.6 : 0.22);
    c.lineCap = "round";
    for (const s of shots) {
      light(s.x, s.y, 20, "#ff6b9a", 0.9);
      c.globalAlpha = 1;
      c.strokeStyle = "#ffe3ec";
      c.lineWidth = 4;
      c.beginPath();
      c.moveTo(s.x - s.vx * 0.022, s.y - s.vy * 0.022);
      c.lineTo(s.x, s.y);
      c.stroke();
    }
    for (const s of sparks) {
      const a = s.life / s.max;
      c.globalAlpha = a;
      c.fillStyle = s.color;
      c.beginPath();
      c.arc(s.x, s.y, s.size * a, 0, Math.PI * 2);
      c.fill();
    }
    c.globalCompositeOperation = "source-over";

    for (const d of drops) {
      const p = POWER[d.id];
      c.save();
      c.translate(d.x, d.y + Math.sin(time * 4 + d.x) * 3);
      c.globalAlpha = 1;
      c.fillStyle = "#151116";
      c.strokeStyle = p.color;
      c.lineWidth = 2;
      c.beginPath();
      c.arc(0, 0, 16, 0, Math.PI * 2);
      c.fill();
      c.stroke();
      c.stroke(new Path2D(p.path));
      c.restore();
    }

    for (const e of enemies) {
      const s = e.r * 2;
      c.save();
      c.translate(e.x, e.y);
      c.rotate(Math.sin(time * 2 + e.spin) * 0.16);
      c.scale(1 + e.hit * 0.16, 1 - e.hit * 0.1);
      c.globalAlpha = 1;
      if (e.kind.img.complete && e.kind.img.naturalWidth) c.drawImage(e.kind.img, -s / 2, -s / 2, s, s);
      else {
        // No icon (yet): a plain sheet with its name.
        c.fillStyle = "#e7e2ea";
        c.beginPath();
        c.roundRect(-s * 0.4, -s / 2, s * 0.8, s, 4);
        c.fill();
        c.fillStyle = "#2a2230";
        c.font = `600 ${Math.round(s * 0.28)}px sans-serif`;
        c.textAlign = "center";
        c.fillText(e.kind.name.slice(0, 4), 0, s * 0.1);
      }
      c.restore();
      c.globalAlpha = 1;
      if (e.tough) {
        c.strokeStyle = TINT[e.tough];
        c.lineWidth = e.tough === "armour" ? 4 : 2;
        c.setLineDash(e.tough === "quick" ? [6, 7] : []);
        c.beginPath();
        c.arc(e.x, e.y, e.r * 1.4, time * 2, time * 2 + Math.PI * 2 * (e.hp / e.max));
        c.stroke();
        c.setLineDash([]);
      } else if (e.hp < e.max) {
        c.fillStyle = "#ffffff30";
        c.fillRect(e.x - e.r, e.y + e.r + 6, e.r * 2, 3);
        c.fillStyle = TINT[""];
        c.fillRect(e.x - e.r, e.y + e.r + 6, (e.r * 2 * e.hp) / e.max, 3);
      }
    }

    if (phase === "on") {
      const lean = Math.max(-0.35, Math.min(0.35, pig.vx / 900));
      c.globalCompositeOperation = "lighter";
      light(pig.x, pig.y, 92, left.shield ? "#2dd4bf" : "#ff6b9a", 0.35);
      c.globalCompositeOperation = "source-over";
      c.save();
      c.translate(pig.x, pig.y + Math.sin(time * 9) * Math.min(3, Math.hypot(pig.vx, pig.vy) / 70));
      c.rotate(lean);
      c.scale(1 + pig.kick * 0.07, 1 - pig.kick * 0.05);
      c.globalAlpha = pig.hurt && Math.sin(time * 30) > 0 ? 0.35 : 1;
      if (face.complete && face.naturalWidth) c.drawImage(face, -38, -38, 76, 76);
      c.restore();
      if (left.shield) {
        c.globalAlpha = left.shield < 2 && Math.sin(time * 18) > 0 ? 0.3 : 0.85;
        c.strokeStyle = "#2dd4bf";
        c.lineWidth = 3;
        c.beginPath();
        c.arc(pig.x, pig.y, 48 + Math.sin(time * 6) * 2, 0, Math.PI * 2);
        c.stroke();
      }
      // Aim, once there is a mouse.
      c.globalAlpha = aim.x || aim.y ? 0.9 : 0;
      c.strokeStyle = "#ffffff";
      c.lineWidth = 2;
      const r = firing ? 9 : 13;
      c.beginPath();
      c.arc(aim.x, aim.y, r, 0, Math.PI * 2);
      for (const [x, y] of [[1, 0], [-1, 0], [0, 1], [0, -1]]) {
        c.moveTo(aim.x + x * (r - 3), aim.y + y * (r - 3));
        c.lineTo(aim.x + x * (r + 5), aim.y + y * (r + 5));
      }
      c.stroke();
    }

    c.textAlign = "center";
    for (const o of words) {
      c.globalAlpha = Math.min(1, o.life * 2);
      c.fillStyle = o.color;
      c.font = o.big ? `600 44px "Epilogue Variable", sans-serif` : `600 14px "JetBrains Mono", monospace`;
      c.fillText(o.text, o.x, o.y);
    }
    if (pig.hurt > 0.7 && phase === "on") {
      c.globalAlpha = (pig.hurt - 0.7) * 0.5;
      c.fillStyle = "#f87171";
      c.fillRect(-20, -20, w + 40, h + 40);
    }
    c.globalAlpha = 1;
  }

  // ---- Controls ----
  /** Typing, or something is open in front. */
  const busy = () => !!(document.activeElement?.closest("input, textarea") || document.querySelector("dialog[open], [role=dialog]"));
  function onkey(e: KeyboardEvent) {
    const key = gameKey(e);
    const at = e.target as HTMLElement;
    if (e.type === "keydown" && busy()) return;
    // The first move or shot starts the round. Space still presses a button that has the focus.
    if (phase === "wait" && e.type === "keydown" && key && !e.altKey && !e.ctrlKey && !e.metaKey && !(key === "Space" && at.closest?.("button"))) start();
    // A tap on Alt opens the window's menu, which swallows the next key.
    if (phase === "on" && e.key === "Alt") e.preventDefault();
    if (phase !== "on" || !key) return;
    if (e.type === "keyup") return void keys.delete(key);
    // Ctrl and Alt are not looked at: Windows can report one as held after it was let go.
    e.preventDefault();
    keys.add(key);
  }
  function point(e: PointerEvent) {
    const box = canvas.getBoundingClientRect();
    aim = { x: e.clientX - box.left, y: e.clientY - box.top };
  }
  /** A second button going down or up comes as a move. */
  function buttons(e: PointerEvent) {
    point(e);
    firing = phase === "on" && !!(e.buttons & 1);
    walking = phase === "on" && !!(e.buttons & 2);
  }
  const release = () => {
    firing = walking = false;
    keys.clear();
  };
</script>

<svelte:window onkeydown={onkey} onkeyup={onkey} onblur={release} />

<div class="game" class:on={phase === "on"} bind:clientWidth={w} bind:clientHeight={h}>
  <canvas
    bind:this={canvas}
    tabindex="-1"
    aria-label={t("Minigame: move with WASD or the arrows, hold the mouse or Space to shoot")}
    onpointermove={buttons}
    onpointerdown={(e) => {
      if (phase === "wait") start();
      if (phase !== "on") return;
      focus();
      canvas.setPointerCapture(e.pointerId);
      buttons(e);
    }}
    onpointerup={buttons}
    onpointercancel={release}
  ></canvas>

  {#if phase === "on"}
    <div class="hud">
      <div class="lives" role="img" aria-label={t("{n} lives", { n: lives })}>
        {#each { length: LIVES } as _, i}
          <svg viewBox="-10 -9 20 18" width="24" height="22" class:gone={i >= lives}><path d={POWER.heart.path} /></svg>
        {/each}
      </div>
      <div class="points num"><strong>{count(score)}</strong>{#if combo >= 5}{#key Math.floor(combo / 5)}<em>×{Math.min(8, 1 + Math.floor(combo / 5))}</em>{/key}{/if}</div>
      <div class="side num"><span>{t("Wave {n}", { n: wave })}</span><span class="dim">{t("best {n}", { n: count(best) })}</span></div>
    </div>
    <div class="powers">
      {#each active as a (a.id)}
        <span style="--c:{POWER[a.id].color}"><svg viewBox="-11 -11 22 22" width="18" height="18"><path d={POWER[a.id].path} /></svg>{t(POWER[a.id].name)}<i style="width:{a.left * 100}%"></i></span>
      {/each}
    </div>
  {:else if phase === "over"}
    <div class="card">
      <Pig size={120} play={record ? "win" : "dizzy"} every={3500} />
      <h2>{t(record ? "New record!" : "Game over")}</h2>
      <p class="num total">{count(score)}</p>
      <p>{t("Wave {n}", { n: wave })} · {t("best {n}", { n: count(best) })}</p>
      <!-- svelte-ignore a11y_autofocus -->
      <button class="primary big" autofocus onclick={start}>{t("Play again")}</button>
    </div>
  {:else}
    <div class="sniffer"><Pig size={128} play="magnify" every={2500} /></div>
    <p class="hint"><kbd>W</kbd><kbd>A</kbd><kbd>S</kbd><kbd>D</kbd> {t("or arrows to play, click to shoot")}</p>
  {/if}
</div>

<style>
  /* Always night in here, whatever the theme. */
  .game {
    position: relative;
    flex: 1;
    width: 100%;
    min-height: 220px;
    color: #fff;
    background: #0b090c;
    border-radius: 14px;
    overflow: hidden;
  }
  canvas {
    position: absolute;
    inset: 0;
    width: 100%;
    height: 100%;
    touch-action: none;
    outline: none;
  }
  .on canvas {
    cursor: none;
  }
  .hud {
    position: absolute;
    inset: 16px 20px auto;
    display: grid;
    grid-template-columns: 1fr auto 1fr;
    align-items: start;
    pointer-events: none;
  }
  .lives {
    display: flex;
    gap: 3px;
  }
  .lives path {
    fill: #ff6b9a;
  }
  .lives svg {
    transition: transform 0.25s, opacity 0.25s;
  }
  .lives .gone {
    opacity: 0.22;
    transform: scale(0.75);
  }
  .lives .gone path {
    fill: #fff;
  }
  .points {
    position: relative;
  }
  .points strong {
    font-size: 34px;
    line-height: 1;
    font-weight: 500;
  }
  .points em {
    position: absolute;
    left: calc(100% + 10px);
    top: 4px;
    font-style: normal;
    font-size: 20px;
    color: #fbbf24;
    animation: bump 0.25s ease-out;
  }
  @keyframes bump {
    from {
      transform: scale(1.9);
    }
  }
  .side {
    display: flex;
    flex-direction: column;
    align-items: flex-end;
    gap: 4px;
    font-size: 14px;
  }
  .dim {
    color: #ffffff80;
    font-size: 12px;
  }
  .powers {
    position: absolute;
    inset: auto 20px 18px;
    display: flex;
    justify-content: center;
    gap: 8px;
    pointer-events: none;
  }
  .powers span {
    position: relative;
    display: flex;
    align-items: center;
    gap: 8px;
    padding: 8px 14px 10px 10px;
    font-size: 13px;
    background: #17121aee;
    border-radius: 10px;
    overflow: hidden;
  }
  .powers path {
    fill: none;
    stroke: var(--c);
    stroke-width: 2;
    stroke-linecap: round;
    stroke-linejoin: round;
  }
  .powers i {
    position: absolute;
    left: 0;
    bottom: 0;
    height: 3px;
    background: var(--c);
  }
  .card {
    position: absolute;
    inset: 0;
    display: flex;
    flex-direction: column;
    align-items: center;
    justify-content: center;
    gap: 12px;
    padding: 20px;
    text-align: center;
    background: #0b090cb0;
    animation: arrive 0.3s ease-out;
  }
  h2 {
    margin: 6px 0 0;
    font-size: 32px;
    font-weight: 500;
    letter-spacing: -0.03em;
  }
  .card p {
    margin: 0;
    max-width: 420px;
    line-height: 1.5;
    color: #ffffffb0;
  }
  .card .total {
    font-size: 46px;
    line-height: 1;
    color: #ff6b9a;
  }
  .card button {
    margin-top: 10px;
    min-width: 150px;
    color: #160a0e;
    background: #ff6b9a;
    border-color: #ff6b9a;
  }
  .card button:hover:not(:disabled) {
    background: #ff8fb3;
  }
  /* Clicks go through to the canvas: one on the pig starts the round too. */
  .sniffer,
  .hint {
    position: absolute;
    pointer-events: none;
  }
  .sniffer {
    inset: 0;
    display: grid;
    place-items: center;
  }
  .hint {
    inset: auto 0 22px;
    display: flex;
    align-items: center;
    justify-content: center;
    gap: 4px;
    margin: 0;
    font-size: 13px;
    color: #ffffff80;
  }
  kbd {
    padding: 5px 8px;
    font: 500 12px/1 var(--mono);
    color: #fff;
    background: #ffffff18;
    border-bottom: 2px solid #ffffff30;
    border-radius: 5px;
  }
</style>
