const $ = selector => document.querySelector(selector);
const japanese = new URLSearchParams(location.search).get("lang") === "ja";
const t = (en, ja) => japanese ? ja : en;
const icon = (button, name) => button.querySelector("use").setAttribute("href", "#" + name);

function label(button, text) {
  button.title = text;
  button.setAttribute("aria-label", text);
}

if (japanese) {
  document.documentElement.lang = "ja";
  document.title = "Kurama 鞍馬: エージェントに、鍵は渡さず使わせる";
  document.querySelectorAll("[data-ja]").forEach(el => {
    el.replaceChildren(...el.dataset.ja.split("`").map((part, index) => {
      if (index % 2 === 0) return part;
      const code = document.createElement("code");
      code.textContent = part;
      return code;
    }));
  });
  document.querySelectorAll('a[href*="/docs/guide/"]').forEach(a => {
    a.href = a.href.replace(".md", ".ja.md");
  });
  const language = $(".language");
  language.textContent = "English";
  language.lang = language.hreflang = "en";
  language.href = "?lang=en";
  $(".readme").href = "https://github.com/ynishimura/kurama/blob/main/README.ja.md";
}

const menu = $("#menu");
const closeMenu = () => menu.setAttribute("aria-expanded", "false");
menu.onclick = () => menu.setAttribute("aria-expanded", menu.getAttribute("aria-expanded") !== "true");
$("#nav").onclick = closeMenu;
document.addEventListener("keydown", event => {
  if (event.key === "Escape" && menu.getAttribute("aria-expanded") === "true") {
    closeMenu();
    menu.focus();
  }
});
const shadeHeader = () => $(".top").classList.toggle("scrolled", scrollY > 20);
window.addEventListener("scroll", shadeHeader, { passive: true });
shadeHeader();

let feedbackTimer;
async function copy(text) {
  const feedback = $("#feedback");
  try {
    await navigator.clipboard.writeText(text);
    feedback.textContent = t("Command copied", "コマンドをコピーしました");
  } catch {
    window.prompt(t("Copy command", "コマンドをコピー"), text);
  }
  clearTimeout(feedbackTimer);
  feedbackTimer = setTimeout(() => { feedback.textContent = ""; }, 1800);
}
for (const button of document.querySelectorAll(".snippet")) {
  const text = button.querySelector("code").textContent;
  label(button, t("Copy ", "コピー: ") + text);
  button.onclick = () => copy(text);
}

// The screens are recordings: docs/assets/demo/record.py keeps, for each step
// of a tour, the lines of the terminal that every key changed.
const reduced = matchMedia("(prefers-reduced-motion: reduce)");
const TYPING = 38;
// Long enough to read what is said and then look at the screen.
const reading = text => Math.max(5000, 1500 + text.length * (japanese ? 130 : 60));

