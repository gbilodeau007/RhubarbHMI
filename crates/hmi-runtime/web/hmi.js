// RhubarbHMI page: draws the screens as SVG, keeps their values live, and tells the
// runtime which object was used. The runtime decides what that does.
"use strict";

const $ = (id) => document.getElementById(id);
const svg = $("screen");

let project = null;     // screens.json
let current = null;     // the screen shown
let updates = [];       // redraw functions of the shown screen's objects: { tag, draw }
let socket = null;
let runId = null;
let operator = false;
let onPanel = false;
const values = {};      // tag: { v, ok }
const links = {};       // connection: connected
const trends = new Map(); // object on this screen: { steps, offset, clock }
const waiting = new Map(); // object: what to do with the answer to its input
let alarms = { now: [], log: [], blind: 0 };
let alarmViews = [];    // redraw functions of the shown screen's alarm objects
let animated = [];      // those of its trends: { run, every, last }
const down = new Map(); // pointer id (or "key"): { screen, object, node }

// ---- Drawing ------------------------------------------------------------------

function el(name, attrs, parent) {
  const n = document.createElementNS("http://www.w3.org/2000/svg", name);
  for (const [k, v] of Object.entries(attrs)) n.setAttribute(k, v);
  if (parent) parent.append(n);
  return n;
}

/** Text in a box, centered vertically; keeps its line breaks. */
function label(parent, box, text, o) {
  const pad = o.pad ?? 0;
  const [x, anchor] = {
    left: [box.x + pad, "start"],
    center: [box.x + box.width / 2, "middle"],
    right: [box.x + box.width - pad, "end"],
  }[o.align];
  const lines = String(text).split("\n");
  const step = o.font_size * 1.2;
  const y = box.y + box.height / 2 - ((lines.length - 1) * step) / 2;
  const t = el("text", {
    x, "text-anchor": anchor, "font-size": o.font_size, fill: o.color, "font-weight": o.bold ? "bold" : "normal",
  }, parent);
  lines.forEach((line, i) => {
    el("tspan", { x, y: y + i * step, "dominant-baseline": "central" }, t).textContent = line;
  });
  return t;
}

/** A number without needless zeros, as exact as steps of this size need. */
const digits = (step) => Math.max(0, Math.min(6, 1 - Math.floor(Math.log10(step))));
const short = (v, step) => String(Number(v.toFixed(digits(step))));

const INK = "#3e4c59";

/** The scale of a bar or slider, beside the box `b`. */
function scale(g, b, up, { min, max }) {
  const step = (max - min) / 4;
  for (let i = 0; i <= 4; i++) {
    const text = short(min + i * step, step);
    if (up) {
      const y = b.y + b.height * (1 - i / 4), x = b.x + b.width;
      el("line", { x1: x, y1: y, x2: x + 6, y2: y, stroke: INK }, g);
      el("text", { x: x + 10, y, "font-size": 15, "dominant-baseline": "central", fill: INK }, g).textContent = text;
    } else {
      const x = b.x + b.width * i / 4, y = b.y + b.height;
      el("line", { x1: x, y1: y, x2: x, y2: y + 6, stroke: INK }, g);
      el("text", { x, y: y + 18, "font-size": 15, "text-anchor": "middle", "dominant-baseline": "central", fill: INK }, g).textContent = text;
    }
  }
}

/** Makes a group act like a button. `run` on a click, Enter or Space. */
function tappable(g, name, run) {
  g.classList.add("use");
  g.setAttribute("role", "button");
  g.setAttribute("aria-label", name);
  g.setAttribute("tabindex", "0");
  g.addEventListener("click", run);
  g.addEventListener("keydown", (e) => {
    if (e.key === "Enter" || e.key === " ") {
      e.preventDefault();
      if (!e.repeat) run();
    }
  });
}

/** Whether a tag can be set now; says why not. */
function mayInput(tag) {
  if (!operator) askPin();
  else if (!values[tag]?.ok) notice("The PLC's value is not available.");
  else return true;
  return false;
}

/** Sends a value that needs no keypad. `done`: called with the answer. */
function input(o, value, done) {
  if (send({ type: "input", screen: current.name, object: o.name, value })) waiting.set(o.name, done);
  else done("No connection to the HMI runtime.");
}

// Colors that an animation can replace: it sets --fill and --color on the object's group.
const fillOf = (c) => `var(--fill, ${c})`;
const colorOf = (c) => `var(--color, ${c})`;

