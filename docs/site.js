// Menu on small screens: close it after a choice
const menu = document.getElementById("menu");
menu.addEventListener("click", e => { if (e.target.closest("a") && menu.matches(":popover-open")) menu.hidePopover(); });

// The screens: a list, a phone and a click wheel instead of a row of pictures
const row = document.querySelector(".shots");
if (row) {
  const shots = [...row.children], words = shots.map(s => s.querySelector("figcaption"));
  const make = (tag, name, html = "") => Object.assign(document.createElement(tag), { className: name, innerHTML: html });
  const all = make("div", "try"), phone = make("div", "phone"), texts = make("div", "texts"), list = make("ul", ""), say = make("p", "say");
  const wheel = make("div", "wheel", `<button class="up" aria-label="First screen">MENU</button><button class="back" aria-label="Previous screen"></button>
    <button class="mid" aria-label="Next screen" tabindex="-1"></button><button class="on" aria-label="Next screen"></button><button class="play" aria-label="Show all screens in turn" aria-pressed="false"></button>`);
  let at = 0, timer = 0;
  const show = i => {
    at = (i + shots.length) % shots.length;
    images.forEach((m, n) => m.hidden = n !== at);
    buttons.forEach((b, n) => n === at ? b.setAttribute("aria-current", "true") : b.removeAttribute("aria-current"));
    say.innerHTML = words[at].innerHTML;
  };
  const stop = () => { clearInterval(timer); timer = 0; play.setAttribute("aria-pressed", "false"); };
  const images = shots.map(s => s.querySelector("img"));
  const buttons = words.map((w, n) => {
    const item = make("li", ""), b = make("button", "", w.querySelector("b").textContent);
    b.onclick = () => { stop(); show(n); };
    item.append(b); list.append(item);
    return b;
  });
  const play = wheel.querySelector(".play");
  say.setAttribute("aria-live", "polite");
  phone.append(...images); texts.append(list, say); all.append(document.querySelector(".intro"), phone, texts, wheel); row.replaceWith(all);
  for (const [name, go] of [["up", () => 0], ["back", () => at - 1], ["mid", () => at + 1], ["on", () => at + 1]])
    wheel.querySelector("." + name).onclick = () => { stop(); show(go()); };
  play.onclick = () => { if (timer) return stop(); timer = setInterval(() => show(at + 1), 2000); play.setAttribute("aria-pressed", "true"); show(at + 1); };

  // Turning: one screen for every 30 degrees. Only a real turn takes the pointer, so the buttons still get their clicks
  const angle = e => { const r = wheel.getBoundingClientRect(); return Math.atan2(e.clientY - r.top - r.height / 2, e.clientX - r.left - r.width / 2) * 180 / Math.PI; };
  let last = null, turned = 0;
  wheel.onpointerdown = e => { last = angle(e); turned = 0; };
  wheel.onpointermove = e => {
    if (last === null) return;
    const now = angle(e);
    turned += (now - last + 540) % 360 - 180; last = now;
    if (Math.abs(turned) > 6 && !wheel.hasPointerCapture(e.pointerId)) { wheel.setPointerCapture(e.pointerId); stop(); }
    while (Math.abs(turned) >= 30) { show(at + Math.sign(turned)); turned -= 30 * Math.sign(turned); }
  };
  wheel.onpointerup = wheel.onpointercancel = () => last = null;
  addEventListener("pointerup", () => last = null);
  show(0);
}
