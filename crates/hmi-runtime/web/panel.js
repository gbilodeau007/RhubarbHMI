"use strict";
const $ = (id) => document.getElementById(id);
let version = "", asking = 0, starting = 0, refused = "", last = "";

function text(id, s) {
  if ($(id).textContent !== s) $(id).textContent = s;
}

function show(s) {
  // The runtime was updated while the window was open: load the new one's page.
  if (version && s.version !== version) return location.reload();
  version = s.version;
  document.body.classList.remove("lost");
  text("name", s.name || "–");
  text("address", s.address || "no network");
  text("type", s.type);
  text("version", s.version);
  text("project", s.project);
  const links = Object.entries(s.links).map(([name, up]) => `${name}: ${up ? "connected" : "not connected"}`);
  text("links", links.join(", ") || "no connection in the project");
  $("start").disabled = !s.kiosk || s.shown || Date.now() < starting;
  text("note", !s.kiosk ? "no kiosk on this computer" : s.shown ? "running" : Date.now() < starting ? "starting…" : asking ? "press again: the desktop and its programs close" : "");
  text("alert", refused);
  $("alert").hidden = !refused;
  const now = JSON.stringify(s.messages);
  if (now === last) return;
  last = now;
  $("msgs").replaceChildren(...s.messages.reverse().map((m) => {
    const li = document.createElement("li"), t = document.createElement("time"), d = document.createElement("span");
    t.textContent = new Date(m.t).toLocaleTimeString([], { hour12: false });
    t.title = new Date(m.t).toLocaleString();
    d.textContent = m.text;
    li.append(t, d);
    return li;
  }));
}

function lost() {
  document.body.classList.add("lost");
  stopAsking();
  $("start").disabled = true;
  text("note", "");
  text("alert", "No answer from the HMI runtime");
  $("alert").hidden = false;
}

async function refresh() {
  try {
    const r = await fetch("/panel.json", { cache: "no-store", signal: AbortSignal.timeout(3000) });
    if (!r.ok) throw 0;
    show(await r.json());
  } catch {
    lost();
  }
}

function stopAsking() {
  clearTimeout(asking);
  asking = 0;
  $("start").classList.remove("ask");
}

// It closes the desktop with everything open on it, so it takes two presses.
$("start").onclick = async () => {
  refused = "";
  if (!asking) {
    $("start").classList.add("ask");
    asking = setTimeout(() => { stopAsking(); refresh(); }, 4000);
    return refresh();
  }
  stopAsking();
  starting = Date.now() + 15000;
  try {
    const r = await fetch("/panel/start", { method: "POST", headers: { "X-RhubarbHMI": "1" }, signal: AbortSignal.timeout(5000) });
    refused = (await r.json()).error || "";
  } catch {
    refused = "The start may not have reached the runtime";
  }
  if (refused) starting = 0;
  refresh();
};

(async function loop() {
  await refresh();
  setTimeout(loop, 1000);
})();