const draw = {
  Line(g, o) {
    el("line", {
      x1: o.x, y1: o.y, x2: o.x + o.width, y2: o.y + o.height,
      stroke: colorOf(o.color), "stroke-width": o.thickness, "stroke-linecap": "round",
    }, g);
  },

  Rectangle(g, o) {
    el("rect", {
      x: o.x, y: o.y, width: o.width, height: o.height, rx: o.corner_radius,
      fill: fillOf(o.fill), stroke: colorOf(o.border_color), "stroke-width": o.border_width,
    }, g);
  },

  Circle(g, o) {
    el("ellipse", {
      cx: o.x + o.width / 2, cy: o.y + o.height / 2, rx: o.width / 2, ry: o.height / 2,
      fill: fillOf(o.fill), stroke: colorOf(o.border_color), "stroke-width": o.border_width,
    }, g);
  },

  Text(g, o) {
    label(g, o, o.text, { ...o, color: colorOf(o.color) });
  },

  Button(g, o) {
    g.classList.add("use", "button");
    g.setAttribute("role", "button");
    g.setAttribute("aria-label", o.text || o.name);
    g.setAttribute("tabindex", "0");
    el("rect", { class: "face", x: o.x, y: o.y, width: o.width, height: o.height, rx: 8, fill: fillOf(o.fill) }, g);
    label(g, o, o.text, { ...o, color: colorOf(o.color), align: "center", bold: true });
    g.addEventListener("pointerdown", (e) => {
      if (e.button !== 0) return;
      e.preventDefault();
      press(e.pointerId, o, g);
    });
    g.addEventListener("keydown", (e) => {
      if ((e.key === " " || e.key === "Enter") && !e.repeat) {
        e.preventDefault();
        press("key", o, g);
      }
    });
  },

  IoField(g, o) {
    const input = o.mode === "input_output";
    el("rect", {
      class: "face", x: o.x, y: o.y, width: o.width, height: o.height, rx: 3,
      fill: fillOf(o.fill), stroke: input ? "#0b7fab" : "#9aa5b1", "stroke-width": input ? 2 : 1,
    }, g);
    const box = { x: o.x, y: o.y, width: o.width, height: o.height };
    let shown = null;
    live(o.tag, (v, ok) => {
      const text = ok ? format(v, o) + (o.unit ? " " + o.unit : "") : "#####";
      if (text === shown) return;
      shown = text;
      g.querySelector("text")?.remove();
      label(g, box, text.replaceAll("\n", " "), { ...o, color: ok ? colorOf(o.color) : "#7b8794", pad: 10 });
    });
    if (!input) return;
    g.classList.add("use");
    g.setAttribute("role", "button");
    g.setAttribute("aria-label", "Enter " + o.name);
    g.setAttribute("tabindex", "0");
    g.addEventListener("click", () => enterValue(o));
    g.addEventListener("keydown", (e) => {
      if (e.key === "Enter") {
        e.preventDefault();
        enterValue(o);
      }
    });
  },

  Lamp(g, o) {
    const r = Math.min(o.width, o.height) / 2;
    const at = { cx: o.x + o.width / 2, cy: o.y + o.height / 2 };
    const face = el("circle", { ...at, r: r - 2, stroke: "#3e4c59", "stroke-width": 3 }, g);
    const unknown = label(g, o, "?", { font_size: r, color: "#ffffff", align: "center", bold: true });
    live(o.tag, (v, ok) => {
      const on = typeof v === "string" ? Number(v) !== 0 : Boolean(v);
      face.setAttribute("fill", !ok ? "#9aa5b1" : fillOf(on ? o.on_color : o.off_color));
      unknown.setAttribute("visibility", ok ? "hidden" : "visible");
    });
  },

  Bar(g, o) {
    const up = o.direction === "up";
    const room = !o.scale ? 0 : up ? Math.min(60, o.width / 2) : Math.min(28, o.height / 2);
    // The ends of the scale would be cut off at the box's ends.
    const end = o.scale ? (up ? 8 : 20) : 0;
    const b = up
      ? { x: o.x, y: o.y + end, width: o.width - room, height: o.height - 2 * end }
      : { x: o.x + end, y: o.y, width: o.width - 2 * end, height: o.height - room };
    const box = { x: b.x, y: b.y, width: b.width, height: b.height };
    el("rect", { ...box, fill: fillOf(o.background) }, g);
    const fill = el("rect", { ...box, fill: colorOf(o.color) }, g);
    el("rect", { ...box, fill: "none", stroke: "#7b8794", "stroke-width": 1 }, g);
    if (o.scale) scale(g, b, up, o);
    const unknown = label(g, b, "?", { font_size: 24, color: "#7b8794", align: "center", bold: true });
    live(o.tag, (v, ok) => {
      const part = Math.max(0, Math.min(1, (Number(v) - o.min) / (o.max - o.min))) || 0;
      const shown = ok && Number.isFinite(Number(v));
      if (up) {
        fill.setAttribute("height", b.height * part);
        fill.setAttribute("y", b.y + b.height * (1 - part));
      } else {
        fill.setAttribute("width", b.width * part);
      }
      fill.setAttribute("visibility", shown ? "visible" : "hidden");
      unknown.setAttribute("visibility", shown ? "hidden" : "visible");
    });
  },

  Gauge(g, o) {
    const r = Math.min(o.width, o.height) / 2 - 2;
    const cx = o.x + o.width / 2, cy = o.y + o.height / 2;
    // From lower left over the top to lower right
    const at = (part, radius) => {
      const a = (135 + 270 * part) * Math.PI / 180;
      return [cx + radius * Math.cos(a), cy + radius * Math.sin(a)];
    };
    const part = (v) => Math.max(0, Math.min(1, (v - o.min) / (o.max - o.min)));
    const arc = (from, to, color) => {
      const [x1, y1] = at(from, r * 0.88), [x2, y2] = at(to, r * 0.88);
      el("path", {
        d: `M${x1} ${y1}A${r * 0.88} ${r * 0.88} 0 ${to - from > 2 / 3 ? 1 : 0} 1 ${x2} ${y2}`,
        fill: "none", stroke: color, "stroke-width": r * 0.1,
      }, g);
    };
    el("circle", { cx, cy, r, fill: fillOf(o.background), stroke: "#7b8794", "stroke-width": 1 }, g);
    arc(0, 1, "#cbd2d9");
    for (const z of o.zones) if (part(z.to) > part(z.from)) arc(part(z.from), part(z.to), z.color);
    const step = (o.max - o.min) / 4;
    for (let i = 0; i <= 4; i++) {
      const [x1, y1] = at(i / 4, r * 0.82), [x2, y2] = at(i / 4, r * 0.74), [x, y] = at(i / 4, r * 0.58);
      el("line", { x1, y1, x2, y2, stroke: INK, "stroke-width": 2 }, g);
      const t = { x, y, "font-size": r * 0.14, "text-anchor": "middle", "dominant-baseline": "central", fill: INK };
      el("text", t, g).textContent = short(o.min + i * step, step);
    }
    const needle = el("path", {
      d: `M${cx} ${cy - r * 0.78}L${cx + r * 0.04} ${cy + r * 0.1}H${cx - r * 0.04}Z`, fill: colorOf(o.color), class: "needle",
    }, g);
    needle.style.transformOrigin = `${cx}px ${cy}px`;
    el("circle", { cx, cy, r: r * 0.08, fill: colorOf(o.color) }, g);
    const box = { x: cx - r, y: cy + r * 0.62, width: 2 * r, height: r * 0.24 };
    live(o.tag, (v, ok) => {
      const n = Number(v), shown = ok && Number.isFinite(n);
      needle.setAttribute("visibility", shown ? "visible" : "hidden");
      if (shown) needle.style.transform = `rotate(${270 * part(n) - 135}deg)`;
      g.querySelector(".value")?.remove();
      const text = ok ? format(v, o) + (o.unit ? " " + o.unit : "") : "#####";
      label(g, box, text, { font_size: r * 0.2, color: ok ? "#1f2933" : "#7b8794", align: "center", bold: true }).classList.add("value");
    });
  },

  Slider(g, o) {
    const up = o.direction === "up";
    const room = !o.scale ? 0 : up ? Math.min(60, o.width / 2) : Math.min(28, o.height / 2);
    const radius = Math.min(28, (up ? o.width - room : o.height - room) / 2 - 1);
    const end = Math.max(radius + 1, o.scale ? (up ? 8 : 20) : 0);
    const b = up
      ? { x: o.x, y: o.y + end, width: o.width - room, height: Math.max(1, o.height - 2 * end) }
      : { x: o.x + end, y: o.y, width: Math.max(1, o.width - 2 * end), height: o.height - room };
    // The whole object takes the finger.
    el("rect", { x: o.x, y: o.y, width: o.width, height: o.height, fill: "transparent" }, g);
    const thick = Math.min(12, radius);
    const track = up
      ? { x: b.x + b.width / 2 - thick / 2, y: b.y, width: thick, height: b.height, rx: thick / 2 }
      : { x: b.x, y: b.y + b.height / 2 - thick / 2, width: b.width, height: thick, rx: thick / 2 };
    el("rect", { ...track, fill: fillOf(o.background) }, g);
    const fill = el("rect", { ...track, fill: colorOf(o.color) }, g);
    if (o.scale) scale(g, b, up, o);
    const thumb = el("circle", { class: "face", r: radius, fill: "#ffffff", stroke: colorOf(o.color), "stroke-width": 3 }, g);
    const type = project.tags[o.tag], whole = type !== "Real" && type !== "LReal";
    const least = o.step || (whole ? 1 : (o.max - o.min) / 1000);
    /** The nearest value it can be set to, as text. */
    const nearest = (v) => {
      const n = Math.min(o.max, o.min + Math.round((v - o.min) / least) * least);
      return whole ? String(Math.round(n)) : String(Number(Math.max(o.min, n).toPrecision(7)));
    };
    let value = NaN;    // the PLC's
    let wanted = null;  // text: chosen here, until the PLC has it
    let drag = null;    // { id, from, value }
    let bubble = null;
    const place = () => {
      const v = wanted === null ? value : Number(wanted);
      const p = Math.max(0, Math.min(1, (v - o.min) / (o.max - o.min))) || 0;
      const known = Number.isFinite(v);
      const x = up ? b.x + b.width / 2 : b.x + b.width * p, y = up ? b.y + b.height * (1 - p) : b.y + b.height / 2;
      thumb.setAttribute("cx", x);
      thumb.setAttribute("cy", y);
      thumb.setAttribute("visibility", known ? "visible" : "hidden");
      if (up) {
        fill.setAttribute("y", y);
        fill.setAttribute("height", b.y + b.height - y);
      } else {
        fill.setAttribute("width", x - b.x);
      }
      fill.setAttribute("visibility", known ? "visible" : "hidden");
      g.setAttribute("aria-valuenow", known ? v : "");
      bubble?.remove();
      bubble = null;
      if (!drag) return;
      // Beside the finger, on top of everything, and inside the panel
      const w = 40 + wanted.length * 15, far = radius + 34, { width } = project.panel;
      const bx = up ? (x - far - w > 0 ? x - far - w / 2 : x + far + w / 2) : Math.max(w / 2, Math.min(width - w / 2, x));
      const by = up ? y : y - far > 24 ? y - far : y + far;
      bubble = el("g", {}, svg);
      const box = { x: bx - w / 2, y: by - 22, width: w, height: 44 };
      el("rect", { ...box, rx: 8, fill: "#1f2933" }, bubble);
      label(bubble, box, wanted, { font_size: 26, color: "#ffffff", align: "center", bold: true });
    };
    const forget = () => {
      if (!drag) wanted = null;
      place();
    };
    const write = () => input(o, wanted, (error) => {
      if (error) {
        notice(error);
        forget();
      } else {
        setTimeout(forget, 600); // by then the PLC's value is here
      }
    });
    const where = (e) => {
      const p = new DOMPoint(e.clientX, e.clientY).matrixTransform(svg.getScreenCTM().inverse());
      return up ? -p.y / b.height : p.x / b.width;
    };
    g.classList.add("use");
    for (const [k, v] of Object.entries({ role: "slider", tabindex: "0", "aria-label": o.name, "aria-valuemin": o.min, "aria-valuemax": o.max })) {
      g.setAttribute(k, v);
    }
    g.addEventListener("pointerdown", (e) => {
      if (e.button !== 0 || drag || !mayInput(o.tag) || !Number.isFinite(value)) return;
      e.preventDefault();
      // It moves with the finger, and doesn't jump to it: a touch alone changes nothing.
      drag = { id: e.pointerId, from: where(e), value: Math.max(o.min, Math.min(o.max, value)), moved: false };
      wanted = nearest(drag.value);
      g.setPointerCapture(e.pointerId);
      place();
    });
    g.addEventListener("pointermove", (e) => {
      if (drag?.id !== e.pointerId) return;
      const by = where(e) - drag.from;
      // A finger is never quite still.
      drag.moved ||= Math.abs(by) * (up ? b.height : b.width) > 6;
      wanted = nearest(drag.value + (drag.moved ? by * (o.max - o.min) : 0));
      place();
    });
    const finish = (e, set) => {
      if (drag?.id !== e.pointerId) return;
      const change = set && drag.moved && Number(wanted) !== value;
      drag = null;
      if (change) write();
      else forget();
      place();
    };
    g.addEventListener("pointerup", (e) => finish(e, true));
    for (const lost of ["pointercancel", "lostpointercapture"]) g.addEventListener(lost, (e) => finish(e, false));
    g.addEventListener("keydown", (e) => {
      const by = { ArrowUp: 1, ArrowRight: 1, ArrowDown: -1, ArrowLeft: -1 }[e.key];
      if (!by || drag) return;
      e.preventDefault();
      if (!mayInput(o.tag)) return;
      const step = o.step || Math.max(least, (o.max - o.min) / 100);
      wanted = nearest((wanted === null ? value : Number(wanted)) + by * step);
      write();
      place();
    });
    live(o.tag, (v, ok) => {
      value = ok ? Number(v) : NaN;
      if (!ok) wanted = drag = null; // nothing may be set by letting go now
      else if (!drag && wanted !== null && Math.abs(value - Number(wanted)) < least / 2) wanted = null;
      place();
    });
  },

  Switch(g, o) {
    const h = Math.min(o.height, o.width / 1.8), w = h * 1.8, y = o.y + (o.height - h) / 2;
    el("rect", { x: o.x, y: o.y, width: o.width, height: o.height, fill: "transparent" }, g);
    const track = el("rect", { class: "face", x: o.x + 1, y: y + 1, width: w - 2, height: h - 2, rx: h / 2 }, g);
    const knob = el("circle", { cy: y + h / 2, r: h / 2 - 5, fill: "#ffffff" }, g);
    const box = { x: o.x + w + 10, y: o.y, width: Math.max(0, o.width - w - 10), height: o.height };
    let on = false;
    tappable(g, o.name, () => {
      // To what it doesn't show now: a second tap before the PLC answers asks for the same.
      if (mayInput(o.tag)) input(o, on ? "0" : "1", (error) => error && notice(error));
    });
    g.setAttribute("role", "switch");
    live(o.tag, (v, ok) => {
      on = v === true;
      track.setAttribute("fill", !ok ? "#9aa5b1" : fillOf(on ? o.on_color : o.off_color));
      knob.setAttribute("cx", o.x + (ok ? (on ? w - h / 2 : h / 2) : w / 2));
      g.setAttribute("aria-checked", ok ? on : "mixed");
      g.querySelector("text")?.remove();
      label(g, box, ok ? (on ? o.on_text : o.off_text) : "?", { font_size: o.font_size, color: colorOf(o.color), align: "left" });
    });
  },

  Trend(g, o) {
    const rows = o.pens.length > 4 ? 2 : 1, across = Math.ceil(o.pens.length / rows);
    const plot = { x: o.x + 58, y: o.y + 14 + rows * 24, width: Math.max(1, o.width - 74), height: Math.max(1, o.height - 42 - rows * 24) };
    el("rect", { x: o.x, y: o.y, width: o.width, height: o.height, fill: fillOf(o.background), stroke: "#7b8794" }, g);
    const step = (o.max - o.min) / 4;
    for (let i = 0; i <= 4; i++) {
      const y = plot.y + plot.height * (1 - i / 4), x = plot.x + plot.width * i / 4;
      el("line", { x1: plot.x, y1: y, x2: plot.x + plot.width, y2: y, stroke: "#d5dae0" }, g);
      el("line", { x1: x, y1: plot.y, x2: x, y2: plot.y + plot.height, stroke: "#d5dae0" }, g);
      const t = { x: plot.x - 8, y, "font-size": 15, "text-anchor": "end", "dominant-baseline": "central", fill: INK };
      el("text", t, g).textContent = short(o.min + i * step, step);
    }
    const times = [0, 1, 2, 3, 4].map((i) => el("text", {
      x: plot.x + plot.width * i / 4, y: plot.y + plot.height + 16, "font-size": 14, fill: INK, "dominant-baseline": "central",
      "text-anchor": i === 4 ? "end" : "middle",
    }, g));
    // A nested svg cuts off what is outside.
    const inside = el("svg", plot, g);
    const lines = o.pens.map((p) => el("path", { fill: "none", stroke: p.color, "stroke-width": 2, "stroke-linejoin": "round" }, inside));
    const ruler = el("line", { y1: 0, y2: plot.height, stroke: INK, "stroke-dasharray": "4 3", visibility: "hidden" }, inside);
    const legend = o.pens.map((p, i) => {
      const w = (o.width - 16) / across;
      const s = el("svg", { x: o.x + 8 + (i % across) * w, y: o.y + 4 + Math.floor(i / across) * 24, width: Math.max(1, w - 6), height: 24 }, g);
      el("line", { x1: 0, y1: 12, x2: 16, y2: 12, stroke: p.color, "stroke-width": 4 }, s);
      const t = el("text", { x: 22, y: 12, "font-size": 16, "dominant-baseline": "central", fill: "#1f2933" }, s);
      const value = el("tspan", { "font-weight": "bold" }, t);
      el("tspan", { dx: 6 }, t).textContent = p.tag;
      return value;
    });
    const long = o.seconds * 1000, y = (v) => plot.height * (1 - (Math.max(-1e9, Math.min(1e9, v)) - o.min) / (o.max - o.min));
    const decimals = digits((o.max - o.min) / 10);
    const clock = (ms) => {
      const d = new Date(ms), two = (n) => String(n).padStart(2, "0");
      const time = `${two(d.getHours())}:${two(d.getMinutes())}`;
      return o.seconds >= 86400 ? `${two(d.getMonth() + 1)}-${two(d.getDate())} ${time}` : o.seconds >= 7200 ? time : `${time}:${two(d.getSeconds())}`;
    };
    let at = null; // where the finger or mouse is: part of the width
    const run = () => {
      const h = trends.get(o.name);
      if (!h) return;
      const now = performance.now() + h.offset, start = now - long;
      times.forEach((t, i) => (t.textContent = clock(h.clock + start + long * i / 4)));
      const x = (t) => (t - start) / long * plot.width;
      const looked = at === null ? null : start + at * long;
      ruler.setAttribute("visibility", at === null ? "hidden" : "visible");
      if (at !== null) for (const a of ["x1", "x2"]) ruler.setAttribute(a, at * plot.width);
      const then = looked === null ? null : h.steps.find(([end]) => end >= looked);
      o.pens.forEach((p, i) => {
        let d = "", pen = false, before = 0;
        const point = (t, v) => {
          d += `${pen ? "L" : "M"}${x(t).toFixed(1)} ${y(v).toFixed(1)}`;
          pen = true;
          before = v;
        };
        for (const [end, spans] of h.steps) {
          const s = spans[i];
          if (!s) {
            pen = false;
            continue;
          }
          // All at the end of the step, so that a jump is upright; peaks on the way.
          const [first, low, high, last] = s;
          const way = low === high ? [last] : last < first ? [first, high, low, last] : [first, low, high, last];
          way.forEach((v, k) => v !== way[k - 1] && point(end, v));
        }
        const t = values[p.tag], ok = Boolean(t?.ok) && socket?.readyState === WebSocket.OPEN && Number.isFinite(Number(t.v));
        if (ok && pen) point(now, before);
        if (ok) point(now, Number(t.v));
        lines[i].setAttribute("d", d);
        const type = project.tags[p.tag], v = then ? then[1][i]?.[3] : ok ? t.v : undefined;
        legend[i].textContent = v === undefined ? "–"
          : type === "Bool" ? (Number(v) ? "TRUE" : "FALSE") : format(Number(v), { tag: p.tag, decimals });
      });
    };
    const look = (e) => {
      const p = new DOMPoint(e.clientX, e.clientY).matrixTransform(svg.getScreenCTM().inverse());
      const part = (p.x - plot.x) / plot.width;
      at = part >= 0 && part <= 1 ? part : null;
      run();
    };
    g.addEventListener("pointerdown", look);
    g.addEventListener("pointermove", look);
    for (const end of ["pointerleave", "pointercancel"]) g.addEventListener(end, () => {
      at = null;
      run();
    });
    animated.push({ run, every: Math.max(250, Math.min(5000, long / 1000)), last: 0 });
  },

  AlarmList(g, o) {
    const f = o.font_size, row = f * 2.2;
    const count = Math.max(1, Math.floor((o.height - row - 8) / row));
    // A narrow list has short words, so that the alarm's text has room.
    const narrow = o.width < f * 34, all = narrow ? f * 5 : f * 10, one = narrow ? f * 3 : f * 7, date = narrow ? f * 4.8 : f * 8;
    let log = false, page = 0, drawn = "";
    const button = (x, y, width, text, on, run) => {
      const b = el("g", {}, inside);
      const box = { x, y: y + 3, width, height: row - 6 };
      el("rect", { class: "face", ...box, rx: 6, fill: on ? "#3e4c59" : "#7b8794" }, b);
      label(b, box, text, { font_size: f * 0.9, color: "#ffffff", align: "center", bold: true });
      tappable(b, text, run);
    };
    const words = (x, y, width, text, more) => {
      const s = el("svg", { x, y, width: Math.max(1, width), height: row }, inside);
      label(s, { x: 0, y: 0, width, height: row }, text.replaceAll("\n", " "), { font_size: f, color: "#1f2933", align: "left", ...more });
    };
    const time = (ms) => {
      const d = new Date(ms), two = (n) => String(n).padStart(2, "0");
      const time = `${two(d.getHours())}:${two(d.getMinutes())}:${two(d.getSeconds())}`;
      return narrow ? time : `${two(d.getMonth() + 1)}-${two(d.getDate())} ${time}`;
    };
    el("rect", { x: o.x, y: o.y, width: o.width, height: o.height, fill: fillOf(o.background), stroke: "#7b8794" }, g);
    const inside = el("svg", { x: o.x, y: o.y, width: o.width, height: o.height }, g);
    const run = () => {
      const { now, blind } = alarms;
      const list = log ? alarms.log.toReversed() : now;
      const last = Math.max(0, Math.ceil(list.length / count) - 1);
      page = Math.min(page, last);
      const rows = list.slice(page * count, (page + 1) * count);
      const waiting = now.filter((a) => !a.acked).map((a) => a.id);
      const state = JSON.stringify([rows, log, page, last, waiting, blind, now.length]);
      // Buttons stay as they are under a finger when nothing changed.
      if (state === drawn) return;
      drawn = state;
      inside.replaceChildren();
      const turn = (to) => () => {
        to();
        run();
      };
      button(4, 2, f * 6.5, `Now (${now.length})`, !log, turn(() => ((log = false), (page = 0))));
      button(8 + f * 6.5, 2, f * 3.5, "Log", log, turn(() => ((log = true), (page = 0))));
      if (last > 0) {
        button(12 + f * 10, 2, f * 2.5, "▲", page > 0, turn(() => (page = Math.max(0, page - 1))));
        button(16 + f * 12.5, 2, f * 2.5, "▼", page < last, turn(() => (page = Math.min(last, page + 1))));
        words(24 + f * 15, 2, f * 4, `${page + 1}/${last + 1}`);
      }
      if (waiting.length) button(o.width - all - 4, 2, all, narrow ? "Ack all" : "Acknowledge all", true, () => acknowledge(waiting));
      rows.forEach((a, i) => {
        const y = row + 4 + i * row, error = a.class === "error", open = !log && !a.acked;
        if (open) el("rect", { x: 0, y, width: o.width, height: row - 2, fill: "#fbe3e1" }, inside);
        el("rect", { x: 4, y: y + 2, width: 8, height: row - 6, fill: error ? "#dc3c3d" : "#fbb315" }, inside);
        words(20, y, date, time(log ? a.time : a.came));
        const kind = log ? { came: "Came", gone: "Gone", acknowledged: "Acknowledged" }[a.what] : error ? "Error" : "Warning";
        const wide = log ? f * 7 : f * 4.5;
        words(20 + date, y, wide, kind);
        const text = a.text + (log || (a.on && a.known) ? "" : !a.known ? " (no connection)" : " (gone)");
        words(20 + date + wide, y, o.width - 28 - date - wide - (open ? one + 8 : 0), text, { bold: open });
        if (open) button(o.width - one - 4, y - 1, one, narrow ? "Ack" : "Acknowledge", true, () => acknowledge([a.id]));
      });
      if (!rows.length || (!log && blind && rows.length < count)) {
        const text = [!rows.length && (log ? "Nothing happened since the start." : blind ? "" : "No alarms"),
          !log && blind && `${blind} ${blind === 1 ? "alarm is" : "alarms are"} not watched: no value from the PLC.`];
        words(20, row + 4 + rows.length * row, o.width - 28, text.filter(Boolean).join(" "), { color: "#52606d" });
      }
    };
    alarmViews.push(run);
    run();
  },

  AlarmIndicator(g, o) {
    const face = el("rect", { class: "face", x: o.x, y: o.y, width: o.width, height: o.height, rx: 8 }, g);
    const run = () => {
      const { now, blind } = alarms, n = now.length, error = now.some((a) => a.class === "error");
      const [fill, color] = error ? ["#b42318", "#ffffff"] : n ? ["#fbb315", "#1f2933"] : ["#6b7785", "#ffffff"];
      const what = error ? "alarm" : "warning";
      const text = n ? `${n} ${what}${n === 1 ? "" : "s"}` : blind ? "Alarms: ?" : "No alarms";
      face.setAttribute("fill", fillOf(fill));
      face.classList.toggle("flash", now.some((a) => !a.acked));
      g.querySelector("text")?.remove();
      label(g, o, text, { font_size: o.font_size, color: colorOf(color), align: "center", bold: true });
      g.setAttribute("aria-label", text);
    };
    if (o.screen) tappable(g, "Alarms", () => show(o.screen));
    alarmViews.push(run);
    run();
  },
};