function play(root, recording, ids, autoplay) {
  const screen = root.querySelector(".screen");
  const said = root.querySelector(".caption p");
  const next = root.querySelector(".next");
  const previous = root.querySelector(".previous");
  const toggle = root.querySelector(".toggle");
  const tabs = [...root.querySelectorAll("[data-tour]")];
  let tour = recording.tours.find(one => one.id === ids[0]);
  let step = 0, size = "", running = autoplay && !reduced.matches, visible = false, timer;

  function draw(frame) {
    for (const [y, runs] of Object.entries(frame)) {
      screen.children[y].replaceChildren(...runs.map(([text, style]) => {
        const [fg, bg, bold] = recording.styles[style];
        const run = document.createElement("span");
        // A kanji is two cells wide, whatever font it comes from.
        run.replaceChildren(...text.split(/([\u3000-\u9fff]+)/).map((part, index) => {
          if (index % 2 === 0) return part;
          const wide = document.createElement("span");
          wide.className = "cells";
          wide.style.width = 2 * part.length + "ch";
          wide.textContent = part;
          return wide;
        }));
        if (fg !== "default") run.style.color = "#" + fg;
        if (bg !== "default") run.style.background = "#" + bg;
        if (bold) run.className = "bold";
        return run;
      }));
    }
  }

  // The keys of a step on the button that presses them. A command typed into a
  // shell is too long for it, and the screen shows it anyway.
  function keys({ send }) {
    if (!tour.command.startsWith("kurama")) return [];
    return send.flatMap((item, index) => {
      const isKey = /^(Enter|Ctrl .|Esc|Tab|[↑↓jpsv/])$/.test(item);
      const part = document.createElement(isKey ? "kbd" : "q");
      part.textContent = item.length > 14 ? item.slice(0, 13) + "…" : item;
      return index ? [" ", part] : [part];
    });
  }

  function describe() {
    said.textContent = tour.steps[step][japanese ? "ja" : "en"].replace("--", "-\u2060-\u2060");
    const following = tour.steps[step + 1];
    next.replaceChildren(...following
      ? [t("Next", "次へ"), " ", ...keys(following)]
      : [ids.length > 1 ? t("Next tour", "次の画面へ") : t("Again", "もう一度")]);
    if (previous) previous.disabled = step === 0;
  }

  function schedule() {
    clearTimeout(timer);
    if (running && visible) timer = setTimeout(advance, reading(said.textContent));
  }

  // Show a step: at once, or key by key as it was typed.
  function show(typed) {
    clearTimeout(timer);
    describe();
    const frames = tour.steps[step][size];
    if (!typed || reduced.matches) {
      if (!typed) screen.replaceChildren(...Array.from({ length: tour.sizes[size][1] }, () => document.createElement("div")));
      const from = typed ? step : 0;
      for (const shown of tour.steps.slice(from, step + 1)) shown[size].forEach(draw);
      return schedule();
    }
    let index = 0;
    const type = () => {
      draw(frames[index++]);
      if (index < frames.length) timer = setTimeout(type, TYPING);
      else schedule();
    };
    if (frames.length) type(); else schedule();
  }

  function open(id) {
    tour = recording.tours.find(one => one.id === id);
    step = 0;
    tabs.forEach(tab => tab.setAttribute("aria-pressed", tab.dataset.tour === id));
    size = "";
    fit();
  }

  function advance() {
    if (step + 1 < tour.steps.length) {
      // Finish what is still being typed before the next key.
      clearTimeout(timer);
      show(false);
      step++;
      show(true);
    } else {
      open(ids[(ids.indexOf(tour.id) + 1) % ids.length]);
    }
  }

  function run(on) {
    running = on;
    if (toggle) {
      icon(toggle, on ? "pause" : "play");
      label(toggle, on ? t("Pause", "一時停止") : t("Play", "再生"));
    }
    schedule();
  }

  function fit() {
    // Letters under nine pixels are not read: then the narrow terminal.
    const wanted = screen.clientWidth < tour.sizes.wide[0] * .6 * 9 ? "narrow" : "wide";
    if (wanted === size) return;
    size = wanted;
    root.dataset.size = size;
    const [columns, rows] = tour.sizes[size];
    screen.style.setProperty("--columns", columns);
    screen.style.setProperty("--rows", rows);
    show(false);
  }

  next.onclick = () => { run(false); advance(); };
  if (previous) {
    label(previous, t("Back one step", "1 つ戻る"));
    previous.onclick = () => { run(false); step--; show(false); };
  }
  if (toggle) toggle.onclick = () => run(!running);
  tabs.forEach(tab => { tab.onclick = () => { run(false); open(tab.dataset.tour); }; });
  reduced.addEventListener("change", () => run(autoplay && !reduced.matches));
  run(running);
  new ResizeObserver(fit).observe(screen);
  new IntersectionObserver(([entry]) => {
    visible = entry.isIntersecting;
    schedule();
  }, { threshold: .4 }).observe(screen);
}

fetch("screens.json").then(answer => answer.json()).then(recording => {
  play($("#tour"), recording, ["agent", "connect", "aws", "api", "db", "data"], true);
  play($("#audit"), recording, ["audit"], false);
});

// A breeze across the ridge. CSS handles the flight and reduced motion.
for (let i = 0; i < 14; i++) {
  const leaf = document.createElement("i");
  leaf.style.setProperty("--x", (45 + Math.random() * 80) + "%");
  leaf.style.setProperty("--size", (4 + Math.random() * 13) + "px");
  leaf.style.setProperty("--time", (9 + Math.random() * 10) + "s");
  leaf.style.setProperty("--delay", (-Math.random() * 16) + "s");
  $(".leaves").append(leaf);
}
new IntersectionObserver(([entry]) => $(".leaves").classList.toggle("still", !entry.isIntersecting)).observe($("#hero"));