/** Colors, visibility and movement by tags. Without their values: faded, as drawn. */
function animate(g, o) {
  const { appearance, visibility, move_x, move_y, rotate } = o.animations;
  const used = [appearance, visibility, move_x, move_y, rotate].filter(Boolean);
  g.classList.add("animated");
  g.style.transformOrigin = `${o.x + o.width / 2}px ${o.y + o.height / 2}px`;
  const now = {};
  const run = () => {
    const known = used.every((a) => Number.isFinite(now[a.tag]));
    const within = (r, v) => v >= r.from && v <= r.to;
    const range = known && appearance?.ranges.find((r) => within(r, now[appearance.tag]));
    for (const c of ["fill", "color"]) {
      if (range && range[c]) g.style.setProperty("--" + c, range[c]);
      else g.style.removeProperty("--" + c);
    }
    g.classList.toggle("flash", Boolean(range && range.flash));
    g.classList.toggle("unknown", !known);
    const shown = !known || !visibility || within(visibility, now[visibility.tag]) !== visibility.hide;
    g.style.display = shown ? "" : "none";
    const by = (m) => (known && m ? m.by * Math.max(0, Math.min(1, (now[m.tag] - m.from) / (m.to - m.from))) : 0);
    g.style.transform = `translate(${by(move_x)}px, ${by(move_y)}px) rotate(${by(rotate)}deg)`;
  };
  for (const tag of new Set(used.map((a) => a.tag))) {
    live(tag, (v, ok) => {
      now[tag] = ok ? Number(v) : NaN;
      run();
    });
  }
}

function live(tag, redraw) {
  const run = () => {
    const t = values[tag];
    redraw(t?.v, Boolean(t?.ok) && socket?.readyState === WebSocket.OPEN);
  };
  updates.push({ tag, run });
  run();
}

function format(v, o) {
  if (typeof v === "boolean") return v ? "TRUE" : "FALSE";
  const type = project.tags[o.tag];
  if (typeof v === "number" && (type === "Real" || type === "LReal")) return v.toFixed(Math.min(o.decimals, 20));
  return String(v);
}

function show(name) {
  const s = project.screens.find((s) => s.name === name);
  if (!s) return;
  current = s;
  updates = [];
  alarmViews = [];
  animated = [];
  trends.clear();
  waiting.clear();
  svg.replaceChildren();
  const { width, height } = project.panel;
  svg.setAttribute("viewBox", `0 0 ${width} ${height}`);
  el("rect", { x: 0, y: 0, width, height, fill: s.background }, svg);
  // Nothing outside the panel's area, whatever the window's shape.
  const clip = el("clipPath", { id: "panel" }, svg);
  el("rect", { x: 0, y: 0, width, height }, clip);
  const all = el("g", { "clip-path": "url(#panel)" }, svg);
  for (const o of s.objects) {
    const g = el("g", { "data-name": o.name }, all);
    draw[o.type]?.(g, o);
    if (o.animations) animate(g, o);
  }
  askTrends();
  opened();
}

/** The past of this screen's trends; an empty answer ends those of the last screen. */
function askTrends() {
  send({ type: "trends", screen: current.name });
}

setInterval(() => {
  const now = performance.now();
  for (const a of document.hidden ? [] : animated) {
    if (now - a.last >= a.every) {
      a.last = now;
      a.run();
    }
  }
}, 50);

function acknowledge(ids) {
  if (!operator) askPin();
  else if (!send({ type: "acknowledge", ids })) notice("No connection to the HMI runtime.");
}

/** The runtime runs what the project does when this screen opens. */
function opened() {
  if (current?.on_open) send({ type: "open", screen: current.name });
}

function redraw(tags) {
  for (const u of updates) if (!tags || u.tag in tags) u.run();
}

// ---- Buttons ------------------------------------------------------------------

function press(id, o, node) {
  if (down.has(id)) return;
  const d = { screen: current.name, object: o.name, node };
  if (!send({ type: "press", screen: d.screen, object: d.object })) return;
  down.set(id, d);
  node.classList.add("down");
}

function release(id, click) {
  const d = down.get(id);
  if (!d) return;
  down.delete(id);
  d.node.classList.remove("down");
  send({ type: "release", screen: d.screen, object: d.object, click });
}

function releaseAll() {
  for (const id of [...down.keys()]) release(id, false);
}

// Without pointer capture a finger may lift anywhere: listen on the window.
addEventListener("pointerup", (e) => {
  const d = down.get(e.pointerId);
  if (d) release(e.pointerId, d.node.contains(document.elementFromPoint(e.clientX, e.clientY)));
});
addEventListener("pointercancel", (e) => release(e.pointerId, false));
addEventListener("keyup", (e) => {
  if (e.key === " " || e.key === "Enter") release("key", true);
});
addEventListener("blur", releaseAll);
addEventListener("pagehide", releaseAll);
document.addEventListener("visibilitychange", () => document.hidden && releaseAll());
addEventListener("contextmenu", (e) => e.preventDefault());

// A touch panel shows no mouse pointer until a mouse moves. Browsers also report moves
// that are none, after the page changes under the pointer.
addEventListener("pointermove", (e) => {
  if (e.pointerType === "mouse" && (e.movementX || e.movementY)) document.documentElement.classList.remove("touch");
}, true);
addEventListener("pointerdown", (e) => {
  document.documentElement.classList.toggle("touch", e.pointerType === "touch");
}, true);
setInterval(() => down.size && send({ type: "hold" }), 500);
// Only a page that draws says so: the panel's browser is restarted when this stops.
setInterval(() => requestAnimationFrame(() => send({ type: "alive" })), 2000);

// ---- Keypad -------------------------------------------------------------------

const pad = $("pad"), padValue = $("pad-value"), padError = $("pad-error"), padKeys = $("pad-keys");
let padSubmit = null;
let shift = false;

/** Asks for a value; `submit` gets the text. Stays open until closePad(). */
function openPad(title, text, keys, submit, secret) {
  $("pad-title").textContent = title;
  padError.textContent = "";
  padValue.type = secret ? "password" : "text";
  padValue.value = text;
  padSubmit = submit;
  shift = false;
  drawKeys(keys);
  if (!pad.open) pad.showModal();
  padValue.focus();
  // The first key replaces the old value.
  padValue.select();
}

function closePad() {
  if (pad.open) pad.close();
}

function drawKeys(kind) {
  const text = kind === "text";
  const rows = text
    ? [..."1234567890", ..."qwertyuiop", ..."asdfghjkl", "-", ..."zxcvbnm", ",", ".", "_"]
    : ["7", "8", "9", "⌫", "4", "5", "6", "Clear", "1", "2", "3", "Esc", kind === "pin" ? "" : "−", "0", kind === "pin" ? "" : ".", "OK"];
  const keys = rows.map((k) => (text && shift ? k.toUpperCase() : k));
  if (text) keys.push("⇧", "Space", "Clear", "⌫", "Esc", "OK");
  const spans = { "⇧": 3, Space: 6, Clear: 3, "⌫": 2, Esc: 3, OK: 3 };
  pad.className = padKeys.className = text ? "text" : "number";
  padKeys.replaceChildren(...keys.map((k) => {
    if (!k) return document.createElement("span");
    const b = document.createElement("button");
    b.type = "button";
    b.textContent = k;
    if (text && spans[k]) b.style.gridColumn = `span ${spans[k]}`;
    if (k === "OK") b.className = "ok";
    if (k === "⌫") b.setAttribute("aria-label", "Backspace");
    if (k === "⇧") b.setAttribute("aria-label", "Shift");
    // Keep the focus, and with it the selection, in the field.
    b.addEventListener("pointerdown", (e) => e.preventDefault());
    b.addEventListener("click", () => key(k, kind));
    return b;
  }));
}

function key(k, kind) {
  const insert = (t) => padValue.setRangeText(t, padValue.selectionStart, padValue.selectionEnd, "end");
  switch (k) {
    case "OK": return submitPad();
    case "Esc": return closePad();
    case "Clear": padValue.value = ""; break;
    case "Space": insert(" "); break;
    case "−": insert("-"); break;
    case "⇧": shift = !shift; drawKeys(kind); break;
    case "⌫":
      if (padValue.selectionStart === padValue.selectionEnd && padValue.selectionStart > 0) {
        padValue.selectionStart -= 1;
      }
      insert("");
      break;
    default: insert(k);
  }
  padError.textContent = "";
  padValue.focus();
}

function submitPad() {
  padError.textContent = "";
  padSubmit?.(padValue.value);
}

padValue.addEventListener("keydown", (e) => {
  if (e.key === "Enter") {
    e.preventDefault();
    submitPad();
  }
});

function enterValue(o) {
  if (!operator) return askPin();
  const type = project.tags[o.tag], t = values[o.tag], screen = current.name;
  if (!t?.ok) return notice("The PLC's value is not available.");
  const limits = o.min != null && o.max != null ? ` (${o.min} to ${o.max})` : o.min != null ? ` (from ${o.min})` : o.max != null ? ` (up to ${o.max})` : "";
  const hint = type === "Bool" ? " (1 or 0)" : limits;
  const old = type === "Bool" ? (t.v ? "1" : "0") : format(t.v, o);
  openPad(o.name + hint + (o.unit ? `, ${o.unit}` : ""), old, type === "String" ? "text" : "number", (value) => {
    if (!send({ type: "input", screen, object: o.name, value })) padError.textContent = "No connection to the HMI runtime.";
  });
}

function askPin() {
  openPad("PIN to operate", "", "pin", (pin) => {
    if (!send({ type: "login", pin })) padError.textContent = "No connection to the HMI runtime.";
  }, true);
}

$("login").addEventListener("click", () => (operator ? send({ type: "logout" }) : askPin()));

// ---- Messages -----------------------------------------------------------------

let noticeTimer = 0;
function notice(text) {
  $("notice").textContent = text;
  $("notice").hidden = false;
  clearTimeout(noticeTimer);
  noticeTimer = setTimeout(() => ($("notice").hidden = true), 5000);
}

function showState() {
  const lost = Object.keys(links).filter((l) => !links[l]);
  $("banner").hidden = lost.length === 0;
  $("banner").textContent = "No connection to " + lost.join(", ");
  $("login").hidden = onPanel;
  $("login").textContent = operator ? "Log out" : "🔒 View only: log in";
}

// ---- Connection to the runtime ------------------------------------------------

function send(m) {
  if (socket?.readyState !== WebSocket.OPEN) return false;
  socket.send(JSON.stringify(m));
  return true;
}

const receive = {
  hello(m) {
    // The runtime was started again, perhaps with other screens.
    if (runId && runId !== m.run) return location.reload();
    const first = !runId;
    runId = m.run;
    onPanel = operator = m.panel;
    $("note").hidden = !m.note;
    $("note").textContent = m.note ?? "";
    const token = sessionStorage.getItem("login");
    if (token && !onPanel) send({ type: "resume", token });
    askTrends();
    if (first) opened();
    $("offline").hidden = true;
    showState();
  },
  values(m) {
    Object.assign(values, m.tags);
    Object.assign(links, m.links);
    redraw(m.tags);
    showState();
  },
  auth(m) {
    operator = m.operator;
    if (m.token) sessionStorage.setItem("login", m.token);
    else sessionStorage.removeItem("login");
    if (m.error) {
      padError.textContent = m.error;
      padValue.value = "";
    } else {
      closePad();
    }
    showState();
  },
  trend(m) {
    if (m.screen !== current?.name) return;
    let h = trends.get(m.object);
    if (!h || m.first) trends.set(m.object, (h = { steps: [] }));
    h.steps.push(...m.add);
    // The computer's clock here may differ from the panel's.
    h.offset = m.now - performance.now();
    h.clock = m.clock - m.now;
    const seconds = current.objects.find((o) => o.name === m.object).seconds;
    // One step stays beyond the left edge, for the line that leads in.
    while (h.steps.length > 2 && h.steps[1][0] < m.now - seconds * 1000) h.steps.shift();
  },
  alarms(m) {
    alarms = { now: m.now, blind: m.blind, log: [...(m.first ? [] : alarms.log), ...m.log].slice(-200) };
    for (const run of alarmViews) run();
  },
  input(m) {
    const done = waiting.get(m.object);
    if (done) {
      waiting.delete(m.object);
      return done(m.error);
    }
    if (m.error) {
      padError.textContent = m.error;
      if (!pad.open) notice(m.error);
    } else {
      closePad();
    }
  },
  screen: (m) => show(m.screen),
  notice: (m) => notice(m.text),
  login_needed: askPin,
};

function connect() {
  const s = new WebSocket(`${location.protocol === "https:" ? "wss" : "ws"}://${location.host}/ws`);
  socket = s;
  s.onmessage = (e) => {
    const m = JSON.parse(e.data);
    receive[m.type]?.(m);
  };
  s.onclose = () => {
    down.forEach((d) => d.node.classList.remove("down"));
    down.clear();
    waiting.clear();
    closePad();
    $("offline").hidden = false;
    redraw();
    setTimeout(connect, 1000);
  };
}

async function start() {
  try {
    const r = await fetch("screens.json");
    if (!r.ok) throw new Error(r.statusText);
    project = await r.json();
  } catch {
    $("offline").hidden = false;
    setTimeout(start, 2000);
    return;
  }
  document.title = project.name;
  show(project.start_screen);
  connect();
}

start();
